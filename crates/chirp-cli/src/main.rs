//! `rchirp` – program radios from the command line.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};

use chirp_core::transport::SerialTransport;
use chirp_core::{format_freq, parse_freq, Memory, PowerLevel, Progress, Radio};

#[derive(Parser)]
#[command(
    name = "rchirp",
    version,
    about = "Program amateur radios (a Rust port of CHIRP)"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List supported radio models
    Models,
    /// List serial ports
    Ports,
    /// Read the radio's memory into an image file
    Download {
        #[arg(short, long)]
        port: String,
        /// Model, e.g. "UV-9R" or "Baofeng UV-82WP" (see `rchirp models`)
        #[arg(short, long)]
        model: String,
        #[arg(short, long)]
        output: PathBuf,
        /// Overwrite the output file if it exists
        #[arg(long)]
        force: bool,
    },
    /// Write an image file to the radio
    Upload {
        #[arg(short, long)]
        port: String,
        image: PathBuf,
        /// Don't ask for confirmation
        #[arg(short, long)]
        yes: bool,
    },
    /// Show the model and basic facts about an image
    Info { image: PathBuf },
    /// List channels
    List {
        image: PathBuf,
        /// Include empty channels
        #[arg(long)]
        all: bool,
    },
    /// Export channels to CHIRP CSV (or JSON if the file ends in .json)
    Export { image: PathBuf, output: PathBuf },
    /// Import channels from a CHIRP CSV into an image
    Import {
        image: PathBuf,
        csv: PathBuf,
        /// Write to this file instead of modifying IMAGE in place
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Erase channels not present in the CSV
        #[arg(long)]
        replace: bool,
    },
    /// Create or edit one channel
    Set(Box<SetArgs>),
    /// Erase one or more channels
    Erase {
        image: PathBuf,
        #[arg(required = true)]
        locations: Vec<u32>,
    },
}

#[derive(Args)]
struct SetArgs {
    image: PathBuf,
    location: u32,
    /// RX frequency in MHz
    #[arg(short, long)]
    freq: Option<String>,
    #[arg(short, long)]
    name: Option<String>,
    /// "", "+", "-", "split" or "off"
    #[arg(long, allow_hyphen_values = true)]
    duplex: Option<String>,
    /// Offset in MHz (or TX frequency with --duplex split)
    #[arg(long)]
    offset: Option<String>,
    /// "", "Tone", "TSQL", "DTCS" or "Cross"
    #[arg(long)]
    tmode: Option<String>,
    /// TX CTCSS tone (Hz)
    #[arg(long)]
    rtone: Option<f64>,
    /// RX CTCSS tone (Hz)
    #[arg(long)]
    ctone: Option<f64>,
    #[arg(long)]
    dtcs: Option<u16>,
    #[arg(long)]
    rx_dtcs: Option<u16>,
    /// NN, NR, RN or RR
    #[arg(long)]
    polarity: Option<String>,
    /// e.g. "Tone->DTCS"
    #[arg(long, allow_hyphen_values = true)]
    cross_mode: Option<String>,
    /// FM or NFM
    #[arg(long)]
    mode: Option<String>,
    /// Power level label or wattage
    #[arg(long)]
    power: Option<String>,
    /// "" or "S"
    #[arg(long)]
    skip: Option<String>,
    /// Driver-specific setting, KEY=VALUE (e.g. bcl=true, pttid=BOT)
    #[arg(long = "extra", value_name = "KEY=VALUE")]
    extra: Vec<String>,
}

/// println! that exits quietly when stdout is closed (e.g. piped into `head`).
macro_rules! out {
    ($($t:tt)*) => {{
        let mut o = std::io::stdout().lock();
        if let Err(e) = writeln!(o, $($t)*) {
            if e.kind() == std::io::ErrorKind::BrokenPipe { std::process::exit(0); }
        }
    }};
}

fn main() {
    if let Err(e) = run(Cli::parse()) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn progress_bar() -> impl FnMut(&Progress) {
    move |p: &Progress| {
        let pct = ((p.cur + 1) * 100).checked_div(p.max).unwrap_or(0);
        eprint!("\r{} {:>3}%", p.msg, pct.min(100));
        let _ = std::io::stderr().flush();
    }
}

fn open(path: &Path) -> Result<Box<dyn Radio>> {
    chirp_drivers::open_image(path).with_context(|| format!("opening {}", path.display()))
}

fn confirm(question: &str) -> Result<bool> {
    eprint!("{question} [y/N] ");
    std::io::stderr().flush()?;
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    Ok(matches!(s.trim(), "y" | "Y" | "yes"))
}

fn run(cli: Cli) -> Result<()> {
    match cli.cmd {
        Cmd::Models => {
            for m in chirp_drivers::models() {
                let aliases: Vec<String> =
                    m.aliases.iter().map(|(v, n)| format!("{v} {n}")).collect();
                if aliases.is_empty() {
                    out!("{}", m.full_name());
                } else {
                    out!("{}  (also: {})", m.full_name(), aliases.join(", "));
                }
            }
        }
        Cmd::Ports => {
            let ports = chirp_core::transport::list_ports();
            if ports.is_empty() {
                out!("no serial ports found (is the cable plugged in?)");
            }
            for p in ports {
                out!("{p}");
            }
        }
        Cmd::Download {
            port,
            model,
            output,
            force,
        } => {
            if output.exists() && !force {
                bail!("{} exists; use --force to overwrite", output.display());
            }
            let info = chirp_drivers::find_model(&model)?;
            let mut t = SerialTransport::open(&port).with_context(|| format!("opening {port}"))?;
            eprintln!("Downloading from {} on {port}...", info.full_name());
            let radio = (info.download)(&mut t, &mut progress_bar())?;
            eprintln!();
            radio.save(&output)?;
            let used = radio.memories()?.iter().filter(|m| !m.empty).count();
            out!("Saved {} ({used} channels in use)", output.display());
            out!("Tip: keep an unedited copy of this first download as a backup.");
        }
        Cmd::Upload { port, image, yes } => {
            let radio = open(&image)?;
            let info = radio.info();
            if let Some(p) = radio.prompts().pre_upload {
                eprintln!("{p}");
            }
            if !yes
                && !confirm(&format!(
                    "Upload {} to the {} on {port}?",
                    image.display(),
                    info.full_name()
                ))?
            {
                bail!("aborted");
            }
            let mut t = SerialTransport::open(&port).with_context(|| format!("opening {port}"))?;
            radio.upload(&mut t, &mut progress_bar())?;
            eprintln!();
            out!("Upload complete");
        }
        Cmd::Info { image } => {
            let radio = open(&image)?;
            let f = radio.features();
            let info = radio.info();
            out!("Model:     {}", info.full_name());
            out!(
                "Channels:  {}..={} ({} in use)",
                f.memory_bounds.0,
                f.memory_bounds.1,
                radio.memories()?.iter().filter(|m| !m.empty).count()
            );
            let bands: Vec<String> = f
                .valid_bands
                .iter()
                .map(|(a, b)| format!("{}-{} MHz", a / 1_000_000, b / 1_000_000))
                .collect();
            out!("Bands:     {}", bands.join(", "));
            let pw: Vec<String> = f
                .valid_power_levels
                .iter()
                .map(|p| format!("{} ({}W)", p.label, p.watts))
                .collect();
            out!("Power:     {}", pw.join(", "));
            out!("Name len:  {}", f.valid_name_length);
            if let Some(v) = radio.image().meta_str("chirp_version") {
                out!("Saved by:  {v}");
            }
        }
        Cmd::List { image, all } => {
            let radio = open(&image)?;
            out!(
                "{:>4}  {:<8} {:>11}  {:<5} {:>10}  {:<6} {:<12} {:<4} {:<5} {}",
                "Loc",
                "Name",
                "Freq",
                "Dup",
                "Offset",
                "Tone",
                "Value",
                "Mode",
                "Power",
                "Skip"
            );
            for m in radio.memories()? {
                if m.empty {
                    if all {
                        out!("{:>4}  (empty)", m.number);
                    }
                    continue;
                }
                out!(
                    "{:>4}  {:<8} {:>11}  {:<5} {:>10}  {:<6} {:<12} {:<4} {:<5} {}",
                    m.number,
                    m.name,
                    format_freq(m.freq),
                    m.duplex.as_str(),
                    if m.offset == 0 {
                        String::new()
                    } else {
                        format_freq(m.offset)
                    },
                    m.tmode.as_str(),
                    tone_summary(&m),
                    m.mode.as_str(),
                    m.power.as_ref().map(|p| p.label.as_str()).unwrap_or(""),
                    m.skip.as_str()
                );
            }
        }
        Cmd::Export { image, output } => {
            let radio = open(&image)?;
            let mems: Vec<Memory> = radio.memories()?.into_iter().filter(|m| !m.empty).collect();
            let file = std::fs::File::create(&output)?;
            if output.extension().is_some_and(|e| e == "json") {
                serde_json::to_writer_pretty(file, &mems)?;
            } else {
                chirp_core::csv::write_csv(file, &mems)?;
            }
            out!("Exported {} channels to {}", mems.len(), output.display());
        }
        Cmd::Import {
            image,
            csv,
            output,
            replace,
        } => {
            let mut radio = open(&image)?;
            let levels = radio.features().valid_power_levels;
            let file =
                std::fs::File::open(&csv).with_context(|| format!("opening {}", csv.display()))?;
            let mems = chirp_core::csv::read_csv(file, &levels)?;
            let mut errors = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for m in &mems {
                seen.insert(m.number);
                if let Err(e) = radio.set_memory(m) {
                    errors.push(e.to_string());
                }
            }
            if replace {
                let (lo, hi) = radio.features().memory_bounds;
                for n in (lo..=hi).filter(|n| !seen.contains(n)) {
                    radio.erase_memory(n)?;
                }
            }
            for e in &errors {
                eprintln!("skipped: {e}");
            }
            let out = output.unwrap_or(image);
            radio.save(&out)?;
            out!(
                "Imported {} of {} channels into {}",
                mems.len() - errors.len(),
                mems.len(),
                out.display()
            );
        }
        Cmd::Set(a) => set_channel(*a)?,
        Cmd::Erase { image, locations } => {
            let mut radio = open(&image)?;
            for n in &locations {
                radio.erase_memory(*n)?;
            }
            radio.save(&image)?;
            out!("Erased {} channel(s)", locations.len());
        }
    }
    Ok(())
}

fn tone_summary(m: &Memory) -> String {
    use chirp_core::ToneMode::*;
    match m.tmode {
        Tone => format!("{:.1}", m.rtone),
        Tsql => format!("{:.1}", m.ctone),
        Dtcs => format!(
            "D{:03}{}",
            m.dtcs,
            if m.dtcs_polarity.tx_reversed {
                "I"
            } else {
                "N"
            }
        ),
        Cross => {
            let (tx, rx) = m.cross_mode.parts();
            let part = |kind: &str, tone: f64, code: u16| match kind {
                "Tone" => format!("{tone:.1}"),
                "DTCS" => format!("D{code:03}"),
                _ => "-".into(),
            };
            format!(
                "{}/{}",
                part(tx, m.rtone, m.dtcs),
                part(rx, m.ctone, m.rx_dtcs)
            )
        }
        _ => String::new(),
    }
}

fn set_channel(a: SetArgs) -> Result<()> {
    let mut radio = open(&a.image)?;
    let mut m = radio.get_memory(a.location)?;
    if m.empty {
        m = Memory::new(a.location);
        m.power = radio.features().valid_power_levels.first().cloned();
        if a.freq.is_none() {
            bail!("channel {} is empty; --freq is required", a.location);
        }
    }
    if let Some(v) = &a.freq {
        m.freq = parse_freq(v)?;
    }
    if let Some(v) = a.name {
        m.name = v;
    }
    if let Some(v) = &a.duplex {
        m.duplex = v.parse()?;
    }
    if let Some(v) = &a.offset {
        m.offset = parse_freq(v)?;
    }
    if let Some(v) = &a.tmode {
        m.tmode = v.parse()?;
    }
    if let Some(v) = a.rtone {
        m.rtone = v;
    }
    if let Some(v) = a.ctone {
        m.ctone = v;
    }
    if let Some(v) = a.dtcs {
        m.dtcs = v;
    }
    if let Some(v) = a.rx_dtcs {
        m.rx_dtcs = v;
    }
    if let Some(v) = &a.polarity {
        m.dtcs_polarity = v.parse()?;
    }
    if let Some(v) = &a.cross_mode {
        m.cross_mode = v.parse()?;
    }
    if let Some(v) = &a.mode {
        m.mode = v.parse()?;
    }
    if let Some(v) = &a.skip {
        m.skip = v.parse()?;
    }
    if let Some(v) = &a.power {
        let levels = radio.features().valid_power_levels;
        m.power = Some(PowerLevel::find(&levels, v).cloned().with_context(|| {
            let names: Vec<_> = levels.iter().map(|l| l.label.as_str()).collect();
            format!("unknown power {v:?}; choose one of {}", names.join(", "))
        })?);
    }
    for kv in &a.extra {
        let (k, v) = kv.split_once('=').context("--extra expects KEY=VALUE")?;
        m.extra.insert(k.to_string(), v.to_string());
    }
    // The TSQL tone lives in ctone; make `--tmode TSQL --rtone X` do what users expect.
    if m.tmode == chirp_core::ToneMode::Tsql && a.rtone.is_some() && a.ctone.is_none() {
        m.ctone = m.rtone;
    }
    radio.set_memory(&m)?;
    radio.save(&a.image)?;
    out!(
        "Channel {} set: {} {}",
        m.number,
        format_freq(m.freq),
        m.name
    );
    Ok(())
}
