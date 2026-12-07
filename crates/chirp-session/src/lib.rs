//! Frontend-agnostic application layer for chirp-rs.
//!
//! Every frontend (the `rchirp` CLI, the COSMIC app, and any future GTK, TUI or
//! web frontend) talks to radios through this crate only. It holds everything
//! a UI needs except the UI itself:
//!
//! * [`Session`]: an open radio image with save/save-as, dirty tracking,
//!   undo/redo and CSV import/export.
//! * [`Column`]: a table view of channels as strings, with per-column parsing,
//!   validation and dropdown choices, so frontends don't reimplement them.
//! * [`job`]: download/upload on a background thread, with progress events
//!   over a plain `std::sync::mpsc` channel and cancellation. No async
//!   runtime is required, so any toolkit can poll or bridge it.
//!
//! The types frontends need are re-exported from here, so a frontend depends on
//! `chirp-session` alone and never on `chirp-core` or `chirp-drivers` directly.

pub mod columns;
pub mod job;
pub mod session;

pub use chirp_core::{
    format_freq, parse_freq, CrossMode, DtcsPolarity, Duplex, Error, Memory, Mode, ModelInfo,
    PowerLevel, Progress, RadioFeatures, Result, Skip, ToneMode,
};
pub use columns::Column;
pub use job::{CloneJob, JobEvent, JobOutcome};
pub use session::{ImportReport, Session};

/// All supported radio models.
pub fn models() -> Vec<&'static ModelInfo> {
    chirp_drivers::models()
}

/// Looks up a model by name or alias ("UV-9R Plus", "Baofeng UV-82WP", ...).
pub fn find_model(query: &str) -> Result<&'static ModelInfo> {
    chirp_drivers::find_model(query)
}

/// Serial ports on this machine, USB adapters (the usual programming
/// cables) first.
#[cfg(feature = "serial")]
pub fn serial_ports() -> Vec<String> {
    let mut ports = chirp_core::transport::list_ports();
    let rank = |p: &String| {
        if p.contains("ttyUSB") || p.contains("ttyACM") {
            0
        } else {
            1
        }
    };
    ports.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.cmp(b)));
    ports
}
