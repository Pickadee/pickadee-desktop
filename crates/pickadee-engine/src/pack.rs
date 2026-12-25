//! A photo's pack (fast-newest-events spec §6.1): the small pictures Pickadee keeps on the computer's own
//! disk, under the data folder's `cache`, so a recent event opens without the library. The thumbnail,
//! the camera's preview as the file has it, and the 1:1 eye inset. Whoever already holds a photo's
//! bytes makes them: the import from the card, the engine worker from the raw it analyses, the app's
//! background builder and the image routes. Nothing here reads a photo or the catalog.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, imageops};

/// The thumbnail's longer side.
pub const THUMB: u32 = 320;
const THUMB_QUALITY: u8 = 82;
/// The eye inset's side.
pub const SIDE: u32 = 320;
const EYE_QUALITY: u8 = 95;
/// The width of the copy kept of a photo that is a JPG itself: the cameras' own preview width.
pub const SMALL: u32 = 1616;
const SMALL_QUALITY: u8 = 85;
/// The app's ground colour, #050607, outside the image.
pub const GROUND: Rgb<u8> = Rgb([5, 6, 7]);

/// Where a photo's pictures are, under the data folder's `cache`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    pub cache: PathBuf,
}

impl Places {
    pub fn new(cache: impl Into<PathBuf>) -> Self {
        Self { cache: cache.into() }
    }

    pub fn thumbs(&self) -> PathBuf {
        self.cache.join("thumbs")
    }

    pub fn thumb(&self, id: i64) -> PathBuf {
        self.thumbs().join(format!("{id}.jpg"))
    }

    /// The camera's preview of a raw, its bytes as in the file.
    pub fn preview(&self, id: i64) -> PathBuf {
        self.cache.join("previews").join(format!("{id}.jpg"))
    }

    /// The smaller copy of a photo that is a JPG itself. It has a name of its own because the viewer
    /// shows such a photo at 1:1 from its original: this one stands in only while that is away.
    pub fn small(&self, id: i64) -> PathBuf {
        self.cache.join("previews").join(format!("{id}-small.jpg"))
    }

    /// The copy on this computer of the original at `original` (spec §7.1): `raws\<id>.<ext>`, its
    /// extension in lower case. None for an extension a copy's name can't carry.
    pub fn raw(&self, id: i64, original: &Path) -> Option<PathBuf> {
        let ext = original.extension()?.to_str()?.to_ascii_lowercase();
        let fits = (2..=5).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric());
        fits.then(|| self.cache.join("raws").join(format!("{id}.{ext}")))
    }

    pub fn eye(&self, id: i64, point: (f64, f64)) -> PathBuf {
        self.thumbs().join("eyes").join(eye_name(id, point))
    }
}

/// An eye inset's file name: the point is in it, so a moved eye makes a new one.
pub fn eye_name(id: i64, point: (f64, f64)) -> String {
    format!("{id}-{:.4}-{:.4}.jpg", point.0, point.1)
}

/// The thumbnail: `jpeg`, an embedded JPEG or the JPG itself, made small and turned upright.
pub fn thumb(jpeg: &[u8], orientation: u16) -> Result<Vec<u8>> {
    let img = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)?;
    encode(&upright(img.thumbnail(THUMB, THUMB), orientation), THUMB_QUALITY)
}

/// The smaller copy of a JPG photo, `SMALL` wide at most. Its pixels stay as the sensor reads, as in
/// the original: the viewer turns both by the catalog's orientation.
pub fn small_copy(jpeg: &[u8]) -> Result<Vec<u8>> {
    let img = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)?;
    let small = if img.width() > SMALL { img.thumbnail(SMALL, u32::MAX) } else { img };
    encode(&small, SMALL_QUALITY)
}

/// The eye inset: the `SIDE` px square of the full-size JPEG `full` with `point` (fractions of the
/// stored image) at its centre, never resized, turned upright. Past the image's edge it is ground.
pub fn eye(full: &[u8], orientation: u16, point: (f64, f64)) -> Result<Vec<u8>> {
    let img = image::load_from_memory_with_format(full, ImageFormat::Jpeg)?;
    encode(&upright(DynamicImage::ImageRgb8(square(&img, point)), orientation), EYE_QUALITY)
}

fn encode(img: &DynamicImage, quality: u8) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality).encode_image(&img.to_rgb8())?;
    Ok(out)
}

/// The square's top-left corner in the image's pixels for a point in fractions of a `width` ×
/// `height` image: the point's pixel lands at (`SIDE` / 2, `SIDE` / 2) of the square. Negative
/// where the square reaches past the top or left edge.
pub fn window(point: (f64, f64), width: u32, height: u32) -> (i64, i64) {
    let at = |v: f64, extent: u32| (v * f64::from(extent)).round() as i64 - i64::from(SIDE / 2);
    (at(point.0, width), at(point.1, height))
}

/// The square of `img` around `point`, ground-coloured where it reaches past the edge.
pub fn square(img: &DynamicImage, point: (f64, f64)) -> RgbImage {
    let (x0, y0) = window(point, img.width(), img.height());
    let (left, top) = (x0.max(0), y0.max(0));
    let right = (x0 + i64::from(SIDE)).min(i64::from(img.width()));
    let bottom = (y0 + i64::from(SIDE)).min(i64::from(img.height()));
    let mut canvas = RgbImage::from_pixel(SIDE, SIDE, GROUND);
    if right > left && bottom > top {
        // Only the part inside the square is converted, never the whole decoded JPEG.
        let part = img.crop_imm(left as u32, top as u32, (right - left) as u32, (bottom - top) as u32).to_rgb8();
        imageops::replace(&mut canvas, &part, left - x0, top - y0);
    }
    canvas
}

/// Turns an image stored with EXIF `orientation` upright. Cameras use 1, 3, 6 and 8.
pub fn upright(img: DynamicImage, orientation: u16) -> DynamicImage {
    match orientation {
        3 => img.rotate180(),
        6 => img.rotate90(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// Writes a picture whole: to a `.part` of its own, then under its name, so a crash or a full disk
/// never leaves half a picture there (§8). One already there stays, and false is returned.
pub fn save(path: &Path, bytes: &[u8]) -> Result<bool> {
    static N: AtomicU64 = AtomicU64::new(0);
    if path.exists() {
        return Ok(false);
    }
    let folder = path.parent().context("a picture has a folder")?;
    std::fs::create_dir_all(folder).with_context(|| format!("making {}", folder.display()))?;
    let name = path.file_name().and_then(|n| n.to_str()).context("a picture has a name")?;
    // The app and its worker may make the same picture at the same time: each has its own `.part`.
    let part = folder.join(format!("{name}.{}-{}.part", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let mut file = File::create(&part).with_context(|| format!("writing {}", part.display()))?;
    file.write_all(bytes).and_then(|()| file.sync_all()).with_context(|| format!("writing {}", part.display()))?;
    drop(file);
    match pickadee_library::fsops::move_no_replace(&part, path) {
        Ok(()) => Ok(true),
        // The other one was first. The `.part` stays, for the index to list (copies.rs).
        Err(_) if path.exists() => Ok(false),
        Err(e) => Err(e).with_context(|| format!("naming {}", path.display())),
    }
}

/// What the worker keeps of the photo it analyses: where, and how the photo is turned.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PackJob {
    /// The data folder's `cache`.
    pub cache: PathBuf,
    pub orientation: u16,
}

/// The pictures of photo `id` not there yet, from its raw's bytes `raw`: the thumbnail, the preview
/// and, with a `point`, the eye inset, from the full-size JPEG `full` when the caller has made it already (a
/// HEIF photo's takes seconds). Each is tried whatever became of the others; the first failure is returned.
pub fn from_raw(
    places: &Places,
    id: i64,
    raw: &[u8],
    full: Option<&[u8]>,
    orientation: u16,
    point: Option<(f64, f64)>,
) -> Result<()> {
    let small = || -> Result<()> {
        let (thumb_at, preview_at) = (places.thumb(id), places.preview(id));
        if !thumb_at.exists() || !preview_at.exists() {
            let jpeg = pickadee_raw::small_jpeg_in(raw, 1600)?;
            save(&preview_at, &jpeg)?;
            if !thumb_at.exists() {
                save(&thumb_at, &thumb(&jpeg, orientation)?)?;
            }
        }
        Ok(())
    };
    let inset = || -> Result<()> {
        let Some(point) = point else { return Ok(()) };
        let at = places.eye(id, point);
        if !at.exists() {
            let full = full.map_or_else(|| pickadee_raw::full_jpeg_in(raw), |full| Ok(full.into()))?;
            save(&at, &eye(&full, orientation, point)?)?;
        }
        Ok(())
    };
    let (a, b) = (small(), inset());
    a.and(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grey JPG of `w` × `h` with one red block at a stored position.
    fn jpg(w: u32, h: u32, (bx, by, side): (u32, u32, u32)) -> Vec<u8> {
        let mut img = RgbImage::from_pixel(w, h, Rgb([128, 128, 128]));
        for y in by..(by + side).min(h) {
            for x in bx..(bx + side).min(w) {
                img.put_pixel(x, y, Rgb([255, 0, 0]));
            }
        }
        encode(&DynamicImage::ImageRgb8(img), 95).unwrap()
    }

    fn open(bytes: &[u8]) -> RgbImage {
        image::load_from_memory(bytes).unwrap().to_rgb8()
    }

    fn red(img: &RgbImage, x: u32, y: u32) -> bool {
        let p = img.get_pixel(x, y).0;
        p[0] > 190 && p[1] < 70 && p[2] < 70
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        out.sort();
        out
    }

    #[test]
    fn a_picture_is_written_whole_and_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("previews").join("7.jpg");
        assert!(save(&at, b"first").unwrap());
        assert_eq!(names(at.parent().unwrap()), ["7.jpg"], "no .part stays");
        assert!(!save(&at, b"second").unwrap(), "one already there stays");
        assert_eq!(std::fs::read(&at).unwrap(), b"first");
    }

    #[test]
    fn a_picture_that_cant_be_written_leaves_nothing_under_its_name() {
        let dir = tempfile::tempdir().unwrap();
        // A file where its folder should be.
        std::fs::write(dir.path().join("previews"), b"").unwrap();
        let at = dir.path().join("previews").join("7.jpg");
        assert!(save(&at, b"x").is_err());
        assert!(!at.exists());
    }

    #[test]
    fn the_small_copy_of_a_jpg_keeps_its_width_and_its_turn() {
        // Red in the stored picture's top left: still there, as the viewer turns it.
        let copy = open(&small_copy(&jpg(3232, 2160, (0, 0, 400))).unwrap());
        assert_eq!(copy.dimensions(), (1616, 1080));
        assert!(red(&copy, 100, 100) && !red(&copy, 1500, 1000));
        assert_eq!(open(&small_copy(&jpg(800, 600, (0, 0, 10))).unwrap()).dimensions(), (800, 600), "never made larger");
    }

    #[test]
    fn the_inset_has_the_point_at_its_centre_and_is_upright() {
        let full = jpg(2000, 1000, (1480, 240, 40));
        let inset = open(&eye(&full, 1, (0.75, 0.26)).unwrap());
        assert_eq!(inset.dimensions(), (SIDE, SIDE));
        assert!(red(&inset, 160, 160) && !red(&inset, 100, 160));
        assert!(red(&open(&eye(&full, 6, (0.75, 0.26)).unwrap()), 160, 160), "turned around the point");
        let corner = open(&eye(&full, 1, (0.0, 0.0)).unwrap());
        assert!(corner.get_pixel(10, 10).0.iter().all(|v| *v < 30), "ground past the edge");
    }

    #[test]
    fn the_thumbnail_is_upright() {
        let t = open(&thumb(&jpg(1616, 1080, (0, 0, 50)), 6).unwrap());
        assert!(t.height() == THUMB && t.width() < THUMB, "{:?}", t.dimensions());
    }

    /// With a real raw: the three pictures from its bytes are those the app makes from its file.
    #[test]
    fn a_raws_pack_comes_from_its_bytes_alone() {
        let samples = std::env::var_os("PICKADEE_TEST_SAMPLES")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples"));
        let sample = samples.join("best__DSC03743.ARW");
        if !sample.exists() {
            eprintln!("{} missing, skipping", sample.display());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let places = Places::new(dir.path());
        let raw = std::fs::read(&sample).unwrap();
        from_raw(&places, 5, &raw, None, 1, Some((0.5, 0.4))).unwrap();
        let preview = pickadee_raw::read_small_jpeg(&sample, 1600).unwrap();
        assert_eq!(std::fs::read(places.preview(5)).unwrap(), preview, "the camera's own bytes");
        assert_eq!(std::fs::read(places.thumb(5)).unwrap(), thumb(&preview, 1).unwrap());
        let full = pickadee_raw::read_embedded_jpeg(&sample).unwrap();
        assert_eq!(std::fs::read(places.eye(5, (0.5, 0.4))).unwrap(), eye(&full, 1, (0.5, 0.4)).unwrap());
        from_raw(&places, 6, &raw, None, 1, None).unwrap();
        assert!(places.thumb(6).exists() && !places.thumbs().join("eyes").join("6").exists());
        assert_eq!(names(&places.thumbs().join("eyes")).len(), 1, "no inset without a point");
    }
}
