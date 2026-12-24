//! The clips in an event folder (video review design, §2): `MP4` and `MOV` files anywhere in it
//! but in proxy folders (`Proxy`, `SUB`), rejects folders and the NAS's own. A clip in a card's
//! `CLIP` folder takes `SUB\{clip}S03.MP4` beside it as its proxy and `THMBNL\{clip}T01.JPG` as
//! its thumbnail; any other clip a same-named file in a `Proxy` folder beside it. Either takes
//! `{clip}M01.XML` beside it as its sidecar. Read only; pairs come from the listing, without
//! asking the NAS again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pickadee_raw::Capture;

use crate::clips::{Sidecar, read_sidecar};

const CLIP_EXTS: &[&str] = &["MP4", "MOV"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundClip {
    pub path: PathBuf,
    pub proxy: Option<PathBuf>,
    pub thumb: Option<PathBuf>,
    pub sidecar: Option<PathBuf>,
}

/// What a found clip's sidecar or file says of it.
#[derive(Clone, Debug, PartialEq)]
pub struct FoundClipFacts {
    pub size: u64,
    pub capture: Option<Capture>,
    /// `capture` as the catalog keeps it, the rule an imported clip uses (`Capture::epoch_ms`), so
    /// found and imported clips sort alike.
    pub captured_ms: Option<i64>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub duration_ms: Option<i64>,
}

pub(crate) fn is_clip(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| CLIP_EXTS.iter().any(|c| e.eq_ignore_ascii_case(c)))
}

/// Folders whose files are no clips of their own: proxies.
pub(crate) fn holds_no_clips(name: &str) -> bool {
    name.eq_ignore_ascii_case("Proxy") || name.eq_ignore_ascii_case("SUB")
}

/// Folders not walked at all: rejects folders (Pickadee's own clips there are known by path) and the
/// NAS's and system's folders.
pub(crate) fn skipped(name: &str) -> bool {
    pickadee_library::is_rejects_dir(name)
        || name.starts_with(['.', '@', '#'])
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
        || name.eq_ignore_ascii_case("System Volume Information")
}

/// The file lies in a proxy folder at any depth below `folder` (the folder itself is not checked).
fn in_proxy_folder(file: &Path, folder: &Path) -> bool {
    file.ancestors()
        .skip(1)
        .take_while(|a| *a != folder)
        .any(|a| a.file_name().and_then(|n| n.to_str()).is_some_and(holds_no_clips))
}

/// Every clip of the folder, sorted by path. A folder that can't be listed fails the whole walk,
/// so a NAS that drops out never makes clips look gone.
pub fn walk_clips(folder: &Path) -> Result<Vec<FoundClip>> {
    walk_clips_in(folder, &|_| Ok(true))
}

/// `walk_clips`, which asks `enter` before it lists a folder, as `found::walk_in` does.
pub fn walk_clips_in(folder: &Path, enter: &dyn Fn(&Path) -> Result<bool>) -> Result<Vec<FoundClip>> {
    let mut files = Vec::new();
    collect(folder, enter, &mut files)?;
    // A pair is the file as listed (its real case), not the spelling asked for.
    let present: HashMap<String, &PathBuf> = files.iter().map(|f| (key(f), f)).collect();
    let has = |p: PathBuf| present.get(&key(&p)).map(|f| (*f).clone());
    let mut clips: Vec<FoundClip> = files
        .iter()
        .filter(|f| is_clip(f))
        .filter(|f| !in_proxy_folder(f, folder))
        .map(|f| {
            let dir = f.parent().unwrap_or(folder);
            let stem = f.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            let in_clip = dir.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("CLIP"));
            let (proxy, thumb) = match (in_clip, dir.parent()) {
                (true, Some(card)) => (
                    has(card.join("SUB").join(format!("{stem}S03.MP4"))),
                    has(card.join("THMBNL").join(format!("{stem}T01.JPG"))),
                ),
                _ => (has(dir.join("Proxy").join(f.file_name().unwrap())), None),
            };
            FoundClip { path: f.clone(), proxy, thumb, sidecar: has(dir.join(format!("{stem}M01.XML"))) }
        })
        .collect();
    clips.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(clips)
}

/// A path compared ignoring case (Windows' and the NAS's names do).
fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn collect(dir: &Path, enter: &dyn Fn(&Path) -> Result<bool>, out: &mut Vec<PathBuf>) -> Result<()> {
    if !enter(dir)? {
        return Ok(());
    }
    let entries = std::fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("listing {}", dir.display()))?;
        let kind = entry.file_type().with_context(|| format!("listing {}", dir.display()))?;
        let path = entry.path();
        if kind.is_dir() {
            if !path.file_name().and_then(|n| n.to_str()).is_none_or(skipped) {
                collect(&path, enter, out)?;
            }
        } else if kind.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

/// A found clip's size, start, camera, lens and duration: its sidecar's, else the file's modified
/// time as the start (no offset). One small read for a camera clip; no hash.
pub fn read_clip(c: &FoundClip) -> Result<FoundClipFacts> {
    let meta = std::fs::metadata(&c.path).with_context(|| format!("reading {}", c.path.display()))?;
    let side: Sidecar = match &c.sidecar {
        Some(s) => {
            let bytes = std::fs::read(s).with_context(|| format!("reading {}", s.display()))?;
            read_sidecar(&String::from_utf8_lossy(&bytes))
        }
        None => Sidecar::default(),
    };
    let capture = side.created.or_else(|| {
        let t: chrono::DateTime<chrono::Local> = meta.modified().ok()?.into();
        Some(Capture { local: t.naive_local(), offset_minutes: None })
    });
    let captured_ms = capture.as_ref().map(Capture::epoch_ms);
    Ok(FoundClipFacts {
        size: meta.len(),
        capture,
        captured_ms,
        camera: side.camera,
        lens: side.lens,
        duration_ms: side.duration_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }

    #[test]
    fn clips_are_paired_with_their_proxy_thumbnail_and_sidecar() {
        let root = tempfile::tempdir().unwrap();
        let ev = root.path().join("2026-11-24_Bay");
        let cam = ev.join("camera");
        for f in [
            r"CLIP\C0412.MP4", r"CLIP\C0412M01.XML", r"SUB\C0412S03.MP4", r"THMBNL\C0412T01.JPG", // all three
            r"CLIP\C0450.MP4",                                                                    // none
            r"Video\2026_a.MP4", r"Video\Proxy\2026_a.MP4",                                      // Pickadee's layout
            r"phone\IMG_1.MOV",
            r"_Rejects\Video\2026_b.MP4", r"@eaDir\C0412.MP4",                                   // never walked
        ] {
            touch(&cam.join(f));
        }
        let clips = walk_clips(&ev).unwrap();
        let names: Vec<_> = clips.iter().map(|c| c.path.strip_prefix(&cam).unwrap().to_path_buf()).collect();
        assert_eq!(
            names,
            vec![PathBuf::from(r"CLIP\C0412.MP4"), PathBuf::from(r"CLIP\C0450.MP4"), PathBuf::from(r"Video\2026_a.MP4"), PathBuf::from(r"phone\IMG_1.MOV")]
        );
        assert_eq!(clips[0].proxy, Some(cam.join(r"SUB\C0412S03.MP4")));
        assert_eq!(clips[0].thumb, Some(cam.join(r"THMBNL\C0412T01.JPG")));
        assert_eq!(clips[0].sidecar, Some(cam.join(r"CLIP\C0412M01.XML")));
        assert_eq!((clips[1].proxy.clone(), clips[1].thumb.clone(), clips[1].sidecar.clone()), (None, None, None));
        assert_eq!(clips[2].proxy, Some(cam.join(r"Video\Proxy\2026_a.MP4")));
        assert!(clips.iter().all(|c| !c.path.starts_with(cam.join("SUB")) && !c.path.starts_with(cam.join(r"Video\Proxy"))));
    }

    #[test]
    fn pairs_keep_the_names_on_disk_and_proxy_folders_at_any_depth_hold_no_clips() {
        let root = tempfile::tempdir().unwrap();
        let ev = root.path().join("ev");
        for f in [r"cam\CLIP\C0412.MP4", r"cam\Sub\c0412s03.mp4", r"cam\Video\Proxy\deep\x.MP4", r"cam\Video\a.MP4"] {
            touch(&ev.join(f));
        }
        let clips = walk_clips(&ev).unwrap();
        let names: Vec<_> = clips.iter().map(|c| c.path.strip_prefix(&ev).unwrap().to_path_buf()).collect();
        assert_eq!(names, vec![PathBuf::from(r"cam\CLIP\C0412.MP4"), PathBuf::from(r"cam\Video\a.MP4")]);
        assert_eq!(clips[0].proxy, Some(ev.join(r"cam\Sub\c0412s03.mp4")), "the on-disk spelling");
    }

    #[test]
    fn a_clip_without_a_sidecar_starts_at_its_files_time() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path().join("IMG_1.MOV");
        std::fs::write(&p, vec![0u8; 42]).unwrap();
        let f = read_clip(&FoundClip { path: p, proxy: None, thumb: None, sidecar: None }).unwrap();
        assert_eq!(f.size, 42);
        assert!(f.capture.is_some_and(|c| c.offset_minutes.is_none()));
        assert_eq!(f.captured_ms, f.capture.map(|c| c.local.and_utc().timestamp_millis()), "no offset: local read as UTC");
        assert_eq!(f.duration_ms, None);
    }

    #[test]
    fn a_sidecar_start_keeps_its_offset_in_captured_ms() {
        let root = tempfile::tempdir().unwrap();
        let clip = root.path().join("C1.MP4");
        let xml = root.path().join("C1M01.XML");
        std::fs::write(&clip, b"x").unwrap();
        std::fs::write(&xml, crate::testkit::sony_sidecar("2026-11-26T09:04:24+08:00", 456, "50p")).unwrap();
        let f = read_clip(&FoundClip { path: clip, proxy: None, thumb: None, sidecar: Some(xml) }).unwrap();
        assert_eq!(f.captured_ms, Some(f.capture.unwrap().epoch_ms()));
        assert_eq!(f.duration_ms, Some(9120));
    }
}
