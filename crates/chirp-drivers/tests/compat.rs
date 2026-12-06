//! Compatibility tests against Python CHIRP.
//!
//! `tests/data/*.chirp.json` were produced by running Python CHIRP's driver
//! over CHIRP's own test images (see tools/refdump.py). The Rust driver must
//! decode every channel identically.

use chirp_core::Memory;
use chirp_drivers::baofeng::wp970i::{self, MSTRING_WP970I};
use chirp_drivers::emulator::BaofengEmulator;
use serde_json::Value;

fn data(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn assert_matches_reference(m: &Memory, r: &Value) {
    let n = m.number;
    let s = |k: &str| r[k].as_str().unwrap().to_string();
    let f = |k: &str| r[k].as_f64().unwrap();
    assert_eq!(m.freq, r["freq"].as_u64().unwrap(), "freq @{n}");
    assert_eq!(m.duplex.as_str(), s("duplex"), "duplex @{n}");
    assert_eq!(m.offset, r["offset"].as_u64().unwrap(), "offset @{n}");
    assert_eq!(m.name, s("name"), "name @{n}");
    assert_eq!(m.tmode.as_str(), s("tmode"), "tmode @{n}");
    assert_eq!(m.rtone, f("rtone"), "rtone @{n}");
    assert_eq!(m.ctone, f("ctone"), "ctone @{n}");
    assert_eq!(m.dtcs as u64, r["dtcs"].as_u64().unwrap(), "dtcs @{n}");
    assert_eq!(
        m.rx_dtcs as u64,
        r["rx_dtcs"].as_u64().unwrap(),
        "rx_dtcs @{n}"
    );
    assert_eq!(m.dtcs_polarity.to_string(), s("dtcs_polarity"), "pol @{n}");
    assert_eq!(m.cross_mode.as_str(), s("cross_mode"), "cross @{n}");
    assert_eq!(m.skip.as_str(), s("skip"), "skip @{n}");
    assert_eq!(m.mode.as_str(), s("mode"), "mode @{n}");
    assert_eq!(m.power.as_ref().unwrap().label, s("power"), "power @{n}");
}

fn check_image(img: &str, reference: &str, model: &str) {
    let radio = chirp_drivers::open_image(data(img)).unwrap();
    assert_eq!(radio.info().model, model);
    let reference: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(data(reference)).unwrap()).unwrap();
    let mems: Vec<Memory> = radio
        .memories()
        .unwrap()
        .into_iter()
        .filter(|m| !m.empty)
        .collect();
    assert_eq!(mems.len(), reference.len());
    for (m, r) in mems.iter().zip(&reference) {
        assert_eq!(m.number as u64, r["number"].as_u64().unwrap());
        assert_matches_reference(m, r);
    }
}

#[test]
fn uv9g_matches_python_chirp() {
    check_image("Baofeng_UV-9G.img", "Baofeng_UV-9G.chirp.json", "UV-9G");
}

#[test]
fn bfa58s_matches_python_chirp() {
    check_image(
        "Baofeng_BF-A58S.img",
        "Baofeng_BF-A58S.chirp.json",
        "BF-A58S",
    );
}

/// Writing every decoded memory back must decode to the same memory.
#[test]
fn set_get_roundtrip() {
    for img in ["Baofeng_UV-9G.img", "Baofeng_BF-A58S.img"] {
        let mut radio = chirp_drivers::open_image(data(img)).unwrap();
        let before = radio.memories().unwrap();
        for m in &before {
            radio.set_memory(m).unwrap();
        }
        assert_eq!(radio.memories().unwrap(), before, "{img}");
    }
}

/// Edge cases: DCS with reversed polarity, cross modes, split, TX off.
#[test]
fn encode_edge_cases() {
    use chirp_core::{CrossMode, Duplex, ToneMode};
    let mut radio = chirp_drivers::open_image(data("Baofeng_UV-9G.img")).unwrap();
    let base = |n: u32| {
        let mut m = Memory::new(n);
        m.freq = 145_500_000;
        m
    };
    let mut a = base(100);
    a.tmode = ToneMode::Dtcs;
    a.dtcs = 645;
    a.rx_dtcs = 645;
    a.dtcs_polarity = "RR".parse().unwrap();
    let mut b = base(101);
    b.tmode = ToneMode::Cross;
    b.cross_mode = CrossMode::ToneDtcs;
    b.rtone = 77.0;
    b.rx_dtcs = 72;
    b.dtcs_polarity = "NR".parse().unwrap();
    let mut c = base(102);
    c.duplex = Duplex::Split;
    c.offset = 435_000_000;
    let mut d = base(103);
    d.duplex = Duplex::Off;
    d.name = "TXOFF".into();
    let cases = vec![a, b, c, d];
    for c in &cases {
        radio.set_memory(c).unwrap();
        let mut back = radio.get_memory(c.number).unwrap();
        back.extra.clear();
        let mut want = c.clone();
        want.power = Some(radio.features().valid_power_levels[0].clone());
        if want.tmode == ToneMode::Cross {
            // Not stored for the unused half; CHIRP returns defaults there.
            want.dtcs = back.dtcs;
            want.ctone = back.ctone;
        }
        assert_eq!(back, want);
    }
    let mut bad = Memory::new(104);
    bad.freq = 300_000_000;
    assert!(radio.set_memory(&bad).is_err());
}

/// Full download + upload against the emulated radio.
#[test]
fn clone_protocol_roundtrip() {
    let original = chirp_core::Image::load(data("Baofeng_UV-9G.img")).unwrap();
    let mem = original.data[..0x2000].to_vec();
    let ident = &original.data[0x2000..0x2008];
    let mut emu = BaofengEmulator::new(mem.clone(), MSTRING_WP970I, ident);

    let radio = (wp970i::UV9R.download)(&mut emu, &mut |_| {}).unwrap();
    assert_eq!(&radio.image().data[..0x2000], &mem[..]);
    assert_eq!(radio.image().data.len(), 0x2008);

    let mut radio = (wp970i::UV9R.open)(radio.image().clone()).unwrap();
    let mut m = Memory::new(5);
    m.freq = 145_725_000;
    m.name = "PI3UTR".into();
    radio.set_memory(&m).unwrap();

    let mut emu = BaofengEmulator::new(mem, MSTRING_WP970I, ident);
    radio.upload(&mut emu, &mut |_| {}).unwrap();
    assert_eq!(&emu.memory[..], &radio.image().data[..0x2000]);
    // Aux area matched, so the full range including 0x1E80.. was written.
    assert!(emu.writes.iter().any(|&(a, _)| a == 0x1E80));
}

/// An image from a different radio must not overwrite calibration data.
#[test]
fn upload_skips_foreign_calibration() {
    let original = chirp_core::Image::load(data("Baofeng_UV-9G.img")).unwrap();
    let mut mem = original.data[..0x2000].to_vec();
    mem[0x1F00] ^= 0x55; // this radio's calibration differs from the image
    let mut emu = BaofengEmulator::new(mem.clone(), MSTRING_WP970I, &original.data[0x2000..0x2008]);
    let radio = (wp970i::UV9R.open)(original.clone()).unwrap();
    radio.upload(&mut emu, &mut |_| {}).unwrap();
    assert_eq!(emu.memory[0x1F00], mem[0x1F00]);
    assert!(!emu
        .writes
        .iter()
        .any(|&(a, _)| (0x1F00..0x1F60).contains(&a)));
}
