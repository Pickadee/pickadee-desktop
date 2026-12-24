//! Brightness: the raw render is brought to the camera JPEG's mean brightness, so it looks like
//! what the camera showed (the camera's JPEG has an exposure and tone curve the raw lacks).
//! Measured on green: the camera JPEG's mean in linear light against the raw's mean green.

use image::ImageFormat;
use pickadee_raw::CfaImage;

pub const MIN_GAIN: f32 = 0.5;
pub const MAX_GAIN: f32 = 8.0;

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// Mean green of a JPEG in linear light, 0 to 1. Black bars along the top and bottom are left
/// out (up to an eighth of the height each): the A6700's 160×120 thumbnail letterboxes the 3:2
/// frame, which would otherwise make the target about 12% too dark.
pub fn jpeg_green_mean(jpeg: &[u8]) -> Option<f32> {
    let img = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg).ok()?.to_rgb8();
    let table: Vec<f32> = (0..=255u8).map(|v| srgb_to_linear(f32::from(v) / 255.0)).collect();
    let (w, h) = (img.width(), img.height());
    let bar = |y: u32| (0..w).all(|x| img.get_pixel(x, y).0.iter().all(|&c| c < 16));
    let limit = h / 8;
    let top = (0..limit).find(|&y| !bar(y)).unwrap_or(limit);
    let bottom = (h - limit..h).rev().find(|&y| !bar(y)).map_or(h - limit, |y| y + 1);
    let (top, bottom) = if top < bottom { (top, bottom) } else { (0, h) };
    let n = f64::from((bottom - top) * w);
    let sum: f64 = (top..bottom)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| f64::from(table[img.get_pixel(x, y)[1] as usize]))
        .sum();
    (n > 0.0).then(|| (sum / n) as f32)
}

/// The gain that brings the raw's mean green (normalised, sampled every third photosite) to
/// `target`, clamped to 0.5–8; 1 for a black frame.
pub fn exposure_gain(img: &CfaImage, target: f32) -> f32 {
    let pattern = img.cfa.as_bytes();
    let (mut sum, mut n) = (0f64, 0u64);
    for y in (0..img.height).step_by(3) {
        for x in (0..img.width).step_by(3) {
            let i = (y % 2) * 2 + x % 2;
            if pattern.get(i) != Some(&b'G') {
                continue;
            }
            let v = (f32::from(img.data[y * img.width + x]) - img.black[i]) / (img.white[i] - img.black[i]);
            sum += f64::from(v.clamp(0.0, 1.0));
            n += 1;
        }
    }
    if n == 0 || sum <= 0.0 {
        return 1.0;
    }
    (target / (sum / n as f64) as f32).clamp(MIN_GAIN, MAX_GAIN)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pickadee_raw::CfaImage;

    fn flat(value: u16) -> CfaImage {
        CfaImage {
            make: "T".into(),
            model: "T".into(),
            width: 8,
            height: 8,
            cfa: "RGGB".into(),
            black: [0.0; 4],
            white: [1000.0; 4],
            wb: [1.0; 4],
            crop: None,
            orientation: 1,
            matrix: pickadee_raw::IDENTITY,
            data: vec![value; 64],
        }
    }

    #[test]
    fn linear_mean_of_a_jpeg() {
        // A mid-grey JPEG (sRGB 118 ≈ 0.18 linear).
        let img = image::RgbImage::from_pixel(16, 16, image::Rgb([118, 118, 118]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95).encode_image(&img).unwrap();
        let mean = jpeg_green_mean(&jpeg).unwrap();
        assert!((mean - 0.18).abs() < 0.01, "{mean}");
    }

    #[test]
    fn letterbox_bars_are_left_out() {
        // The camera's 160×120 thumbnail of a 3:2 frame: black bars above and below.
        let img = image::RgbImage::from_fn(160, 120, |_, y| {
            if (7..114).contains(&y) { image::Rgb([118, 118, 118]) } else { image::Rgb([0, 0, 0]) }
        });
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95).encode_image(&img).unwrap();
        let mean = jpeg_green_mean(&jpeg).unwrap();
        assert!((mean - 0.18).abs() < 0.01, "{mean}");
    }

    #[test]
    fn a_black_frame_stays_black() {
        let img = image::RgbImage::from_pixel(16, 16, image::Rgb([0, 0, 0]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95).encode_image(&img).unwrap();
        assert!(jpeg_green_mean(&jpeg).unwrap() < 0.01);
    }

    #[test]
    fn gain_brings_the_raw_to_the_target() {
        assert!((exposure_gain(&flat(90), 0.18) - 2.0).abs() < 1e-3);
        assert_eq!(exposure_gain(&flat(10), 0.18), MAX_GAIN, "clamped");
        assert_eq!(exposure_gain(&flat(0), 0.18), 1.0, "black frame: no gain");
    }
}
