//! Core building blocks for chirp-rs, a Rust port of CHIRP.
//!
//! * [`memory`] – the radio-independent channel model (`Memory`), mirroring
//!   `chirp_common.Memory` so CSV files and images stay interchangeable.
//! * [`image`] – CHIRP `.img` files (raw memory map + base64 JSON metadata).
//! * [`radio`] – the `Radio` trait drivers implement, plus model registry types.
//! * [`transport`] – byte-level serial access, mockable for tests.
//! * [`bcd`] – BCD helpers used by most clone-mode radios.

pub mod bcd;
pub mod csv;
pub mod error;
pub mod features;
pub mod image;
pub mod memory;
pub mod radio;
pub mod tones;
pub mod transport;

pub use error::{Error, Result};
pub use features::RadioFeatures;
pub use image::Image;
pub use memory::{
    format_freq, parse_freq, CrossMode, DtcsPolarity, Duplex, Memory, Mode, PowerLevel, Skip,
    ToneMode,
};
pub use radio::{ModelInfo, Progress, Prompts, Radio};
pub use transport::Transport;
