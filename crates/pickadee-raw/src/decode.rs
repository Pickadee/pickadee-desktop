//! Decodes a raw file's sensor data with rawler.

use anyhow::{Result, bail};
use rawler::{Orientation, RawImageData};
use rawler::decoders::RawDecodeParams;
use rawler::imgop::xyz::Illuminant;
use rawler::rawimage::RawPhotometricInterpretation;
use rawler::rawsource::RawSource;

/// Bayer sensor data plus what the renderer needs to turn it into colour.
#[derive(Clone, Debug)]
pub struct CfaImage {
    pub make: String,
    pub model: String,
    pub width: usize,
    pub height: usize,
    /// Colour pattern at the data's top-left corner, e.g. "RGGB".
    pub cfa: String,
    /// Black and white levels for the four positions of the 2×2 pattern, row by row.
    pub black: [f32; 4],
    pub white: [f32; 4],
    /// As-shot white balance multipliers (R, G, B, G2). NaN when the camera didn't record them.
    pub wb: [f32; 4],
    /// Usable area as (x, y, width, height), when the decoder knows it.
    pub crop: Option<[usize; 4]>,
    /// EXIF orientation, 1 to 8.
    pub orientation: u16,
    /// The camera's XYZ→camera matrix for D65 daylight, row-major; identity when unknown.
    pub matrix: [f32; 9],
    /// One value per photosite, row by row.
    pub data: Vec<u16>,
}

/// Decodes the sensor data of a whole raw file held in memory.
pub fn decode(bytes: &[u8]) -> Result<CfaImage> {
    let source = RawSource::new_from_slice(bytes);
    let raw = rawler::decode(&source, &RawDecodeParams::default())
        .map_err(|e| anyhow::Error::new(e).context("rawler could not decode the file"))?;
    let cfa = match &raw.photometric {
        RawPhotometricInterpretation::Cfa(config) => config.cfa.name.clone(),
        _ => bail!("{} {}: not a colour-filter-array image", raw.clean_make, raw.clean_model),
    };
    if raw.cpp != 1 || cfa.len() != 4 {
        bail!(
            "{} {}: unsupported sensor layout {cfa} with {} values per pixel",
            raw.clean_make,
            raw.clean_model,
            raw.cpp
        );
    }
    let data = match raw.data {
        RawImageData::Integer(data) => data,
        RawImageData::Float(_) => {
            bail!("{} {}: floating-point raw data is not supported", raw.clean_make, raw.clean_model)
        }
    };
    // The primary profile: the decoder's own for the camera, or the one a DNG carries.
    let matrix = raw
        .camera_profiles
        .first()
        .and_then(|p| p.color_matrix[p.best_slot(&[Illuminant::D65])?].as_ref())
        .filter(|m| m.len() >= 9)
        .map(|m| std::array::from_fn(|i| m[i]))
        .unwrap_or(crate::color::IDENTITY);
    // The black levels repeat every `width` x `height` photosites: once for all, or the 2x2 pattern.
    let levels = &raw.blacklevel;
    let black = std::array::from_fn(|i| {
        levels.levels[(i / 2 % levels.height) * levels.width + i % 2 % levels.width].as_f32()
    });
    Ok(CfaImage {
        width: raw.width,
        height: raw.height,
        cfa,
        black,
        white: raw.whitelevel.as_bayer_array(),
        wb: raw.wb_coeffs,
        crop: raw.crop_area.map(|r| [r.p.x, r.p.y, r.d.w, r.d.h]),
        orientation: raw.orientation.unwrap_or(Orientation::Normal).to_u16(),
        matrix,
        make: raw.clean_make,
        model: raw.clean_model,
        data,
    })
}

/// Whether `decode`'s error says the file's data is broken, rather than a camera or layout it
/// doesn't support.
pub fn damaged(e: &anyhow::Error) -> bool {
    // rawler gives a compression it doesn't know the same error, and only its words tell.
    e.chain().any(|c| {
        matches!(c.downcast_ref(), Some(e @ rawler::RawlerError::DecoderFailed { .. }) if !e.to_string().contains("not supported"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bytes_that_are_not_a_raw_file() {
        assert!(decode(b"definitely not a raw file").is_err());
    }

    /// What rawler says of a Nikon Z 9's High efficiency raw, then of a file cut short.
    #[test]
    fn a_compression_rawler_doesnt_support_is_no_damage() {
        let says = |why: &str| damaged(&anyhow::Error::new(rawler::RawlerError::decoder_failed(why)).context("in it"));
        assert!(!says("NEF compression Some(HighEfficency) is not supported"));
        assert!(says("decompress_16le(): buffer too short (148940762 < 210510336)"));
    }
}
