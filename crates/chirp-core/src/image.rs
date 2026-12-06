//! CHIRP `.img` files: the raw memory map, optionally followed by
//! `MAGIC` and a base64-encoded JSON metadata blob.

use base64::Engine;
use serde_json::{Map, Value};
use std::path::Path;

use crate::{Error, Result};

pub const MAGIC: &[u8] = b"\x00\xffchirp\xeeimg\x00\x01";

/// Recorded as `chirp_version`. It has no dot, so Python CHIRP parses it as
/// version 0 and never warns that the file comes from a newer CHIRP.
pub const CHIRP_VERSION_TAG: &str = "chirp-rs";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Image {
    /// The radio memory map (without metadata).
    pub data: Vec<u8>,
    pub metadata: Map<String, Value>,
}

impl Image {
    pub fn new(data: Vec<u8>) -> Self {
        Image {
            data,
            metadata: Map::new(),
        }
    }

    pub fn from_bytes(raw: &[u8]) -> Result<Self> {
        let Some(idx) = raw.windows(MAGIC.len()).position(|w| w == MAGIC) else {
            return Ok(Image::new(raw.to_vec()));
        };
        let blob = &raw[idx + MAGIC.len()..];
        let metadata = base64::engine::general_purpose::STANDARD
            .decode(blob.trim_ascii())
            .ok()
            .and_then(|b| serde_json::from_slice::<Map<String, Value>>(&b).ok())
            .unwrap_or_default();
        Ok(Image {
            data: raw[..idx].to_vec(),
            metadata,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = self.data.clone();
        if !self.metadata.is_empty() {
            out.extend_from_slice(MAGIC);
            let json = serde_json::to_vec(&self.metadata).expect("metadata serializes");
            out.extend_from_slice(
                base64::engine::general_purpose::STANDARD
                    .encode(json)
                    .as_bytes(),
            );
        }
        out
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_bytes(&std::fs::read(path)?)
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        Ok(std::fs::write(path, self.to_bytes())?)
    }

    /// Sets the identifying metadata keys CHIRP writes on save.
    pub fn stamp(&mut self, rclass: &str, vendor: &str, model: &str, variant: &str) {
        let m = &mut self.metadata;
        m.insert("rclass".into(), rclass.into());
        m.insert("vendor".into(), vendor.into());
        m.insert("model".into(), model.into());
        m.insert("variant".into(), variant.into());
        m.insert("chirp_version".into(), CHIRP_VERSION_TAG.into());
    }

    pub fn meta_str(&self, key: &str) -> Option<&str> {
        self.metadata.get(key).and_then(Value::as_str)
    }

    /// Bounds-checked slice access.
    pub fn bytes(&self, start: usize, len: usize) -> Result<&[u8]> {
        self.data
            .get(start..start + len)
            .ok_or_else(|| Error::InvalidData(format!("image too short for 0x{start:04x}+{len}")))
    }

    pub fn bytes_mut(&mut self, start: usize, len: usize) -> Result<&mut [u8]> {
        self.data
            .get_mut(start..start + len)
            .ok_or_else(|| Error::InvalidData(format!("image too short for 0x{start:04x}+{len}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_roundtrip() {
        let mut img = Image::new(vec![1, 2, 3]);
        img.stamp("UV9R", "Baofeng", "UV-9R", "");
        let back = Image::from_bytes(&img.to_bytes()).unwrap();
        assert_eq!(back, img);
        assert_eq!(back.meta_str("model"), Some("UV-9R"));
    }
}
