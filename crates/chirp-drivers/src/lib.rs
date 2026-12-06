//! Radio drivers for chirp-rs, ported from CHIRP (GPL).
//!
//! Each driver exposes [`ModelInfo`] entries; [`models`] lists them all and
//! [`open_image`] picks the right driver for a `.img` file.

pub mod baofeng;
pub mod emulator;

use std::path::Path;

use chirp_core::{Error, Image, ModelInfo, Radio, Result};

/// Every supported model, in display order.
pub fn models() -> Vec<&'static ModelInfo> {
    baofeng::wp970i::MODELS.to_vec()
}

/// Finds a model by "Vendor Model", "Model", alias or CHIRP class name.
pub fn find_model(query: &str) -> Result<&'static ModelInfo> {
    models()
        .into_iter()
        .find(|m| m.matches(query))
        .ok_or_else(|| Error::UnknownModel(query.to_string()))
}

/// Opens an image with the driver named in its metadata, or by legacy detection.
pub fn open_image_data(image: Image) -> Result<Box<dyn Radio>> {
    if let Some(rclass) = image.meta_str("rclass") {
        if let Some(m) = models().into_iter().find(|m| m.rclass == rclass) {
            return (m.open)(image);
        }
        if let Some(model) = image.meta_str("model") {
            if let Ok(m) = find_model(model) {
                return (m.open)(image);
            }
        }
        return Err(Error::UnknownModel(rclass.to_string()));
    }
    let m = models()
        .into_iter()
        .find(|m| (m.match_image)(&image.data))
        .ok_or_else(|| Error::UnknownModel("could not detect radio model from image".into()))?;
    (m.open)(image)
}

pub fn open_image(path: impl AsRef<Path>) -> Result<Box<dyn Radio>> {
    open_image_data(Image::load(path)?)
}
