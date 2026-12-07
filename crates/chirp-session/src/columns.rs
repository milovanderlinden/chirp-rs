//! The channel table as text: what each column shows, how edits are parsed,
//! and which values a dropdown should offer. Frontends render strings and
//! pass strings back, which keeps them thin.

use chirp_core::tones::TONES;
use chirp_core::{
    format_freq, parse_freq, Duplex, Error, Memory, PowerLevel, RadioFeatures, Result, ToneMode,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Column {
    Location,
    Frequency,
    Name,
    Duplex,
    Offset,
    ToneMode,
    TxTone,
    RxTone,
    Dtcs,
    RxDtcs,
    DtcsPolarity,
    CrossMode,
    Mode,
    Power,
    Skip,
}

impl Column {
    pub const ALL: &'static [Column] = &[
        Column::Location,
        Column::Frequency,
        Column::Name,
        Column::Duplex,
        Column::Offset,
        Column::ToneMode,
        Column::TxTone,
        Column::RxTone,
        Column::Dtcs,
        Column::RxDtcs,
        Column::DtcsPolarity,
        Column::CrossMode,
        Column::Mode,
        Column::Power,
        Column::Skip,
    ];

    /// Header text, matching CHIRP's column names where it has one.
    pub fn label(&self) -> &'static str {
        match self {
            Column::Location => "Loc",
            Column::Frequency => "Frequency",
            Column::Name => "Name",
            Column::Duplex => "Duplex",
            Column::Offset => "Offset",
            Column::ToneMode => "Tone Mode",
            Column::TxTone => "Tone",
            Column::RxTone => "ToneSql",
            Column::Dtcs => "DTCS Code",
            Column::RxDtcs => "RX DTCS Code",
            Column::DtcsPolarity => "DTCS Pol",
            Column::CrossMode => "Cross Mode",
            Column::Mode => "Mode",
            Column::Power => "Power",
            Column::Skip => "Skip",
        }
    }

    pub fn editable(&self) -> bool {
        *self != Column::Location
    }

    /// The columns this radio supports, in display order.
    pub fn for_features(f: &RadioFeatures) -> Vec<Column> {
        Column::ALL
            .iter()
            .copied()
            .filter(|c| match c {
                Column::Name => f.has_name,
                Column::RxTone => f.has_ctone,
                Column::RxDtcs => f.has_rx_dtcs,
                Column::DtcsPolarity => f.has_dtcs_polarity,
                Column::CrossMode => f.valid_tmodes.contains(&ToneMode::Cross),
                Column::Power => !f.valid_power_levels.is_empty(),
                _ => true,
            })
            .collect()
    }

    /// The cell text for `m`. Empty memories show only their location.
    pub fn display(&self, m: &Memory) -> String {
        if m.empty && *self != Column::Location {
            return String::new();
        }
        match self {
            Column::Location => m.number.to_string(),
            Column::Frequency => format_freq(m.freq),
            Column::Name => m.name.clone(),
            Column::Duplex => m.duplex.as_str().to_string(),
            Column::Offset => match m.duplex {
                Duplex::Simplex | Duplex::Off => String::new(),
                _ => format_freq(m.offset),
            },
            Column::ToneMode => m.tmode.as_str().to_string(),
            Column::TxTone => format!("{:.1}", m.rtone),
            Column::RxTone => format!("{:.1}", m.ctone),
            Column::Dtcs => format!("{:03}", m.dtcs),
            Column::RxDtcs => format!("{:03}", m.rx_dtcs),
            Column::DtcsPolarity => m.dtcs_polarity.to_string(),
            Column::CrossMode => m.cross_mode.as_str().to_string(),
            Column::Mode => m.mode.as_str().to_string(),
            Column::Power => m
                .power
                .as_ref()
                .map(|p| p.label.clone())
                .unwrap_or_default(),
            Column::Skip => m.skip.as_str().to_string(),
        }
    }

    /// Whether this column means anything for `m`. A table can blank cells
    /// that don't apply (e.g. the DTCS code of a CTCSS channel); an editor
    /// should still show them.
    pub fn is_relevant(&self, m: &Memory) -> bool {
        if m.empty {
            return *self == Column::Location;
        }
        let (tx, rx) = match m.tmode {
            ToneMode::Tone => ("Tone", ""),
            ToneMode::Tsql | ToneMode::TsqlR => ("", "Tone"),
            ToneMode::Dtcs | ToneMode::DtcsR => ("DTCS", ""),
            ToneMode::Cross => m.cross_mode.parts(),
            ToneMode::None => ("", ""),
        };
        match self {
            Column::Offset => !matches!(m.duplex, Duplex::Simplex | Duplex::Off),
            Column::TxTone => tx == "Tone",
            Column::RxTone => rx == "Tone",
            Column::Dtcs => tx == "DTCS",
            Column::RxDtcs => m.tmode == ToneMode::Cross && rx == "DTCS",
            Column::DtcsPolarity => tx == "DTCS" || rx == "DTCS",
            Column::CrossMode => m.tmode == ToneMode::Cross,
            _ => true,
        }
    }

    /// [`Column::display`], or "" where the column doesn't apply to `m`.
    pub fn display_relevant(&self, m: &Memory) -> String {
        if self.is_relevant(m) {
            self.display(m)
        } else {
            String::new()
        }
    }

    /// Values a dropdown should offer, or `None` for free text.
    pub fn choices(&self, f: &RadioFeatures) -> Option<Vec<String>> {
        let strs = |v: Vec<&str>| Some(v.into_iter().map(String::from).collect());
        match self {
            Column::Duplex => strs(f.valid_duplexes.iter().map(|d| d.as_str()).collect()),
            Column::ToneMode => strs(f.valid_tmodes.iter().map(|t| t.as_str()).collect()),
            Column::CrossMode => strs(f.valid_cross_modes.iter().map(|c| c.as_str()).collect()),
            Column::Mode => strs(f.valid_modes.iter().map(|m| m.as_str()).collect()),
            Column::Skip => strs(f.valid_skips.iter().map(|s| s.as_str()).collect()),
            Column::Power => Some(
                f.valid_power_levels
                    .iter()
                    .map(|p| p.label.clone())
                    .collect(),
            ),
            Column::DtcsPolarity => strs(vec!["NN", "NR", "RN", "RR"]),
            Column::TxTone | Column::RxTone => {
                Some(TONES.iter().map(|t| format!("{t:.1}")).collect())
            }
            Column::Dtcs | Column::RxDtcs => Some(
                f.valid_dtcs_codes
                    .iter()
                    .map(|c| format!("{c:03}"))
                    .collect(),
            ),
            _ => None,
        }
    }

    /// Applies an edit to `m`. Editing an empty slot turns it into a channel
    /// with CHIRP's defaults, so a frequency is needed first.
    pub fn apply(&self, m: &mut Memory, value: &str, f: &RadioFeatures) -> Result<()> {
        let v = value.trim();
        if m.empty {
            if *self != Column::Frequency {
                return Err(Error::Parse("enter a frequency first".into()));
            }
            *m = Memory::new(m.number);
            m.power = f.valid_power_levels.first().cloned();
        }
        let num = |s: &str| {
            s.parse::<f64>()
                .map_err(|_| Error::Parse(format!("{:?} is not a number", s)))
        };
        let code = |s: &str| {
            s.parse::<u16>()
                .map_err(|_| Error::Parse(format!("{:?} is not a DTCS code", s)))
        };
        match self {
            Column::Location => return Err(Error::Parse("location cannot be edited".into())),
            Column::Frequency => {
                let old = m.freq;
                m.freq = parse_freq(v)?;
                // Moving to another band: keep the repeater offset sane by
                // dropping it, as CHIRP does for odd splits.
                if m.duplex == Duplex::Split && old != 0 && !f.is_split(m.freq, m.offset) {
                    m.duplex = Duplex::Simplex;
                    m.offset = 0;
                }
            }
            Column::Name => m.name = v.to_string(),
            Column::Duplex => m.duplex = v.parse()?,
            Column::Offset => m.offset = if v.is_empty() { 0 } else { parse_freq(v)? },
            Column::ToneMode => m.tmode = v.parse()?,
            Column::TxTone => m.rtone = num(v)?,
            Column::RxTone => m.ctone = num(v)?,
            Column::Dtcs => m.dtcs = code(v)?,
            Column::RxDtcs => m.rx_dtcs = code(v)?,
            Column::DtcsPolarity => m.dtcs_polarity = v.parse()?,
            Column::CrossMode => m.cross_mode = v.parse()?,
            Column::Mode => m.mode = v.parse()?,
            Column::Power => {
                m.power = Some(
                    PowerLevel::find(&f.valid_power_levels, v)
                        .cloned()
                        .ok_or_else(|| Error::Parse(format!("unknown power level {v:?}")))?,
                )
            }
            Column::Skip => m.skip = v.parse()?,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn irrelevant_cells_are_blank() {
        let mut m = Memory::new(1);
        m.freq = 145_500_000;
        m.tmode = ToneMode::Tsql;
        m.ctone = 77.0;
        assert_eq!(Column::RxTone.display_relevant(&m), "77.0");
        assert_eq!(Column::TxTone.display_relevant(&m), "");
        assert_eq!(Column::Dtcs.display_relevant(&m), "");
        m.tmode = ToneMode::Cross;
        m.cross_mode = chirp_core::CrossMode::ToneDtcs;
        assert!(Column::TxTone.is_relevant(&m) && Column::RxDtcs.is_relevant(&m));
        assert!(!Column::RxTone.is_relevant(&m) && !Column::Dtcs.is_relevant(&m));
    }

    #[test]
    fn every_column_has_a_label() {
        for c in Column::ALL {
            assert!(!c.label().is_empty());
        }
    }
}
