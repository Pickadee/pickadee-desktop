//! The Cull screen's 1:1 eye insets: a 320 × 320 px square of the camera's full-size JPEG with
//! the eye point always at its centre (160, 160), never resized (one camera-JPEG pixel per device
//! pixel), turned upright, kept in the data folder's cache next to the thumbnails. Where the square
//! reaches past the image's edge, it is filled with the ground colour.
//!
//! The largest embedded JPEG is assumed to have the raw's framing (true for the A6700 and the
//! D5300 at 3:2), so the eye's fractions of the frame are also its fractions of that JPEG.

use std::path::Path;
use std::sync::{Condvar, Mutex};

use anyhow::{Context, Result};
use pickadee_engine::pack;
/// The cache file's name: the point is in it, so a moved eye makes a new crop.
pub use pickadee_engine::pack::eye_name as file_name;
use pickadee_library::{Library, PhotoId};

use crate::thumbs::Keep;

/// How many crops are made at once. A burst's insets are asked for together and a full-size JPEG
/// of 66 MP takes about 0.3 s to decode, so one at a time made the last of eight wait 3 s; four at
/// once, 1.3 s (eight, 1.1 s). Each decodes to 77 MB (24 MP) to 200 MB (66 MP): four keep that bounded.
const MAKERS: usize = 4;

static MAKING: Gate = Gate::new(MAKERS);

/// Lets at most `most` holders through at once; the others wait for a pass to be dropped.
struct Gate {
    busy: Mutex<usize>,
    freed: Condvar,
    most: usize,
}

struct Pass<'a>(&'a Gate);

impl Gate {
    const fn new(most: usize) -> Self {
        Self { busy: Mutex::new(0), freed: Condvar::new(), most }
    }

    fn enter(&self) -> Pass<'_> {
        let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        while *busy >= self.most {
            busy = self.freed.wait(busy).unwrap_or_else(|e| e.into_inner());
        }
        *busy += 1;
        Pass(self)
    }
}

impl Drop for Pass<'_> {
    fn drop(&mut self) {
        *self.0.busy.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.0.freed.notify_one();
    }
}

/// The eye point of a photo: the user's mark, else the engine's measured eye, else the middle.
pub fn eye_point(lib: &Library, photo: PhotoId) -> Result<(f64, f64)> {
    if let Some(mark) = lib.decision(photo)?.eye {
        return Ok(mark);
    }
    let measured = crate::lifelist::facts(lib, photo)?.and_then(|f| f.eye);
    Ok(measured.unwrap_or((0.5, 0.5)))
}

/// The crop of photo `id` around `point` if `<dir>\eyes\` has it already. It needs no original,
/// so a photo on a drive that is offline keeps its insets.
pub fn cached(dir: &Path, id: i64, point: (f64, f64)) -> Option<Vec<u8>> {
    std::fs::read(dir.join("eyes").join(file_name(id, point))).ok()
}

/// The 320 px square of the full-size JPEG around `point` (fractions of the stored image), turned
/// upright, from `<dir>\eyes\` or made now and given to `keep`. The point is at its centre. A JPG
/// original and a raw's embedded JPEG are both stored as the sensor reads, so both are turned by
/// `orientation`.
pub fn eye_crop(
    dir: &Path,
    id: i64,
    photo: &Path,
    orientation: u16,
    point: (f64, f64),
    keep: Keep,
) -> Result<Vec<u8>> {
    crop_through(&MAKING, dir, id, photo, orientation, point, keep)
}

/// The crop made from the photo's file, whatever the cache has (packs.rs).
pub fn make(photo: &Path, orientation: u16, point: (f64, f64)) -> Result<Vec<u8>> {
    let full = crate::state::load_full_jpeg(photo)?;
    let _making = MAKING.enter();
    pack::eye(&full, orientation, point).with_context(|| format!("decoding the full-size JPEG of {}", photo.display()))
}

fn crop_through(
    gate: &Gate,
    dir: &Path,
    id: i64,
    photo: &Path,
    orientation: u16,
    point: (f64, f64),
    keep: Keep,
) -> Result<Vec<u8>> {
    if let Some(bytes) = cached(dir, id, point) {
        return Ok(bytes);
    }
    // The file may be on a slow disk: read it before taking a pass.
    let full = crate::state::load_full_jpeg(photo)?;
    let making = gate.enter();
    if let Some(bytes) = cached(dir, id, point) {
        return Ok(bytes);
    }
    let out = pack::eye(&full, orientation, point)
        .with_context(|| format!("decoding the full-size JPEG of {}", photo.display()))?;
    drop(making);
    keep(&dir.join("eyes").join(file_name(id, point)), &out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use image::codecs::jpeg::JpegEncoder;
    use image::{DynamicImage, Rgb, RgbImage, imageops};
    use pickadee_engine::facts::Facts;
    use pickadee_engine::pack::{GROUND, SIDE, square, window};
    use pickadee_library::{Change, EngineResult, NewPhoto, Source};

    use super::*;

    fn kept(path: &Path, jpeg: &[u8]) {
        pack::save(path, jpeg).unwrap();
    }

    fn eye_crop(dir: &Path, id: i64, photo: &Path, orientation: u16, point: (f64, f64)) -> Result<Vec<u8>> {
        super::eye_crop(dir, id, photo, orientation, point, &kept)
    }

    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];

    /// A grey JPG of `w` × `h` with coloured blocks (x, y, side, colour) at stored positions.
    fn write_jpg(path: &Path, w: u32, h: u32, blocks: &[(u32, u32, u32, [u8; 3])]) {
        let mut img = RgbImage::from_pixel(w, h, Rgb([128, 128, 128]));
        for &(bx, by, side, colour) in blocks {
            for y in by..(by + side).min(h) {
                for x in bx..(bx + side).min(w) {
                    img.put_pixel(x, y, Rgb(colour));
                }
            }
        }
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 95).encode_image(&img).unwrap();
        std::fs::write(path, jpeg).unwrap();
    }

    fn near(img: &RgbImage, x: u32, y: u32, colour: [u8; 3]) -> bool {
        let p = img.get_pixel(x, y).0;
        p.iter().zip(colour).all(|(a, b)| a.abs_diff(b) < 60)
    }

    fn open(bytes: &[u8]) -> RgbImage {
        image::load_from_memory(bytes).unwrap().to_rgb8()
    }

    #[test]
    fn the_window_puts_the_point_at_the_centre() {
        assert_eq!(window((0.5, 0.5), 6192, 4128), (2936, 1904));
        assert_eq!(window((0.0, 0.0), 6192, 4128), (-160, -160), "reaches past the corner");
        assert_eq!(window((1.0, 1.0), 6192, 4128), (6192 - 160, 4128 - 160));
    }

    #[test]
    fn a_few_crops_are_made_at_once_never_more() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (gate, inside, most) = (Gate::new(2), AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| {
                    let _pass = gate.enter();
                    most.fetch_max(inside.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    inside.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        assert_eq!(most.load(Ordering::SeqCst), 2, "two at once, as many as the gate lets through");
        assert_eq!(*gate.busy.lock().unwrap(), 0, "every pass was given back");
    }

    /// A burst's eight insets asked for together, made 1, 4 (`MAKERS`) and 8 at a time:
    /// `PICKADEE_INSET_BENCH=<a folder of raws> cargo test --release -p pickadee-app insets_of_a_burst -- --ignored --nocapture`,
    /// with `PICKADEE_INSET_FROM=<n>` to start at the folder's n-th raw. Each run reads eight raws of
    /// its own, so none finds another's in memory: pick a stretch of raws of one size.
    #[test]
    #[ignore = "times real raws from PICKADEE_INSET_BENCH"]
    fn insets_of_a_burst() {
        let folder = PathBuf::from(std::env::var("PICKADEE_INSET_BENCH").expect("PICKADEE_INSET_BENCH names a folder of raws"));
        let from: usize = std::env::var("PICKADEE_INSET_FROM").map_or(0, |n| n.parse().unwrap());
        let mut all: Vec<PathBuf> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("arw")))
            .collect();
        all.sort();
        assert!(all.len() >= from + 24, "{} raws in {}", from + 24, folder.display());
        let all = &all[from..];
        for (most, raws) in [(1, &all[0..8]), (MAKERS, &all[8..16]), (8, &all[16..24])] {
            let dir = tempfile::tempdir().unwrap();
            let gate = Gate::new(most);
            let start = std::time::Instant::now();
            let done: Vec<u128> = std::thread::scope(|s| {
                let runs: Vec<_> = raws
                    .iter()
                    .enumerate()
                    .map(|(n, raw)| {
                        let (gate, dir) = (&gate, dir.path());
                        s.spawn(move || {
                            crop_through(gate, dir, n as i64, raw, 1, (0.5, 0.4), &kept).unwrap();
                            start.elapsed().as_millis()
                        })
                    })
                    .collect();
                runs.into_iter().map(|r| r.join().unwrap()).collect()
            });
            println!("{most} at a time: done at {done:?} ms");
        }
    }

    #[test]
    fn cache_names_carry_the_point() {
        assert_eq!(file_name(7, (0.12346, 0.5)), "7-0.1235-0.5000.jpg");
    }

    #[test]
    fn the_point_is_at_the_centre_even_at_a_corner() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("corner.jpg");
        write_jpg(&photo, 1000, 600, &[(0, 0, 30, RED)]);
        let img = open(&eye_crop(&dir.path().join("cache"), 1, &photo, 1, (0.0, 0.0)).unwrap());
        assert_eq!((img.width(), img.height()), (SIDE, SIDE));
        assert!(near(&img, 160, 160, RED), "the corner pixel is at the centre");
        assert!(near(&img, 170, 170, RED));
        assert!(near(&img, 10, 10, [5, 6, 7]), "the ground outside the image");
        assert!(near(&img, 300, 300, [128, 128, 128]), "the image beyond the corner");
    }

    #[test]
    fn a_small_image_is_still_a_centred_square() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("small.jpg");
        write_jpg(&photo, 200, 100, &[(140, 40, 20, RED)]);
        let img = open(&eye_crop(&dir.path().join("cache"), 1, &photo, 1, (0.75, 0.5)).unwrap());
        assert_eq!((img.width(), img.height()), (SIDE, SIDE));
        assert!(near(&img, 160, 160, RED));
        assert!(near(&img, 310, 310, [5, 6, 7]));
        assert!(near(&img, 160, 40, [5, 6, 7]), "above the image");
    }

    #[test]
    fn the_point_is_at_the_centre_in_every_orientation() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("turned.jpg");
        // The eye block is centred on (700, 200); a second block lies 60 px to its right.
        write_jpg(&photo, 1000, 600, &[(680, 180, 40, RED), (750, 190, 20, BLUE)]);
        let point = (0.7, 200.0 / 600.0);
        // (orientation, where the block to the right goes)
        for (n, (orientation, (bx, by))) in
            [(6u16, (159, 220)), (3, (100, 159)), (8, (160, 100))].into_iter().enumerate()
        {
            let img = open(&eye_crop(dir.path(), 10 + n as i64, &photo, orientation, point).unwrap());
            assert_eq!((img.width(), img.height()), (SIDE, SIDE));
            assert!(near(&img, 160, 160, RED), "orientation {orientation}: the eye is at the centre");
            assert!(near(&img, bx, by, BLUE), "orientation {orientation}: the block went to ({bx}, {by})");
        }
    }

    #[test]
    fn the_square_is_the_same_cut_before_converting() {
        // The square as it was made before: the whole image converted, then cut.
        let reference = |img: &DynamicImage, point: (f64, f64)| {
            let rgb = img.to_rgb8();
            let (x0, y0) = window(point, rgb.width(), rgb.height());
            let mut canvas = RgbImage::from_pixel(SIDE, SIDE, GROUND);
            imageops::replace(&mut canvas, &rgb, -x0, -y0);
            canvas
        };
        let mut colour = RgbImage::new(1000, 600);
        for (x, y, p) in colour.enumerate_pixels_mut() {
            *p = Rgb([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8]);
        }
        let grey = DynamicImage::ImageLuma8(DynamicImage::ImageRgb8(colour.clone()).to_luma8());
        let small = DynamicImage::ImageRgb8(RgbImage::from_fn(200, 100, |x, y| Rgb([x as u8, y as u8, 7])));
        for img in [DynamicImage::ImageRgb8(colour), grey, small] {
            for point in [(0.0, 0.0), (0.5, 0.5), (0.7, 1.0 / 3.0), (1.0, 1.0), (0.999, 0.01)] {
                assert!(square(&img, point) == reference(&img, point), "{point:?} of {:?}", img.color());
            }
        }
    }

    #[test]
    fn a_crop_made_once_needs_no_original() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("away.jpg");
        write_jpg(&photo, 1000, 600, &[(680, 180, 40, RED)]);
        let (cache, point) = (dir.path().join("cache"), (0.7, 0.33));
        assert_eq!(cached(&cache, 3, point), None);
        let made = eye_crop(&cache, 3, &photo, 1, point).unwrap();
        assert_eq!(cached(&cache, 3, point), Some(made.clone()));
        let gone = dir.path().join("not-there.jpg");
        assert_eq!(eye_crop(&cache, 3, &gone, 1, point).unwrap(), made, "served from the cache");
        assert!(eye_crop(&cache, 3, &gone, 1, (0.5, 0.5)).is_err(), "a new point needs the original");
    }

    #[test]
    fn makes_and_reuses_a_crop() {
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples/best__DSC03743.ARW");
        if !sample.exists() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let point = (0.5, 0.4);
        let first = eye_crop(dir.path(), 42, &sample, 1, point).unwrap();
        let img = image::load_from_memory(&first).unwrap();
        assert_eq!((img.width(), img.height()), (SIDE, SIDE));
        let file = dir.path().join("eyes").join(file_name(42, point));
        assert!(file.exists());
        std::fs::write(&file, &first[..first.len() - 1]).unwrap();
        let second = eye_crop(dir.path(), 42, &sample, 1, point).unwrap();
        assert_eq!(second.len(), first.len() - 1, "the second call reads the cache");
    }

    #[test]
    fn the_mark_beats_the_measured_eye_beats_the_middle() {
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("Egrets", Path::new(r"D:\e"), day, day).unwrap();
        let photo = lib.add_photo(&NewPhoto::new(event, PathBuf::from(r"D:\e\A.ARW"), "A.ARW", 1, 2)).unwrap();
        assert_eq!(eye_point(&lib, photo).unwrap(), (0.5, 0.5), "nothing known");
        let facts = Facts { eye: Some((0.3, 0.2)), ..Facts::default() };
        let json = serde_json::to_string(&facts).unwrap();
        lib.save_engine_result(photo, pickadee_engine::ENGINE, &EngineResult::Done(json), None).unwrap();
        assert_eq!(eye_point(&lib, photo).unwrap(), (0.3, 0.2), "the measured eye");
        lib.decide(photo, Change::Eye(Some((0.6, 0.7))), Source::User).unwrap();
        assert_eq!(eye_point(&lib, photo).unwrap(), (0.6, 0.7), "the user's mark");
    }
}
