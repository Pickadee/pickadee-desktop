//! Events already on the NAS (plan nas-events): the library's top-level folders Pickadee didn't
//! create. Their names give a first name and day, and their photos are found the way a card's are
//! (`scan.rs`): raws, JPGs and HEIFs in any subfolder, a JPG beside a raw with its name being that raw's
//! companion. Video folders, DxO's outputs and everything that isn't a photo are left out.
//! Folders and files are only read, and a photo only its first 512 KB.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::NaiveDate;

use crate::found_clips;
use crate::scan::{ScannedPhoto, pair_companions, scan_one};

/// The raw formats found in an event folder (JPG, JPEG and HEIF are photos too).
pub const FOUND_RAWS: &[&str] = &["ARW", "NEF", "DNG", "CR2", "CR3", "RAF", "ORF", "RW2"];

/// Subfolders holding videos, never photos to cull: a camera's video structure (Sony's) and the
/// `Video` folder Pickadee imports clips into (video import design, §2.3).
pub const VIDEO_DIRS: &[&str] = &["CLIP", "SUB", "TAKE", "THMBNL", "GENERAL", "PROXY", "VIDEO"];

/// A photo in a found event's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundFile {
    pub path: PathBuf,
    /// In bytes, as the listing gives it (nothing more is asked of the storage).
    pub size: u64,
    /// A same-named JPG or HEIF beside a raw, or a HEIF beside a JPG.
    pub companion: Option<PathBuf>,
    /// Under a `_Rejects` folder (Pickadee's) or a phone app's (`_app_rejected`).
    pub in_rejects: bool,
    /// The same-named `.xmp` beside it, if there is one.
    pub sidecar: Option<PathBuf>,
}

/// Whether a top-level folder of the library can be an event: not hidden or system (names
/// starting with `.`, `_`, `@` or `#`, `$RECYCLE.BIN`, `System Volume Information`).
pub fn is_event_folder(name: &str) -> bool {
    let name = name.trim();
    !(name.is_empty()
        || name.starts_with(['.', '_', '@', '#'])
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
        || name.eq_ignore_ascii_case("System Volume Information"))
}

/// A folder's name and first day, from a date at the start of its name: `YYYY-MM-DD_Name` (that
/// day), `YYYY-MM_Name` (the 1st), `YYYY_Name` (1 January), with `_`, `-` or a space after the
/// date, and `-` or `_` inside it (`YYYY_MM_DD_Name`). The rest of the name stays as the user spelled it, underscores and all. Anything else is
/// named by the whole folder name, on `modified_day`. A date alone gives no name.
pub fn parse_folder(name: &str, modified_day: NaiveDate) -> (String, NaiveDate) {
    let name = name.trim();
    let b = name.as_bytes();
    let digits = |from: usize, n: usize| -> Option<u32> {
        let s = name.get(from..from + n)?;
        s.bytes().all(|c| c.is_ascii_digit()).then(|| s.parse().ok()).flatten()
    };
    // After the date: the end of the name, or a separator and the rest.
    let rest = |at: usize| -> Option<String> {
        match b.get(at) {
            None => Some(String::new()),
            Some(b'_' | b'-' | b' ') => Some(name[at + 1..].trim().to_string()),
            _ => None,
        }
    };
    // Between the year, the month and the day: `-` or `_` (`2023_01_Bali`, `2026-09_12_Park`).
    let dash = |at: usize| matches!(b.get(at), Some(b'-' | b'_'));
    if let Some(year) = digits(0, 4).filter(|y| (1900..=2100).contains(y)) {
        let year = year as i32;
        if dash(4) {
            if let Some(month) = digits(5, 2) {
                if dash(7) {
                    if let (Some(day), Some(rest)) = (digits(8, 2), rest(10)) {
                        if let Some(d) = NaiveDate::from_ymd_opt(year, month, day) {
                            return (rest, d);
                        }
                    }
                }
                if let (Some(rest), Some(d)) = (rest(7), NaiveDate::from_ymd_opt(year, month, 1)) {
                    return (rest, d);
                }
            }
        }
        if let (Some(rest), Some(d)) = (rest(4), NaiveDate::from_ymd_opt(year, 1, 1)) {
            return (rest, d);
        }
    }
    (name.to_string(), modified_day)
}

/// Subfolders whose files aren't the event's photos: a camera's video structure, and the NAS's
/// and the system's own folders (Synology's `@eaDir` holds thumbnails named like photos). They
/// can't be picked as an event either.
pub fn is_skipped_dir(name: &str) -> bool {
    VIDEO_DIRS.iter().any(|v| name.eq_ignore_ascii_case(v))
        || name.starts_with(['.', '@', '#'])
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
        || name.eq_ignore_ascii_case("System Volume Information")
}

/// DxO PureRAW's outputs (`DSC01234-DxO_DeepPRIME XD3.dng`, `DSC01234_DxO.dng`): not photos of their own.
pub fn is_dxo_output(file_name: &str) -> bool {
    let n = file_name.to_ascii_lowercase();
    n.contains("-dxo_") || n.contains("_dxo")
}

/// The photos in a found event's folder, in any subfolder but the skipped ones, sorted by path. A
/// folder that can't be listed fails the whole walk, so a NAS that drops out never makes photos
/// look gone.
pub fn walk(folder: &Path) -> Result<Vec<FoundFile>> {
    walk_in(folder, &|_| Ok(true))
}

/// `walk`, which asks `enter` before it lists a folder: one it says false of is left out, and an error ends
/// the walk (a listing nobody waits for any more).
pub fn walk_in(folder: &Path, enter: &dyn Fn(&Path) -> Result<bool>) -> Result<Vec<FoundFile>> {
    let mut files = Vec::new();
    collect(folder, enter, &mut files)?;
    let sizes: HashMap<PathBuf, u64> = files.iter().cloned().collect();
    // Sidecars by their photo's name, without asking the NAS again.
    let sidecars: HashMap<String, PathBuf> = files
        .iter()
        .map(|(f, _)| f)
        .filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("xmp")))
        .map(|f| (key(&f.with_extension("")), f.clone()))
        .collect();
    let photos = files
        .into_iter()
        .map(|(f, _)| f)
        .filter(|f| !f.file_name().and_then(|n| n.to_str()).is_some_and(is_dxo_output))
        .collect::<Vec<_>>();
    Ok(pair_companions(photos, FOUND_RAWS)
        .into_iter()
        .map(|(path, companion)| {
            let in_rejects = path.strip_prefix(folder).ok().and_then(Path::parent).is_some_and(|rel| {
                rel.components().any(|c| c.as_os_str().to_str().is_some_and(pickadee_library::is_rejects_dir))
            });
            let sidecar = sidecars.get(&key(&path.with_extension(""))).cloned();
            let size = sizes.get(&path).copied().unwrap_or_default();
            FoundFile { path, size, companion, in_rejects, sidecar }
        })
        .collect())
}

/// Whether `folder` holds a photo or clip (as `walk` and `walk_clips` find them) outside the folders
/// `inner` below it, which aren't listed: a year folder whose photos are all in events' folders is no
/// event itself (spec 2026-12-14 §9).
pub fn holds_others(folder: &Path, inner: &[PathBuf]) -> Result<bool> {
    // `below` compares without case, as the names of Windows and of a network disk do.
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    let inner: Vec<String> = inner.iter().map(|p| low(p)).collect();
    others_in(folder, &|dir| {
        let dir = low(dir);
        if inner.contains(&dir) {
            return Some(false);
        }
        inner.iter().any(|i| i.strip_prefix(&dir).is_some_and(|rest| rest.starts_with(['\\', '/']))).then_some(true)
    })
}

/// `kind` says of a folder: None, no event's folder is in it; true, one is; false, it is one.
fn others_in(dir: &Path, kind: &dyn Fn(&Path) -> Option<bool>) -> Result<bool> {
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))? {
        let entry = entry.with_context(|| format!("listing {}", dir.display()))?;
        let path = entry.path();
        if entry.file_type().with_context(|| format!("listing {}", dir.display()))?.is_dir() {
            folders.push(path);
        } else if is_photo(&path) || found_clips::is_clip(&path) {
            return Ok(true);
        }
    }
    for path in folders {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let holds = match kind(&path) {
            Some(false) => false,
            Some(true) => others_in(&path, kind)?,
            None => {
                (!is_skipped_dir(&name) && !walk(&path)?.is_empty())
                    || (!found_clips::skipped(&name)
                        && !found_clips::holds_no_clips(&name)
                        && !found_clips::walk_clips(&path)?.is_empty())
            }
        };
        if holds {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A file `walk` takes for a photo, companions of a raw among them.
fn is_photo(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    (FOUND_RAWS.iter().chain(&["JPG", "JPEG"]).chain(pickadee_raw::HEIF_EXTENSIONS)).any(|e| ext.eq_ignore_ascii_case(e))
        && !path.file_name().and_then(|n| n.to_str()).is_some_and(is_dxo_output)
}

/// A path without its extension, compared ignoring case (Windows' and the NAS's names do).
fn key(stem: &Path) -> String {
    stem.to_string_lossy().to_lowercase()
}

fn collect(dir: &Path, enter: &dyn Fn(&Path) -> Result<bool>, out: &mut Vec<(PathBuf, u64)>) -> Result<()> {
    if !enter(dir)? {
        return Ok(());
    }
    let entries = std::fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("listing {}", dir.display()))?;
        let kind = entry.file_type().with_context(|| format!("listing {}", dir.display()))?;
        let path = entry.path();
        if kind.is_dir() {
            let skipped = path.file_name().and_then(|n| n.to_str()).is_none_or(is_skipped_dir);
            if !skipped {
                collect(&path, enter, out)?;
            }
        } else if kind.is_file() {
            // On Windows this comes with the listing.
            let size = entry.metadata().with_context(|| format!("listing {}", dir.display()))?.len();
            out.push((path, size));
        }
    }
    Ok(())
}

/// A photo's file name in lower case, without the date an import put before it until December 2026
/// (`2026-11-15_093515_DSC09184.ARW`): the same for both names of one photo.
pub fn bare_name(path: &Path) -> String {
    const DATED: &[u8] = b"0000-00-00_000000_";
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let dated = name.len() > DATED.len()
        && name.bytes().zip(DATED).all(|(c, d)| if *d == b'0' { c.is_ascii_digit() } else { c == *d });
    if dated { name[DATED.len()..].to_string() } else { name }
}

/// One found photo's size and metadata (as for a card).
pub fn read(file: &FoundFile) -> Result<ScannedPhoto> {
    scan_one(file.path.clone(), file.companion.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{synth_jpeg, synth_raw, write};

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn folder_names_give_a_name_and_a_day() {
        let modified = day(2024, 7, 9);
        let p = |n: &str| parse_folder(n, modified);
        assert_eq!(p("2026-05-23_Mangrove egrets"), ("Mangrove egrets".into(), day(2026, 5, 23)));
        assert_eq!(p("2026-02_Tanzania"), ("Tanzania".into(), day(2026, 2, 1)));
        assert_eq!(p("2019_Pyrenees"), ("Pyrenees".into(), day(2019, 1, 1)));
        assert_eq!(p("2019 Pyrenees"), ("Pyrenees".into(), day(2019, 1, 1)), "a space after the date");
        assert_eq!(p("2026-02-Tanzania"), ("Tanzania".into(), day(2026, 2, 1)), "a dash after the month");
        assert_eq!(p("2026-01-11 Bali"), ("Bali".into(), day(2026, 1, 11)));
        assert_eq!(p("2025-04_Raja_Ampat"), ("Raja_Ampat".into(), day(2025, 4, 1)), "the user's underscores stay");
        assert_eq!(p("2026-05-23"), (String::new(), day(2026, 5, 23)), "a date alone");
        assert_eq!(p("Hong Kong 2023"), ("Hong Kong 2023".into(), modified), "no date at the start");
        assert_eq!(p("20190512_Name"), ("20190512_Name".into(), modified), "a year in another form");
        assert_eq!(p("2019.05 Name"), ("2019.05 Name".into(), modified));
        assert_eq!(p("2026-13_Nowhere"), ("13_Nowhere".into(), day(2026, 1, 1)), "no month 13: the year");
        assert_eq!(p("0042_Name"), ("0042_Name".into(), modified), "not a year");
        // An underscore between the year, the month and the day, as on the NAS.
        assert_eq!(p("2023_01_Indonesia-Bali"), ("Indonesia-Bali".into(), day(2023, 1, 1)));
        assert_eq!(p("2024_04_Maldives-Rasdhoo"), ("Maldives-Rasdhoo".into(), day(2024, 4, 1)));
        assert_eq!(p("2026_02-Shenzhen-Birding-Baihe-2"), ("Shenzhen-Birding-Baihe-2".into(), day(2026, 2, 1)));
        assert_eq!(p("2026_02_Shenzhen-Birding-Baihe"), ("Shenzhen-Birding-Baihe".into(), day(2026, 2, 1)));
        assert_eq!(p("2026-09_12_Birding_Elm_Park"), ("Birding_Elm_Park".into(), day(2026, 9, 12)), "mixed");
        assert_eq!(p("2026_05_23_Egrets"), ("Egrets".into(), day(2026, 5, 23)));
        assert_eq!(p("2026_13_Nowhere"), ("13_Nowhere".into(), day(2026, 1, 1)), "no month 13 after _ either");
        assert_eq!(p("2026_02_30_Name"), ("30_Name".into(), day(2026, 2, 1)), "no 30 February: the month");
        assert_eq!(p("2026_Tanzania"), ("Tanzania".into(), day(2026, 1, 1)));
    }

    #[test]
    fn hidden_and_system_folders_are_no_events() {
        for name in [".git", "_scratch", "@eaDir", "#recycle", "$RECYCLE.BIN", "System Volume Information", "  "] {
            assert!(!is_event_folder(name), "{name}");
        }
        for name in ["2026-02_Tanzania", "Hong Kong 2023", "others"] {
            assert!(is_event_folder(name), "{name}");
        }
    }

    #[test]
    fn a_walk_leaves_out_the_folders_it_is_told_to_and_ends_when_told() {
        let dir = tempfile::tempdir().unwrap();
        for at in ["A/1.ARW", "A/in/2.ARW", "A/in/C1.MP4", "B/3.ARW", "B/C2.MP4"] {
            write(dir.path(), at, b"x");
        }
        let names = |files: Vec<PathBuf>| -> Vec<String> {
            files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect()
        };
        let not_in = |d: &Path| Ok(!d.ends_with("in"));
        let photos = walk_in(dir.path(), &not_in).unwrap().into_iter().map(|f| f.path).collect();
        assert_eq!(names(photos), ["1.ARW", "3.ARW"]);
        let clips = found_clips::walk_clips_in(dir.path(), &not_in).unwrap().into_iter().map(|c| c.path).collect();
        assert_eq!(names(clips), ["C2.MP4"]);
        let ended = |d: &Path| if d.ends_with("B") { anyhow::bail!("ended") } else { Ok(true) };
        assert_eq!(walk_in(dir.path(), &ended).unwrap_err().to_string(), "ended");
        assert_eq!(found_clips::walk_clips_in(dir.path(), &ended).unwrap_err().to_string(), "ended");
    }

    #[test]
    fn walks_photos_and_leaves_out_videos_dxo_and_the_rest() {
        let root = tempfile::tempdir().unwrap();
        let ev = root.path().join("2024_Pyrenees");
        let raw = synth_raw("2024:06:01 09:00:00", "000", 600, 100);
        let jpg = synth_jpeg("2024:06:01 09:00:00", "000");
        let w = |rel: &str, bytes: &[u8]| write(&ev, rel, bytes);
        w("DSC00001.ARW", &raw);
        w("DSC00001.JPG", &jpg); // its companion
        w("DSC00001.xmp", b"<x/>");
        w("DSC00002.JPG", &jpg); // a JPG on its own
        w("IMG_0003.CR2", &raw);
        w("others/DSC00004.NEF", &raw);
        w("others/deep/DSC00005.dng", &raw);
        w("others/deep/DSC00005.XMP", b"<x/>");
        w("DSC00001-DxO_DeepPRIME XD3.dng", &raw);
        w("DSC00006_DxO.dng", &raw);
        w("_app_rejected/DSC00007.ARW", &raw);
        w("_Rejects/later/DSC00008.ARW", &raw);
        for video in
            ["CLIP", "thmbnl", "SUB", "TAKE", "GENERAL", "PROXY", "Video", "camera/Video", "camera/Video/Proxy"]
        {
            w(&format!("PRIVATE/M4ROOT/{video}/C0001.JPG"), &jpg);
            w(&format!("{video}/C0001.JPG"), &jpg);
            w(&format!("{video}/C0001.MP4"), b"video");
        }
        w("@eaDir/DSC00001.ARW/SYNOPHOTO_THUMB_XL.jpg", &jpg);
        w("C0002.MP4", b"video");
        w("notes.txt", b"text");
        w("export.png", b"png");

        let found = walk(&ev).unwrap();
        let rel = |f: &FoundFile| f.path.strip_prefix(&ev).unwrap().to_string_lossy().replace('\\', "/");
        let names: Vec<String> = found.iter().map(rel).collect();
        assert_eq!(
            names,
            [
                "DSC00001.ARW",
                "DSC00002.JPG",
                "IMG_0003.CR2",
                "_Rejects/later/DSC00008.ARW",
                "_app_rejected/DSC00007.ARW",
                "others/DSC00004.NEF",
                "others/deep/DSC00005.dng"
            ]
        );
        let get = |n: &str| found.iter().find(|f| rel(f) == n).unwrap();
        assert_eq!(get("DSC00001.ARW").companion, Some(ev.join("DSC00001.JPG")));
        assert_eq!(get("DSC00001.ARW").sidecar, Some(ev.join("DSC00001.xmp")));
        assert_eq!(get("others/deep/DSC00005.dng").sidecar, Some(ev.join("others/deep/DSC00005.XMP")), "any case");
        assert_eq!(get("DSC00002.JPG").companion, None);
        for f in &found {
            assert_eq!(f.size, std::fs::metadata(&f.path).unwrap().len(), "{}", f.path.display());
        }
        assert_ne!(get("DSC00001.ARW").size, get("DSC00002.JPG").size);
        assert!(get("_app_rejected/DSC00007.ARW").in_rejects && get("_Rejects/later/DSC00008.ARW").in_rejects);
        assert!(!get("others/DSC00004.NEF").in_rejects);

        let photo = read(get("DSC00001.ARW")).unwrap();
        assert_eq!(
            (photo.original_name.as_str(), photo.local.to_string()),
            ("DSC00001.ARW", "2024-06-01 09:00:00".into())
        );
        assert_eq!(photo.companion, Some(ev.join("DSC00001.JPG")));
    }

    #[test]
    fn a_bare_name_leaves_out_an_imports_date() {
        let bare = |n: &str| bare_name(&Path::new("ev").join(n));
        assert_eq!(bare("2026-11-15_093515_DSC09184.ARW"), "dsc09184.arw");
        assert_eq!(bare("DSC09184.ARW"), "dsc09184.arw");
        let own = ["2026-11-15_Heron.ARW", "2026-11-15_0935_DSC1.ARW", "2026-11-15_093515_", "2026-11-15 093515_DSC1.ARW"];
        for own in own {
            assert_eq!(bare(own), own.to_lowercase(), "the user's own name");
        }
    }

    #[test]
    fn a_year_folder_holds_others_only_when_a_photo_or_clip_lies_outside_its_events() {
        let root = tempfile::tempdir().unwrap();
        let year = root.path().join("2026");
        let inner = [year.join("Bay"), year.join("autumn").join("BALI")];
        write(&year, "Bay/DSC00001.ARW", b"raw");
        write(&year, "autumn/Bali/DSC00002.ARW", b"raw");
        write(&year, "notes.txt", b"text");
        write(&year, "autumn/@eaDir/DSC00002.JPG", b"thumb");
        write(&year, "autumn/THMBNL/C0001T01.JPG", b"thumb");
        write(&year, "Bay 2/DSC00001-DxO_DeepPRIME.dng", b"output");
        assert!(!holds_others(&year, &inner).unwrap(), "any case");
        assert!(holds_others(&year, &inner[..1]).unwrap());
        for other in ["DSC1.jpg", "autumn/IMG_1.HEIC", "autumn/DSC1.ARW", "Bay 2/deep/DSC1.ARW", "autumn/CLIP/C0001.MP4", "C0002.MOV"] {
            let root = tempfile::tempdir().unwrap();
            write(root.path(), "2026/Bay/DSC00001.ARW", b"raw");
            write(root.path(), "2026/autumn/Bali/DSC00002.ARW", b"raw");
            write(root.path(), &format!("2026/{other}"), b"another");
            let year = root.path().join("2026");
            assert!(holds_others(&year, &[year.join("Bay"), year.join("autumn/Bali")]).unwrap(), "{other}");
        }
        assert!(holds_others(&root.path().join("not there"), &[]).is_err());
    }

    #[test]
    fn a_folder_of_videos_has_no_photos_and_an_unlisted_one_fails() {
        let root = tempfile::tempdir().unwrap();
        let ev = root.path().join("2023_GoPro");
        write(&ev, "GOPR0001.MP4", b"video");
        write(&ev, "GOPR0001.THM", b"thumb");
        write(&ev, "GOPR0001.LRV", b"low");
        write(&ev, "PRIVATE/M4ROOT/CLIP/C0001.MP4", b"video");
        assert!(walk(&ev).unwrap().is_empty());
        assert!(walk(&root.path().join("not there")).is_err(), "a folder that can't be listed is an error, not empty");
    }
}
