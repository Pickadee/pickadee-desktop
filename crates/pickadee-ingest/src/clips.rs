//! The clips on a card (video import design, §4): Sony's structure (`PRIVATE/M4ROOT/CLIP`, or
//! `M4ROOT/CLIP` at the root of a CFexpress card), each clip with its sidecar `{clip}M01.XML`, its
//! proxy `SUB/{clip}S03.MP4` and its thumbnail `THMBNL/{clip}T01.JPG` when they are there; and
//! `MP4` and `MOV` under `DCIM`, with nothing attached. Files are only read, and a clip itself
//! never: its facts come from the sidecar, else the file's time.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Local, NaiveDateTime};
use pickadee_raw::Capture;

#[derive(Clone, Debug, PartialEq)]
pub struct ScannedClip {
    pub path: PathBuf,
    /// The camera's name, e.g. `C0397.MP4`.
    pub original_name: String,
    pub size: u64,
    /// The start: the sidecar's, else the file's modified time read in this computer's zone and kept
    /// with no zone (its `captured_ms` is that local time as UTC, as for a photo without EXIF time).
    pub capture: Capture,
    /// True when the start came from the file's time.
    pub time_from_file: bool,
    pub sidecar: Option<(PathBuf, u64)>,
    pub proxy: Option<(PathBuf, u64)>,
    pub thumb: Option<PathBuf>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub duration_ms: Option<i64>,
}

impl ScannedClip {
    pub fn local(&self) -> NaiveDateTime {
        self.capture.local
    }

    pub fn captured_ms(&self) -> i64 {
        self.capture.epoch_ms()
    }

    /// The start time the catalog matches it by. None for a Sony clip (in `M4ROOT/CLIP`) with no
    /// sidecar on the card: a clear that stopped after removing its sidecar leaves it timed by its
    /// file, so it is matched by name and size only. Every other clip keeps its start, the file's
    /// time included: an action camera restarts its numbering and cuts chapters of one size, so a
    /// new `DCIM` clip can share an old one's name and size.
    pub fn match_ms(&self) -> Option<i64> {
        let named = |p: Option<&Path>, want: &str| {
            p.and_then(Path::file_name).and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(want))
        };
        let folder = self.path.parent();
        let sony = named(folder, "CLIP") && named(folder.and_then(Path::parent), "M4ROOT");
        if sony && self.sidecar.is_none() { None } else { Some(self.captured_ms()) }
    }

    /// The bytes the import copies for it: the original, its proxy and its sidecar.
    pub fn bytes(&self) -> u64 {
        self.size + self.proxy.as_ref().map_or(0, |p| p.1) + self.sidecar.as_ref().map_or(0, |s| s.1)
    }
}

/// What a Sony sidecar says about its clip.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sidecar {
    pub created: Option<Capture>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub duration_ms: Option<i64>,
    /// Size and frame rate as the Videos view shows them, e.g. `3840×2160 · 50p`.
    pub format: Option<String>,
}

/// The value of attribute `name` on the first `<tag …>` element of `xml`. It reads the camera's own
/// XML only: values in double quotes, with no `>` inside them.
fn attr<'a>(xml: &'a str, tag: &str, name: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let mut from = 0;
    while let Some(i) = xml[from..].find(&open) {
        let start = from + i + open.len();
        // `<Lens` must not match `<LensUnit`.
        if xml[start..].starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
            let end = start + xml[start..].find('>')?;
            let element = &xml[start..end];
            let key = format!("{name}=\"");
            // `value="` must not match inside `xvalue="`.
            let v = element.match_indices(&key).find(|(i, _)| element[..*i].ends_with(char::is_whitespace))?.0
                + key.len();
            return element[v..].find('"').map(|e| &element[v..v + e]);
        }
        from = start;
    }
    None
}

/// Reads a Sony `M01.XML` sidecar. Anything missing or unreadable is left out.
pub fn read_sidecar(xml: &str) -> Sidecar {
    let created = attr(xml, "CreationDate", "value").and_then(|v| DateTime::parse_from_rfc3339(v).ok()).map(|t| {
        Capture { local: t.naive_local(), offset_minutes: Some(t.offset().local_minus_utc() / 60) }
    });
    let fps = attr(xml, "VideoFrame", "formatFps")
        .or_else(|| attr(xml, "VideoFrame", "captureFps"))
        .and_then(|f| f.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f64>().ok())
        .filter(|f| *f > 0.0);
    let frames = attr(xml, "Duration", "value").and_then(|v| v.parse::<u64>().ok());
    let duration_ms = match (frames, fps) {
        (Some(n), Some(f)) => Some((n as f64 * 1000.0 / f).round() as i64),
        _ => None,
    };
    let size = attr(xml, "VideoLayout", "pixel").zip(attr(xml, "VideoLayout", "numOfVerticalLine"));
    let rate = attr(xml, "VideoFrame", "formatFps").or_else(|| attr(xml, "VideoFrame", "captureFps"));
    let format = match (size, rate) {
        (Some((w, h)), Some(r)) => Some(format!("{w}×{h} · {r}")),
        (Some((w, h)), None) => Some(format!("{w}×{h}")),
        (None, Some(r)) => Some(r.to_string()),
        (None, None) => None,
    };
    let text = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    Sidecar {
        format,
        created,
        camera: text(attr(xml, "Device", "modelName")),
        lens: text(attr(xml, "Lens", "modelName")),
        duration_ms,
    }
}

/// The card's clips in shooting order.
pub fn scan_clips(root: &Path) -> Result<Vec<ScannedClip>> {
    let mut out = Vec::new();
    for m4 in [root.join("PRIVATE").join("M4ROOT"), root.join("M4ROOT")] {
        let Ok(entries) = std::fs::read_dir(m4.join("CLIP")) else { continue };
        for entry in entries {
            let path = entry.with_context(|| format!("listing {}", m4.display()))?.path();
            if is_ext(&path, &["MP4"]) {
                out.push(sony_clip(&m4, path)?);
            }
        }
    }
    let mut loose = Vec::new();
    collect(&root.join("DCIM"), &mut loose)?;
    for path in loose {
        out.push(plain_clip(path)?);
    }
    out.sort_by(|a, b| a.local().cmp(&b.local()).then_with(|| a.original_name.cmp(&b.original_name)));
    Ok(out)
}

fn is_ext(path: &Path, exts: &[&str]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(()) };
    for entry in entries {
        let path = entry.with_context(|| format!("listing {}", dir.display()))?.path();
        if path.is_dir() {
            collect(&path, out)?;
        } else if is_ext(&path, &["MP4", "MOV"]) {
            out.push(path);
        }
    }
    Ok(())
}

fn sized(path: PathBuf) -> Option<(PathBuf, u64)> {
    let len = std::fs::metadata(&path).ok().filter(|m| m.is_file())?.len();
    Some((path, len))
}

fn sony_clip(m4: &Path, path: PathBuf) -> Result<ScannedClip> {
    let stem = path.file_stem().and_then(|s| s.to_str()).context("clip name is not valid Unicode")?.to_string();
    let sidecar = sized(path.with_file_name(format!("{stem}M01.XML")));
    let facts = match &sidecar {
        Some((p, _)) => {
            let bytes = std::fs::read(p).with_context(|| format!("reading {}", p.display()))?;
            read_sidecar(&String::from_utf8_lossy(&bytes))
        }
        None => Sidecar::default(),
    };
    let proxy = sized(m4.join("SUB").join(format!("{stem}S03.MP4")));
    let thumb = Some(m4.join("THMBNL").join(format!("{stem}T01.JPG"))).filter(|t| t.is_file());
    let mut clip = plain_clip(path)?;
    if let Some(created) = facts.created {
        clip.capture = created;
        clip.time_from_file = false;
    }
    clip.sidecar = sidecar;
    clip.proxy = proxy;
    clip.thumb = thumb;
    clip.camera = facts.camera;
    clip.lens = facts.lens;
    clip.duration_ms = facts.duration_ms;
    Ok(clip)
}

fn plain_clip(path: PathBuf) -> Result<ScannedClip> {
    let info = std::fs::metadata(&path).with_context(|| format!("reading {}", path.display()))?;
    let local = DateTime::<Local>::from(info.modified()?);
    let original_name =
        path.file_name().and_then(|n| n.to_str()).context("file name is not valid Unicode")?.to_string();
    Ok(ScannedClip {
        path,
        original_name,
        size: info.len(),
        // No zone, as a photo without EXIF time: the computer's zone today is not the clip's, and a
        // time-zone or DST change would move its start and lose it in the catalog.
        capture: Capture { local: local.naive_local(), offset_minutes: None },
        time_from_file: true,
        sidecar: None,
        proxy: None,
        thumb: None,
        camera: None,
        lens: None,
        duration_ms: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{sony_card_with_clips, sony_sidecar};

    #[test]
    fn reads_a_sony_sidecar() {
        let s = read_sidecar(&sony_sidecar("2026-11-26T09:04:24+08:00", 456, "50p"));
        let c = s.created.unwrap();
        assert_eq!(c.local.to_string(), "2026-11-26 09:04:24");
        assert_eq!(c.offset_minutes, Some(480));
        assert_eq!(s.duration_ms, Some(9120));
        assert_eq!(s.camera.as_deref(), Some("ILCE-6700"));
        assert_eq!(s.lens.as_deref(), Some("FE 400-800mm F6.3-8 G OSS"));
        assert_eq!(read_sidecar("not xml"), Sidecar::default());
    }

    #[test]
    fn a_sidecar_gives_the_format() {
        let xml = r#"<NonRealTimeMeta><Duration value="456"/><VideoFormat><VideoFrame captureFps="50p" formatFps="50p"/>
            <VideoLayout pixel="3840" numOfVerticalLine="2160" aspectRatio="16:9"/></VideoFormat></NonRealTimeMeta>"#;
        assert_eq!(read_sidecar(xml).format.as_deref(), Some("3840×2160 · 50p"));
        assert_eq!(read_sidecar("<x/>").format, None);
    }

    #[test]
    fn attributes_match_whole_names_and_durations_need_a_plain_frame_count() {
        let xml = r#"<Duration xvalue="1" value="2"/>"#;
        assert_eq!(attr(xml, "Duration", "value"), Some("2"));
        let with = |frames: &str, video: &str| {
            read_sidecar(&format!(r#"<Duration value="{frames}"/><VideoFrame {video}/>"#)).duration_ms
        };
        assert_eq!(with("inf", r#"formatFps="50p""#), None);
        assert_eq!(with("NaN", r#"formatFps="50p""#), None);
        assert_eq!(with("-5", r#"formatFps="50p""#), None);
        assert_eq!(with("456", r#"formatFps="59.94p""#), Some(7608));
        assert_eq!(with("456", r#"captureFps="50p""#), Some(9120), "only captureFps");
    }

    #[test]
    fn finds_sony_clips_with_their_files_and_loose_ones() {
        let card = tempfile::tempdir().unwrap();
        sony_card_with_clips(card.path());
        let clips = scan_clips(card.path()).unwrap();
        let get = |n: &str| clips.iter().find(|c| c.original_name == n).unwrap();
        let mut names: Vec<&str> = clips.iter().map(|c| c.original_name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["C0376.MP4", "C0397.MP4", "C0398.MP4", "MAH00012.MOV"], "no LRV, no THM");

        let c = get("C0397.MP4");
        assert_eq!((c.size, c.time_from_file, c.duration_ms), (4000, false, Some(9120)));
        assert_eq!(c.local().to_string(), "2026-05-23 10:15:02");
        assert!(c.sidecar.as_ref().unwrap().0.ends_with("C0397M01.XML"));
        assert_eq!(c.proxy.as_ref().map(|p| p.1), Some(400));
        assert!(c.thumb.as_ref().unwrap().ends_with("C0397T01.JPG"));
        assert_eq!(c.bytes(), 4000 + 400 + c.sidecar.as_ref().unwrap().1);

        let d = get("C0398.MP4");
        assert!(d.proxy.is_none() && d.thumb.is_some() && d.sidecar.is_some(), "no proxy is fine");
        let bare = get("C0376.MP4");
        assert!(bare.time_from_file && bare.sidecar.is_none() && bare.proxy.is_none());
        assert!(get("MAH00012.MOV").time_from_file);

        assert_eq!(c.match_ms(), Some(c.captured_ms()), "a sidecar's start");
        assert_eq!(bare.match_ms(), None, "a Sony clip without its sidecar: name and size");
        let mah = get("MAH00012.MOV");
        assert_eq!(mah.match_ms(), Some(mah.captured_ms()), "a DCIM clip keeps its file's time");
    }

    #[test]
    fn a_file_timed_clip_has_no_zone_so_a_zone_change_never_moves_its_start() {
        let card = tempfile::tempdir().unwrap();
        sony_card_with_clips(card.path());
        let clips = scan_clips(card.path()).unwrap();
        for c in clips.iter().filter(|c| c.time_from_file) {
            // As a photo without EXIF time: the local time read as UTC, whatever this computer's zone.
            assert_eq!(c.capture.offset_minutes, None, "{}", c.original_name);
            assert_eq!(c.captured_ms(), c.local().and_utc().timestamp_millis(), "{}", c.original_name);
        }
        assert!(clips.iter().any(|c| c.time_from_file && c.original_name == "MAH00012.MOV"));
    }

    #[test]
    fn sony_card_holds_one_bare_clip_and_a_card_without_dcim_or_m4root_none() {
        let card = tempfile::tempdir().unwrap();
        crate::testkit::sony_card(card.path());
        let clips = scan_clips(card.path()).unwrap();
        assert_eq!(clips.len(), 1, "sony_card holds C0376.MP4 only");
        assert!(scan_clips(&card.path().join("none")).unwrap().is_empty());
    }
}
