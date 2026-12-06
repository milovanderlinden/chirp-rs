//! What a radio supports, and memory validation against it (`chirp_common.RadioFeatures`).

use crate::memory::{CrossMode, Duplex, Memory, Mode, PowerLevel, Skip, ToneMode};
use crate::tones::is_valid_tone;

#[derive(Debug, Clone)]
pub struct RadioFeatures {
    pub memory_bounds: (u32, u32),
    /// Inclusive (low, high) Hz ranges.
    pub valid_bands: Vec<(u64, u64)>,
    pub valid_modes: Vec<Mode>,
    pub valid_tmodes: Vec<ToneMode>,
    pub valid_duplexes: Vec<Duplex>,
    pub valid_cross_modes: Vec<CrossMode>,
    pub valid_skips: Vec<Skip>,
    pub valid_power_levels: Vec<PowerLevel>,
    pub valid_name_length: usize,
    pub valid_characters: String,
    pub valid_dtcs_codes: Vec<u16>,
    pub valid_tuning_steps: Vec<f64>,
    pub has_name: bool,
    pub has_ctone: bool,
    pub has_rx_dtcs: bool,
    pub has_dtcs_polarity: bool,
    pub has_settings: bool,
    pub can_odd_split: bool,
}

impl RadioFeatures {
    /// Whether `hz` lies in any valid band.
    pub fn in_band(&self, hz: u64) -> bool {
        self.valid_bands
            .iter()
            .any(|&(lo, hi)| hz >= lo && hz <= hi)
    }

    /// Equivalent of `chirp_common.is_split`: true if the two frequencies are not in the same band.
    pub fn is_split(&self, f1: u64, f2: u64) -> bool {
        !self
            .valid_bands
            .iter()
            .any(|&(lo, hi)| f1 >= lo && f1 <= hi && f2 >= lo && f2 <= hi)
    }

    /// Returns a list of problems; empty means the memory can be stored as-is.
    pub fn validate_memory(&self, m: &Memory) -> Vec<String> {
        let mut p = Vec::new();
        let (lo, hi) = self.memory_bounds;
        if m.number < lo || m.number > hi {
            p.push(format!("location {} outside {}..={}", m.number, lo, hi));
        }
        if m.empty {
            return p;
        }
        if !self.in_band(m.freq) {
            p.push(format!(
                "frequency {} Hz is outside the supported bands",
                m.freq
            ));
        }
        if self.has_name {
            if m.name.chars().count() > self.valid_name_length {
                p.push(format!(
                    "name longer than {} characters",
                    self.valid_name_length
                ));
            }
            if let Some(c) = m.name.chars().find(|c| !self.valid_characters.contains(*c)) {
                p.push(format!("name contains unsupported character {c:?}"));
            }
        }
        if !self.valid_modes.contains(&m.mode) {
            p.push(format!("mode {} not supported", m.mode));
        }
        if !self.valid_duplexes.contains(&m.duplex) {
            p.push(format!("duplex {:?} not supported", m.duplex.as_str()));
        }
        if m.duplex == Duplex::Split && !self.in_band(m.offset) {
            p.push("split TX frequency is outside the supported bands".into());
        }
        if !self.valid_tmodes.contains(&m.tmode) {
            p.push(format!("tone mode {:?} not supported", m.tmode.as_str()));
        }
        let (tx, rx) = match m.tmode {
            ToneMode::Cross => {
                if !self.valid_cross_modes.contains(&m.cross_mode) {
                    p.push(format!("cross mode {} not supported", m.cross_mode));
                }
                m.cross_mode.parts()
            }
            ToneMode::Tone => ("Tone", ""),
            ToneMode::Tsql | ToneMode::TsqlR => ("", "Tone"),
            ToneMode::Dtcs | ToneMode::DtcsR => ("DTCS", "DTCS"),
            ToneMode::None => ("", ""),
        };
        if tx == "Tone" && !is_valid_tone(m.rtone) {
            p.push(format!("TX tone {} is not a standard CTCSS tone", m.rtone));
        }
        if rx == "Tone" && !is_valid_tone(m.ctone) {
            p.push(format!("RX tone {} is not a standard CTCSS tone", m.ctone));
        }
        if tx == "DTCS" && !self.valid_dtcs_codes.contains(&m.dtcs) {
            p.push(format!("DTCS code {:03} not supported", m.dtcs));
        }
        let rx_code = if m.tmode == ToneMode::Cross {
            m.rx_dtcs
        } else {
            m.dtcs
        };
        if rx == "DTCS" && !self.valid_dtcs_codes.contains(&rx_code) {
            p.push(format!("RX DTCS code {:03} not supported", rx_code));
        }
        if !self.valid_skips.contains(&m.skip) {
            p.push(format!("skip {:?} not supported", m.skip.as_str()));
        }
        if let Some(pw) = &m.power {
            if !self.valid_power_levels.is_empty() && !self.valid_power_levels.contains(pw) {
                p.push(format!("power level {pw} not supported"));
            }
        }
        p
    }
}
