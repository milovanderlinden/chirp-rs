//! CHIRP's generic CSV format, so exports open in Python CHIRP and vice versa.

use std::io::{Read, Write};

use crate::memory::{format_freq, parse_freq, Memory, PowerLevel};
use crate::{Error, Result};

pub const HEADER: &[&str] = &[
    "Location",
    "Name",
    "Frequency",
    "Duplex",
    "Offset",
    "Tone",
    "rToneFreq",
    "cToneFreq",
    "DtcsCode",
    "DtcsPolarity",
    "RxDtcsCode",
    "CrossMode",
    "Mode",
    "TStep",
    "Skip",
    "Power",
    "Comment",
    "URCALL",
    "RPT1CALL",
    "RPT2CALL",
    "DVCODE",
];

/// One row in CHIRP's `Memory.to_csv` format.
pub fn to_row(m: &Memory) -> Vec<String> {
    vec![
        m.number.to_string(),
        m.name.clone(),
        format_freq(m.freq),
        m.duplex.to_string(),
        format_freq(m.offset),
        m.tmode.to_string(),
        format!("{:.1}", m.rtone),
        format!("{:.1}", m.ctone),
        format!("{:03}", m.dtcs),
        m.dtcs_polarity.to_string(),
        format!("{:03}", m.rx_dtcs),
        m.cross_mode.to_string(),
        m.mode.to_string(),
        format!("{:.2}", m.tuning_step),
        m.skip.to_string(),
        m.power
            .as_ref()
            .map(|p| p.label.clone())
            .unwrap_or_default(),
        m.comment.clone(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
    ]
}

/// Writes non-empty memories with a header line.
pub fn write_csv<W: Write>(w: W, mems: &[Memory]) -> Result<()> {
    let mut wr = csv::Writer::from_writer(w);
    wr.write_record(HEADER)?;
    for m in mems.iter().filter(|m| !m.empty) {
        wr.write_record(to_row(m))?;
    }
    wr.flush()?;
    Ok(())
}

/// Reads a CHIRP CSV. Columns are matched by header name, so files with
/// extra or missing optional columns still load. Power labels are resolved
/// against `power_levels`; unknown labels leave power unset.
pub fn read_csv<R: Read>(r: R, power_levels: &[PowerLevel]) -> Result<Vec<Memory>> {
    let mut rd = csv::ReaderBuilder::new().flexible(true).from_reader(r);
    let headers = rd.headers()?.clone();
    let col = |name: &str| headers.iter().position(|h| h == name);
    let loc = col("Location").ok_or_else(|| Error::Parse("CSV has no Location column".into()))?;
    let freq =
        col("Frequency").ok_or_else(|| Error::Parse("CSV has no Frequency column".into()))?;

    let mut out = Vec::new();
    for (line, rec) in rd.records().enumerate() {
        let rec = rec?;
        let get = |name: &str| {
            col(name)
                .and_then(|i| rec.get(i))
                .map(str::trim)
                .unwrap_or("")
        };
        let ctx = |e: Error| Error::Parse(format!("CSV row {}: {e}", line + 2));
        let parse_f = |s: &str| {
            s.parse::<f64>()
                .map_err(|_| Error::Parse(format!("bad number {s:?}")))
        };
        let parse_u = |s: &str| {
            s.parse::<u16>()
                .map_err(|_| Error::Parse(format!("bad code {s:?}")))
        };

        let number: u32 = rec[loc]
            .trim()
            .parse()
            .map_err(|_| Error::Parse(format!("CSV row {}: bad Location", line + 2)))?;
        let mut m = Memory::new(number);
        m.freq = parse_freq(&rec[freq]).map_err(ctx)?;
        m.name = get("Name").to_string();
        if let Some(v) = col("Duplex").and_then(|i| rec.get(i)) {
            m.duplex = v.trim().parse().map_err(ctx)?;
        }
        if let Some(v) = opt(get("Offset")) {
            m.offset = parse_freq(v).map_err(ctx)?;
        }
        if let Some(v) = col("Tone").and_then(|i| rec.get(i)) {
            m.tmode = v.trim().parse().map_err(ctx)?;
        }
        if let Some(v) = opt(get("rToneFreq")) {
            m.rtone = parse_f(v).map_err(ctx)?;
        }
        if let Some(v) = opt(get("cToneFreq")) {
            m.ctone = parse_f(v).map_err(ctx)?;
        }
        if let Some(v) = opt(get("DtcsCode")) {
            m.dtcs = parse_u(v).map_err(ctx)?;
        }
        // CHIRP: RxDtcsCode defaults to DtcsCode when the column is absent.
        m.rx_dtcs = match opt(get("RxDtcsCode")) {
            Some(v) => parse_u(v).map_err(ctx)?,
            None => m.dtcs,
        };
        if let Some(v) = opt(get("DtcsPolarity")) {
            m.dtcs_polarity = v.parse().map_err(ctx)?;
        }
        if let Some(v) = opt(get("CrossMode")) {
            m.cross_mode = v.parse().map_err(ctx)?;
        }
        if let Some(v) = opt(get("Mode")) {
            m.mode = v.parse().map_err(ctx)?;
        }
        if let Some(v) = opt(get("TStep")) {
            m.tuning_step = parse_f(v).map_err(ctx)?;
        }
        if let Some(v) = col("Skip").and_then(|i| rec.get(i)) {
            m.skip = v.trim().parse().map_err(ctx)?;
        }
        if let Some(v) = opt(get("Power")) {
            m.power = PowerLevel::find(power_levels, v).cloned();
        }
        m.comment = get("Comment").to_string();
        out.push(m);
    }
    Ok(out)
}

fn opt(s: &str) -> Option<&str> {
    (!s.is_empty()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::ToneMode;

    #[test]
    fn roundtrip() {
        let levels = [PowerLevel::new("High", 5.0), PowerLevel::new("Low", 1.0)];
        let mut m = Memory::new(3);
        m.freq = 145_600_000;
        m.duplex = crate::Duplex::Minus;
        m.offset = 600_000;
        m.tmode = ToneMode::Tone;
        m.rtone = 77.0;
        m.name = "PI2NOS".into();
        m.power = Some(levels[1].clone());
        let mut buf = Vec::new();
        write_csv(&mut buf, std::slice::from_ref(&m)).unwrap();
        let back = read_csv(&buf[..], &levels).unwrap();
        assert_eq!(back, vec![m]);
    }
}
