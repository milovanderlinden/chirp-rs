//! Baofeng WP970I family: UV-9R, UV-9R Plus, UV-9R Pro, UV-82WP, GT-3WP,
//! BF-A58, BF-A58S, UV-S9X3, 5RX, UV-9G, Retevis RT6.
//! Ported from CHIRP `chirp/drivers/baofeng_wp970i.py` (Jim Unroe KC9HI).
//!
//! Memory map (0x2000 bytes):
//! * 0x0000: 128 channels x 16 bytes
//! * 0x1000: 128 names x 16 bytes (7 chars used)
//! * 0x0E20..: settings (not yet exposed; preserved byte-for-byte)
//! * 0x1EC0..0x2000: firmware id, calibration ("aux") — never edited here

use std::collections::BTreeMap;

use chirp_core::bcd::{int_to_lbcd, lbcd_to_int};
use chirp_core::features::RadioFeatures;
use chirp_core::radio::{check_bounds, ProgressFn, Prompts};
use chirp_core::tones::dtcs_codes_with;
use chirp_core::{
    CrossMode, Duplex, Error, Image, Memory, Mode, ModelInfo, PowerLevel, Radio, Result, Skip,
    ToneMode, Transport,
};

use super::common::{self, CloneParams};

pub const MSTRING_WP970I: &[u8] = b"\x50\xBB\xFF\x20\x14\x04\x13";
pub const MSTRING_UV9G: &[u8] = b"\x50\xBB\xFF\x20\x12\x05\x25";
pub const MSTRING_UVS9X3: &[u8] = b"\x50\xBB\xFF\x20\x12\x07\x25";

const MEM_SIZE: usize = 0x2000;
const CHANNELS: u32 = 128;
const NAMES_BASE: usize = 0x1000;

pub const LIST_PTTID: &[&str] = &["Off", "BOT", "EOT", "Both"];
pub const STEPS: &[f64] = &[2.5, 5.0, 6.25, 10.0, 12.5, 20.0, 25.0, 50.0];
const VALID_PUNCT: &str = "!@#$%^&*()+-=[]:\";'<>?,./";
const TXPOWER_HIGH: u8 = 0x00;
const TXPOWER_LOW: u8 = 0x02;

const VHF: (u64, u64) = (130_000_000, 180_000_000);
const VHF2: (u64, u64) = (200_000_000, 260_000_000);
const UHF: (u64, u64) = (400_000_000, 521_000_000);

const RANGES: &[(usize, usize)] = &[
    (0x0000, 0x0DF0),
    (0x0E00, 0x1800),
    (0x1EE0, 0x1EF0),
    (0x1F60, 0x1F70),
    (0x1F80, 0x1F90),
    (0x1FC0, 0x1FD0),
];

const PW_HML: &[(&str, f64)] = &[("High", 5.0), ("Med", 3.0), ("Low", 1.0)];
const PW_HL: &[(&str, f64)] = &[("High", 5.0), ("Low", 1.0)];
const PW_UV9G: &[(&str, f64)] = &[("High", 5.0), ("Med", 1.0), ("Low", 0.5)];

/// Per-model differences within the family.
pub struct Config {
    pub info: &'static ModelInfo,
    pub name_len: usize,
    pub power_levels: &'static [(&'static str, f64)],
    /// High/Low radios store power as 0x00/0x02 instead of an index.
    pub tri_band: bool,
    pub magics: &'static [&'static [u8]],
    pub bands: &'static [(u64, u64)],
    /// Firmware ids (at 0x1EF0) for legacy images without metadata.
    pub fileid: &'static [&'static [u8]],
    /// Whether legacy (metadata-less) images may be detected as this model.
    pub legacy_match: bool,
}

impl Config {
    fn clone_params(&self) -> CloneParams {
        CloneParams {
            magics: self.magics,
            magic_response_length: 8,
            fw_ver_start: 0x1EF0,
            recv_block_size: 0x40,
            mem_size: MEM_SIZE,
            ack_block: true,
            ranges: RANGES,
            send_block_size: 0x10,
            vendor: self.info.vendor,
        }
    }

    fn power_levels(&self) -> Vec<PowerLevel> {
        self.power_levels
            .iter()
            .map(|&(l, w)| PowerLevel::new(l, w))
            .collect()
    }

    /// CHIRP `match_model` for images that carry no metadata.
    fn match_legacy(&self, data: &[u8]) -> bool {
        if !self.legacy_match || !(data.len() == 0x2008 || data.len() == 0x2010) {
            return false;
        }
        if data.len() > 0x2008 {
            data[0x2008..0x2010].starts_with(self.info.model.as_bytes())
        } else {
            self.fileid.contains(&&data[0x1EF0..0x1EF7])
        }
    }
}

pub struct Wp970i {
    cfg: &'static Config,
    image: Image,
}

impl Wp970i {
    pub fn new(cfg: &'static Config, image: Image) -> Result<Self> {
        if image.data.len() < MEM_SIZE {
            return Err(Error::InvalidData(format!(
                "image is {} bytes, expected at least {MEM_SIZE}",
                image.data.len()
            )));
        }
        Ok(Wp970i { cfg, image })
    }

    fn dtcs_codes() -> Vec<u16> {
        dtcs_codes_with(&[645])
    }

    /// Decodes a tone word: returns ("", "Tone", "DTCS"), CTCSS Hz, DCS code, reversed.
    fn decode_tone(raw: u16, codes: &[u16]) -> Result<(&'static str, f64, u16, bool)> {
        if raw == 0 || raw == 0xFFFF {
            Ok(("", 0.0, 0, false))
        } else if raw >= 0x0258 {
            Ok(("Tone", raw as f64 / 10.0, 0, false))
        } else {
            let (idx, rev) = if raw >= 0x6A {
                (raw - 0x6A, true)
            } else {
                (raw - 1, false)
            };
            let code = *codes
                .get(idx as usize)
                .ok_or_else(|| Error::InvalidData(format!("invalid DCS index 0x{raw:04x}")))?;
            Ok(("DTCS", 0.0, code, rev))
        }
    }
}

impl Radio for Wp970i {
    fn info(&self) -> &'static ModelInfo {
        self.cfg.info
    }

    fn features(&self) -> RadioFeatures {
        let mut chars: String = ('A'..='Z').chain('a'..='z').collect();
        chars.push(' ');
        chars.push_str("1234567890");
        chars.push_str(VALID_PUNCT);
        RadioFeatures {
            memory_bounds: (0, CHANNELS - 1),
            valid_bands: self.cfg.bands.to_vec(),
            valid_modes: vec![Mode::Nfm, Mode::Fm],
            valid_tmodes: vec![
                ToneMode::None,
                ToneMode::Tone,
                ToneMode::Tsql,
                ToneMode::Dtcs,
                ToneMode::Cross,
            ],
            valid_duplexes: vec![
                Duplex::Simplex,
                Duplex::Minus,
                Duplex::Plus,
                Duplex::Split,
                Duplex::Off,
            ],
            valid_cross_modes: vec![
                CrossMode::ToneTone,
                CrossMode::DtcsNone,
                CrossMode::NoneDtcs,
                CrossMode::ToneDtcs,
                CrossMode::DtcsTone,
                CrossMode::NoneTone,
                CrossMode::DtcsDtcs,
            ],
            valid_skips: vec![Skip::None, Skip::Skip],
            valid_power_levels: self.cfg.power_levels(),
            valid_name_length: self.cfg.name_len,
            valid_characters: chars,
            valid_dtcs_codes: Self::dtcs_codes(),
            valid_tuning_steps: STEPS.to_vec(),
            has_name: true,
            has_ctone: true,
            has_rx_dtcs: true,
            has_dtcs_polarity: true,
            has_settings: false,
            can_odd_split: true,
        }
    }

    fn get_memory(&self, number: u32) -> Result<Memory> {
        let features = self.features();
        check_bounds(&features, number)?;
        let raw = self.image.bytes(number as usize * 16, 16)?;
        let nam = self.image.bytes(NAMES_BASE + number as usize * 16, 16)?;

        if raw[0] == 0xFF {
            return Ok(Memory::empty(number));
        }
        let mut mem = Memory::new(number);
        mem.freq = lbcd_to_int(&raw[0..4]) * 10;

        let tx_raw = &raw[4..8];
        if tx_raw == [0xFF; 4] || tx_raw == [0x00; 4] {
            mem.duplex = Duplex::Off;
            mem.offset = 0;
        } else {
            let tx = lbcd_to_int(tx_raw) * 10;
            if tx != mem.freq {
                if features.is_split(mem.freq, tx) {
                    mem.duplex = Duplex::Split;
                    mem.offset = tx;
                } else if tx < mem.freq {
                    mem.duplex = Duplex::Minus;
                    mem.offset = mem.freq - tx;
                } else {
                    mem.duplex = Duplex::Plus;
                    mem.offset = tx - mem.freq;
                }
            }
        }

        // The OEM software may leave 0xFF mid-name.
        mem.name = nam[..7]
            .iter()
            .map(|&b| if b == 0xFF { ' ' } else { b as char })
            .collect::<String>()
            .trim_end()
            .to_string();

        let codes = Self::dtcs_codes();
        let rxtone = u16::from_le_bytes([raw[8], raw[9]]);
        let txtone = u16::from_le_bytes([raw[10], raw[11]]);
        let (txmode, rtone, dtcs, tx_rev) = Self::decode_tone(txtone, &codes)?;
        let (rxmode, ctone, rx_dtcs, rx_rev) = Self::decode_tone(rxtone, &codes)?;
        if txmode == "Tone" {
            mem.rtone = rtone;
        }
        if txmode == "DTCS" {
            mem.dtcs = dtcs;
        }
        if rxmode == "Tone" {
            mem.ctone = ctone;
        }
        if rxmode == "DTCS" {
            mem.rx_dtcs = rx_dtcs;
        }
        mem.dtcs_polarity.tx_reversed = tx_rev;
        mem.dtcs_polarity.rx_reversed = rx_rev;

        mem.tmode = if txmode == "Tone" && rxmode.is_empty() {
            ToneMode::Tone
        } else if txmode == "Tone" && rxmode == "Tone" && mem.rtone == mem.ctone {
            ToneMode::Tsql
        } else if txmode == "DTCS" && rxmode == "DTCS" && mem.dtcs == mem.rx_dtcs {
            ToneMode::Dtcs
        } else if !rxmode.is_empty() || !txmode.is_empty() {
            mem.cross_mode = CrossMode::from_parts(txmode, rxmode)?;
            ToneMode::Cross
        } else {
            ToneMode::None
        };

        let (b12, b14, b15) = (raw[12], raw[14], raw[15]);
        let scode = b12 & 0x0F;
        let lowpower = b14 & 0x03;
        let wide = (b15 >> 6) & 1 == 1;
        let bcl = (b15 >> 3) & 1 == 1;
        let scan = (b15 >> 2) & 1 == 1;
        let pttid = b15 & 0x03;

        if !scan {
            mem.skip = Skip::Skip;
        }
        let levels = self.cfg.power_levels();
        mem.power = Some(if self.cfg.tri_band {
            match lowpower {
                TXPOWER_LOW => levels[1].clone(),
                _ => levels[0].clone(),
            }
        } else {
            levels.get(lowpower as usize).unwrap_or(&levels[0]).clone()
        });
        mem.mode = if wide { Mode::Fm } else { Mode::Nfm };

        let mut extra = BTreeMap::new();
        extra.insert("bcl".into(), bcl.to_string());
        extra.insert("pttid".into(), LIST_PTTID[pttid as usize].to_string());
        extra.insert("scode".into(), (scode + 1).to_string());
        mem.extra = extra;
        Ok(mem)
    }

    fn set_memory(&mut self, mem: &Memory) -> Result<()> {
        let features = self.features();
        check_bounds(&features, mem.number)?;
        let problems = features.validate_memory(mem);
        if !problems.is_empty() {
            return Err(Error::Validation {
                number: mem.number,
                problems,
            });
        }
        let n = mem.number as usize;
        let name_len = self.cfg.name_len;

        if mem.empty {
            self.image.bytes_mut(n * 16, 16)?.fill(0xFF);
            self.image.bytes_mut(NAMES_BASE + n * 16, 16)?.fill(0xFF);
            return Ok(());
        }

        let mut raw = [0u8; 16];
        int_to_lbcd(mem.freq / 10, &mut raw[0..4]);
        match mem.duplex {
            Duplex::Off => raw[4..8].fill(0xFF),
            _ => int_to_lbcd(mem.tx_freq().unwrap_or(mem.freq) / 10, &mut raw[4..8]),
        }

        let codes = Self::dtcs_codes();
        let dcs_index = |code: u16| -> Result<u16> {
            codes
                .iter()
                .position(|&c| c == code)
                .map(|i| i as u16 + 1)
                .ok_or_else(|| Error::InvalidData(format!("unsupported DCS code {code:03}")))
        };
        let tone10 = |hz: f64| (hz * 10.0).round() as u16;

        let (mut txtone, mut rxtone) = (0u16, 0u16);
        let (mut txmode, mut rxmode) = ("", "");
        match mem.tmode {
            ToneMode::Tone => txtone = tone10(mem.rtone),
            ToneMode::Tsql => {
                txtone = tone10(mem.ctone);
                rxtone = tone10(mem.ctone);
            }
            ToneMode::Dtcs => {
                txmode = "DTCS";
                rxmode = "DTCS";
                txtone = dcs_index(mem.dtcs)?;
                rxtone = txtone;
            }
            ToneMode::Cross => {
                (txmode, rxmode) = mem.cross_mode.parts();
                txtone = match txmode {
                    "Tone" => tone10(mem.rtone),
                    "DTCS" => dcs_index(mem.dtcs)?,
                    _ => 0,
                };
                rxtone = match rxmode {
                    "Tone" => tone10(mem.ctone),
                    "DTCS" => dcs_index(mem.rx_dtcs)?,
                    _ => 0,
                };
            }
            ToneMode::None => {}
            other => {
                return Err(Error::InvalidData(format!(
                    "tone mode {other} not supported"
                )))
            }
        }
        if txmode == "DTCS" && mem.dtcs_polarity.tx_reversed {
            txtone += 0x69;
        }
        if rxmode == "DTCS" && mem.dtcs_polarity.rx_reversed {
            rxtone += 0x69;
        }
        raw[8..10].copy_from_slice(&rxtone.to_le_bytes());
        raw[10..12].copy_from_slice(&txtone.to_le_bytes());

        let lowpower = if self.cfg.tri_band {
            let levels = self.cfg.power_levels();
            match &mem.power {
                Some(p) if *p == levels[1] => TXPOWER_LOW,
                _ => TXPOWER_HIGH,
            }
        } else {
            match &mem.power {
                None => 0,
                Some(p) => self
                    .cfg
                    .power_levels()
                    .iter()
                    .position(|l| l == p)
                    .ok_or_else(|| Error::InvalidData(format!("unsupported power level {p}")))?
                    as u8,
            }
        };

        let get = |k: &str| mem.extra.get(k).map(String::as_str);
        let bcl = matches!(get("bcl"), Some("true" | "True" | "1" | "on"));
        let pttid = match get("pttid") {
            Some(s) => LIST_PTTID
                .iter()
                .position(|v| v.eq_ignore_ascii_case(s))
                .ok_or_else(|| Error::InvalidData(format!("invalid pttid {s:?}")))?
                as u8,
            None => 0,
        };
        let scode = match get("scode") {
            Some(s) => match s.parse::<u8>() {
                Ok(v @ 1..=16) => v - 1,
                _ => return Err(Error::InvalidData(format!("invalid scode {s:?} (1-15)"))),
            },
            None => 0,
        };

        raw[12] = scode & 0x0F;
        raw[14] = lowpower & 0x03;
        raw[15] = ((mem.mode == Mode::Fm) as u8) << 6
            | (bcl as u8) << 3
            | ((mem.skip != Skip::Skip) as u8) << 2
            | (pttid & 0x03);

        self.image.bytes_mut(n * 16, 16)?.copy_from_slice(&raw);
        let name_bytes: Vec<u8> = mem.name.chars().map(|c| c as u32 as u8).collect();
        let nam = self.image.bytes_mut(NAMES_BASE + n * 16, 16)?;
        for (i, b) in nam.iter_mut().take(name_len).enumerate() {
            *b = *name_bytes.get(i).unwrap_or(&0xFF);
        }
        Ok(())
    }

    fn image(&self) -> &Image {
        &self.image
    }

    fn upload(&self, t: &mut dyn Transport, progress: ProgressFn) -> Result<()> {
        common::upload(t, &self.cfg.clone_params(), &self.image.data, progress)
    }

    fn prompts(&self) -> Prompts {
        Prompts {
            experimental: Some(
                "This driver is a beta version. Save an unedited copy of your first \
                 successful download to an .img file.",
            ),
            pre_download: Some(
                "1 - Turn off your radio\n2 - Connect your interface cable\n\
                 3 - Turn on your radio\n4 - Start the download",
            ),
            pre_upload: Some(
                "1 - Turn off your radio\n2 - Connect your interface cable\n\
                 3 - Turn on your radio\n4 - Start the upload",
            ),
        }
    }
}

macro_rules! wp_model {
    ($info:ident, $cfg:ident, $vendor:expr, $model:expr, $rclass:expr, aliases: $aliases:expr,
     name_len: $nl:expr, power: $pw:expr, tri_band: $tb:expr, magics: $mg:expr,
     bands: $bands:expr, fileid: $fid:expr, legacy: $leg:expr) => {
        pub static $info: ModelInfo = ModelInfo {
            vendor: $vendor,
            model: $model,
            rclass: $rclass,
            aliases: $aliases,
            open: |img| Ok(Box::new(Wp970i::new(&$cfg, img)?)),
            download: |t, p| {
                let data = common::download(t, &$cfg.clone_params(), p)?;
                Ok(Box::new(Wp970i::new(&$cfg, Image::new(data))?))
            },
            match_image: |d| $cfg.match_legacy(d),
        };
        pub static $cfg: Config = Config {
            info: &$info,
            name_len: $nl,
            power_levels: $pw,
            tri_band: $tb,
            magics: $mg,
            bands: $bands,
            fileid: $fid,
            legacy_match: $leg,
        };
    };
}

const STD_BANDS: &[(u64, u64)] = &[VHF, UHF];
const TRI_BANDS: &[(u64, u64)] = &[VHF, VHF2, UHF];
const RX5_BANDS: &[(u64, u64)] = &[
    (108_000_000, 136_000_000),
    (136_000_000, 174_000_000),
    VHF2,
    (350_000_000, 390_000_000),
    (400_000_000, 520_000_000),
];

wp_model!(WP970I, WP970I_CFG, "Baofeng", "WP970I", "WP970I", aliases: &[],
    name_len: 6, power: PW_HML, tri_band: false, magics: &[MSTRING_WP970I],
    bands: STD_BANDS, fileid: &[], legacy: true);
wp_model!(BFA58, BFA58_CFG, "Baofeng", "BF-A58", "BFA58",
    aliases: &[("Rugged", "RH5X"), ("Baofeng", "UV-9R Pro")],
    name_len: 7, power: PW_HML, tri_band: false, magics: &[MSTRING_WP970I],
    bands: STD_BANDS, fileid: &[b"BFT515 ", b"BFT517 "], legacy: true);
wp_model!(UV82WP, UV82WP_CFG, "Baofeng", "UV-82WP", "UV82WP", aliases: &[],
    name_len: 6, power: PW_HML, tri_band: false, magics: &[MSTRING_WP970I],
    bands: STD_BANDS, fileid: &[], legacy: true);
wp_model!(GT3WP, GT3WP_CFG, "Baofeng", "GT-3WP", "GT3WP", aliases: &[],
    name_len: 7, power: PW_HML, tri_band: false, magics: &[MSTRING_WP970I],
    bands: STD_BANDS, fileid: &[], legacy: true);
wp_model!(RT6, RT6_CFG, "Retevis", "RT6", "RT6", aliases: &[],
    name_len: 6, power: PW_HML, tri_band: false, magics: &[MSTRING_WP970I],
    bands: STD_BANDS, fileid: &[], legacy: true);
wp_model!(BFA58S, BFA58S_CFG, "Baofeng", "BF-A58S", "BFA58S", aliases: &[("Baofeng", "UV-82III")],
    name_len: 7, power: PW_HL, tri_band: true, magics: &[MSTRING_WP970I],
    bands: TRI_BANDS, fileid: &[], legacy: true);
wp_model!(UVS9X3, UVS9X3_CFG, "Baofeng", "UV-S9X3", "UVS9X3", aliases: &[],
    name_len: 7, power: PW_HL, tri_band: true, magics: &[MSTRING_UVS9X3],
    bands: TRI_BANDS, fileid: &[], legacy: true);
wp_model!(BF5RX, BF5RX_CFG, "Baofeng", "5RX", "BF5RXRadio", aliases: &[],
    name_len: 7, power: PW_HL, tri_band: true, magics: &[MSTRING_UVS9X3],
    bands: RX5_BANDS, fileid: &[], legacy: true);
wp_model!(UV9R, UV9R_CFG, "Baofeng", "UV-9R", "UV9R",
    aliases: &[("Baofeng", "UV-9R Plus"), ("Baofeng", "UV-9R+"), ("Baofeng", "UV-S9 Plus")],
    name_len: 7, power: PW_HML, tri_band: false, magics: &[MSTRING_WP970I],
    bands: STD_BANDS, fileid: &[], legacy: true);
wp_model!(UV9G, UV9G_CFG, "Baofeng", "UV-9G", "UV9G", aliases: &[],
    name_len: 7, power: PW_UV9G, tri_band: false, magics: &[MSTRING_UV9G],
    bands: STD_BANDS, fileid: &[], legacy: false);

pub static MODELS: &[&ModelInfo] = &[
    &UV9R, &UV82WP, &BFA58, &BFA58S, &GT3WP, &UV9G, &UVS9X3, &BF5RX, &WP970I, &RT6,
];
