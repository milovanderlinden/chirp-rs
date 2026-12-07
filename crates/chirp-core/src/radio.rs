//! The interface every radio driver implements.

use crate::features::RadioFeatures;
use crate::image::Image;
use crate::memory::Memory;
use crate::transport::Transport;
use crate::{Error, Result};

/// Clone progress, reported block by block.
#[derive(Debug, Clone)]
pub struct Progress {
    pub cur: usize,
    pub max: usize,
    pub msg: String,
}

pub type ProgressFn<'a> = &'a mut dyn FnMut(&Progress);

/// Instructions to show the user before cloning.
#[derive(Debug, Clone, Default)]
pub struct Prompts {
    pub experimental: Option<&'static str>,
    pub pre_download: Option<&'static str>,
    pub pre_upload: Option<&'static str>,
}

/// A radio backed by a memory image (CHIRP's `CloneModeRadio`).
pub trait Radio: Send {
    fn info(&self) -> &'static ModelInfo;
    fn features(&self) -> RadioFeatures;
    fn get_memory(&self, number: u32) -> Result<Memory>;
    /// Validates and writes `mem` into the image.
    fn set_memory(&mut self, mem: &Memory) -> Result<()>;
    fn image(&self) -> &Image;
    /// Writes the current image to the radio.
    fn upload(&self, t: &mut dyn Transport, progress: ProgressFn) -> Result<()>;

    fn prompts(&self) -> Prompts {
        Prompts::default()
    }

    /// All memories in bounds, empty ones included.
    fn memories(&self) -> Result<Vec<Memory>> {
        let (lo, hi) = self.features().memory_bounds;
        (lo..=hi).map(|n| self.get_memory(n)).collect()
    }

    fn erase_memory(&mut self, number: u32) -> Result<()> {
        self.set_memory(&Memory::empty(number))
    }

    /// Saves as a CHIRP-compatible `.img` file.
    fn save(&self, path: &std::path::Path) -> Result<()> {
        let info = self.info();
        let mut img = self.image().clone();
        img.stamp(info.rclass, info.vendor, info.model, "");
        img.save(path)
    }
}

/// Static description of a supported model, used by the driver registry.
pub struct ModelInfo {
    pub vendor: &'static str,
    pub model: &'static str,
    /// CHIRP's Python class name, stored as `rclass` in image metadata.
    pub rclass: &'static str,
    /// Other (vendor, model) names this driver also handles.
    pub aliases: &'static [(&'static str, &'static str)],
    /// Open an image already read from disk.
    pub open: fn(Image) -> Result<Box<dyn Radio>>,
    /// Download from a radio over `Transport`.
    pub download: fn(&mut dyn Transport, ProgressFn) -> Result<Box<dyn Radio>>,
    /// Legacy detection for images without metadata.
    pub match_image: fn(&[u8]) -> bool,
}

impl ModelInfo {
    pub fn full_name(&self) -> String {
        format!("{} {}", self.vendor, self.model)
    }

    /// Matches "Vendor Model", "Model", or an alias, ignoring case and punctuation.
    pub fn matches(&self, query: &str) -> bool {
        let norm = |s: &str| {
            s.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase()
        };
        let q = norm(query);
        std::iter::once((self.vendor, self.model))
            .chain(self.aliases.iter().copied())
            .any(|(v, m)| q == norm(m) || q == norm(&format!("{v}{m}")))
            || q == norm(self.rclass)
    }
}

impl std::fmt::Debug for ModelInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ModelInfo({} {})", self.vendor, self.model)
    }
}

pub fn check_bounds(features: &RadioFeatures, number: u32) -> Result<()> {
    let (lo, hi) = features.memory_bounds;
    if number < lo || number > hi {
        return Err(Error::OutOfRange(number));
    }
    Ok(())
}
