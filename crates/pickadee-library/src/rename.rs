//! Renaming an event: its name in the catalog and, for the folder the app made, that folder on
//! disk. The folder is renamed in one call, so all that is in it goes with it, and never onto another one.
//! The rename is written in `folder_moves` before the folder moves, and the name and every path change in
//! one transaction that ends after it: a crash in between is settled by `recover_folder_moves`.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rusqlite::{Transaction, params};

use crate::fsops;
use crate::library::{Library, now, path_text};
use crate::model::*;

/// Why a rename is refused when the event's folder isn't where the catalog has it.
pub const FOLDER_OUT_OF_REACH: &str = "The event's folder can't be reached: nothing was changed.";

/// Another program, or the app, has a file of the folder open.
fn in_use(e: &io::Error) -> bool {
    // ERROR_ACCESS_DENIED (a folder with an open file in it), ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION.
    matches!(e.raw_os_error(), Some(5 | 32 | 33))
}

/// One folder on Windows, written in another case.
fn same_but_case(a: &Path, b: &Path) -> bool {
    a != b && a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Whether the folder has exactly this name on disk, its case included.
fn listed_as(folder: &Path) -> bool {
    let (Some(parent), Some(name)) = (folder.parent(), folder.file_name()) else { return false };
    std::fs::read_dir(parent).is_ok_and(|entries| entries.flatten().any(|entry| entry.file_name() == name))
}

impl Library {
    /// Names an event whose folder keeps its name. `by_hand`: a found event doesn't take its folder's name
    /// again.
    pub fn name_event(&self, event: EventId, name: &str, by_hand: bool) -> Result<()> {
        let n = self
            .conn
            .execute("UPDATE events SET name = ?2, named = ?3 WHERE id = ?1", params![event.0, name, by_hand])?;
        if n != 1 {
            bail!("event {} not found", event.0);
        }
        Ok(())
    }

    /// Names the event and renames its folder to `to`, a free name beside it. False when a file in the folder
    /// is open; then, and on an error, nothing has changed. An event with no file and no folder yet gets
    /// `to` for its folder.
    pub fn rename_event(&self, event: EventId, name: &str, to: &Path) -> Result<bool> {
        let from = self.event(event)?.folder;
        let there = |p: &Path| p.try_exists().unwrap_or(false);
        let on_disk = there(&from);
        if !from.parent().is_some_and(there) || (!on_disk && self.has_files(event)?) {
            bail!(FOLDER_OUT_OF_REACH);
        }
        if there(to) && !same_but_case(&from, to) {
            bail!("{} is there already", to.display());
        }
        self.plan_folder_move(event, &from, to, name)?;
        let moved = || -> Result<Transaction<'_>> {
            let tx = self.conn.unchecked_transaction()?;
            self.folder_moved(&tx, event, &from, to, name)?;
            // Last, once the catalog has taken every path: what it refuses leaves the disk alone.
            if on_disk {
                fsops::move_no_replace(&from, to)?;
            }
            Ok(tx)
        };
        match moved() {
            // Not written, the row planned above stays for `recover_folder_moves`.
            Ok(tx) => tx.commit().map(|()| true).context("saving the event's new folder"),
            Err(e) => {
                self.forget_folder_move(event)?;
                if e.downcast_ref().is_some_and(in_use) {
                    return Ok(false);
                }
                Err(e.context(format!("renaming {} to {}", from.display(), to.display())))
            }
        }
    }

    /// Settles the renames a crash left half way: the catalog follows a folder that has its new name, and
    /// nothing changes for one that kept the old. One that can't be told (its storage is away) waits for the
    /// next call. One line per rename settled.
    pub fn recover_folder_moves(&self) -> Result<Vec<String>> {
        let planned: Vec<(i64, String, String, String, String)> = self
            .conn
            .prepare(
                "SELECT m.event_id, m.from_folder, m.to_folder, m.name, e.folder
                 FROM folder_moves m JOIN events e ON e.id = m.event_id",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut notes = Vec::new();
        for (event, from, to, name, folder) in planned {
            let event = EventId(event);
            let (from, to) = (PathBuf::from(from), PathBuf::from(to));
            let (Ok(old), Ok(new)) = (from.try_exists(), to.try_exists()) else { continue };
            let arrived = if same_but_case(&from, &to) { listed_as(&to) } else { new && !old };
            // Relinked since, the event has another folder.
            if Path::new(&folder) != from || (old && !arrived) {
                self.forget_folder_move(event)?;
                notes.push(format!("{} kept its name", from.display()));
            } else if arrived {
                let tx = self.conn.unchecked_transaction()?;
                // A catalog that can't follow is no reason not to start: it is tried again.
                match self.folder_moved(&tx, event, &from, &to, &name) {
                    Ok(()) => tx.commit()?,
                    Err(e) => {
                        notes.push(format!("{} is {} now: {e:#}", from.display(), to.display()));
                        continue;
                    }
                }
                notes.push(format!("{} had become {}", from.display(), to.display()));
            }
        }
        Ok(notes)
    }

    fn plan_folder_move(&self, event: EventId, from: &Path, to: &Path, name: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO folder_moves (event_id, from_folder, to_folder, name, at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![event.0, path_text(from)?, path_text(to)?, name, now()],
        )?;
        Ok(())
    }

    fn forget_folder_move(&self, event: EventId) -> Result<()> {
        self.conn.execute("DELETE FROM folder_moves WHERE event_id = ?1", [event.0])?;
        Ok(())
    }

    /// The event's folder is `to`: its name, and every path under the old folder, an event's inside it too.
    fn folder_moved(&self, tx: &Transaction, event: EventId, from: &Path, to: &Path, name: &str) -> Result<()> {
        self.move_paths(tx, path_text(from)?, path_text(to)?, &[], HashSet::new())?;
        self.name_event(event, name, false)?;
        self.forget_folder_move(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moves::REJECTS_DIR;
    use crate::testutil::day;
    use tempfile::TempDir;

    /// An event in `2026-05-23_Egrets`: a photo with its sidecar and a photo in `_Rejects`.
    fn setup() -> (TempDir, Library, EventId, Vec<PhotoId>) {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("2026-05-23_Egrets");
        std::fs::create_dir_all(folder.join(REJECTS_DIR)).unwrap();
        let lib = Library::open_in_memory().unwrap();
        let event = lib.create_event("Egrets", &folder, day(), day()).unwrap();
        let ids = [folder.join("DSC1.ARW"), folder.join(REJECTS_DIR).join("DSC2.ARW")]
            .into_iter()
            .map(|path| {
                std::fs::write(&path, [1; 64]).unwrap();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                lib.add_photo(&NewPhoto::new(event, path, &name, 64, 1)).unwrap()
            })
            .collect();
        std::fs::write(folder.join("DSC1.xmp"), "<x/>").unwrap();
        (root, lib, event, ids)
    }

    /// The event's name and folder, the first photo's folder, and the renames not settled.
    fn stands(lib: &Library, event: EventId, photo: PhotoId) -> (String, String, String, i64) {
        let last = |p: &Path| p.file_name().unwrap().to_string_lossy().into_owned();
        let e = lib.event(event).unwrap();
        let planned = lib.conn.query_row("SELECT COUNT(*) FROM folder_moves", [], |r| r.get(0)).unwrap();
        (e.name, last(&e.folder), last(lib.photo(photo).unwrap().path.parent().unwrap()), planned)
    }

    fn at(name: &str) -> (String, String, String, i64) {
        let folder = format!("2026-05-23_{name}");
        (name.into(), folder.clone(), folder, 0)
    }

    #[test]
    fn the_folder_is_renamed_whole_and_every_path_follows() {
        let (root, lib, event, ids) = setup();
        let to = root.path().join("2026-05-23_Terns");
        // An event inside it follows too.
        let inside = lib.create_event("In", &root.path().join("2026-05-23_Egrets").join("In"), day(), day()).unwrap();
        lib.relocate_photo(ids[1], &lib.photo(ids[1]).unwrap().path, Location::Rejects).unwrap();
        assert!(lib.rename_event(event, "Terns", &to).unwrap());
        assert_eq!(stands(&lib, event, ids[0]), at("Terns"));
        assert_eq!(lib.photo(ids[1]).unwrap().path, to.join(REJECTS_DIR).join("DSC2.ARW"));
        assert_eq!(lib.event(inside).unwrap().folder, to.join("In"));
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1, "renamed, not copied");
        assert!(to.join("DSC1.xmp").exists() && to.join("DSC1.ARW").exists());
        lib.restore(ids[1], Verdict::Keep).unwrap();
        assert!(to.join("DSC2.ARW").exists(), "what follows uses the new folder");
        // A change of case is the same folder.
        assert!(lib.rename_event(event, "TERNS", &root.path().join("2026-05-23_TERNS")).unwrap());
        assert_eq!(stands(&lib, event, ids[0]), at("TERNS"));
        assert!(listed_as(&root.path().join("2026-05-23_TERNS")));
    }

    #[test]
    fn nothing_changes_when_the_folder_is_away_taken_or_in_use() {
        let (root, lib, event, ids) = setup();
        let from = root.path().join("2026-05-23_Egrets");
        let to = root.path().join("2026-05-23_Terns");
        std::fs::create_dir(&to).unwrap();
        assert!(lib.rename_event(event, "Terns", &to).unwrap_err().to_string().ends_with("is there already"));
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 0);
        // A folder the catalog has for another event: refused before the disk is touched.
        let taken = root.path().join("2026-05-23_Kites");
        lib.create_event("Kites", &taken, day(), day()).unwrap();
        assert!(lib.rename_event(event, "Kites", &taken).is_err());
        assert!(from.join("DSC1.ARW").exists() && !taken.exists());

        let free = root.path().join("2026-05-23_Gulls");
        let open = std::fs::File::open(from.join(REJECTS_DIR).join("DSC2.ARW")).unwrap();
        assert!(!lib.rename_event(event, "Gulls", &free).unwrap());
        assert!(from.join("DSC1.ARW").exists() && !free.exists());
        drop(open);
        assert_eq!(stands(&lib, event, ids[0]), at("Egrets"));

        let away = root.path().join("away");
        fsops::move_no_replace(&from, &away).unwrap();
        assert_eq!(lib.rename_event(event, "Gulls", &free).unwrap_err().to_string(), FOLDER_OUT_OF_REACH);
        assert_eq!(stands(&lib, event, ids[0]), at("Egrets"));
        fsops::move_no_replace(&away, &from).unwrap();
        assert!(lib.rename_event(event, "Gulls", &free).unwrap());
        assert_eq!(stands(&lib, event, ids[0]), at("Gulls"));
    }

    #[test]
    fn a_crash_in_the_middle_is_settled() {
        let (root, lib, event, ids) = setup();
        let from = root.path().join("2026-05-23_Egrets");
        let to = root.path().join("2026-05-23_Terns");
        // Before the folder moved.
        lib.plan_folder_move(event, &from, &to, "Terns").unwrap();
        assert_eq!(lib.recover_moves().unwrap().len(), 1);
        assert_eq!(stands(&lib, event, ids[0]), at("Egrets"));
        // After it, with the storage away at first.
        lib.plan_folder_move(event, &from, &to, "Terns").unwrap();
        let away = root.path().join("away");
        fsops::move_no_replace(&from, &away).unwrap();
        assert!(lib.recover_moves().unwrap().is_empty());
        assert_eq!(stands(&lib, event, ids[0]).3, 1, "it waits");
        fsops::move_no_replace(&away, &to).unwrap();
        assert_eq!(lib.recover_moves().unwrap().len(), 1);
        assert_eq!(stands(&lib, event, ids[0]), at("Terns"));
        assert!(lib.recover_moves().unwrap().is_empty());
    }

    #[test]
    fn a_found_event_named_by_hand_keeps_its_name() {
        let lib = Library::open_in_memory().unwrap();
        let event = lib.create_found_event(Path::new(r"D:\lib\Bay"), "Bay", day(), day()).unwrap();
        lib.name_event(event, "Terns", true).unwrap();
        lib.set_found_event_name(event, "Bay", None).unwrap();
        assert_eq!(lib.event(event).unwrap().name, "Terns");
        lib.name_event(event, "Bay", false).unwrap();
        lib.set_found_event_name(event, "Bay 2", None).unwrap();
        assert_eq!(lib.event(event).unwrap().name, "Bay 2");
    }
}
