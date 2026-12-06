//! Radio-independent channel model, mirroring `chirp_common.Memory`.
//!
//! String forms of every enum match CHIRP exactly ("", "+", "TSQL",
//! "Tone->DTCS", ...) so CSV files exchange cleanly with Python CHIRP.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use crate::{Error, Result};

macro_rules! string_enum {
    ($(#[$m:meta])* $name:ident { $($var:ident => $s:expr),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name { $($var),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),+];
            pub fn as_str(&self) -> &'static str {
                match self { $($name::$var => $s),+ }
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
        impl FromStr for $name {
            type Err = Error;
            fn from_str(s: &str) -> Result<Self> {
                match s {
                    $($s => Ok($name::$var),)+
                    _ => Err(Error::Parse(format!(
                        "invalid {}: {:?}", stringify!($name), s))),
                }
            }
        }
        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
                s.serialize_str(self.as_str())
            }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
                let s = String::deserialize(d)?;
                s.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}

string_enum!(
    /// Transmit offset direction.
    Duplex { Simplex => "", Plus => "+", Minus => "-", Split => "split", Off => "off" }
);

string_enum!(
    /// Tone / squelch mode.
    ToneMode {
        None => "", Tone => "Tone", Tsql => "TSQL", Dtcs => "DTCS",
        DtcsR => "DTCS-R", TsqlR => "TSQL-R", Cross => "Cross",
    }
);

string_enum!(
    /// TX->RX combination used when `tmode` is `Cross`.
    CrossMode {
        ToneTone => "Tone->Tone", ToneDtcs => "Tone->DTCS", DtcsTone => "DTCS->Tone",
        ToneNone => "Tone->", NoneTone => "->Tone", DtcsNone => "DTCS->",
        NoneDtcs => "->DTCS", DtcsDtcs => "DTCS->DTCS",
    }
);

impl CrossMode {
    /// Splits into (tx, rx) halves, e.g. `Tone->DTCS` gives ("Tone", "DTCS").
    pub fn parts(&self) -> (&'static str, &'static str) {
        let s = self.as_str();
        let i = s.find("->").unwrap();
        (&s[..i], &s[i + 2..])
    }

    pub fn from_parts(tx: &str, rx: &str) -> Result<Self> {
        format!("{tx}->{rx}").parse()
    }
}

string_enum!(
    /// Scan behaviour.
    Skip { None => "", Skip => "S", Priority => "P" }
);

string_enum!(
    /// Modulation.
    Mode {
        Wfm => "WFM", Fm => "FM", Nfm => "NFM", Am => "AM", Nam => "NAM", Dv => "DV",
        Usb => "USB", Lsb => "LSB", Cw => "CW", Rtty => "RTTY", Dig => "DIG", Pkt => "PKT",
        Ncw => "NCW", Ncwr => "NCWR", Cwr => "CWR", P25 => "P25", Auto => "Auto",
        Rttyr => "RTTYR", Fsk => "FSK", Fskr => "FSKR", Dmr => "DMR", Dn => "DN", Nxdn => "NXDN",
    }
);

macro_rules! default_variant {
    ($($t:ident => $v:ident),+) => { $(impl Default for $t { fn default() -> Self { $t::$v } })+ };
}
default_variant!(Duplex => Simplex, ToneMode => None, CrossMode => ToneTone, Skip => None, Mode => Fm);

/// DCS polarity for TX and RX, written "NN", "NR", "RN" or "RR".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct DtcsPolarity {
    pub tx_reversed: bool,
    pub rx_reversed: bool,
}

impl fmt::Display for DtcsPolarity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let c = |r: bool| if r { 'R' } else { 'N' };
        write!(f, "{}{}", c(self.tx_reversed), c(self.rx_reversed))
    }
}

impl FromStr for DtcsPolarity {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        let b = s.as_bytes();
        let p = |c: u8| match c {
            b'N' => Ok(false),
            b'R' => Ok(true),
            _ => Err(Error::Parse(format!("invalid DTCS polarity: {s:?}"))),
        };
        if b.len() != 2 {
            return Err(Error::Parse(format!("invalid DTCS polarity: {s:?}")));
        }
        Ok(DtcsPolarity {
            tx_reversed: p(b[0])?,
            rx_reversed: p(b[1])?,
        })
    }
}

impl Serialize for DtcsPolarity {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}
impl<'de> Deserialize<'de> for DtcsPolarity {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// A transmit power level. Like CHIRP, two levels are equal when their wattage is.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerLevel {
    pub label: String,
    pub watts: f64,
}

impl PowerLevel {
    pub fn new(label: &str, watts: f64) -> Self {
        PowerLevel {
            label: label.to_string(),
            watts,
        }
    }

    /// Finds a level in `levels` by label (case-insensitive) or by "5W"/"0.5" style wattage.
    pub fn find<'a>(levels: &'a [PowerLevel], s: &str) -> Option<&'a PowerLevel> {
        let s = s.trim();
        if let Some(l) = levels.iter().find(|l| l.label.eq_ignore_ascii_case(s)) {
            return Some(l);
        }
        let w: f64 = s.trim_end_matches(['W', 'w']).parse().ok()?;
        levels.iter().find(|l| (l.watts - w).abs() < 1e-6)
    }
}

impl PartialEq for PowerLevel {
    fn eq(&self, other: &Self) -> bool {
        (self.watts - other.watts).abs() < 1e-9
    }
}

impl fmt::Display for PowerLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// One memory channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub number: u32,
    pub empty: bool,
    /// Receive frequency in Hz.
    pub freq: u64,
    pub duplex: Duplex,
    /// Offset in Hz, or the TX frequency when `duplex` is `Split`.
    pub offset: u64,
    pub name: String,
    pub tmode: ToneMode,
    /// TX CTCSS tone (Hz).
    pub rtone: f64,
    /// RX CTCSS tone (Hz).
    pub ctone: f64,
    pub dtcs: u16,
    pub rx_dtcs: u16,
    pub dtcs_polarity: DtcsPolarity,
    pub cross_mode: CrossMode,
    pub mode: Mode,
    pub tuning_step: f64,
    pub skip: Skip,
    pub power: Option<PowerLevel>,
    pub comment: String,
    /// Driver-specific per-channel settings (e.g. "bcl", "pttid", "scode").
    #[serde(default)]
    pub extra: BTreeMap<String, String>,
    /// Fields the radio does not allow to be changed on this channel.
    #[serde(default)]
    pub immutable: Vec<String>,
}

impl Memory {
    /// A non-empty memory with CHIRP's default values.
    pub fn new(number: u32) -> Self {
        Memory {
            number,
            empty: false,
            freq: 0,
            duplex: Duplex::Simplex,
            offset: 0,
            name: String::new(),
            tmode: ToneMode::None,
            rtone: 88.5,
            ctone: 88.5,
            dtcs: 23,
            rx_dtcs: 23,
            dtcs_polarity: DtcsPolarity::default(),
            cross_mode: CrossMode::ToneTone,
            mode: Mode::Fm,
            tuning_step: 5.0,
            skip: Skip::None,
            power: None,
            comment: String::new(),
            extra: BTreeMap::new(),
            immutable: Vec::new(),
        }
    }

    /// An empty memory slot.
    pub fn empty(number: u32) -> Self {
        Memory {
            empty: true,
            ..Memory::new(number)
        }
    }

    /// The transmit frequency in Hz, or `None` if TX is disabled.
    pub fn tx_freq(&self) -> Option<u64> {
        match self.duplex {
            Duplex::Simplex => Some(self.freq),
            Duplex::Plus => Some(self.freq + self.offset),
            Duplex::Minus => self.freq.checked_sub(self.offset),
            Duplex::Split => Some(self.offset),
            Duplex::Off => None,
        }
    }
}

/// Formats Hz as CHIRP does: "146.520000".
pub fn format_freq(hz: u64) -> String {
    format!("{}.{:06}", hz / 1_000_000, hz % 1_000_000)
}

/// Parses a frequency in MHz ("146.52", "446.00625") to Hz without float rounding.
pub fn parse_freq(s: &str) -> Result<u64> {
    let s = s.trim();
    let err = || Error::Parse(format!("invalid frequency: {s:?}"));
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    if whole.is_empty() && frac.is_empty() {
        return Err(err());
    }
    let whole: u64 = if whole.is_empty() {
        0
    } else {
        whole.parse().map_err(|_| err())?
    };
    if frac.len() > 6 && frac[6..].bytes().any(|b| b != b'0') {
        return Err(err());
    }
    let mut frac_digits: String = frac.chars().take(6).collect();
    if !frac_digits.chars().all(|c| c.is_ascii_digit()) {
        return Err(err());
    }
    while frac_digits.len() < 6 {
        frac_digits.push('0');
    }
    let frac: u64 = frac_digits.parse().map_err(|_| err())?;
    Ok(whole * 1_000_000 + frac)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freq_roundtrip() {
        assert_eq!(parse_freq("146.52").unwrap(), 146_520_000);
        assert_eq!(parse_freq("446.00625").unwrap(), 446_006_250);
        assert_eq!(parse_freq("146").unwrap(), 146_000_000);
        assert_eq!(format_freq(446_006_250), "446.006250");
        assert!(parse_freq("1.0000001").is_err());
        assert!(parse_freq("abc").is_err());
    }

    #[test]
    fn enums() {
        assert_eq!("".parse::<Duplex>().unwrap(), Duplex::Simplex);
        assert_eq!(CrossMode::ToneDtcs.parts(), ("Tone", "DTCS"));
        assert_eq!(
            CrossMode::from_parts("", "Tone").unwrap(),
            CrossMode::NoneTone
        );
        assert_eq!("NR".parse::<DtcsPolarity>().unwrap().to_string(), "NR");
    }
}
