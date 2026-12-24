//! Square portraits for the life list: the photo cropped around its animal, turned upright,
//! 480 px, kept in the data folder's cache next to the thumbnails.

use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat};

pub const SIDE: u32 = 480;
const QUALITY: u8 = 85;

/// One portrait is made at a time: a page of cards asks for many at once, and a full-size JPEG
/// decodes to about 77 MB.
static MAKING: Mutex<()> = Mutex::new(());

/// The crop in pixels (x, y, side) of a `width` × `height` image for a subject box in fractions:
/// the box grown by a quarter of its longer side on each side, made square around its centre,
/// moved inside the image, and shrunk to the image's shorter side when larger. None gives the
/// centred square of the shorter side.
pub fn square(bbox: Option<[f64; 4]>, width: u32, height: u32) -> (u32, u32, u32) {
    let (w, h) = (f64::from(width), f64::from(height));
    let short = width.min(height).max(1);
    let Some(b) = bbox else {
        return ((width - short.min(width)) / 2, (height - short.min(height)) / 2, short);
    };
    let (x0, y0, x1, y1) = (b[0] * w, b[1] * h, b[2] * w, b[3] * h);
    let long = (x1 - x0).abs().max((y1 - y0).abs());
    let side = ((long * 1.5).round() as u32).clamp(1, short);
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let place = |centre: f64, extent: u32| {
        let start = (centre - f64::from(side) / 2.0).round();
        start.clamp(0.0, f64::from(extent - side)) as u32
    };
    (place(cx, width), place(cy, height), side)
}

fn is_jpeg(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
}

fn decode(jpeg: &[u8], photo: &Path) -> Result<DynamicImage> {
    image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)
        .with_context(|| format!("decoding a preview of {}", photo.display()))
}

/// The cache file's name: the box is in it, so a new analysis makes a new portrait.
pub fn file_name(id: i64, bbox: Option<[f64; 4]>) -> String {
    match bbox {
        Some([x0, y0, x1, y1]) => format!("{id}-{x0:.3}-{y0:.3}-{x1:.3}-{y1:.3}.jpg"),
        None => format!("{id}-c.jpg"),
    }
}

/// The portrait of photo `id`, from `dir` or made now from the small embedded JPEG (or the JPG
/// itself). When the crop would be narrower than `SIDE` in it, the full-size JPEG is used. The
/// file name carries the box, so a new analysis makes a new portrait. One just made goes to `keep`.
pub fn portrait(
    dir: &Path,
    id: i64,
    photo: &Path,
    orientation: u16,
    bbox: Option<[f64; 4]>,
    keep: crate::thumbs::Keep,
) -> Result<Vec<u8>> {
    let file = dir.join("portraits").join(file_name(id, bbox));
    if let Ok(bytes) = std::fs::read(&file) {
        return Ok(bytes);
    }
    let _making = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(bytes) = std::fs::read(&file) {
        return Ok(bytes);
    }
    let small = if is_jpeg(photo) { crate::unreadable::read_jpeg(photo)? } else { pickadee_raw::read_small_jpeg(photo, 1600)? };
    let mut img = decode(&small, photo)?;
    let mut crop = square(bbox, img.width(), img.height());
    if crop.2 < SIDE && !is_jpeg(photo) {
        img = decode(&crate::state::load_full_jpeg(photo)?, photo)?;
        crop = square(bbox, img.width(), img.height());
    }
    let (x, y, side) = crop;
    let square = img.crop_imm(x, y, side, side).resize_exact(SIDE, SIDE, FilterType::Lanczos3);
    let upright = crate::thumbs::upright(square, orientation);
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, QUALITY).encode_image(&upright.to_rgb8())?;
    keep(&file, &out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_square_is_around_the_animal_and_inside_the_image() {
        // 200×120 px box at (400, 240): grown to 300, centred on (500, 300).
        assert_eq!(square(Some([0.4, 0.4, 0.6, 0.6]), 1000, 600), (350, 150, 300));
        // 100×120 px at the right edge: 180 px, moved left to end at the edge.
        assert_eq!(square(Some([0.9, 0.4, 1.0, 0.6]), 1000, 600), (820, 210, 180));
        // Larger than the image: the shorter side, centred on the box.
        assert_eq!(square(Some([0.0, 0.0, 1.0, 1.0]), 1000, 600), (200, 0, 600));
        assert_eq!(square(None, 1000, 600), (200, 0, 600), "no box: the centred square");
        assert_eq!(square(None, 600, 1000), (0, 200, 600));
        // A tall 50×240 px box in a wide image: 360 px, from its longer side.
        assert_eq!(square(Some([0.45, 0.3, 0.5, 0.7]), 1000, 600), (295, 120, 360));
        // Near the top left corner: moved inside.
        assert_eq!(square(Some([0.0, 0.0, 0.1, 0.1]), 1000, 600), (0, 0, 150));
    }

    #[test]
    fn cache_names_carry_the_box() {
        assert_eq!(file_name(42, Some([0.1, 0.25, 0.5, 0.75])), "42-0.100-0.250-0.500-0.750.jpg");
        assert_eq!(file_name(42, None), "42-c.jpg");
    }

    #[test]
    fn makes_and_reuses_a_portrait() {
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples/best__DSC03743.ARW");
        if !sample.exists() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let bbox = Some([0.4, 0.3, 0.6, 0.7]);
        let keep = |path: &Path, jpeg: &[u8]| pickadee_engine::pack::save(path, jpeg).map(drop).unwrap();
        let portrait = |dir: &Path, id, sample: &Path, o, bbox| portrait(dir, id, sample, o, bbox, &keep);
        let first = portrait(dir.path(), 42, &sample, 1, bbox).unwrap();
        let img = image::load_from_memory(&first).unwrap();
        assert_eq!((img.width(), img.height()), (SIDE, SIDE));
        assert!(dir.path().join("portraits").join(file_name(42, bbox)).exists());
        assert_eq!(portrait(dir.path(), 42, &sample, 1, bbox).unwrap(), first, "from the cache");
        // A small box: the crop comes from the full-size JPEG, still 480 px.
        let small = portrait(dir.path(), 43, &sample, 8, Some([0.5, 0.5, 0.52, 0.53])).unwrap();
        assert_eq!(image::load_from_memory(&small).unwrap().width(), SIDE);
        let centred = portrait(dir.path(), 44, &sample, 1, None).unwrap();
        assert_eq!(image::load_from_memory(&centred).unwrap().height(), SIDE);
        assert!(dir.path().join("portraits").join("44-c.jpg").exists());
    }
}
