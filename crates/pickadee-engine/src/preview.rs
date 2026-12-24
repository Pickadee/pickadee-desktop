//! The picture the detector sees (spec §11.3 step 2): the camera's preview JPEG, at least 1600 px
//! wide, cropped to the raw's aspect if it is letterboxed. The raw and the preview are both
//! unrotated, so a fraction of one is the same fraction of the other.

use std::path::Path;

use anyhow::{Context, Result};
use image::{ImageFormat, RgbImage};
use pickadee_raw::CfaImage;

/// The detector's picture for the raw at `path`, whose cropped image is `raw_width`×`raw_height`.
pub fn detection_image(path: &Path, raw_width: usize, raw_height: usize) -> Result<RgbImage> {
    detection_image_at(path, raw_width as f64 / raw_height as f64)
}

/// The same for a raw whose cropped image is `aspect` = width / height.
pub fn detection_image_at(path: &Path, aspect: f64) -> Result<RgbImage> {
    picture(&pickadee_raw::read_small_jpeg(path, 1600)?, aspect, path)
}

/// The same from the raw's bytes already in memory (the worker holds them while it analyses):
/// the file isn't read again (fast-events stage A §5.2). `path` only names it in errors.
pub fn detection_image_in(raw: &[u8], aspect: f64, path: &Path) -> Result<RgbImage> {
    let jpeg =
        pickadee_raw::small_jpeg_in(raw, 1600).with_context(|| format!("reading the preview of {}", path.display()))?;
    picture(&jpeg, aspect, path)
}

/// The preview JPEG decoded and cropped to the raw's `aspect`.
fn picture(jpeg: &[u8], aspect: f64, path: &Path) -> Result<RgbImage> {
    let img = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)
        .with_context(|| format!("decoding the preview of {}", path.display()))?
        .to_rgb8();
    Ok(match_aspect(img, aspect))
}

/// The full-size `jpeg` of a HEIF photo, which has no sensor data, as if a sensor had read it: one linear
/// colour per pixel in the RGGB pattern, so its facts are measured as a raw's are. The camera has
/// sharpened it and taken its noise out: its sharpness compares with other HEIF photos', not with a raw's.
pub fn as_sensor(jpeg: &[u8]) -> Result<CfaImage> {
    let img = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)?.into_rgb8();
    let linear: [u16; 256] = std::array::from_fn(|v| {
        let v = v as f64 / 255.0;
        let light = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        (light * f64::from(u16::MAX)).round() as u16
    });
    let data = img.enumerate_pixels().map(|(x, y, p)| linear[usize::from(p.0[(x % 2 + y % 2) as usize])]).collect();
    Ok(CfaImage {
        make: String::new(),
        model: String::new(),
        width: img.width() as usize,
        height: img.height() as usize,
        cfa: "RGGB".into(),
        black: [0.0; 4],
        white: [f32::from(u16::MAX); 4],
        wb: [1.0; 4],
        crop: None,
        orientation: 1,
        matrix: pickadee_raw::IDENTITY,
        data,
    })
}

/// Crops the middle of `img` to `aspect` (width / height) when it differs by more than 1%.
pub fn match_aspect(img: RgbImage, aspect: f64) -> RgbImage {
    let (w, h) = img.dimensions();
    let have = w as f64 / h as f64;
    if (have / aspect - 1.0).abs() <= 0.01 {
        return img;
    }
    if have < aspect {
        let nh = ((w as f64 / aspect).round() as u32).clamp(1, h);
        image::imageops::crop_imm(&img, 0, (h - nh) / 2, w, nh).to_image()
    } else {
        let nw = ((h as f64 * aspect).round() as u32).clamp(1, w);
        image::imageops::crop_imm(&img, (w - nw) / 2, 0, nw, h).to_image()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jpeg_as_a_sensor_has_each_colour_where_a_sensor_has_it() {
        let img = RgbImage::from_pixel(64, 48, image::Rgb([255, 128, 0]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 100).encode_image(&img).unwrap();
        let s = as_sensor(&jpeg).unwrap();
        assert_eq!((s.width, s.height, s.data.len()), (64, 48, 64 * 48));
        let at = |x: usize, y: usize| f64::from(s.data[y * 64 + x]) / 65535.0;
        assert!(at(10, 10) > 0.97 && at(11, 11) < 0.01, "red {} blue {}", at(10, 10), at(11, 11));
        for green in [at(11, 10), at(10, 11)] {
            assert!((green - 0.216).abs() < 0.01, "128 is 21.6% of the light: {green}");
        }
    }

    #[test]
    fn letterbox_bars_are_cut_to_the_raws_aspect() {
        let img = RgbImage::new(160, 120);
        let out = match_aspect(img, 6192.0 / 4128.0);
        assert_eq!(out.dimensions(), (160, 107));
        let wide = match_aspect(RgbImage::new(300, 100), 1.5);
        assert_eq!(wide.dimensions(), (150, 100));
        let same = match_aspect(RgbImage::new(1616, 1080), 6192.0 / 4128.0);
        assert_eq!(same.dimensions(), (1616, 1080), "within 1%: unchanged");
    }

    #[test]
    fn the_picture_from_the_raws_bytes_is_the_picture_from_its_file() {
        let samples = std::env::var_os("PICKADEE_TEST_SAMPLES")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples"));
        let sample = samples.join("best__DSC03743.ARW");
        if !sample.exists() {
            eprintln!("{} missing, skipping", sample.display());
            return;
        }
        let bytes = std::fs::read(&sample).unwrap();
        let from_file = detection_image_at(&sample, 6192.0 / 4128.0).unwrap();
        let from_bytes = detection_image_in(&bytes, 6192.0 / 4128.0, &sample).unwrap();
        assert!(from_file == from_bytes, "the same picture");
    }
}
