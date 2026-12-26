//! The photos on a card (spec §6.2): raws, JPG and HEIF under `DCIM`. A JPG or HEIF with the same
//! name as a raw in the same folder is that raw's companion: it is copied and moved with the raw, and
//! is not a photo of its own. Videos are `clips`' part. Files are only read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Local, NaiveDateTime};
pub use pickadee_raw::RAW_EXTENSIONS;
use pickadee_raw::{HEIF_EXTENSIONS, Metadata, read_head, read_metadata_any};

#[derive(Clone, Debug, PartialEq)]
pub struct ScannedPhoto {
    pub path: PathBuf,
    pub original_name: String,
    pub size: u64,
    pub metadata: Metadata,
    /// Camera local time: from EXIF, or the file's modified time when EXIF has none.
    pub local: NaiveDateTime,
    /// True when `local` came from the file's modified time.
    pub time_from_file: bool,
    /// A same-named JPG or HEIF next to a raw, or a HEIF next to a JPG.
    pub companion: Option<PathBuf>,
}

impl ScannedPhoto {
    /// Milliseconds since the epoch, for sorting and matching against the catalog.
    pub fn captured_ms(&self) -> i64 {
        match self.metadata.capture {
            Some(c) => c.epoch_ms(),
            None => self.local.and_utc().timestamp_millis(),
        }
    }

    /// The stars given in the camera, 0 to 5: an import copies the most-starred photos first.
    pub fn stars(&self) -> u8 {
        self.metadata.rating.unwrap_or(0)
    }
}

/// The card's photos in capture order.
pub fn scan_card(root: &Path) -> Result<Vec<ScannedPhoto>> {
    let mut files = Vec::new();
    collect(&root.join("DCIM"), &mut files)?;
    let photos = pair_companions(files, RAW_EXTENSIONS);
    let mut scanned =
        photos.into_iter().map(|(path, companion)| scan_one(path, companion)).collect::<Result<Vec<_>>>()?;
    scanned.sort_by(|a, b| a.local.cmp(&b.local).then_with(|| a.original_name.cmp(&b.original_name)));
    Ok(scanned)
}

/// The photos among `files`: raws (by `raws`, upper-case extensions), JPGs and HEIFs. A JPG or a HEIF with
/// the same name as a raw in the same folder is that raw's companion, not a photo of its own; so is a HEIF
/// beside a JPG alone, one shot in two formats. Other files are left out, and a HEIF beside a raw and its
/// JPG. Sorted by path.
pub fn pair_companions(mut files: Vec<PathBuf>, raws: &[&str]) -> Vec<(PathBuf, Option<PathBuf>)> {
    files.sort();
    let mut raw_files: HashMap<(PathBuf, String), PathBuf> = HashMap::new();
    let (mut jpgs, mut heifs) = (Vec::new(), Vec::new());
    for file in files {
        let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_uppercase();
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_uppercase();
        let key = (file.parent().map(Path::to_path_buf).unwrap_or_default(), stem);
        if raws.contains(&ext.as_str()) {
            raw_files.insert(key, file);
        } else if ext == "JPG" || ext == "JPEG" {
            jpgs.push((key, file));
        } else if HEIF_EXTENSIONS.contains(&ext.as_str()) {
            heifs.push((key, file));
        }
    }
    let mut photos: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let mut companions: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut alone = HashMap::new();
    for (key, jpg) in jpgs {
        match raw_files.get(&key) {
            Some(raw) => {
                companions.insert(raw.clone(), jpg);
            }
            None => {
                photos.push((jpg.clone(), None));
                alone.insert(key, jpg);
            }
        }
    }
    for (key, heif) in heifs {
        match raw_files.get(&key).or(alone.get(&key)) {
            Some(photo) => {
                companions.entry(photo.clone()).or_insert(heif);
            }
            None => photos.push((heif, None)),
        }
    }
    photos.extend(raw_files.into_values().map(|raw| (raw, None)));
    for (photo, companion) in &mut photos {
        *companion = companions.remove(photo);
    }
    photos.sort();
    photos
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(()) };
    for entry in entries {
        let path = entry.with_context(|| format!("listing {}", dir.display()))?.path();
        if path.is_dir() {
            collect(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

/// One photo's size, and the metadata in its first 512 KB: the file is not read further, but for a HEIF
/// or a DNG that keeps it at its end (`read_head`).
pub fn scan_one(path: PathBuf, companion: Option<PathBuf>) -> Result<ScannedPhoto> {
    let info = std::fs::metadata(&path).with_context(|| format!("reading {}", path.display()))?;
    let head = read_head(&path).with_context(|| format!("reading {}", path.display()))?;
    let metadata = read_metadata_any(&head).unwrap_or_default();
    let (local, time_from_file) = match metadata.capture {
        Some(c) => (c.local, false),
        None => (DateTime::<Local>::from(info.modified()?).naive_local(), true),
    };
    let original_name =
        path.file_name().and_then(|n| n.to_str()).context("file name is not valid Unicode")?.to_string();
    Ok(ScannedPhoto { path, original_name, size: info.len(), metadata, local, time_from_file, companion })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::sony_card;

    #[test]
    fn finds_photos_with_metadata_and_companions() {
        let card = tempfile::tempdir().unwrap();
        sony_card(card.path());
        let photos = scan_card(card.path()).unwrap();
        let names: Vec<&str> = photos.iter().map(|p| p.original_name.as_str()).collect();
        assert_eq!(
            names,
            [
                "DSC03933.ARW",
                "DSC03934.ARW",
                "DSC03935.ARW",
                "DSC03950.ARW",
                "DSC03951.ARW",
                "DSC03960.ARW",
                "DSC03961.JPG"
            ]
        );
        let raw = &photos[5];
        assert_eq!(raw.companion.as_ref().and_then(|c| c.file_name()).unwrap(), "DSC03960.JPG");
        assert_eq!(raw.metadata.model.as_deref(), Some("ILCE-6700"));
        assert_eq!(photos[0].local.to_string(), "2026-05-23 09:43:05.120");
        assert_eq!(photos[6].local.to_string(), "2026-05-24 15:00:01");
        assert!(photos.iter().all(|p| !p.time_from_file));
        assert_eq!(photos[0].size, std::fs::metadata(&photos[0].path).unwrap().len());
    }

    /// A HEIF is a photo, the companion of a raw as a JPG is, and never a second photo beside a JPG.
    #[test]
    fn a_heif_is_a_photo_or_a_companion() {
        let file = |n: &str| Path::new("DCIM").join(n);
        let files = ["1.ARW", "1.HIF", "2.HIF", "3.jpg", "3.heic", "4.ARW", "4.HIF", "4.JPG", "5.HEIF", "6.JPG", "7.JPEG"];
        let photos = pair_companions(files.map(file).to_vec(), RAW_EXTENSIONS);
        let expected = [
            ("1.ARW", Some("1.HIF")),
            ("2.HIF", None),
            ("3.jpg", Some("3.heic")),
            ("4.ARW", Some("4.JPG")),
            ("5.HEIF", None),
            ("6.JPG", None),
            ("7.JPEG", None),
        ];
        assert_eq!(photos, expected.map(|(p, c)| (file(p), c.map(file))));
    }

    #[test]
    fn reads_the_stars_given_in_the_camera() {
        let card = tempfile::tempdir().unwrap();
        crate::testkit::rated_card(card.path());
        let photos = scan_card(card.path()).unwrap();
        let stars: Vec<(&str, u8)> = photos.iter().map(|p| (p.original_name.as_str(), p.stars())).collect();
        assert_eq!(
            stars,
            [
                ("DSC03933.ARW", 0),
                ("DSC03934.ARW", 5),
                ("DSC03935.ARW", 1),
                ("DSC03950.ARW", 4),
                ("DSC03951.ARW", 0),
                ("DSC03960.ARW", 5),
                ("DSC03961.JPG", 3)
            ],
            "the card is still listed in capture order"
        );
        assert_eq!(photos[4].metadata.rating, None, "no packet: the file doesn't say");
        assert_eq!(photos[0].metadata.rating, Some(0));
    }

    /// A raw whose EXIF can't be read is still taken, dated by its file.
    #[test]
    fn takes_every_raw_format_from_a_card_with_the_jpg_beside_it() {
        let card = tempfile::tempdir().unwrap();
        let dcim = card.path().join("DCIM").join("100MSDCF");
        std::fs::create_dir_all(&dcim).unwrap();
        for ext in RAW_EXTENSIONS {
            std::fs::write(dcim.join(format!("A{ext}.{ext}")), b"a raw").unwrap();
        }
        std::fs::write(dcim.join("ARAF.JPG"), b"its jpeg").unwrap();
        let photos = scan_card(card.path()).unwrap();
        assert_eq!(photos.len(), RAW_EXTENSIONS.len());
        assert!(photos.iter().all(|p| p.time_from_file));
        let raf = photos.iter().find(|p| p.original_name == "ARAF.RAF").unwrap();
        assert_eq!(raf.companion.as_ref().and_then(|c| c.file_name()).unwrap(), "ARAF.JPG");
    }

    #[test]
    fn a_card_without_dcim_has_no_photos() {
        let card = tempfile::tempdir().unwrap();
        assert!(scan_card(card.path()).unwrap().is_empty());
    }
}
