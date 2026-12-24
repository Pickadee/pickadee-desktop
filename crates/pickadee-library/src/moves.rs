//! Moving photos into `_Rejects` and back (spec §7.4). Every move is journalled before any file
//! moves; files are renamed without ever replacing one; a crash is settled by `recover_moves`,
//! which the app calls once after opening the catalog.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rusqlite::params;

use crate::decisions::Change;
use crate::fsops;
use crate::library::{Library, now, path_text};
use crate::model::*;
use crate::xmp::sidecar_path;

pub const REJECTS_DIR: &str = "_Rejects";
/// Why the rejects left were not moved: the moves stopped (the library went away).
pub const STOPPED: &str = "not moved: the library stopped answering";
/// Why a photo was not moved: the file at its path has another size than the catalog's. After a folder was
/// renamed it can be another photo's. The caller has the event read again, which tells.
pub const OTHER_FILE: &str = "not moved: its file has changed, and the event is being read again";

/// Whether a folder name is a rejects folder, in any case: Pickadee's `_Rejects`, or the one a phone
/// app leaves in an album it culled, named after itself (`_app_rejected`). Found events may have one.
pub fn is_rejects_dir(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == REJECTS_DIR.to_ascii_lowercase()
        || name.strip_prefix('_').and_then(|n| n.strip_suffix("_rejected")).is_some_and(|app| !app.is_empty())
}

/// Where a photo in a rejects folder goes back to: the folder that holds its rejects folder (the
/// nearest one above it); the event folder when it is in none.
pub fn restore_dir(photo: &Path, event_folder: &Path) -> PathBuf {
    photo
        .ancestors()
        .skip(1)
        .find(|dir| dir.file_name().and_then(|n| n.to_str()).is_some_and(is_rejects_dir))
        .and_then(Path::parent)
        .map_or_else(|| event_folder.to_path_buf(), Path::to_path_buf)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MoveReport {
    pub moved: Vec<PhotoId>,
    pub failed: Vec<(PhotoId, String)>,
}

/// A photo brought back from its rejects folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhotoRestore {
    /// The verdict's action (None when the verdict was the same already).
    pub action: Option<ActionId>,
    /// Files of the photo (sidecar, companion JPG) that stayed in the rejects folder, each with why.
    pub left_behind: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FileMove {
    pub role: &'static str,
    pub from: PathBuf,
    pub to: PathBuf,
}

/// Whether `path` is there; an error when that can't be told (the NAS doesn't answer), never a
/// "no" that would leave a sidecar behind.
fn there(path: &Path) -> Result<bool> {
    path.try_exists().with_context(|| format!("can't tell whether {} is there", path.display()))
}

/// The event's folder must be there before a file of it moves: renamed or moved outside Pickadee, it would
/// come back as an empty folder holding a `_Rejects`, and the event would not be looked for where it is
/// now.
pub(crate) fn folder_there(event: &Event) -> Result<()> {
    if !there(&event.folder)? {
        bail!("the event's folder isn't there any more: {}", event.folder.display());
    }
    Ok(())
}

/// The photo and the files that travel with it: its sidecar and its companion, a same-named JPG or HEIF
/// (`pair_companions` in pickadee-ingest's scan.rs: a JPG has a HEIF only, a HEIF nothing).
fn travelling_files(photo: &Path) -> Result<Vec<(&'static str, PathBuf)>> {
    let mut files = vec![("photo", photo.to_path_buf())];
    let sidecar = sidecar_path(photo);
    if there(&sidecar)? {
        files.push(("sidecar", sidecar));
    }
    const JPG: &[&str] = &["JPG", "jpg"];
    const HEIF: &[&str] = &["HIF", "hif", "HEIC", "heic", "HEIF", "heif"];
    let is = |exts: &[&str]| photo.extension().is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)));
    if !is(HEIF) {
        for ext in JPG.iter().filter(|_| !is(JPG)).chain(HEIF) {
            let companion = photo.with_extension(ext);
            if there(&companion)? {
                files.push(("companion", companion));
                break;
            }
        }
    }
    Ok(files)
}

fn stayed_behind(with_photo: bool, left: &[String]) -> String {
    let lead = if with_photo { "the photo moved, but these stayed behind" } else { "these stayed behind" };
    format!("{lead}: {}", left.join(", "))
}

/// An error when the file at the photo's path isn't of its size: a folder renamed since the last read.
fn its_file(photo: &Photo) -> Result<()> {
    let size = std::fs::metadata(&photo.path).with_context(|| format!("reading {}", photo.path.display()))?.len();
    if size != photo.size {
        bail!(OTHER_FILE);
    }
    Ok(())
}

impl Library {
    /// Moves every rejected photo of the event that is still in the event folder into the
    /// `_Rejects` folder of the device folder that holds it (`camera\_Rejects`), or the event's own
    /// `_Rejects`, with its sidecar and companion JPG. Marks the Rejects step done
    /// when every move succeeded. Every event may be written to (decided 2026-11-22).
    pub fn confirm_rejects(&self, event: EventId) -> Result<MoveReport> {
        self.confirm_rejects_while(event, |_| true)
    }

    /// `confirm_rejects`, asking `go_on` before each photo (with whether the last move failed):
    /// once it says no (the NAS went away), the photos left are listed as failed with `STOPPED`,
    /// untouched, and nothing more is tried. A rejected photo already in a rejects folder whose
    /// sidecar or JPG stayed behind (a move that half-failed) gets them moved after it; a photo that
    /// moved with files left behind is failed.
    pub fn confirm_rejects_while(&self, event: EventId, go_on: impl Fn(bool) -> bool) -> Result<MoveReport> {
        let e = self.event(event)?;
        let mut strays = self.stray_files(event)?;
        let mut report = MoveReport::default();
        let mut last_failed = false;
        let mut stopped = false;
        let mut looked = false;
        for photo in self.photos(event)? {
            let with_photo = photo.location == Location::Event;
            let stray = if with_photo { Vec::new() } else { strays.remove(&photo.id).unwrap_or_default() };
            if (!with_photo && stray.is_empty()) || self.decision(photo.id)?.verdict != Verdict::Reject {
                continue;
            }
            if stopped || !go_on(last_failed) {
                stopped = true;
                report.failed.push((photo.id, STOPPED.into()));
                continue;
            }
            if !looked {
                folder_there(&e)?;
                looked = true;
            }
            let result = if with_photo {
                let to_dir = crate::layout::rejects_dir_for(&photo.path, &e.folder);
                self.move_photo(&photo, &to_dir, Location::Rejects)
            } else {
                // Beside another photo's file, what stayed behind may be that one's too.
                its_file(&photo).and_then(|()| self.move_files(photo.id, &stray, Location::Rejects))
            };
            match result {
                Ok(left) if left.is_empty() => {
                    report.moved.push(photo.id);
                    last_failed = false;
                }
                Ok(left) => {
                    report.failed.push((photo.id, stayed_behind(with_photo, &left)));
                    last_failed = true;
                }
                Err(e) => {
                    report.failed.push((photo.id, format!("{e:#}")));
                    last_failed = true;
                }
            }
        }
        if report.failed.is_empty() {
            self.mark_step_done(event, Step::Rejects)?;
        }
        Ok(report)
    }

    /// Moves a photo back from its rejects folder into the folder that holds it (the event folder
    /// for Pickadee's `_Rejects`) and gives it `verdict`; that decision's action (None when the verdict
    /// was already `verdict`). Undoing it takes back the verdict only: the files stay where they came
    /// back to. When the photo is back but its sidecar or JPG stayed behind, the verdict is given all
    /// the same (else the next confirm would move it out again) and the files that stayed come back
    /// in `left_behind`; an error only when the photo itself didn't move.
    pub fn restore(&self, photo: PhotoId, verdict: Verdict) -> Result<PhotoRestore> {
        let p = self.photo(photo)?;
        if p.location != Location::Rejects {
            bail!("photo {} is not in {REJECTS_DIR}", photo.0);
        }
        let e = self.event(p.event)?;
        folder_there(&e)?;
        let folder = restore_dir(&p.path, &e.folder);
        let left = self.move_photo(&p, &folder, Location::Event)?;
        let action = self.decide(photo, Change::Verdict(verdict), Source::User)?;
        Ok(PhotoRestore { action, left_behind: left })
    }

    /// The files the last move of each of the event's photos in a rejects folder left behind: a
    /// failed sidecar or JPG of that move still where it was, its place beside the photo free.
    fn stray_files(&self, event: EventId) -> Result<HashMap<PhotoId, Vec<FileMove>>> {
        let rows: Vec<(i64, String, String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT m.photo_id, m.role, m.from_path, p.path
                 FROM moves m
                 JOIN moves ph ON ph.batch = m.batch AND ph.role = 'photo' AND ph.status = 'done'
                 JOIN photos p ON p.id = m.photo_id AND p.path = ph.to_path
                 WHERE p.event_id = ?1 AND p.location = ?2 AND p.missing = 0
                   AND m.role != 'photo' AND m.status = 'failed'
                   AND ph.batch = (SELECT MAX(batch) FROM moves
                                   WHERE photo_id = m.photo_id AND role = 'photo' AND status = 'done')
                 ORDER BY m.id",
            )?;
            stmt.query_map(params![event.0, Location::Rejects.as_str()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut strays: HashMap<PhotoId, Vec<FileMove>> = HashMap::new();
        for (photo, role, from, photo_path) in rows {
            let from = PathBuf::from(from);
            let to = Path::new(&photo_path).with_extension(from.extension().unwrap_or_default());
            // Where it can't be told, it is tried: the move says why it failed.
            if !from.try_exists().unwrap_or(true) || to.try_exists().unwrap_or(false) {
                continue;
            }
            let role = if role == "sidecar" { "sidecar" } else { "companion" };
            strays.entry(PhotoId(photo)).or_default().push(FileMove { role, from, to });
        }
        Ok(strays)
    }

    /// Settles moves a crash left planned: done when the file reached its target, failed when it
    /// never left, and left planned when that can't be told (the NAS doesn't answer): it is
    /// settled at a later call. Returns one line per settled move.
    pub fn recover_moves(&self) -> Result<Vec<String>> {
        // An event's folder first: its files' paths follow it.
        let mut notes = self.recover_folder_moves()?;
        let planned: Vec<(i64, i64, String, String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT batch, photo_id, from_path, to_path, role FROM moves WHERE status = 'planned' ORDER BY id",
            )?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (batch, photo, from, to, role) in planned {
            let m = FileMove {
                role: match role.as_str() {
                    "photo" => "photo",
                    "sidecar" => "sidecar",
                    _ => "companion",
                },
                from: PathBuf::from(&from),
                to: PathBuf::from(&to),
            };
            let (Ok(arrived), Ok(left)) = (m.to.try_exists(), m.from.try_exists().map(|x| !x)) else {
                notes.push(format!("{from}: can't tell where it is yet"));
                continue;
            };
            if arrived && left {
                let into_rejects = m.to.parent().and_then(|p| p.file_name()).is_some_and(|n| n == REJECTS_DIR);
                let location = if into_rejects { Location::Rejects } else { Location::Event };
                self.finish_move(batch, PhotoId(photo), &m, location)?;
                notes.push(format!("{from} had reached {to}"));
            } else {
                self.fail_move(batch, &m, "interrupted before the file moved")?;
                notes.push(format!("{from} stayed where it was"));
            }
        }
        notes.extend(self.recover_video_moves()?);
        Ok(notes)
    }

    /// Moves the photo and the files that travel with it into `to_dir`. The files that stayed
    /// behind; an error only when the photo itself did not move.
    fn move_photo(&self, photo: &Photo, to_dir: &Path, location: Location) -> Result<Vec<String>> {
        its_file(photo)?;
        std::fs::create_dir_all(to_dir).with_context(|| format!("creating {}", to_dir.display()))?;
        let files = travelling_files(&photo.path)?;
        let stem = photo.path.file_stem().and_then(|s| s.to_str()).context("the photo's name is not valid Unicode")?;
        let extensions: Vec<String> =
            files.iter().map(|(_, f)| f.extension().and_then(|e| e.to_str()).unwrap_or("").to_string()).collect();
        let new_stem = fsops::free_stem(to_dir, stem, &extensions);
        let moves: Vec<FileMove> = files
            .iter()
            .zip(&extensions)
            .map(|((role, from), ext)| FileMove {
                role,
                from: from.clone(),
                to: to_dir.join(format!("{new_stem}.{ext}")),
            })
            .collect();
        self.move_files(photo.id, &moves, location)
    }

    /// Journals and makes `moves` (the photo first, when it is one of them). The files that stayed
    /// behind; an error only when the photo did not move.
    fn move_files(&self, photo: PhotoId, moves: &[FileMove], location: Location) -> Result<Vec<String>> {
        let batch = self.plan_moves(photo, moves)?;
        let mut left_behind = Vec::new();
        for (i, m) in moves.iter().enumerate() {
            match fsops::move_no_replace(&m.from, &m.to) {
                Ok(()) => self.finish_move(batch, photo, m, location)?,
                Err(e) if m.role == "photo" => {
                    self.fail_move(batch, m, &e.to_string())?;
                    for rest in &moves[i + 1..] {
                        self.fail_move(batch, rest, "the photo did not move")?;
                    }
                    bail!("moving {} to {}: {e}", m.from.display(), m.to.display());
                }
                Err(e) => {
                    self.fail_move(batch, m, &e.to_string())?;
                    left_behind.push(format!("{} ({e})", m.from.display()));
                }
            }
        }
        Ok(left_behind)
    }

    /// Journals `moves` (photo first) as planned; returns their batch number.
    pub(crate) fn plan_moves(&self, photo: PhotoId, moves: &[FileMove]) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        let batch: i64 = tx.query_row("SELECT COALESCE(MAX(batch), 0) + 1 FROM moves", [], |r| r.get(0))?;
        for m in moves {
            tx.execute(
                "INSERT INTO moves (batch, photo_id, from_path, to_path, role, status, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'planned', ?6)",
                params![batch, photo.0, path_text(&m.from)?, path_text(&m.to)?, m.role, now()],
            )?;
        }
        tx.commit()?;
        Ok(batch)
    }

    fn finish_move(&self, batch: i64, photo: PhotoId, m: &FileMove, location: Location) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE moves SET status = 'done', at = ?3 WHERE batch = ?1 AND from_path = ?2",
            params![batch, path_text(&m.from)?, now()],
        )?;
        if m.role == "photo" {
            tx.execute(
                "UPDATE photos SET path = ?2, location = ?3 WHERE id = ?1",
                params![photo.0, path_text(&m.to)?, location.as_str()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    fn fail_move(&self, batch: i64, m: &FileMove, error: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE moves SET status = 'failed', error = ?3, at = ?4 WHERE batch = ?1 AND from_path = ?2",
            params![batch, path_text(&m.from)?, error, now()],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::library_with_event;
    use tempfile::TempDir;

    /// An event folder with one file per name (distinct bytes), registered in a catalog.
    fn setup(names: &[&str]) -> (TempDir, Library, EventId, Vec<PhotoId>) {
        let dir = tempfile::tempdir().unwrap();
        let (lib, event) = library_with_event(dir.path());
        let ids = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let path = dir.path().join(name);
                std::fs::write(&path, vec![i as u8; 64]).unwrap();
                lib.add_photo(&NewPhoto::new(event, path, name, 64, i as u64)).unwrap()
            })
            .collect();
        (dir, lib, event, ids)
    }

    #[test]
    fn nothing_moves_and_no_folder_comes_back_while_the_events_folder_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Bay");
        let (lib, event) = library_with_event(&folder);
        std::fs::create_dir(&folder).unwrap();
        let ids = ["1.ARW", "2.ARW"].map(|name| {
            std::fs::write(folder.join(name), name).unwrap();
            lib.add_photo(&NewPhoto::new(event, folder.join(name), name, 5, 1)).unwrap()
        });
        lib.decide(ids[0], Change::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.confirm_rejects(event).unwrap();
        lib.decide(ids[1], Change::Verdict(Verdict::Reject), Source::User).unwrap();
        fsops::move_no_replace(&folder, &dir.path().join("Bay 2")).unwrap();
        assert!(lib.confirm_rejects(event).is_err());
        assert!(lib.restore(ids[0], Verdict::Keep).is_err());
        assert!(!folder.exists());
        assert_eq!(lib.decision(ids[0]).unwrap().verdict, Verdict::Reject);
    }

    #[test]
    fn a_file_of_another_size_at_the_photos_path_is_never_moved() {
        let dir = tempfile::tempdir().unwrap();
        let (lib, event) = library_with_event(dir.path());
        let at = |folder: &str| dir.path().join(folder).join("DSC00050.ARW");
        let ids = [("camera", 5), ("camera-2", 7)].map(|(folder, size)| {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
            std::fs::write(at(folder), vec![size as u8; size]).unwrap();
            lib.add_photo(&NewPhoto::new(event, at(folder), "DSC00050.ARW", size as u64, 1)).unwrap()
        });
        let swap = || {
            for (from, to) in [("camera", "away"), ("camera-2", "camera"), ("away", "camera-2")] {
                fsops::move_no_replace(&dir.path().join(from), &dir.path().join(to)).unwrap();
            }
        };
        lib.decide(ids[0], Change::Verdict(Verdict::Reject), Source::User).unwrap();
        swap();
        let report = lib.confirm_rejects(event).unwrap();
        assert_eq!(report, MoveReport { moved: vec![], failed: vec![(ids[0], OTHER_FILE.into())] });
        assert!(at("camera").exists() && !dir.path().join("camera").join(REJECTS_DIR).exists());
        assert_eq!(lib.photo(ids[0]).unwrap().location, Location::Event);
        assert!(lib.steps_done(event).unwrap().is_empty());
        // The names put right, it moves. Swapped again, the other file in `_Rejects` isn't brought back.
        swap();
        assert_eq!(lib.confirm_rejects(event).unwrap().moved, [ids[0]]);
        let rejects = dir.path().join("camera").join(REJECTS_DIR).join("DSC00050.ARW");
        std::fs::write(&rejects, b"another photo").unwrap();
        assert_eq!(lib.restore(ids[0], Verdict::Keep).unwrap_err().to_string(), OTHER_FILE);
        assert!(rejects.exists() && !at("camera").exists());
        assert_eq!(lib.decision(ids[0]).unwrap().verdict, Verdict::Reject);
    }

    /// A HEIF goes with its raw or its JPG as a JPG does; alone, it takes nothing with it.
    #[test]
    fn a_heif_companion_moves_with_its_photo() {
        let (dir, _, _, _) = setup(&[]);
        for name in ["1.ARW", "1.HIF", "2.JPG", "2.HEIC", "3.HIF", "3.xmp", "4.ARW", "4.JPG"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        let with = |name: &str| -> Vec<String> {
            let files = travelling_files(&dir.path().join(name)).unwrap();
            files.iter().skip(1).map(|(_, f)| f.file_name().unwrap().to_string_lossy().into_owned()).collect()
        };
        assert_eq!(with("1.ARW"), ["1.HIF"]);
        assert_eq!(with("2.JPG"), ["2.HEIC"]);
        assert_eq!(with("2.HEIC"), [""; 0], "never the JPG, a photo of its own");
        assert_eq!(with("3.HIF"), ["3.xmp"]);
        assert_eq!(with("4.ARW"), ["4.JPG"]);
    }

    #[test]
    fn confirming_rejects_moves_photos_with_their_sidecar_and_jpg() {
        let (dir, lib, event, ids) = setup(&["a_DSC1.ARW", "a_DSC2.ARW"]);
        std::fs::write(dir.path().join("a_DSC1.xmp"), "<x/>").unwrap();
        std::fs::write(dir.path().join("a_DSC1.JPG"), b"jpg").unwrap();
        lib.decide(ids[0], Change::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.decide(ids[1], Change::Stars(5), Source::User).unwrap();
        let report = lib.confirm_rejects(event).unwrap();
        assert_eq!(report, MoveReport { moved: vec![ids[0]], failed: vec![] });
        let rejects = dir.path().join(REJECTS_DIR);
        for name in ["a_DSC1.ARW", "a_DSC1.xmp", "a_DSC1.JPG"] {
            assert!(rejects.join(name).exists(), "{name} moved");
            assert!(!dir.path().join(name).exists(), "{name} left the event folder");
        }
        let moved = lib.photo(ids[0]).unwrap();
        assert_eq!((moved.path.clone(), moved.location), (rejects.join("a_DSC1.ARW"), Location::Rejects));
        assert!(dir.path().join("a_DSC2.ARW").exists());
        assert_eq!(lib.steps_done(event).unwrap(), vec![Step::Rejects]);
        assert_eq!(lib.confirm_rejects(event).unwrap(), MoveReport::default(), "nothing left to move");
    }

    #[test]
    fn a_taken_name_gets_a_suffix_for_every_file() {
        let (dir, lib, event, ids) = setup(&["a_DSC1.ARW"]);
        std::fs::write(dir.path().join("a_DSC1.xmp"), "<x/>").unwrap();
        let rejects = dir.path().join(REJECTS_DIR);
        std::fs::create_dir_all(&rejects).unwrap();
        std::fs::write(rejects.join("a_DSC1.ARW"), b"someone else's").unwrap();
        lib.decide(ids[0], Change::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.confirm_rejects(event).unwrap();
        assert_eq!(std::fs::read(rejects.join("a_DSC1.ARW")).unwrap(), b"someone else's");
        assert!(rejects.join("a_DSC1-2.ARW").exists());
        assert!(rejects.join("a_DSC1-2.xmp").exists());
        assert_eq!(lib.photo(ids[0]).unwrap().path, rejects.join("a_DSC1-2.ARW"));
    }

    #[test]
    fn restoring_moves_back_and_sets_the_verdict() {
        let (dir, lib, event, ids) = setup(&["a_DSC1.ARW"]);
        lib.decide(ids[0], Change::Reasons(vec![Reason::Soft]), Source::User).unwrap();
        lib.confirm_rejects(event).unwrap();
        let restored = lib.restore(ids[0], Verdict::Keep).unwrap();
        assert!(restored.left_behind.is_empty());
        let action = restored.action.expect("the verdict changed");
        let photo = lib.photo(ids[0]).unwrap();
        assert_eq!((photo.path, photo.location), (dir.path().join("a_DSC1.ARW"), Location::Event));
        assert_eq!(lib.decision(ids[0]).unwrap().verdict, Verdict::Keep);
        assert!(lib.restore(ids[0], Verdict::Keep).is_err(), "not in _Rejects any more");
        // Undone, the verdict comes back; the files stay in the event folder, waiting to be confirmed.
        lib.undo(action).unwrap();
        let d = lib.decision(ids[0]).unwrap();
        assert_eq!((d.verdict, d.reasons), (Verdict::Reject, vec![Reason::Soft]));
        assert_eq!(lib.photo(ids[0]).unwrap().location, Location::Event);
        assert!(dir.path().join("a_DSC1.ARW").exists());
    }

    #[test]
    fn a_found_event_takes_moves_too() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
        let e = lib.create_found_event(dir.path(), "Pyrenees", day, day).unwrap();
        let path = dir.path().join("a.ARW");
        std::fs::write(&path, b"photo").unwrap();
        let photo = lib.add_found_photo(&NewPhoto::new(e, path.clone(), "a.ARW", 5, 0), Location::Event, None).unwrap();
        lib.decide(photo, Change::Verdict(Verdict::Reject), Source::User).unwrap();

        // No switch to turn on first (decided 2026-11-22): every event may be written to.
        let report = lib.confirm_rejects(e).unwrap();
        assert_eq!(report.moved, vec![photo]);
        assert!(!path.exists() && dir.path().join(REJECTS_DIR).join("a.ARW").exists());
        lib.restore(photo, Verdict::Keep).unwrap();
        assert!(path.exists(), "back in the event folder");
    }

    #[test]
    fn a_rejects_folder_is_known_by_its_shape() {
        for name in ["_Rejects", "_rejects", "_app_rejected", "_OtherApp_Rejected"] {
            assert!(is_rejects_dir(name), "{name}");
        }
        for name in ["Rejects", "_rejected", "__rejected", "app_rejected", "_app_rejected_2", "_Keepers", ""] {
            assert!(!is_rejects_dir(name), "{name}");
        }
    }

    #[test]
    fn a_photo_in_app_rejected_is_restored_to_the_folder_that_holds_it() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
        let event = dir.path().join("2024_Pyrenees");
        let e = lib.create_found_event(&event, "Pyrenees", day, day).unwrap();
        let old = event.join("others").join("_app_rejected").join("DSC1.ARW");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, b"old reject").unwrap();
        std::fs::write(old.with_extension("xmp"), "<x/>").unwrap();
        let photo =
            lib.add_found_photo(&NewPhoto::new(e, old.clone(), "DSC1.ARW", 10, 0), Location::Rejects, None).unwrap();
        lib.restore(photo, Verdict::Undecided).unwrap();
        let back = event.join("others").join("DSC1.ARW");
        let p = lib.photo(photo).unwrap();
        assert_eq!((p.path, p.location), (back.clone(), Location::Event));
        assert!(back.exists() && back.with_extension("xmp").exists() && !old.exists(), "with its sidecar");

        assert_eq!(restore_dir(&event.join(REJECTS_DIR).join("a.ARW"), &event), event, "Pickadee's own _Rejects");
        assert_eq!(
            restore_dir(&event.join("_PICKADEE_REJECTED").join("x").join("a.ARW"), &event),
            event,
            "any case, any depth"
        );
        assert_eq!(restore_dir(&event.join("a.ARW"), &event), event, "in no rejects folder: the event folder");
    }

    #[test]
    fn recovery_settles_interrupted_moves() {
        let (dir, lib, _event, ids) = setup(&["a_DSC1.ARW", "a_DSC2.ARW"]);
        let rejects = dir.path().join(REJECTS_DIR);
        std::fs::create_dir_all(&rejects).unwrap();
        // DSC1 reached _Rejects before the crash; DSC2 never left.
        let reached = FileMove { role: "photo", from: dir.path().join("a_DSC1.ARW"), to: rejects.join("a_DSC1.ARW") };
        let stayed = FileMove { role: "photo", from: dir.path().join("a_DSC2.ARW"), to: rejects.join("a_DSC2.ARW") };
        lib.plan_moves(ids[0], std::slice::from_ref(&reached)).unwrap();
        lib.plan_moves(ids[1], std::slice::from_ref(&stayed)).unwrap();
        fsops::move_no_replace(&reached.from, &reached.to).unwrap();
        let notes = lib.recover_moves().unwrap();
        assert_eq!(notes.len(), 2);
        assert_eq!(lib.photo(ids[0]).unwrap().location, Location::Rejects);
        assert_eq!(lib.photo(ids[1]).unwrap().location, Location::Event);
        let statuses: Vec<String> = lib
            .conn
            .prepare("SELECT status FROM moves ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(statuses, vec!["done", "failed"]);
        assert!(lib.recover_moves().unwrap().is_empty());
    }

    fn statuses(lib: &Library) -> Vec<String> {
        lib.conn
            .prepare("SELECT status FROM moves ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn moves_stop_when_told_and_leave_the_rest_where_they_are() {
        let (dir, lib, event, ids) = setup(&["a_DSC1.ARW", "a_DSC2.ARW", "a_DSC3.ARW"]);
        for id in &ids {
            lib.decide(*id, Change::Verdict(Verdict::Reject), Source::User).unwrap();
        }
        // The NAS stops answering after the first move.
        let asked = std::cell::Cell::new(0);
        let report = lib
            .confirm_rejects_while(event, |_| {
                asked.set(asked.get() + 1);
                asked.get() == 1
            })
            .unwrap();
        assert_eq!(report.moved, vec![ids[0]]);
        assert_eq!(report.failed, vec![(ids[1], STOPPED.to_string()), (ids[2], STOPPED.to_string())]);
        assert_eq!(asked.get(), 2, "not asked again once it said no");
        assert!(dir.path().join("a_DSC2.ARW").exists() && dir.path().join("a_DSC3.ARW").exists(), "untouched");
        assert_eq!(lib.photo(ids[1]).unwrap().location, Location::Event);
        assert!(lib.steps_done(event).unwrap().is_empty(), "the step isn't done");
        assert_eq!(statuses(&lib), vec!["done"], "nothing planned for the photos left");
    }

    /// A name Windows refuses to look at: asking whether it is there fails, as on a share that
    /// doesn't answer, but at once.
    #[cfg(windows)]
    const CANT_TELL: &str = "a|b";

    #[cfg(windows)]
    #[test]
    fn a_sidecar_that_cant_be_looked_at_stops_the_move_before_anything_is_planned() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join(CANT_TELL).join("DSC1.ARW");
        let e = travelling_files(&photo).unwrap_err();
        assert!(format!("{e:#}").contains("can't tell whether"), "{e:#}");
        assert_eq!(
            travelling_files(&dir.path().join("DSC1.ARW")).unwrap().len(),
            1,
            "a missing sidecar is just missing"
        );
    }

    #[cfg(windows)]
    #[test]
    fn recovery_leaves_a_move_it_cant_tell_planned() {
        let (dir, lib, _event, ids) = setup(&["a_DSC1.ARW"]);
        let away = FileMove {
            role: "photo",
            from: dir.path().join("a_DSC1.ARW"),
            to: dir.path().join(CANT_TELL).join("a.ARW"),
        };
        lib.plan_moves(ids[0], std::slice::from_ref(&away)).unwrap();
        let notes = lib.recover_moves().unwrap();
        assert!(notes[0].ends_with("can't tell where it is yet"), "{notes:?}");
        assert_eq!(statuses(&lib), vec!["planned"], "settled at a later call");
        assert_eq!(lib.photo(ids[0]).unwrap().location, Location::Event);
    }

    /// Opens a file so that nothing can move it until the handle is dropped.
    #[cfg(windows)]
    fn held(path: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn a_restore_that_leaves_the_sidecar_behind_still_gives_the_verdict() {
        let (dir, lib, event, ids) = setup(&["a_DSC1.ARW"]);
        std::fs::write(dir.path().join("a_DSC1.xmp"), "<x/>").unwrap();
        lib.decide(ids[0], Change::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.confirm_rejects(event).unwrap();
        let rejects = dir.path().join(REJECTS_DIR);
        let handle = held(&rejects.join("a_DSC1.xmp"));
        let r = lib.restore(ids[0], Verdict::Keep).unwrap();
        assert!(r.action.is_some(), "the verdict's action is kept for the undo stack");
        assert_eq!(r.left_behind.len(), 1, "{r:?}");
        assert!(r.left_behind[0].contains("a_DSC1.xmp"), "{r:?}");
        assert_eq!(lib.decision(ids[0]).unwrap().verdict, Verdict::Keep);
        let p = lib.photo(ids[0]).unwrap();
        assert_eq!((p.path, p.location), (dir.path().join("a_DSC1.ARW"), Location::Event));
        drop(handle);
        // Kept: the next confirm leaves it where it came back to.
        assert_eq!(lib.confirm_rejects(event).unwrap(), MoveReport::default());
        assert!(dir.path().join("a_DSC1.ARW").exists());
    }

    #[cfg(windows)]
    #[test]
    fn a_sidecar_that_stays_behind_fails_the_confirm_and_follows_the_next_one() {
        let (dir, lib, event, ids) = setup(&["a_DSC1.ARW"]);
        std::fs::write(dir.path().join("a_DSC1.xmp"), "<x/>").unwrap();
        std::fs::write(dir.path().join("a_DSC1.JPG"), b"jpg").unwrap();
        lib.decide(ids[0], Change::Verdict(Verdict::Reject), Source::User).unwrap();
        let handle = held(&dir.path().join("a_DSC1.xmp"));
        let report = lib.confirm_rejects(event).unwrap();
        assert!(report.moved.is_empty() && report.failed.len() == 1, "{report:?}");
        assert!(report.failed[0].1.starts_with("the photo moved, but these stayed behind"), "{report:?}");
        assert!(lib.steps_done(event).unwrap().is_empty(), "the step isn't done");
        let rejects = dir.path().join(REJECTS_DIR);
        assert!(rejects.join("a_DSC1.ARW").exists() && rejects.join("a_DSC1.JPG").exists());

        // Still held: tried again, failed again, nothing else touched.
        let report = lib.confirm_rejects(event).unwrap();
        assert!(report.failed[0].1.starts_with("these stayed behind"), "{report:?}");
        drop(handle);
        let report = lib.confirm_rejects(event).unwrap();
        assert_eq!(report, MoveReport { moved: vec![ids[0]], failed: vec![] });
        assert!(rejects.join("a_DSC1.xmp").exists() && !dir.path().join("a_DSC1.xmp").exists(), "beside its photo");
        assert_eq!(lib.steps_done(event).unwrap(), vec![Step::Rejects]);
        assert_eq!(lib.confirm_rejects(event).unwrap(), MoveReport::default(), "nothing left to move");

        // Back out with all three, as one photo.
        assert!(lib.restore(ids[0], Verdict::Keep).unwrap().left_behind.is_empty());
        for name in ["a_DSC1.ARW", "a_DSC1.xmp", "a_DSC1.JPG"] {
            assert!(dir.path().join(name).exists(), "{name} back");
        }
    }

    #[test]
    fn a_stray_whose_place_is_taken_stays_where_it_is() {
        let (dir, lib, event, ids) = setup(&["a_DSC1.ARW"]);
        let rejects = dir.path().join(REJECTS_DIR);
        lib.decide(ids[0], Change::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.confirm_rejects(event).unwrap();
        // A sidecar journalled as left behind, and another one written beside the photo since.
        let stray = FileMove { role: "sidecar", from: dir.path().join("a_DSC1.xmp"), to: rejects.join("a_DSC1.xmp") };
        let batch: i64 = lib.conn.query_row("SELECT MAX(batch) FROM moves", [], |r| r.get(0)).unwrap();
        lib.conn
            .execute(
                "INSERT INTO moves (batch, photo_id, from_path, to_path, role, status, at)
                 VALUES (?1, ?2, ?3, ?4, 'sidecar', 'failed', ?5)",
                params![batch, ids[0].0, path_text(&stray.from).unwrap(), path_text(&stray.to).unwrap(), now()],
            )
            .unwrap();
        std::fs::write(&stray.from, "<old/>").unwrap();
        assert_eq!(lib.stray_files(event).unwrap().len(), 1, "found while its place is free");
        std::fs::write(&stray.to, "<new/>").unwrap();
        assert!(lib.stray_files(event).unwrap().is_empty());
        assert_eq!(lib.confirm_rejects(event).unwrap(), MoveReport::default());
        assert_eq!(std::fs::read_to_string(&stray.from).unwrap(), "<old/>", "nothing replaced");
        assert_eq!(std::fs::read_to_string(&stray.to).unwrap(), "<new/>");
        // Its place free again, but another photo's file where the photo was: the sidecar isn't its own.
        fsops::move_no_replace(&stray.to, &dir.path().join("aside.xmp")).unwrap();
        std::fs::write(rejects.join("a_DSC1.ARW"), b"another photo").unwrap();
        assert_eq!(lib.confirm_rejects(event).unwrap().failed, [(ids[0], OTHER_FILE.to_string())]);
        assert!(stray.from.exists() && !stray.to.exists());
    }

    #[test]
    fn a_reject_in_a_device_folder_moves_into_that_folders_rejects_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let (lib, event) = library_with_event(dir.path());
        let camera = dir.path().join("camera");
        std::fs::create_dir_all(&camera).unwrap();
        let path = camera.join("2026-11-26_090000_DSC1.ARW");
        std::fs::write(&path, b"raw").unwrap();
        let id = lib.add_photo(&NewPhoto::new(event, path.clone(), "DSC1.ARW", 3, 1)).unwrap();
        lib.decide(id, Change::Verdict(Verdict::Reject), Source::User).unwrap();

        let report = lib.confirm_rejects(event).unwrap();
        assert_eq!(report.moved, vec![id]);
        let moved = camera.join("_Rejects").join("2026-11-26_090000_DSC1.ARW");
        assert!(moved.exists() && !path.exists());
        assert!(!dir.path().join("_Rejects").exists(), "not the event's own _Rejects");
        assert_eq!(lib.photo(id).unwrap().path, moved);

        lib.restore(id, Verdict::Keep).unwrap();
        assert!(path.exists(), "back beside the camera's photos");
    }
}
