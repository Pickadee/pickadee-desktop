//! Folder names (spec §5.1), and the folder each file of a card goes in. Pickadee names folders only: a
//! file keeps the name its camera gave it (decided 2026-12-14). A second, different file of one
//! name in an event (two bodies, a counter that started over) goes to its device's next folder,
//! `camera-2`, instead of taking another name.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::NaiveDate;
use pickadee_library::{Event, Library, Origin, REJECTS_DIR, numbered_device_dir};

use crate::device::Device;
use crate::scan::RAW_EXTENSIONS;

/// The files that travel together to one folder: a photo and its companion; a clip, its
/// sidecar and its proxy. Paths are under the device folder (`DSC03933.ARW`, `Video\C0397.MP4`).
#[derive(Clone, Debug)]
pub struct Together {
    /// Each with its size on the card.
    files: Vec<(PathBuf, u64)>,
    /// Photos of the same name but another type, not of this card's photo: beside it they would
    /// pass for its companion (or its raw), and share its sidecar.
    strangers: Vec<PathBuf>,
}

impl Together {
    /// A clip's files.
    pub fn clip(files: Vec<(PathBuf, u64)>) -> Together {
        Together { files, strangers: Vec::new() }
    }

    /// A photo and its companion, by name and size.
    pub fn photo(files: Vec<(PathBuf, u64)>) -> Together {
        let has = |ext: &str| files.iter().any(|(f, _)| f.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)));
        let strangers = match files.first() {
            Some((photo, _)) => RAW_EXTENSIONS
                .iter()
                .chain(&["JPG", "JPEG"])
                .chain(pickadee_raw::HEIF_EXTENSIONS)
                .filter(|ext| !has(ext))
                .map(|ext| photo.with_extension(ext))
                .collect(),
            None => Vec::new(),
        };
        Together { files, strangers }
    }

    /// Whether they can all go in `dir`: each name is free there, or holds a file of the same size
    /// (a copy an earlier import left, which the verified copy reuses when it reads the same). A
    /// name in `dir`'s `_Rejects` is taken too: rejecting the second one would have to rename it.
    fn fit(&self, dir: &Path) -> bool {
        let rejects = dir.join(REJECTS_DIR);
        self.files.iter().all(|(file, size)| {
            std::fs::metadata(dir.join(file)).map_or(true, |m| m.len() == *size) && !rejects.join(file).exists()
        }) && !self.strangers.iter().any(|s| dir.join(s).exists())
    }
}

/// Where a card's files go in an event: the folders of its device, in order.
#[derive(Clone, Debug)]
pub struct Home {
    event: PathBuf,
    device: Device,
    /// The event is laid out the old way: its own folder comes first, then the device's.
    at_top: bool,
}

impl Home {
    pub fn new(event: PathBuf, device: Device, at_top: bool) -> Home {
        Home { event, device, at_top }
    }

    /// The `n`th folder, from 1: `camera`, `camera-2` …; with the old layout the event's folder,
    /// `camera`, `camera-2` ….
    pub fn dir(&self, n: u32) -> PathBuf {
        match (self.at_top, n) {
            (true, 0 | 1) => self.event.clone(),
            (true, n) => self.event.join(numbered_device_dir(self.device.dir(), n - 1)),
            (false, n) => self.event.join(numbered_device_dir(self.device.dir(), n)),
        }
    }

    /// The first folder that can take `files`.
    pub fn first_for(&self, files: &Together) -> PathBuf {
        self.from(1, files)
    }

    fn from(&self, n: u32, files: &Together) -> PathBuf {
        (n..).map(|n| self.dir(n)).find(|d| files.fit(d)).expect("an unbounded range always finds a free folder")
    }

    /// Where `file` (one of `files`) goes once `taken`, its path in one of the folders, turned out
    /// to hold a different file of the same size.
    pub fn after(&self, taken: &Path, file: &Path, files: &Together) -> PathBuf {
        let n = (1..).find(|n| self.dir(*n).join(file) == taken).expect("taken is in one of the folders");
        self.from(n + 1, files).join(file)
    }
}

/// `{day}_{event}`, or `{day}` alone without a name. Characters Windows forbids in names are
/// dropped, and trailing dots and spaces trimmed.
pub fn event_folder(first_day: NaiveDate, name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') && !c.is_control())
        .collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    let day = first_day.format("%Y-%m-%d").to_string();
    if clean.is_empty() { day } else { format!("{day}_{clean}") }
}

/// `root\{day}_{name}`, or `-2`, `-3` … after it: the first such folder that neither exists on
/// disk nor belongs to an event in the catalog (an event's folder is reserved before it
/// exists). An existing folder belongs to the user or to another event and is never reused.
/// Nothing is created.
pub fn free_event_folder(lib: &Library, root: &Path, day: NaiveDate, name: &str) -> Result<PathBuf> {
    free_folder(lib, root, day, name, None)
}

/// Whether the event's folder has the name the app gave it: `event_folder`'s, or that with `-2`, `-3` …
/// A found event's is the user's, and so is one renamed outside the app.
pub fn has_app_folder(e: &Event) -> bool {
    let Some(folder) = e.folder.file_name().and_then(|n| n.to_str()) else { return false };
    let day = folder.get(..10).and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
    let rest = day.and_then(|day| folder.strip_prefix(&event_folder(day, &e.name)));
    let number = |r: &str| r.strip_prefix('-').is_some_and(|n| n.parse::<u32>().is_ok());
    e.origin == Origin::Imported && rest.is_some_and(|r| r.is_empty() || number(r))
}

/// The folder for an event with an app folder once it is named `name`: `free_event_folder` beside the one it
/// has, which counts as free.
pub fn renamed_event_folder(lib: &Library, e: &Event, name: &str) -> Result<PathBuf> {
    let root = e.folder.parent().with_context(|| format!("{} has no parent folder", e.folder.display()))?;
    free_folder(lib, root, e.first_day, name, Some(&e.folder))
}

fn free_folder(lib: &Library, root: &Path, day: NaiveDate, name: &str, own: Option<&Path>) -> Result<PathBuf> {
    let base = event_folder(day, name);
    for n in 1.. {
        let p = if n == 1 { root.join(&base) } else { root.join(format!("{base}-{n}")) };
        if own.is_some_and(|own| own.to_string_lossy().to_lowercase() == p.to_string_lossy().to_lowercase()) {
            return Ok(p);
        }
        // A folder that can't be looked at (the NAS doesn't answer) is never taken for free.
        let taken = p.try_exists().with_context(|| format!("can't tell whether {} is there", p.display()))?;
        if !taken && lib.event_by_folder(&p)?.is_none() {
            return Ok(p);
        }
    }
    unreachable!("an unbounded range always finds a free name")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::write;
    use chrono::NaiveDate;

    fn photo(files: &[(&str, u64)]) -> Together {
        Together::photo(files.iter().map(|(f, n)| (PathBuf::from(f), *n)).collect())
    }

    #[test]
    fn a_devices_folders_follow_each_other() {
        let ev = PathBuf::from("ev");
        let home = Home::new(ev.clone(), Device::Camera, false);
        assert_eq!([1, 2, 3].map(|n| home.dir(n)), [ev.join("camera"), ev.join("camera-2"), ev.join("camera-3")]);
        let old = Home::new(ev.clone(), Device::Camera, true);
        assert_eq!([1, 2, 3].map(|n| old.dir(n)), [ev.clone(), ev.join("camera"), ev.join("camera-2")]);
        assert_eq!(Home::new(ev.clone(), Device::GoPro, false).dir(2), ev.join("gopro-2"));
    }

    #[test]
    fn a_taken_name_sends_a_photo_to_the_next_folder() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().to_path_buf(), Device::Camera, false);
        let (first, second, third) = (home.dir(1), home.dir(2), home.dir(3));
        assert_eq!(home.first_for(&photo(&[("DSC1.ARW", 4)])), first, "all free");
        write(dir.path(), "camera/DSC1.ARW", b"1234");
        assert_eq!(home.first_for(&photo(&[("DSC1.ARW", 4)])), first, "perhaps the same photo: the copy tells");
        assert_eq!(home.first_for(&photo(&[("DSC1.ARW", 5)])), second, "another photo");
        assert_eq!(home.first_for(&photo(&[("DSC2.ARW", 5)])), first, "another name");
        // The copy found a different photo of the same size there.
        let files = photo(&[("DSC1.ARW", 4)]);
        assert_eq!(home.after(&first.join("DSC1.ARW"), Path::new("DSC1.ARW"), &files), second.join("DSC1.ARW"));
        // A raw goes where its JPG can go too.
        write(dir.path(), "camera-2/DSC3.JPG", b"jpg");
        write(dir.path(), "camera/DSC3.ARW", b"raw");
        assert_eq!(home.first_for(&photo(&[("DSC3.ARW", 9), ("DSC3.JPG", 9)])), third);
    }

    #[test]
    fn a_photo_never_sits_beside_anothers_raw_or_jpg_nor_shares_a_rejected_name() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().to_path_buf(), Device::Camera, false);
        write(dir.path(), "camera/DSC1.ARW", b"1234");
        assert_eq!(home.first_for(&photo(&[("DSC1.JPG", 4)])), home.dir(2), "it would pass for that raw's JPG");
        write(dir.path(), "camera/_Rejects/DSC2.ARW", b"1234");
        assert_eq!(home.first_for(&photo(&[("DSC2.ARW", 4)])), home.dir(2), "rejecting it would need another name");
    }

    #[test]
    fn a_clip_its_sidecar_and_its_proxy_go_to_one_folder() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().to_path_buf(), Device::Camera, false);
        let files = |orig: u64, side: u64, prox: u64| {
            Together::clip(vec![
                (PathBuf::from("Video/C0397.MP4"), orig),
                (PathBuf::from("Video/C0397M01.XML"), side),
                (PathBuf::from("Video/Proxy/C0397.MP4"), prox),
            ])
        };
        assert_eq!(home.first_for(&files(10, 2, 4)), home.dir(1), "all free");
        // An earlier import left the same files (same sizes): reused.
        write(dir.path(), "camera/Video/C0397.MP4", &[0; 10]);
        write(dir.path(), "camera/Video/Proxy/C0397.MP4", &[0; 4]);
        assert_eq!(home.first_for(&files(10, 2, 4)), home.dir(1));
        // Another clip's proxy holds the name, or another original: all three move on together.
        assert_eq!(home.first_for(&files(10, 2, 5)), home.dir(2));
        assert_eq!(home.first_for(&files(11, 2, 4)), home.dir(2));
        write(dir.path(), "camera-2/_Rejects/Video/C0397.MP4", &[0; 11]);
        assert_eq!(home.first_for(&files(11, 2, 4)), home.dir(3), "a rejected clip keeps its name too");
    }

    #[test]
    fn event_folders_are_day_then_name() {
        let d = NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        assert_eq!(event_folder(d, "Mangrove egrets"), "2026-05-23_Mangrove egrets");
        assert_eq!(event_folder(d, "  "), "2026-05-23");
        assert_eq!(event_folder(d, "a/b:c?\"d\""), "2026-05-23_abcd");
        assert_eq!(event_folder(d, "Trip... "), "2026-05-23_Trip");
    }

    #[test]
    fn a_renamed_event_gets_a_free_folder_beside_its_own() {
        let root = tempfile::tempdir().unwrap();
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let at = |folder: &str| root.path().join(folder);
        std::fs::create_dir(at("2026-05-23_Egrets")).unwrap();
        std::fs::create_dir(at("2026-05-23_Terns")).unwrap();
        lib.create_event("", &at("2026-05-23_Terns-2"), d, d).unwrap();
        let e = lib.event(lib.create_event("Egrets", &at("2026-05-23_Egrets"), d, d).unwrap()).unwrap();
        let to = |name: &str| renamed_event_folder(&lib, &e, name).unwrap();
        assert_eq!(to("Gulls: big"), at("2026-05-23_Gulls big"));
        assert_eq!(to("Terns"), at("2026-05-23_Terns-3"));
        assert_eq!(to("Egrets?"), e.folder);
        assert_eq!(to("EGRETS"), at("2026-05-23_EGRETS"));
        assert_eq!(to(""), at("2026-05-23"));

        let named = |folder: &str, name: &str, origin| {
            has_app_folder(&Event { folder: at(folder), name: name.into(), origin, ..e.clone() })
        };
        use Origin::{Found, Imported};
        assert!(named("2026-05-23_Egrets", "Egrets", Imported) && named("2026-05-20_Egrets-2", "Egrets", Imported));
        assert!(named("2026-05-23", "", Imported) && named("2026-05-23_Gulls big", "Gulls: big", Imported));
        assert!(!named("2026-05-23_Egrets", "Egrets", Found) && !named("2026-05-23_My egrets", "Egrets", Imported));
        assert!(!named("Egrets", "Egrets", Imported) && !named("2026-05-23_Egrets north", "Egrets", Imported));
    }

    #[test]
    fn a_free_event_folder_is_free_on_disk_and_in_the_catalog() {
        let root = tempfile::tempdir().unwrap();
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 11, 9).unwrap();
        let first = free_event_folder(&lib, root.path(), d, "Le Teich").unwrap();
        assert_eq!(first, root.path().join("2026-11-09_Le Teich"));
        assert!(!first.exists(), "nothing is created");
        // Reserved by an event (not on disk): the next one.
        lib.create_event("Le Teich", &first, d, d).unwrap();
        let second = free_event_folder(&lib, root.path(), d, "Le Teich").unwrap();
        assert_eq!(second, root.path().join("2026-11-09_Le Teich-2"));
        // On disk only (the user's folder): the one after.
        std::fs::create_dir_all(&second).unwrap();
        assert_eq!(
            free_event_folder(&lib, root.path(), d, "Le Teich").unwrap(),
            root.path().join("2026-11-09_Le Teich-3")
        );
    }
}
