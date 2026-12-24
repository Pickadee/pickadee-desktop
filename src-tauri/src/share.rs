//! A small JPEG of a photo to send to someone: the camera's full-size rendering, turned
//! upright, its long edge at most `LONG_EDGE`. It is encoded from the pixels alone, so none of the
//! file's EXIF or XMP comes along: no location, no camera serial number.

use anyhow::{Context, Result};
use image::ImageFormat;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use std::path::{Path, PathBuf};

pub const LONG_EDGE: u32 = 2048;

/// The shared JPEG of the photo at `photo`, stored with EXIF `orientation`.
pub fn jpeg(photo: &Path, orientation: u16) -> Result<Vec<u8>> {
    let full = crate::state::load_full_jpeg(photo)?;
    let mut img = image::load_from_memory_with_format(&full, ImageFormat::Jpeg)
        .with_context(|| format!("decoding the JPEG of {}", photo.display()))?;
    // Never enlarged.
    if img.width().max(img.height()) > LONG_EDGE {
        img = img.resize(LONG_EDGE, LONG_EDGE, FilterType::Lanczos3);
    }
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 90).encode_image(&pickadee_engine::pack::upright(img, orientation))?;
    Ok(out)
}

/// Writes `bytes` into `folder` as `<photo's name>.jpg`, or `-2`, `-3`… when that is taken: never
/// over a file that is there.
pub fn save(folder: &Path, photo: &Path, bytes: &[u8]) -> Result<PathBuf> {
    let stem = photo.file_stem().context("a photo without a name")?.to_string_lossy();
    crate::export::write_free(folder, &stem, "jpg", bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3000x2000 camera JPEG whose EXIF says it has a location.
    fn camera_jpeg(path: &Path) {
        let img = image::RgbImage::from_fn(3000, 2000, |x, _| image::Rgb([(x % 256) as u8, 90, 40]));
        let mut plain = Vec::new();
        JpegEncoder::new(&mut plain).encode_image(&img).unwrap();
        let app1 = b"Exif\0\0II*\0GPSLatitude";
        let mut bytes = plain[..2].to_vec();
        bytes.extend([0xFF, 0xE1]);
        bytes.extend((app1.len() as u16 + 2).to_be_bytes());
        bytes.extend(app1);
        bytes.extend(&plain[2..]);
        std::fs::write(path, bytes).unwrap();
    }

    fn has(bytes: &[u8], what: &[u8]) -> bool {
        bytes.windows(what.len()).any(|w| w == what)
    }

    #[test]
    fn a_shared_jpeg_is_2048_upright_and_carries_no_location() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("DSC00001.JPG");
        camera_jpeg(&photo);
        assert!(has(&std::fs::read(&photo).unwrap(), b"GPSLatitude"));
        let out = jpeg(&photo, 6).unwrap();
        let img = image::load_from_memory(&out).unwrap();
        assert_eq!((img.width(), img.height()), (1365, 2048), "resized, then turned portrait");
        assert!(!has(&out, b"Exif") && !has(&out, b"GPS"));
    }

    #[test]
    fn saving_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let photo = Path::new("DSC00001.ARW");
        let first = save(dir.path(), photo, b"one").unwrap();
        let second = save(dir.path(), photo, b"two").unwrap();
        assert_eq!(first, dir.path().join("DSC00001.jpg"));
        assert_eq!(second, dir.path().join("DSC00001-2.jpg"));
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
    }
}
