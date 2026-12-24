//! Moving rejected clips Pickadee imported into `_Rejects\Video` of their device folder and back
//! (video review design, §5): the clip, its sidecar and its proxy together, keeping their shape so
//! the pair still links there. Journalled before a file moves, as photo moves are (spec §7.4);
//! nothing overwritten, nothing deleted. Clips found in hand-made folders are marked only.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rusqlite::params;

use crate::fsops;
use crate::layout::{PROXY_DIR, VIDEO_DIR, video_rejects_dir, video_restore_dir};
use crate::library::{Library, now, path_text};
use crate::model::*;
use crate::moves::{REJECTS_DIR, STOPPED, folder_there, is_rejects_dir};
use crate::video_decisions::VideoChange;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoMoveReport {
    pub moved: Vec<VideoId>,
    /// Rejected clips found in hand-made folders: recorded, never moved.
    pub marked_only: Vec<VideoId>,
    pub failed: Vec<(VideoId, String)>,
}

/// A clip brought back from `_Rejects\Video`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoRestore {
    /// The verdict's action (None when the verdict was the same already).
    pub action: Option<VideoActionId>,
    /// Files of the clip (sidecar, proxy) that stayed in `_Rejects`, each with why.
    pub left_behind: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VideoFileMove {
    pub role: &'static str,
    pub from: PathBuf,
    pub to: PathBuf,
}

/// `name` in `dir`, or `stem-2.ext`, `stem-3.ext`, ... when something else is there already.
/// `source` is the file being moved, which is no one's obstacle.
fn free_name(dir: &Path, name: &str, source: &Path) -> String {
    let free = |n: &str| {
        let target = dir.join(n);
        !target.exists() || fsops::same_path(source, &target)
    };
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1..)
        .map(|n| if n == 1 { name.to_string() } else { format!("{stem}-{n}{ext}") })
        .find(|c| free(c))
        .expect("an unbounded range always finds a free name")
}

/// The clip's files and where each goes in `to_video` (a `Video` folder), under one free name. With
/// `with_clip` false the clip stays where it is and keeps its name: only the files that are not
/// where they belong (a sidecar beside the clip, a proxy in its `Proxy` folder) are planned.
fn plan_files(v: &Video, to_video: &Path, with_clip: bool) -> Result<Vec<VideoFileMove>> {
    let there = |p: &PathBuf| -> Result<bool> {
        p.try_exists().with_context(|| format!("can't tell whether {} is there", p.display()))
    };
    let stem = v.path.file_stem().and_then(|s| s.to_str()).context("the clip's name is not valid Unicode")?;
    let ext = v.path.extension().and_then(|e| e.to_str()).unwrap_or("MP4");
    let proxy_ext = v.proxy.as_ref().and_then(|p| p.extension()?.to_str()).unwrap_or(ext);
    let sidecar = match &v.sidecar {
        Some(s) if there(s)? => Some(s),
        _ => None,
    };
    let proxy = match &v.proxy {
        Some(p) if there(p)? => Some(p),
        _ => None,
    };
    let sidecar_name = sidecar.and_then(|s| s.file_name()?.to_str());
    let sidecar_rest = sidecar_name.and_then(|n| n.strip_prefix(stem));
    let proxy_dir = to_video.join(PROXY_DIR);
    let mut targets: Vec<(&Path, String, Option<&Path>)> = Vec::new();
    if with_clip {
        targets.push((to_video, format!(".{ext}"), Some(&v.path)));
    }
    if let (Some(s), Some(rest)) = (sidecar, sidecar_rest) {
        targets.push((to_video, rest.to_string(), Some(s)));
    }
    if let Some(p) = proxy {
        targets.push((&proxy_dir, format!(".{proxy_ext}"), Some(p)));
    }
    let new = if with_clip { fsops::free_stem_across(stem, &targets) } else { stem.to_string() };
    let mut moves = Vec::new();
    if with_clip {
        moves.push(VideoFileMove { role: "clip", from: v.path.clone(), to: to_video.join(format!("{new}.{ext}")) });
    }
    if let (Some(from), Some(name)) = (sidecar, sidecar_name) {
        let to = match sidecar_rest {
            Some(rest) => to_video.join(format!("{new}{rest}")),
            // A name that is not the clip's: it keeps its own, so it still belongs to nobody else.
            None => to_video.join(free_name(to_video, name, from)),
        };
        moves.push(VideoFileMove { role: "sidecar", from: from.clone(), to });
    }
    if let Some(from) = proxy {
        moves.push(VideoFileMove { role: "proxy", from: from.clone(), to: proxy_dir.join(format!("{new}.{proxy_ext}")) });
    }
    moves.retain(|m| !fsops::same_path(&m.from, &m.to));
    Ok(moves)
}

/// The folder a moved file's clip lives in, for the clip, its sidecar or its proxy at `to`.
fn video_folder_of(role: &str, to: &Path) -> Option<PathBuf> {
    let folder = to.parent()?;
    if role == "proxy" { folder.parent().map(Path::to_path_buf) } else { Some(folder.to_path_buf()) }
}

/// Whether a file moved to `to` ended up in a `_Rejects\Video` folder.
fn into_rejects(role: &str, to: &Path) -> bool {
    let Some(video) = video_folder_of(role, to) else { return false };
    let named = video.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(VIDEO_DIR));
    named && video.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).is_some_and(is_rejects_dir)
}

fn stayed_behind(with_clip: bool, left: &[String]) -> String {
    let lead = if with_clip { "the clip moved, but these stayed behind" } else { "these stayed behind" };
    format!("{lead}: {}", left.join(", "))
}

impl Library {
    pub fn confirm_video_rejects(&self, event: EventId) -> Result<VideoMoveReport> {
        self.confirm_video_rejects_while(event, |_| true)
    }

    /// Moves every rejected clip of the event that Pickadee imported and that is still in its `Video`
    /// folder; counts the rejected found clips as marked only. A rejected clip already in
    /// `_Rejects` whose sidecar or proxy was left behind (a move that half-failed) gets them moved
    /// after it. `go_on` as for photos: once it says no (the NAS went away), the clips left are
    /// failed with `STOPPED`, untouched. A clip that moved with files left behind is failed.
    pub fn confirm_video_rejects_while(&self, event: EventId, go_on: impl Fn(bool) -> bool) -> Result<VideoMoveReport> {
        let mut report = VideoMoveReport::default();
        let (mut last_failed, mut stopped) = (false, false);
        for v in self.shown_videos(event)? {
            if self.video_decision(v.id)?.verdict != Verdict::Reject {
                continue;
            }
            if v.origin == Origin::Found {
                if v.location == Location::Event {
                    report.marked_only.push(v.id);
                }
                continue;
            }
            let with_clip = v.location == Location::Event;
            let folder = if with_clip { video_rejects_dir(&v.path) } else { v.path.parent().map(Path::to_path_buf) };
            if !with_clip && folder.as_ref().is_none_or(|f| plan_files(&v, f, false).is_ok_and(|m| m.is_empty())) {
                continue;
            }
            if stopped || !go_on(last_failed) {
                stopped = true;
                report.failed.push((v.id, STOPPED.into()));
                continue;
            }
            let result = match &folder {
                Some(to) => self.move_video(&v, to, Location::Rejects, with_clip),
                None => Err(anyhow::anyhow!("{} is in no Video folder", v.path.display())),
            };
            match result {
                Ok(left) if left.is_empty() => {
                    report.moved.push(v.id);
                    last_failed = false;
                }
                Ok(left) => {
                    report.failed.push((v.id, stayed_behind(with_clip, &left)));
                    last_failed = true;
                }
                Err(e) => {
                    report.failed.push((v.id, format!("{e:#}")));
                    last_failed = true;
                }
            }
        }
        Ok(report)
    }

    /// Moves a clip back from `_Rejects\Video` into its device's `Video` folder and gives it
    /// `verdict`; that decision's action (None when unchanged). Its undo takes back the verdict only.
    /// When the clip is back but a file of it stayed behind, the verdict is given all the same and
    /// the files that stayed come back in `left_behind`; an error only when the clip didn't move.
    pub fn restore_video(&self, video: VideoId, verdict: Verdict) -> Result<VideoRestore> {
        let v = self.video(video)?;
        if v.location != Location::Rejects {
            bail!("clip {} is not in {REJECTS_DIR}", video.0);
        }
        let to = video_restore_dir(&v.path).with_context(|| format!("{} is in no _Rejects\\Video", v.path.display()))?;
        let left = self.move_video(&v, &to, Location::Event, true)?;
        let action = self.decide_video(video, VideoChange::Verdict(verdict), Source::User)?;
        Ok(VideoRestore { action, left_behind: left })
    }

    /// Moves the clip's files (and the clip, when `with_clip`) into `to_video`. The files that
    /// stayed behind; an error only when the clip itself did not move.
    fn move_video(&self, v: &Video, to_video: &Path, location: Location, with_clip: bool) -> Result<Vec<String>> {
        let moves = plan_files(v, to_video, with_clip)?;
        if moves.is_empty() {
            return Ok(Vec::new());
        }
        folder_there(&self.event(v.event)?)?;
        for m in &moves {
            let dir = m.to.parent().context("a target has a folder")?;
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let batch = self.plan_video_moves(v.id, &moves)?;
        let mut left_behind = Vec::new();
        for (i, m) in moves.iter().enumerate() {
            match fsops::move_no_replace(&m.from, &m.to) {
                Ok(()) => self.finish_video_move(batch, v.id, m, location)?,
                Err(e) if m.role == "clip" => {
                    self.fail_video_move(batch, m, &e.to_string())?;
                    for rest in &moves[i + 1..] {
                        self.fail_video_move(batch, rest, "the clip did not move")?;
                    }
                    bail!("moving {} to {}: {e}", m.from.display(), m.to.display());
                }
                Err(e) => {
                    self.fail_video_move(batch, m, &e.to_string())?;
                    left_behind.push(format!("{} ({e})", m.from.display()));
                }
            }
        }
        Ok(left_behind)
    }

    /// Journals `moves` (the clip first) as planned; their batch number.
    pub(crate) fn plan_video_moves(&self, video: VideoId, moves: &[VideoFileMove]) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        let batch: i64 = tx.query_row("SELECT COALESCE(MAX(batch), 0) + 1 FROM video_moves", [], |r| r.get(0))?;
        for m in moves {
            tx.execute(
                "INSERT INTO video_moves (batch, video_id, from_path, to_path, role, status, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'planned', ?6)",
                params![batch, video.0, path_text(&m.from)?, path_text(&m.to)?, m.role, now()],
            )?;
        }
        tx.commit()?;
        Ok(batch)
    }

    fn finish_video_move(&self, batch: i64, video: VideoId, m: &VideoFileMove, location: Location) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE video_moves SET status = 'done', at = ?3 WHERE batch = ?1 AND from_path = ?2",
            params![batch, path_text(&m.from)?, now()],
        )?;
        let to = path_text(&m.to)?;
        match m.role {
            "clip" => tx.execute(
                "UPDATE videos SET path = ?2, location = ?3 WHERE id = ?1",
                params![video.0, to, location.as_str()],
            )?,
            "sidecar" => tx.execute("UPDATE videos SET sidecar_path = ?2 WHERE id = ?1", params![video.0, to])?,
            _ => tx.execute("UPDATE videos SET proxy_path = ?2 WHERE id = ?1", params![video.0, to])?,
        };
        tx.commit()?;
        Ok(())
    }

    fn fail_video_move(&self, batch: i64, m: &VideoFileMove, error: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE video_moves SET status = 'failed', error = ?3, at = ?4 WHERE batch = ?1 AND from_path = ?2",
            params![batch, path_text(&m.from)?, error, now()],
        )?;
        Ok(())
    }

    /// Settles clip moves a crash left planned, as `recover_moves` does for photos.
    pub(crate) fn recover_video_moves(&self) -> Result<Vec<String>> {
        let planned: Vec<(i64, i64, String, String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT batch, video_id, from_path, to_path, role FROM video_moves WHERE status = 'planned' ORDER BY id",
            )?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut notes = Vec::new();
        for (batch, video, from, to, role) in planned {
            let m = VideoFileMove {
                role: match role.as_str() {
                    "clip" => "clip",
                    "sidecar" => "sidecar",
                    _ => "proxy",
                },
                from: PathBuf::from(&from),
                to: PathBuf::from(&to),
            };
            let (Ok(arrived), Ok(left)) = (m.to.try_exists(), m.from.try_exists().map(|x| !x)) else {
                notes.push(format!("{from}: can't tell where it is yet"));
                continue;
            };
            if arrived && left {
                let location = if into_rejects(m.role, &m.to) { Location::Rejects } else { Location::Event };
                self.finish_video_move(batch, VideoId(video), &m, location)?;
                notes.push(format!("{from} had reached {to}"));
            } else {
                self.fail_video_move(batch, &m, "interrupted before the file moved")?;
                notes.push(format!("{from} stayed where it was"));
            }
        }
        Ok(notes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VideoChange;
    use chrono::NaiveDate;
    use tempfile::TempDir;

    /// An event with one imported clip (original, sidecar, proxy on disk) and one found clip.
    fn setup() -> (TempDir, Library, EventId, VideoId, VideoId) {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
        let event = lib.create_event("Bay", dir.path(), d, d).unwrap();
        let video = dir.path().join(r"camera\Video");
        std::fs::create_dir_all(video.join("Proxy")).unwrap();
        let stem = "2026-11-26_090731_C0398";
        std::fs::write(video.join(format!("{stem}.MP4")), b"clip").unwrap();
        std::fs::write(video.join(format!("{stem}M01.XML")), b"<xml/>").unwrap();
        std::fs::write(video.join("Proxy").join(format!("{stem}.MP4")), b"proxy").unwrap();
        let ours = lib
            .add_video(&NewVideo {
                event,
                path: video.join(format!("{stem}.MP4")),
                original_name: "C0398.MP4".into(),
                captured: None,
                captured_ms: Some(1),
                camera: None,
                lens: None,
                duration_ms: None,
                size: 4,
                xxh64: 1,
                proxy: Some(video.join("Proxy").join(format!("{stem}.MP4"))),
                sidecar: Some(video.join(format!("{stem}M01.XML"))),
            })
            .unwrap();
        let clip = dir.path().join(r"camera\CLIP");
        std::fs::create_dir_all(&clip).unwrap();
        std::fs::write(clip.join("C0001.MP4"), b"hand").unwrap();
        let found = lib
            .add_found_video(
                &NewVideo {
                    event,
                    path: clip.join("C0001.MP4"),
                    original_name: "C0001.MP4".into(),
                    captured: None,
                    captured_ms: Some(2),
                    camera: None,
                    lens: None,
                    duration_ms: None,
                    size: 4,
                    xxh64: 0,
                    proxy: None,
                    sidecar: None,
                },
                None,
            )
            .unwrap();
        (dir, lib, event, ours, found)
    }

    fn files_under(dir: &Path) -> usize {
        walkdir_count(dir)
    }

    fn walkdir_count(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| if p.is_dir() { walkdir_count(&p) } else { 1 })
            .sum()
    }

    #[test]
    fn no_clip_moves_and_no_folder_comes_back_while_the_events_folder_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let (lib, event) = crate::testutil::library_with_event(&dir.path().join("Bay"));
        let ids = ["1.MP4", "2.MP4"].map(|name| {
            let path = dir.path().join(r"Bay\camera\Video").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, name).unwrap();
            let (captured, camera, lens, duration_ms) = (None, None, None, None);
            let v = NewVideo {
                event, path, original_name: name.into(), captured, captured_ms: Some(1), camera, lens, duration_ms,
                size: 5, xxh64: 1, proxy: None, sidecar: None,
            };
            lib.add_video(&v).unwrap()
        });
        lib.decide_video(ids[0], VideoChange::Verdict(Verdict::Reject), Source::User).unwrap();
        assert_eq!(lib.confirm_video_rejects(event).unwrap().moved, [ids[0]]);
        lib.decide_video(ids[1], VideoChange::Verdict(Verdict::Reject), Source::User).unwrap();
        fsops::move_no_replace(&dir.path().join("Bay"), &dir.path().join("Bay 2")).unwrap();
        let report = lib.confirm_video_rejects(event).unwrap();
        assert_eq!((report.moved.len(), report.failed.len()), (0, 1));
        assert!(lib.restore_video(ids[0], Verdict::Keep).is_err());
        assert!(!dir.path().join("Bay").exists());
    }

    #[test]
    fn a_rejected_clip_moves_with_its_sidecar_and_proxy_and_back() {
        let (dir, lib, event, ours, found) = setup();
        let before = files_under(dir.path());
        lib.decide_video(ours, VideoChange::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.decide_video(found, VideoChange::Verdict(Verdict::Reject), Source::User).unwrap();

        let report = lib.confirm_video_rejects(event).unwrap();
        assert_eq!(report, VideoMoveReport { moved: vec![ours], marked_only: vec![found], failed: vec![] });
        let rej = dir.path().join(r"camera\_Rejects\Video");
        let stem = "2026-11-26_090731_C0398";
        for f in [rej.join(format!("{stem}.MP4")), rej.join(format!("{stem}M01.XML")), rej.join("Proxy").join(format!("{stem}.MP4"))] {
            assert!(f.exists(), "{} moved", f.display());
        }
        let v = lib.video(ours).unwrap();
        assert_eq!((v.location, v.path.clone()), (Location::Rejects, rej.join(format!("{stem}.MP4"))));
        assert_eq!(v.proxy, Some(rej.join("Proxy").join(format!("{stem}.MP4"))));
        assert_eq!(v.sidecar, Some(rej.join(format!("{stem}M01.XML"))));
        assert!(dir.path().join(r"camera\CLIP\C0001.MP4").exists(), "a found clip never moves");
        assert_eq!(lib.confirm_video_rejects(event).unwrap().moved, vec![], "nothing left to move");

        let r = lib.restore_video(ours, Verdict::Keep).unwrap();
        assert!(r.action.is_some() && r.left_behind.is_empty());
        let back = dir.path().join(r"camera\Video");
        let v = lib.video(ours).unwrap();
        assert_eq!(v.sidecar, Some(back.join(format!("{stem}M01.XML"))));
        assert_eq!(v.proxy, Some(back.join("Proxy").join(format!("{stem}.MP4"))));
        assert!(back.join(format!("{stem}M01.XML")).exists(), "the sidecar came back");
        assert!(back.join(format!("{stem}.MP4")).exists() && back.join("Proxy").join(format!("{stem}.MP4")).exists());
        assert_eq!(lib.video(ours).unwrap().location, Location::Event);
        assert_eq!(lib.video_decision(ours).unwrap().verdict, Verdict::Keep);
        assert_eq!(files_under(dir.path()), before, "nothing deleted, nothing copied");
    }

    #[test]
    fn a_taken_name_gives_all_three_one_suffix() {
        let (dir, lib, event, ours, _found) = setup();
        let rej = dir.path().join(r"camera\_Rejects\Video");
        std::fs::create_dir_all(rej.join("Proxy")).unwrap();
        std::fs::write(rej.join("Proxy").join("2026-11-26_090731_C0398.MP4"), b"someone's").unwrap();
        lib.decide_video(ours, VideoChange::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.confirm_video_rejects(event).unwrap();
        let s = "2026-11-26_090731_C0398-2";
        assert!(rej.join(format!("{s}.MP4")).exists());
        assert!(rej.join(format!("{s}M01.XML")).exists());
        assert!(rej.join("Proxy").join(format!("{s}.MP4")).exists());
        assert_eq!(std::fs::read(rej.join("Proxy").join("2026-11-26_090731_C0398.MP4")).unwrap(), b"someone's");
    }

    #[test]
    fn a_crash_between_files_is_settled_at_the_next_start() {
        let (dir, lib, _event, ours, _found) = setup();
        let v = lib.video(ours).unwrap();
        let rej = dir.path().join(r"camera\_Rejects\Video");
        std::fs::create_dir_all(rej.join("Proxy")).unwrap();
        let moves = vec![
            VideoFileMove { role: "clip", from: v.path.clone(), to: rej.join(v.path.file_name().unwrap()) },
            VideoFileMove {
                role: "proxy",
                from: v.proxy.clone().unwrap(),
                to: rej.join("Proxy").join(v.path.file_name().unwrap()),
            },
        ];
        lib.plan_video_moves(ours, &moves).unwrap();
        fsops::move_no_replace(&moves[0].from, &moves[0].to).unwrap(); // the clip went; the crash
        let notes = lib.recover_moves().unwrap();
        assert_eq!(notes.len(), 2);
        let v = lib.video(ours).unwrap();
        assert_eq!((v.path, v.location), (moves[0].to.clone(), Location::Rejects));
        assert_eq!(v.proxy, Some(moves[1].from.clone()), "the proxy never left");
        assert_eq!(journal(&lib), vec![("clip".into(), "done".into()), ("proxy".into(), "failed".into())]);
        assert!(lib.recover_moves().unwrap().is_empty(), "settled once");
    }

    #[test]
    fn a_crash_while_a_clip_comes_back_is_settled_too() {
        let (dir, lib, event, ours, _found) = setup();
        lib.decide_video(ours, VideoChange::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.confirm_video_rejects(event).unwrap();
        let v = lib.video(ours).unwrap();
        let back = dir.path().join(r"camera\Video").join(v.path.file_name().unwrap());
        let moves = vec![VideoFileMove { role: "clip", from: v.path.clone(), to: back.clone() }];
        lib.plan_video_moves(ours, &moves).unwrap();
        fsops::move_no_replace(&moves[0].from, &moves[0].to).unwrap();
        assert_eq!(lib.recover_moves().unwrap().len(), 1);
        let v = lib.video(ours).unwrap();
        assert_eq!((v.path, v.location), (back, Location::Event));
    }

    #[test]
    fn a_proxy_keeps_its_extension_and_a_sidecar_of_another_name_follows() {
        let (dir, lib, event, ours, _found) = setup();
        let video = dir.path().join(r"camera\Video");
        let stem = "2026-11-26_090731_C0398";
        fsops::move_no_replace(&video.join("Proxy").join(format!("{stem}.MP4")), &video.join("Proxy").join(format!("{stem}.mov"))).unwrap();
        fsops::move_no_replace(&video.join(format!("{stem}M01.XML")), &video.join("notes.XML")).unwrap();
        lib.conn
            .execute(
                "UPDATE videos SET proxy_path = ?2, sidecar_path = ?3 WHERE id = ?1",
                params![ours.0, video.join("Proxy").join(format!("{stem}.mov")).to_str().unwrap(), video.join("notes.XML").to_str().unwrap()],
            )
            .unwrap();
        lib.decide_video(ours, VideoChange::Verdict(Verdict::Reject), Source::User).unwrap();
        assert_eq!(lib.confirm_video_rejects(event).unwrap().moved, vec![ours]);
        let rej = dir.path().join(r"camera\_Rejects\Video");
        assert!(rej.join("Proxy").join(format!("{stem}.mov")).exists());
        assert!(rej.join("notes.XML").exists());
    }

    fn journal(lib: &Library) -> Vec<(String, String)> {
        let mut stmt = lib.conn.prepare("SELECT role, status FROM video_moves ORDER BY id").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }

    /// Opens a file so that nothing can move it until the handle is dropped.
    #[cfg(windows)]
    fn held(path: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn a_proxy_that_stays_behind_fails_the_confirm_and_follows_the_next_one() {
        let (dir, lib, event, ours, _found) = setup();
        let stem = "2026-11-26_090731_C0398";
        let proxy = dir.path().join(r"camera\Video\Proxy").join(format!("{stem}.MP4"));
        lib.decide_video(ours, VideoChange::Verdict(Verdict::Reject), Source::User).unwrap();
        let handle = held(&proxy);
        let report = lib.confirm_video_rejects(event).unwrap();
        assert!(report.moved.is_empty() && report.failed.len() == 1, "{report:?}");
        assert!(report.failed[0].1.starts_with("the clip moved, but these stayed behind"), "{report:?}");
        let rej = dir.path().join(r"camera\_Rejects\Video");
        assert!(rej.join(format!("{stem}.MP4")).exists());
        drop(handle);
        let report = lib.confirm_video_rejects(event).unwrap();
        assert_eq!(report.moved, vec![ours], "{report:?}");
        assert!(rej.join("Proxy").join(format!("{stem}.MP4")).exists(), "the proxy, under the clip's own name");
        assert!(!rej.join("Proxy").join(format!("{stem}-2.MP4")).exists());
        assert_eq!(lib.video(ours).unwrap().proxy, Some(rej.join("Proxy").join(format!("{stem}.MP4"))));
    }

    #[cfg(windows)]
    #[test]
    fn a_restore_that_leaves_a_file_behind_still_gives_the_verdict() {
        let (dir, lib, event, ours, _found) = setup();
        let stem = "2026-11-26_090731_C0398";
        lib.decide_video(ours, VideoChange::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.confirm_video_rejects(event).unwrap();
        let rej = dir.path().join(r"camera\_Rejects\Video");
        let handle = held(&rej.join("Proxy").join(format!("{stem}.MP4")));
        let r = lib.restore_video(ours, Verdict::Keep).unwrap();
        assert!(r.action.is_some(), "the verdict's action is kept for the undo stack");
        assert_eq!(r.left_behind.len(), 1, "{r:?}");
        assert!(r.left_behind[0].contains(&format!("{stem}.MP4")), "{r:?}");
        assert_eq!(lib.video_decision(ours).unwrap().verdict, Verdict::Keep);
        let v = lib.video(ours).unwrap();
        assert_eq!((v.location, v.path), (Location::Event, dir.path().join(r"camera\Video").join(format!("{stem}.MP4"))));
        drop(handle);
    }
}
