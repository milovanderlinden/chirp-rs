// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::path::PathBuf;

use chirp_session::{CloneJob, Column, Memory, ModelInfo, Session};
use cosmic::app::context_drawer;
use cosmic::dialog::file_chooser::{self, FileFilter};
use cosmic::iced::keyboard::{self, Key, Modifiers};
use cosmic::iced::{event, Alignment, Event, Length, Subscription};
use cosmic::prelude::*;
use cosmic::widget::{self, about::About, menu};

use crate::bridge::{self, JobHandle, JobMsg};

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

pub struct App {
    core: cosmic::Core,
    session: Option<Session>,
    columns: Vec<Column>,
    /// Snapshot of the table, refreshed after every change.
    rows: Vec<(Memory, Vec<String>)>,
    selected: Option<u32>,
    /// Text being typed into the channel editor, per column.
    drafts: HashMap<Column, String>,
    editor_error: Option<String>,
    drawer: Drawer,
    about: About,
    key_binds: HashMap<menu::KeyBind, Action>,
    // radio panel
    models: Vec<&'static ModelInfo>,
    model_names: Vec<String>,
    model_idx: Option<usize>,
    ports: Vec<String>,
    port_idx: Option<usize>,
    job: Option<JobState>,
    status: Option<String>,
}

struct JobState {
    handle: JobHandle,
    label: String,
    progress: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Drawer {
    #[default]
    Channel,
    Radio,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Open,
    Save,
    SaveAs,
    ImportCsv,
    ExportCsv,
    Undo,
    Redo,
    Erase,
    RadioPanel,
    About,
}

impl menu::action::MenuAction for Action {
    type Message = Message;
    fn message(&self) -> Message {
        Message::Action(*self)
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Action(Action),
    Key(Modifiers, Key),
    // files
    Picked(Action, PathBuf),
    DialogCancelled,
    Error(String),
    // table / editor
    Select(u32),
    Draft(Column, String),
    Commit(Column),
    Choose(Column, usize),
    CloseDrawer,
    // radio
    RefreshPorts,
    PickPort(usize),
    PickModel(usize),
    Download,
    Upload,
    CancelJob,
    Job(JobMsg),
    DismissStatus,
    LaunchUrl(String),
}

fn cell_width(c: Column) -> f32 {
    match c {
        Column::Location => 48.0,
        Column::Frequency | Column::Offset => 104.0,
        Column::Name => 96.0,
        Column::CrossMode => 100.0,
        Column::RxDtcs => 110.0,
        Column::ToneMode | Column::DtcsPolarity | Column::Dtcs => 90.0,
        _ => 72.0,
    }
}

impl cosmic::Application for App {
    type Executor = cosmic::executor::Default;
    type Flags = Option<PathBuf>;
    type Message = Message;
    const APP_ID: &'static str = "io.github.milovanderlinden.ChirpRs";

    fn core(&self) -> &cosmic::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut cosmic::Core {
        &mut self.core
    }

    fn init(core: cosmic::Core, initial: Self::Flags) -> (Self, Task<cosmic::Action<Message>>) {
        let models = chirp_session::models();
        let model_names = models.iter().map(|m| m.full_name()).collect();
        let about = About::default()
            .name("CHIRP for COSMIC")
            .version(env!("CARGO_PKG_VERSION"))
            .license(env!("CARGO_PKG_LICENSE"))
            .links([
                ("Repository", REPOSITORY),
                ("Original CHIRP", "https://chirpmyradio.com"),
            ])
            .comments(
                "A Rust port of CHIRP. Radio drivers are ported from CHIRP; thanks to its authors.",
            );

        let mut app = App {
            core,
            session: None,
            columns: Vec::new(),
            rows: Vec::new(),
            selected: None,
            drafts: HashMap::new(),
            editor_error: None,
            drawer: Drawer::Radio,
            about,
            key_binds: key_binds(),
            models,
            model_names,
            model_idx: Some(0),
            ports: chirp_session::serial_ports(),
            port_idx: None,
            job: None,
            status: None,
        };
        app.port_idx = (!app.ports.is_empty()).then_some(0);
        if let Some(path) = initial {
            app.open_path(path);
        } else {
            app.core.window.show_context = true;
        }
        let task = app.update_title();
        (app, task)
    }

    fn header_start(&self) -> Vec<Element<'_, Message>> {
        let kb = &self.key_binds;
        let item = |label: &str, a: Action| menu::Item::Button(label.to_string(), None, a);
        let bar = menu::bar(vec![
            menu::Tree::with_children(
                menu::root("File").apply(Element::from),
                menu::items(
                    kb,
                    vec![
                        item("Open…", Action::Open),
                        item("Save", Action::Save),
                        item("Save as…", Action::SaveAs),
                        menu::Item::Divider,
                        item("Import CSV…", Action::ImportCsv),
                        item("Export CSV…", Action::ExportCsv),
                    ],
                ),
            ),
            menu::Tree::with_children(
                menu::root("Edit").apply(Element::from),
                menu::items(
                    kb,
                    vec![
                        item("Undo", Action::Undo),
                        item("Redo", Action::Redo),
                        menu::Item::Divider,
                        item("Erase channel", Action::Erase),
                    ],
                ),
            ),
            menu::Tree::with_children(
                menu::root("Radio").apply(Element::from),
                menu::items(kb, vec![item("Download / upload…", Action::RadioPanel)]),
            ),
            menu::Tree::with_children(
                menu::root("Help").apply(Element::from),
                menu::items(kb, vec![item("About", Action::About)]),
            ),
        ]);
        vec![bar.into()]
    }

    fn header_end(&self) -> Vec<Element<'_, Message>> {
        vec![widget::button::suggested("Radio")
            .on_press(Message::Action(Action::RadioPanel))
            .into()]
    }

    fn context_drawer(&self) -> Option<context_drawer::ContextDrawer<'_, Message>> {
        if !self.core.window.show_context {
            return None;
        }
        Some(match self.drawer {
            Drawer::About => context_drawer::about(
                &self.about,
                |url| Message::LaunchUrl(url.to_string()),
                Message::CloseDrawer,
            ),
            Drawer::Radio => {
                context_drawer::context_drawer(self.radio_panel(), Message::CloseDrawer)
                    .title("Radio")
            }
            Drawer::Channel => {
                let title = self
                    .selected
                    .map(|n| format!("Channel {n}"))
                    .unwrap_or_default();
                context_drawer::context_drawer(self.channel_editor(), Message::CloseDrawer)
                    .title(title)
            }
        })
    }

    fn view(&self) -> Element<'_, Message> {
        let mut col = widget::Column::new().spacing(8).padding([0, 12]);
        if let Some(s) = &self.status {
            col = col.push(
                widget::Row::new()
                    .push(widget::text::body(s.clone()).width(Length::Fill))
                    .push(widget::button::text("Dismiss").on_press(Message::DismissStatus))
                    .align_y(Alignment::Center),
            );
        }
        if let Some(job) = &self.job {
            col = col.push(
                widget::Row::new()
                    .push(widget::text::body(job.label.clone()))
                    .push(widget::progress_bar::determinate_linear(job.progress))
                    .push(widget::button::destructive("Cancel").on_press(Message::CancelJob))
                    .spacing(12)
                    .align_y(Alignment::Center),
            );
        }
        let body: Element<_> = if self.session.is_none() {
            widget::container(
                widget::Column::new()
                    .push(widget::text::title3("No radio image open"))
                    .push(widget::text::body(
                        "Download from your radio, or open a saved .img file.",
                    ))
                    .push(
                        widget::Row::new()
                            .push(
                                widget::button::suggested("Download from radio")
                                    .on_press(Message::Action(Action::RadioPanel)),
                            )
                            .push(
                                widget::button::standard("Open file…")
                                    .on_press(Message::Action(Action::Open)),
                            )
                            .spacing(12),
                    )
                    .spacing(12)
                    .align_x(Alignment::Center),
            )
            .center(Length::Fill)
            .into()
        } else {
            self.table()
        };
        col.push(body).into()
    }

    fn subscription(&self) -> Subscription<Message> {
        event::listen_with(|ev, status, _| match (ev, status) {
            (
                Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }),
                event::Status::Ignored,
            ) => Some(Message::Key(modifiers, key)),
            _ => None,
        })
    }

    fn update(&mut self, message: Message) -> Task<cosmic::Action<Message>> {
        if std::env::var_os("CHIRP_DEBUG").is_some() {
            eprintln!("msg: {message:?}");
        }
        match message {
            Message::Action(a) => return self.action(a),
            Message::Key(mods, key) => {
                if let Some(a) = shortcut(&self.key_binds, mods, &key) {
                    return self.action(a);
                }
            }
            Message::Picked(action, path) => self.picked(action, path),
            Message::DialogCancelled => {}
            Message::Error(e) => self.status = Some(e),
            Message::Select(n) => {
                self.selected = Some(n);
                self.reset_drafts();
                self.drawer = Drawer::Channel;
                self.core.window.show_context = true;
            }
            Message::Draft(c, v) => {
                self.drafts.insert(c, v);
            }
            Message::Commit(c) => {
                let v = self.drafts.get(&c).cloned().unwrap_or_default();
                if self.current_text(c).as_deref() != Some(v.as_str()) {
                    self.edit(c, &v);
                }
            }
            Message::Choose(c, i) => {
                if let Some(v) = self
                    .session
                    .as_ref()
                    .and_then(|s| s.choices(c))
                    .and_then(|ch| ch.get(i).cloned())
                {
                    self.edit(c, &v);
                }
            }
            Message::CloseDrawer => self.core.window.show_context = false,
            Message::RefreshPorts => {
                self.ports = chirp_session::serial_ports();
                self.port_idx = (!self.ports.is_empty()).then_some(0);
            }
            Message::PickPort(i) => self.port_idx = Some(i),
            Message::PickModel(i) => self.model_idx = Some(i),
            Message::Download => return self.start_download(),
            Message::Upload => return self.start_upload(),
            Message::CancelJob => {
                if let Some(j) = &self.job {
                    j.handle.cancel();
                }
            }
            Message::Job(m) => return self.job_event(m),
            Message::DismissStatus => self.status = None,
            Message::LaunchUrl(url) => {
                let _ = std::process::Command::new("xdg-open").arg(url).spawn();
            }
        }
        self.update_title()
    }
}

impl App {
    fn update_title(&mut self) -> Task<cosmic::Action<Message>> {
        let title = match &self.session {
            Some(s) => format!("{} — {} — CHIRP", s.title(), s.model().full_name()),
            None => "CHIRP".to_string(),
        };
        self.set_header_title(title.clone());
        match self.core.main_window_id() {
            Some(id) => self.set_window_title(title, id),
            None => Task::none(),
        }
    }

    fn refresh(&mut self) {
        match &self.session {
            Some(s) => {
                self.columns = s.columns();
                match s.rows() {
                    Ok(r) => self.rows = r,
                    Err(e) => self.status = Some(format!("Could not read channels: {e}")),
                }
            }
            None => {
                self.columns.clear();
                self.rows.clear();
            }
        }
    }

    fn current_text(&self, c: Column) -> Option<String> {
        let (s, n) = (self.session.as_ref()?, self.selected?);
        s.memory(n).ok().map(|m| c.display(&m))
    }

    fn reset_drafts(&mut self) {
        self.drafts.clear();
        self.editor_error = None;
        if let (Some(s), Some(n)) = (&self.session, self.selected) {
            if let Ok(m) = s.memory(n) {
                for c in &self.columns {
                    self.drafts.insert(*c, c.display(&m));
                }
            }
        }
    }

    fn set_session(&mut self, s: Session) {
        self.session = Some(s);
        self.selected = None;
        self.refresh();
    }

    fn open_path(&mut self, path: PathBuf) {
        match Session::open(&path) {
            Ok(s) => {
                self.set_session(s);
                self.core.window.show_context = false;
            }
            Err(e) => self.status = Some(format!("Could not open {}: {e}", path.display())),
        }
    }

    fn edit(&mut self, c: Column, value: &str) {
        let (Some(s), Some(n)) = (&mut self.session, self.selected) else {
            return;
        };
        match s.edit_cell(n, c, value) {
            Ok(_) => {
                self.refresh();
                self.reset_drafts();
            }
            Err(e) => self.editor_error = Some(format!("{}: {e}", c.label())),
        }
    }

    fn action(&mut self, a: Action) -> Task<cosmic::Action<Message>> {
        match a {
            Action::Open => return open_dialog(a, "Open radio image", "Radio images", "*.img"),
            Action::ImportCsv if self.session.is_some() => {
                return open_dialog(a, "Import CSV", "CHIRP CSV", "*.csv")
            }
            Action::SaveAs if self.session.is_some() => {
                return save_dialog(a, "Save radio image", "radio.img")
            }
            Action::ExportCsv if self.session.is_some() => {
                return save_dialog(a, "Export CSV", "channels.csv")
            }
            Action::Save => {
                let has_path = self.session.as_ref().is_some_and(|s| s.path().is_some());
                if !has_path && self.session.is_some() {
                    return save_dialog(Action::SaveAs, "Save radio image", "radio.img");
                }
                if let Some(s) = &mut self.session {
                    if let Err(e) = s.save() {
                        self.status = Some(format!("Save failed: {e}"));
                    }
                }
            }
            Action::Undo | Action::Redo => {
                if let Some(s) = &mut self.session {
                    let r = if a == Action::Undo {
                        s.undo()
                    } else {
                        s.redo()
                    };
                    if let Err(e) = r {
                        self.status = Some(e.to_string());
                    }
                    self.refresh();
                    self.reset_drafts();
                }
            }
            Action::Erase => {
                if let (Some(s), Some(n)) = (&mut self.session, self.selected) {
                    if let Err(e) = s.erase(&[n]) {
                        self.status = Some(e.to_string());
                    }
                    self.refresh();
                    self.reset_drafts();
                }
            }
            Action::RadioPanel => {
                self.drawer = Drawer::Radio;
                self.core.window.show_context = true;
            }
            Action::About => {
                self.drawer = Drawer::About;
                self.core.window.show_context = true;
            }
            _ => {}
        }
        self.update_title()
    }

    fn picked(&mut self, action: Action, path: PathBuf) {
        match action {
            Action::Open => self.open_path(path),
            Action::SaveAs => {
                if let Some(s) = &mut self.session {
                    if let Err(e) = s.save_as(&path) {
                        self.status = Some(format!("Save failed: {e}"));
                    }
                }
            }
            Action::ExportCsv => {
                if let Some(s) = &self.session {
                    self.status = Some(match s.export_csv(&path) {
                        Ok(n) => format!("Exported {n} channels to {}", path.display()),
                        Err(e) => format!("Export failed: {e}"),
                    });
                }
            }
            Action::ImportCsv => {
                if let Some(s) = &mut self.session {
                    self.status = Some(match s.import_csv(&path, false) {
                        Ok(r) if r.skipped.is_empty() => {
                            format!("Imported {} channels", r.imported)
                        }
                        Ok(r) => format!(
                            "Imported {} channels; skipped {}: {}",
                            r.imported,
                            r.skipped.len(),
                            r.skipped
                                .iter()
                                .map(|(n, w)| format!("#{n} {w}"))
                                .collect::<Vec<_>>()
                                .join("; ")
                        ),
                        Err(e) => format!("Import failed: {e}"),
                    });
                    self.refresh();
                }
            }
            _ => {}
        }
    }

    fn start_download(&mut self) -> Task<cosmic::Action<Message>> {
        let (Some(mi), Some(pi)) = (self.model_idx, self.port_idx) else {
            self.status = Some("Choose a model and a serial port first".into());
            return Task::none();
        };
        if self.session.as_ref().is_some_and(|s| s.is_dirty()) {
            self.status = Some("Save or discard your changes before downloading".into());
            return Task::none();
        }
        let model = self.models[mi];
        match CloneJob::download(model, &self.ports[pi]) {
            Ok(job) => self.run_job(job, format!("Downloading from {}", model.full_name())),
            Err(e) => {
                self.status = Some(format!("Could not open {}: {e}", self.ports[pi]));
                Task::none()
            }
        }
    }

    fn start_upload(&mut self) -> Task<cosmic::Action<Message>> {
        let (Some(s), Some(pi)) = (&self.session, self.port_idx) else {
            self.status = Some("Open an image and choose a serial port first".into());
            return Task::none();
        };
        let label = format!("Uploading to {}", s.model().full_name());
        match CloneJob::upload(s, &self.ports[pi]) {
            Ok(job) => self.run_job(job, label),
            Err(e) => {
                self.status = Some(format!("Could not start upload: {e}"));
                Task::none()
            }
        }
    }

    fn run_job(&mut self, job: CloneJob, label: String) -> Task<cosmic::Action<Message>> {
        let (handle, stream) = bridge::forward(job);
        self.job = Some(JobState {
            handle,
            label,
            progress: 0.0,
        });
        Task::run(stream, |m| cosmic::Action::App(Message::Job(m)))
    }

    fn job_event(&mut self, m: JobMsg) -> Task<cosmic::Action<Message>> {
        match m {
            JobMsg::Progress { cur, max, msg } => {
                if let Some(j) = &mut self.job {
                    j.progress = if max == 0 {
                        0.0
                    } else {
                        (cur + 1) as f32 * 100.0 / max as f32
                    };
                    j.label = msg;
                }
                return Task::none();
            }
            JobMsg::Downloaded(slot) => {
                self.job = None;
                if let Some(s) = slot.take() {
                    self.set_session(s);
                    self.status = Some(
                        "Download complete. Save a copy of this image before making changes."
                            .into(),
                    );
                    self.core.window.show_context = false;
                }
            }
            JobMsg::Uploaded => {
                self.job = None;
                self.status = Some("Upload complete".into());
            }
            JobMsg::Failed(e) => {
                self.job = None;
                self.status = Some(format!("Radio error: {e}"));
            }
        }
        self.update_title()
    }

    fn table(&self) -> Element<'_, Message> {
        let mut header = widget::Row::new().spacing(4).padding([4, 8]);
        for c in &self.columns {
            header = header.push(widget::text::heading(c.label()).width(cell_width(*c)));
        }
        let mut list = widget::Column::new().spacing(0);
        for (m, cells) in &self.rows {
            let mut r = widget::Row::new().spacing(4);
            for (c, v) in self.columns.iter().zip(cells) {
                r = r.push(widget::text::body(v.clone()).width(cell_width(*c)));
            }
            let selected = self.selected == Some(m.number);
            list = list.push(
                widget::button::custom(r)
                    .padding([4, 8])
                    .width(Length::Fill)
                    .class(if selected {
                        cosmic::theme::Button::Suggested
                    } else {
                        cosmic::theme::Button::MenuItem
                    })
                    .selected(selected)
                    .on_press(Message::Select(m.number)),
            );
        }
        widget::Column::new()
            .push(header)
            .push(widget::divider::horizontal::default())
            .push(widget::scrollable(list).height(Length::Fill))
            .into()
    }

    fn channel_editor(&self) -> Element<'_, Message> {
        let (Some(s), Some(n)) = (&self.session, self.selected) else {
            return widget::text::body("Select a channel in the table.").into();
        };
        let empty = s.memory(n).map(|m| m.empty).unwrap_or(true);
        let mut col = widget::Column::new().spacing(12);
        if empty {
            col = col.push(widget::text::body(
                "Empty channel. Enter a frequency to create it.",
            ));
        }
        if let Some(e) = &self.editor_error {
            col = col.push(widget::text::body(e.clone()).class(cosmic::theme::Text::Accent));
        }
        let mut section = widget::settings::section();
        for &c in self.columns.iter().filter(|c| c.editable()) {
            if empty && c != Column::Frequency {
                continue;
            }
            let draft = self.drafts.get(&c).cloned().unwrap_or_default();
            let control: Element<_> = match s.choices(c) {
                Some(choices) if !empty => {
                    let idx = choices.iter().position(|v| *v == draft);
                    let shown: Vec<String> = choices
                        .into_iter()
                        .map(|v| {
                            if v.is_empty() {
                                "(none)".to_string()
                            } else {
                                v
                            }
                        })
                        .collect();
                    widget::dropdown(shown, idx, move |i| Message::Choose(c, i)).into()
                }
                _ => widget::text_input("", draft)
                    .on_input(move |v| Message::Draft(c, v))
                    .on_submit(move |_| Message::Commit(c))
                    .on_unfocus(Message::Commit(c))
                    .width(160)
                    .into(),
            };
            section = section.add(widget::settings::item::builder(c.label()).control(control));
        }
        col = col.push(section);
        if !empty {
            col = col.push(
                widget::button::destructive("Erase channel")
                    .on_press(Message::Action(Action::Erase)),
            );
        }
        col.into()
    }

    fn radio_panel(&self) -> Element<'_, Message> {
        let busy = self.job.is_some();
        let mut col = widget::Column::new().spacing(16);
        col = col.push(widget::text::body(
            "Turn the radio off, connect the programming cable, turn it on, then start.",
        ));
        let ports: Element<_> = if self.ports.is_empty() {
            widget::text::body("No serial ports found").into()
        } else {
            widget::dropdown(self.ports.clone(), self.port_idx, Message::PickPort).into()
        };
        let section = widget::settings::section()
            .add(
                widget::settings::item::builder("Model").control(widget::dropdown(
                    self.model_names.clone(),
                    self.model_idx,
                    Message::PickModel,
                )),
            )
            .add(
                widget::settings::item::builder("Port").control(
                    widget::Row::new()
                        .push(ports)
                        .push(widget::button::text("Refresh").on_press(Message::RefreshPorts))
                        .spacing(8)
                        .align_y(Alignment::Center),
                ),
            );
        col = col.push(section);
        let mut dl = widget::button::suggested("Download from radio");
        let mut ul = widget::button::standard("Upload to radio");
        if !busy {
            dl = dl.on_press(Message::Download);
            if self.session.is_some() {
                ul = ul.on_press(Message::Upload);
            }
        }
        col = col.push(widget::Row::new().push(dl).push(ul).spacing(12));
        if let Some(s) = &self.session {
            col = col.push(widget::text::caption(format!(
                "Upload sends the open image ({}) to a {}.",
                s.title(),
                s.model().full_name()
            )));
        }
        col.into()
    }
}

fn key_binds() -> HashMap<menu::KeyBind, Action> {
    use menu::key_bind::Modifier::{Ctrl, Shift};
    let mut m = HashMap::new();
    let mut bind = |mods: Vec<menu::key_bind::Modifier>, k: &str, a: Action| {
        m.insert(
            menu::KeyBind {
                modifiers: mods,
                key: Key::Character(k.into()),
            },
            a,
        );
    };
    bind(vec![Ctrl], "o", Action::Open);
    bind(vec![Ctrl], "s", Action::Save);
    bind(vec![Ctrl, Shift], "s", Action::SaveAs);
    bind(vec![Ctrl], "z", Action::Undo);
    bind(vec![Ctrl, Shift], "z", Action::Redo);
    bind(vec![Ctrl], "y", Action::Redo);
    m
}

/// Exact shortcut match: the pressed modifiers must equal the binding's,
/// so Ctrl+Z (undo) never fires Ctrl+Shift+Z (redo) or the other way round.
fn shortcut(binds: &HashMap<menu::KeyBind, Action>, mods: Modifiers, key: &Key) -> Option<Action> {
    use menu::key_bind::Modifier;
    let Key::Character(pressed) = key else {
        return None;
    };
    binds.iter().find_map(|(kb, a)| {
        let Key::Character(k) = &kb.key else {
            return None;
        };
        let has = |m: Modifier| kb.modifiers.contains(&m);
        let same_mods = has(Modifier::Ctrl) == mods.control()
            && has(Modifier::Shift) == mods.shift()
            && has(Modifier::Alt) == mods.alt()
            && has(Modifier::Super) == mods.logo();
        (same_mods && k.eq_ignore_ascii_case(pressed)).then_some(*a)
    })
}

fn url_to_path(url: &url::Url) -> Result<PathBuf, String> {
    url.to_file_path()
        .map_err(|_| format!("{url} is not a local file"))
}

fn open_dialog(a: Action, title: &str, filter: &str, glob: &str) -> Task<cosmic::Action<Message>> {
    let title = title.to_string();
    let filter = FileFilter::new(filter).glob(glob);
    cosmic::task::future(async move {
        let d = file_chooser::open::Dialog::new()
            .title(title)
            .filter(filter);
        match d.open_file().await {
            Ok(r) => match url_to_path(r.url()) {
                Ok(p) => Message::Picked(a, p),
                Err(e) => Message::Error(e),
            },
            Err(file_chooser::Error::Cancelled) => Message::DialogCancelled,
            Err(e) => Message::Error(e.to_string()),
        }
    })
}

fn save_dialog(a: Action, title: &str, file_name: &str) -> Task<cosmic::Action<Message>> {
    let title = title.to_string();
    let file_name = file_name.to_string();
    cosmic::task::future(async move {
        let d = file_chooser::save::Dialog::new()
            .title(title)
            .file_name(file_name);
        match d.save_file().await {
            Ok(r) => match r.url().map(url_to_path) {
                Some(Ok(p)) => Message::Picked(a, p),
                Some(Err(e)) => Message::Error(e),
                None => Message::DialogCancelled,
            },
            Err(file_chooser::Error::Cancelled) => Message::DialogCancelled,
            Err(e) => Message::Error(e.to_string()),
        }
    })
}
