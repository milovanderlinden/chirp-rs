use chirp_drivers::baofeng::wp970i::{self, MSTRING_UV9G, MSTRING_WP970I};
use chirp_drivers::emulator::BaofengEmulator;
use chirp_session::{CloneJob, Column, Error, JobEvent, JobOutcome, Session};

fn test_image() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../chirp-drivers/tests/data/Baofeng_UV-9G.img")
}

fn open_copy() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("radio.img");
    std::fs::copy(test_image(), &path).unwrap();
    let s = Session::open(&path).unwrap();
    (dir, s)
}

#[test]
fn edit_undo_redo_and_dirty() {
    let (_d, mut s) = open_copy();
    assert_eq!(s.title(), "radio.img");
    let before = s.memory(10).unwrap();

    s.edit_cell(10, Column::Name, "PI3UTR").unwrap();
    s.edit_cell(10, Column::Power, "Low").unwrap();
    assert!(s.is_dirty());
    assert_eq!(s.title(), "radio.img*");
    assert_eq!(Column::Name.display(&s.memory(10).unwrap()), "PI3UTR");

    assert!(s.undo().unwrap());
    assert_eq!(
        s.memory(10).unwrap().power.unwrap().label,
        before.power.clone().unwrap().label
    );
    assert!(s.undo().unwrap());
    assert_eq!(s.memory(10).unwrap(), before);
    assert!(!s.undo().unwrap());
    assert!(s.redo().unwrap());
    assert_eq!(s.memory(10).unwrap().name, "PI3UTR");

    s.save().unwrap();
    assert!(!s.is_dirty());
    let reopened = Session::open(s.path().unwrap()).unwrap();
    assert_eq!(reopened.memory(10).unwrap().name, "PI3UTR");
}

#[test]
fn invalid_edits_change_nothing() {
    let (_d, mut s) = open_copy();
    let before = s.memory(10).unwrap();
    assert!(s.edit_cell(10, Column::Frequency, "300.000").is_err());
    assert!(s.edit_cell(10, Column::Name, "WAYTOOLONGNAME").is_err());
    assert!(s.edit_cell(10, Column::Power, "9000W").is_err());
    assert_eq!(s.memory(10).unwrap(), before);
    assert!(!s.can_undo());
    assert!(!s.is_dirty());
}

#[test]
fn empty_slot_needs_frequency_first() {
    let (_d, mut s) = open_copy();
    let empty = s
        .memories()
        .unwrap()
        .into_iter()
        .find(|m| m.empty)
        .unwrap()
        .number;
    assert!(s.edit_cell(empty, Column::Name, "X").is_err());
    let m = s.edit_cell(empty, Column::Frequency, "145.5").unwrap();
    assert!(!m.empty);
    assert_eq!(m.freq, 145_500_000);
    s.erase(&[empty]).unwrap();
    assert!(s.memory(empty).unwrap().empty);
}

#[test]
fn swap_is_one_undo_step() {
    let (_d, mut s) = open_copy();
    let (a, b) = (s.memory(1).unwrap(), s.memory(2).unwrap());
    s.swap(1, 2).unwrap();
    assert_eq!(s.memory(1).unwrap().freq, b.freq);
    assert_eq!(s.memory(2).unwrap().freq, a.freq);
    s.undo().unwrap();
    assert_eq!(s.memory(1).unwrap(), a);
}

#[test]
fn table_columns_and_choices() {
    let (_d, s) = open_copy();
    let cols = s.columns();
    assert!(cols.contains(&Column::Name) && cols.contains(&Column::Power));
    let rows = s.rows().unwrap();
    assert_eq!(rows.len(), 128);
    assert!(rows.iter().all(|(_, cells)| cells.len() == cols.len()));
    assert_eq!(s.choices(Column::Power).unwrap(), ["High", "Med", "Low"]);
    assert!(s.choices(Column::Name).is_none());
}

#[test]
fn csv_roundtrip_with_replace() {
    let (d, mut s) = open_copy();
    let csv = d.path().join("ch.csv");
    let n = s.export_csv(&csv).unwrap();
    let before = s.memories().unwrap();
    s.erase(&[1, 2, 3]).unwrap();
    s.edit_cell(120, Column::Frequency, "145.5").unwrap();
    let report = s.import_csv(&csv, true).unwrap();
    assert_eq!(report.imported, n);
    assert!(report.skipped.is_empty());
    let after = s.memories().unwrap();
    let strip = |v: Vec<chirp_session::Memory>| {
        v.into_iter()
            .map(|mut m| {
                m.extra.clear();
                m
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(strip(after), strip(before));
}

fn emulator_with(magic: &[u8]) -> BaofengEmulator {
    let img = std::fs::read(test_image()).unwrap();
    BaofengEmulator::new(img[..0x2000].to_vec(), magic, &img[0x2000..0x2008])
}

fn emulator() -> BaofengEmulator {
    emulator_with(MSTRING_WP970I)
}

#[test]
fn download_job_reports_progress_and_returns_session() {
    let job = CloneJob::download_with(&wp970i::UV9R, emulator());
    let mut ticks = 0;
    let outcome = job.wait(|_| ticks += 1).unwrap();
    assert!(ticks > 100);
    let JobOutcome::Downloaded(s) = outcome else {
        panic!("expected download")
    };
    assert_eq!(s.model().model, "UV-9R");
    assert!(s.is_dirty() && s.path().is_none());
    assert_eq!(s.title(), "Untitled*");
}

#[test]
fn upload_job_writes_snapshot() {
    let (_d, mut s) = open_copy();
    s.edit_cell(4, Column::Name, "UPLOAD").unwrap();
    let job = CloneJob::upload_with(&s, emulator_with(MSTRING_UV9G)).unwrap();
    assert!(matches!(job.wait(|_| {}).unwrap(), JobOutcome::Uploaded));
}

#[test]
fn cancel_stops_job() {
    let job = CloneJob::download_with(&wp970i::UV9R, SlowEmulator(emulator()));
    // Wait for the first progress event, then cancel.
    match job.next_event() {
        Some(JobEvent::Progress(_)) => {}
        Some(JobEvent::Finished(r)) => panic!("finished early: {r:?}"),
        None => panic!("no events"),
    }
    job.cancel();
    let err = job.wait(|_| {}).unwrap_err();
    assert!(matches!(err, Error::Cancelled), "{err}");
}

/// Emulator that takes a little time per block, so cancellation can land mid-clone.
struct SlowEmulator(BaofengEmulator);
impl chirp_core::Transport for SlowEmulator {
    fn configure(&mut self, b: u32, t: std::time::Duration) -> chirp_core::Result<()> {
        self.0.configure(b, t)
    }
    fn write_all(&mut self, d: &[u8]) -> chirp_core::Result<()> {
        std::thread::sleep(std::time::Duration::from_millis(2));
        self.0.write_all(d)
    }
    fn read(&mut self, n: usize) -> chirp_core::Result<Vec<u8>> {
        self.0.read(n)
    }
    fn clear_input(&mut self) -> chirp_core::Result<()> {
        self.0.clear_input()
    }
}
