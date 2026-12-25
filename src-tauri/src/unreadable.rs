//! A photo Pickadee can't read. A `.jpg` that isn't a JPEG (phones and chat apps save WebP or WeChat's
//! own format under that name; a HEIC one opens), a raw it can't decode, such as a new camera's,
//! or a HEIF photo on a computer with nothing to decode it.
//! The image routes say so (`UNREADABLE` starts the text, status 415) instead of a decoder's error. The page
//! shows what the file is and never retries it as if the NAS had failed.

use anyhow::{bail, Context, Result};
use pickadee_library::{Library, PhotoId};
use std::path::Path;
use std::sync::Mutex;

/// Starts the text of an unreadable photo's error, as `protocol::OFFLINE` does for the NAS.
pub const UNREADABLE: &str = "unreadable:";

/// What the first bytes say a file is, when it isn't a JPEG; `None` for a JPEG.
pub fn not_jpeg(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return None;
    }
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        return Some(match &head[8..12] {
            b"avif" | b"avis" => "an AVIF image",
            _ if pickadee_raw::is_heif(head) => "a HEIC image",
            b"qt  " => "a QuickTime video",
            _ => "a video or HEIF file",
        });
    }
    Some(if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        "a PNG image"
    } else if head.len() >= 12 && head.starts_with(b"RIFF") && &head[8..12] == b"WEBP" {
        "a WebP image"
    } else if head.starts_with(b"GIF8") {
        "a GIF image"
    } else if head.starts_with(b"wxgf") {
        "a WeChat image"
    } else if head.starts_with(b"BM") {
        "a BMP image"
    } else if head.is_empty() {
        "an empty file"
    } else {
        "not an image Pickadee knows"
    })
}

/// A `.jpg` photo's bytes, made a JPEG when it is really a HEIC, or the unreadable error naming what it is.
pub fn read_jpeg(path: &Path) -> Result<Vec<u8>> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    if pickadee_raw::is_heif(&bytes) {
        return pickadee_raw::heif_jpeg(&bytes, None).map_err(|e| heif(path, e));
    }
    if let Some(what) = not_jpeg(&bytes[..bytes.len().min(16)]) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        bail!("{UNREADABLE} {name} is {what} saved as .jpg; Pickadee reads JPEGs, HEICs and camera raws only");
    }
    Ok(bytes)
}

/// What a HEIF photo needs that this computer doesn't have.
const NO_DECODER: &str = if cfg!(windows) {
    "to open it, Windows needs the HEIF Image Extensions and HEVC Video Extensions from the Microsoft Store"
} else {
    "Pickadee opens those on Windows only"
};

/// `e`, met making a JPEG of the HEIF photo at `path`, as the unreadable error.
fn heif(path: &Path, e: anyhow::Error) -> anyhow::Error {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let why = if e.is::<pickadee_raw::NoDecoder>() {
        format!("{name} is a HEIC photo: {NO_DECODER}")
    } else {
        format!("{name} can't be decoded: the file may be damaged")
    };
    e.context(format!("{UNREADABLE} {why}"))
}

/// `e`, met decoding the raw at `path` (`head`: its bytes, or their start), as the unreadable error
/// naming the camera its EXIF gives.
pub fn raw(path: &Path, head: &[u8], e: anyhow::Error) -> anyhow::Error {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let why = match pickadee_raw::read_metadata_any(head).ok().and_then(|m| m.model) {
        Some(model) if pickadee_raw::damaged(&e) => {
            format!("{name} ({model}) can't be decoded: the file may be damaged")
        }
        Some(model) => format!("{model} isn't supported yet: Pickadee can't decode {name}"),
        None => format!("{name} isn't a raw Pickadee can read"),
    };
    e.context(format!("{UNREADABLE} {why}"))
}

/// `raw` for a failure reading the raw's own JPEGs, or a HEIF photo's. A read that failed (the NAS away) stays itself.
pub fn raw_file(path: &Path, e: anyhow::Error) -> anyhow::Error {
    if e.chain().any(|c| c.is::<std::io::Error>()) {
        return e;
    }
    // The EXIF sits at the file's start.
    match pickadee_raw::read_prefix(path, 256 * 1024) {
        Ok(head) if pickadee_raw::is_heif(&head) => heif(path, e),
        Ok(head) => raw(path, &head, e),
        Err(_) => e,
    }
}

/// The unreadable error in an error's chain, if that is what it is.
pub fn in_chain(e: &anyhow::Error) -> Option<String> {
    e.chain().map(|c| c.to_string()).find(|m| m.starts_with(UNREADABLE))
}

/// Keeps `why` in the catalog, so the rail and the piles know it before the file is asked for again.
/// A busy catalog is left alone: the next request says it again. A HEIF photo with no decoder
/// isn't kept: the user can add one, and it opens at the next start.
pub fn remember(library: &Mutex<Library>, id: i64, why: &str) {
    if why.ends_with(NO_DECODER) {
        return;
    }
    let Ok(lib) = library.try_lock() else { return };
    if let Err(e) = lib.set_unreadable(PhotoId(id), why, env!("CARGO_PKG_VERSION")) {
        eprintln!("why photo {id} can't be read wasn't kept: {e:#}");
    }
}

/// After a failed analysis of the photo at `path`: remembered when it has no picture to show. A raw that
/// can't be decoded but has the camera's JPEG still shows that, so it is never hidden as unreadable.
pub fn check(library: &Mutex<Library>, id: i64, path: &Path) {
    let jpeg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"));
    let failed = if jpeg {
        read_jpeg(path).err()
    } else {
        pickadee_raw::read_small_jpeg(path, 1600).err().map(|e| raw_file(path, e))
    };
    if let Some(why) = failed.as_ref().and_then(in_chain) {
        remember(library, id, &why);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_what_a_jpg_really_is() {
        assert_eq!(not_jpeg(&[0xFF, 0xD8, 0xFF, 0xE0]), None);
        assert_eq!(not_jpeg(b"\0\0\0\x18ftypheic\0\0"), Some("a HEIC image"));
        assert_eq!(not_jpeg(b"\0\0\0\x1cftypavif\0\0"), Some("an AVIF image"));
        assert_eq!(not_jpeg(b"RIFF\x10\0\0\0WEBPVP8 "), Some("a WebP image"));
        assert_eq!(not_jpeg(b"\x89PNG\r\n\x1a\n\0\0"), Some("a PNG image"));
        assert_eq!(not_jpeg(b"wxgf\x01\x02"), Some("a WeChat image"));
        assert_eq!(not_jpeg(b""), Some("an empty file"));
        assert_eq!(not_jpeg(b"hello there"), Some("not an image Pickadee knows"));
    }

    #[test]
    fn a_fake_jpg_is_unreadable_and_found_in_the_chain() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("img-1656.jpg");
        std::fs::write(&fake, b"\0\0\0\x18ftypavif\0\0\0\0").unwrap();
        let e = read_jpeg(&fake).unwrap_err().context("decoding a preview");
        let text = in_chain(&e).expect("unreadable in the chain");
        assert_eq!(text, "unreadable: img-1656.jpg is an AVIF image saved as .jpg; Pickadee reads JPEGs, HEICs and camera raws only");

        let real = dir.path().join("ok.jpg");
        std::fs::write(&real, [0xFF, 0xD8, 0xFF, 0xE0, 1, 2]).unwrap();
        assert_eq!(read_jpeg(&real).unwrap().len(), 6);
    }

    /// A HEIF photo that can't be decoded says whether the file or the computer is why; the second isn't
    /// kept in the catalog, as it passes once Windows has its decoder.
    #[test]
    fn a_heif_that_cant_be_decoded_says_why() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["DSC1.HIF", "img.jpg"] {
            let path = dir.path().join(name);
            std::fs::write(&path, b"\0\0\0\x18ftypheic\0\0\0\0mif1heic").unwrap();
            assert!(in_chain(&crate::state::load_full_jpeg(&path).unwrap_err()).unwrap().contains(name));
        }
        let path = dir.path().join("DSC1.HIF");
        let missing = in_chain(&raw_file(&path, anyhow::anyhow!("0xC00D5212").context(pickadee_raw::NoDecoder).context("in it")));
        assert_eq!(missing.as_deref(), Some(format!("unreadable: DSC1.HIF is a HEIC photo: {NO_DECODER}").as_str()));
        let broken = in_chain(&raw_file(&path, anyhow::anyhow!("bad data")));
        assert_eq!(broken.as_deref(), Some("unreadable: DSC1.HIF can't be decoded: the file may be damaged"));

        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let lib = Library::open_in_memory().unwrap();
        let event = lib.create_event("Kites", dir.path(), day, day).unwrap();
        let id = lib.add_photo(&pickadee_library::NewPhoto::new(event, path, "DSC1.HIF", 1, 1)).unwrap().0;
        let library = Mutex::new(lib);
        remember(&library, id, &missing.unwrap());
        assert!(library.lock().unwrap().unreadable(event, env!("CARGO_PKG_VERSION")).unwrap().is_empty());
        remember(&library, id, &broken.unwrap());
        assert_eq!(library.lock().unwrap().unreadable(event, env!("CARGO_PKG_VERSION")).unwrap().len(), 1);
    }

    /// With the real HEIF photos of the folder `PICKADEE_TEST_HEIF`: each gives a thumbnail, a preview and a
    /// 1:1 eye crop, under its own name and saved as .jpg.
    #[test]
    #[cfg(windows)]
    fn a_real_heif_opens_under_its_name_and_as_jpg() {
        let Some(from) = std::env::var_os("PICKADEE_TEST_HEIF") else {
            eprintln!("PICKADEE_TEST_HEIF not set, skipping");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        for path in std::fs::read_dir(from).unwrap().map(|e| e.unwrap().path()).filter(|p| pickadee_raw::named_heif(p)) {
            let as_jpg = dir.path().join(path.with_extension("jpg").file_name().unwrap());
            std::fs::copy(&path, &as_jpg).unwrap();
            let mut full = Vec::new();
            for photo in [&path, &as_jpg] {
                let size = |jpeg: &[u8]| image::load_from_memory(jpeg).unwrap().into_rgb8().dimensions();
                let (w, h) = size(&crate::thumbs::made(photo, 1).unwrap());
                assert_eq!(w.max(h), crate::thumbs::THUMB, "{photo:?}");
                let (w, h) = size(&crate::state::load_preview(photo).unwrap());
                assert!(w.max(h) >= 1600, "{photo:?} {w}x{h}");
                full.push(crate::state::load_full_jpeg(photo).unwrap());
                let eye = pickadee_engine::pack::eye(&full[0], 1, (0.5, 0.5)).unwrap();
                assert!(size(&eye).0 >= 100);
            }
            assert!(full[0] == full[1], "{path:?} is the same picture under both names");
        }
    }

    /// The camera is named from the EXIF, both for data that can't be decoded and, with a real
    /// raw renamed to a camera that doesn't exist, for an unsupported one.
    #[test]
    fn a_raw_from_an_unknown_camera_names_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("DSC00001.ARW");
        let said = |bytes: &[u8]| {
            let e = pickadee_raw::decode(bytes).unwrap_err();
            in_chain(&raw(&path, bytes, e)).unwrap()
        };
        let bytes = pickadee_ingest::testkit::synth_raw_by("ILCE-9999", "2026:05:23 09:00:00", "000", 600, 100);
        std::fs::write(&path, &bytes).unwrap();
        let damaged = "unreadable: DSC00001.ARW (ILCE-9999) can't be decoded: the file may be damaged";
        assert_eq!(said(&bytes), damaged);
        // It has no JPEG either: the thumbnail says so too.
        let e = pickadee_raw::read_small_jpeg(&path, 320).unwrap_err();
        assert!(in_chain(&raw_file(&path, e)).unwrap().contains("ILCE-9999"));
        let samples = std::env::var_os("PICKADEE_TEST_SAMPLES")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples"));
        match std::fs::read(samples.join("best__DSC03743.ARW")) {
            Ok(mut real) => {
                let mut at = 0;
                while let Some(i) = real[at..].windows(9).position(|w| w == b"ILCE-6700") {
                    real[at + i..at + i + 9].copy_from_slice(b"ILCE-9999");
                    at += i + 9;
                }
                let unknown = "unreadable: ILCE-9999 isn't supported yet: Pickadee can't decode DSC00001.ARW";
                assert_eq!(said(&real), unknown);
            }
            Err(_) => eprintln!("no sample raw, the unsupported camera isn't checked"),
        }
        // A file that can't be reached is not called unreadable.
        let gone = dir.path().join("gone.ARW");
        let e = pickadee_raw::read_small_jpeg(&gone, 320).unwrap_err();
        assert_eq!(in_chain(&raw_file(&gone, e)), None);
    }

    /// A failed analysis of a file that can't be read is kept in the catalog; a missing one isn't.
    #[test]
    fn a_failed_photo_that_cant_be_read_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let lib = Library::open_in_memory().unwrap();
        let event = lib.create_event("Kites", dir.path(), day, day).unwrap();
        let add = |name: &str, bytes: Option<&[u8]>, at: i64| {
            let path = dir.path().join(name);
            if let Some(bytes) = bytes {
                std::fs::write(&path, bytes).unwrap();
            }
            let p = pickadee_library::NewPhoto::new(event, path.clone(), name, 1, at as u64);
            (lib.add_photo(&p).unwrap(), path)
        };
        let fake = add("a.jpg", Some(b"RIFF\x10\0\0\0WEBPVP8 "), 1);
        let gone = add("b.ARW", None, 2);
        let library = Mutex::new(lib);
        check(&library, fake.0.0, &fake.1);
        check(&library, gone.0.0, &gone.1);
        let kept = library.lock().unwrap().unreadable(event, env!("CARGO_PKG_VERSION")).unwrap();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].0 == fake.0 && kept[0].1.starts_with("unreadable: a.jpg is a WebP image"), "{kept:?}");
    }
}
