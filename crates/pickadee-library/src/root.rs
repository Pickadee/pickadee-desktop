//! The library folder the catalog's paths live under. Event folders and every file path are stored
//! whole (`\\192.0.2.127\media\events\2026-11-29_HaiBin\camera\DSC1.ARW`), so when the library
//! moves (the NAS given a new address in Settings) they all follow it here; otherwise an import
//! still writes to the old address, and the NAS look finds every folder again as a new event.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, Transaction, params};

use crate::library::{EVENT_TABLES, Library, path_text};

/// Columns holding a path under the library folder.
pub(crate) const PATH_COLUMNS: &[(&str, &str)] = &[
    ("events", "folder"),
    ("photos", "path"),
    ("videos", "path"),
    ("videos", "proxy_path"),
    ("videos", "sidecar_path"),
    ("videos", "thumb_path"),
    ("dng_files", "path"),
    ("moves", "from_path"),
    ("moves", "to_path"),
    ("video_moves", "from_path"),
    ("video_moves", "to_path"),
];

/// The folders of the relinks and of a rename a crash interrupted: they follow a new library folder, but
/// not an event's own move.
const MOVED_FOLDERS: &[(&str, &str)] = &[
    ("relinks", "from_folder"),
    ("relinks", "to_folder"),
    ("folder_moves", "from_folder"),
    ("folder_moves", "to_folder"),
];

/// Rows of a photo, by `photo_id`, and of a clip, by `video_id`.
pub(crate) const PHOTO_TABLES: &[&str] =
    &["decisions", "decision_log", "engine_results", "scene_vectors", "scene_moves", "dng_files", "moves", "photo_exports", "unreadable"];
pub(crate) const VIDEO_TABLES: &[&str] = &["video_decisions", "video_log", "video_moves"];

/// What following a new library folder changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootMoved {
    /// The folder the paths were under.
    pub from: PathBuf,
    /// Events whose folder now sits under the new one.
    pub events: usize,
    /// Found events dropped because they were the same folders seen again at the new address
    /// (their originals keep the decisions, the engine's results and the photo ids).
    pub dropped: usize,
}

impl Library {
    /// The library folder the catalog's paths were written under, once known.
    pub fn library_root(&self) -> Result<Option<PathBuf>> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM catalog_info WHERE key = 'library_root'", [], |r| r.get(0))
            .optional()?;
        Ok(v.map(PathBuf::from))
    }

    /// Makes `root` the library folder of every path in the catalog. Paths under the folder the
    /// catalog had are moved under `root`, keeping what follows it. A found event already under
    /// `root` with the same folder as one moved there (the NAS look ran on the new address before
    /// the catalog followed) is dropped with its photos' rows, its open tab going to the original.
    /// Nothing changes when `root` is the folder already, or when none is known and the catalog
    /// has no event (it is recorded then). A catalog from before this was recorded is taken to be
    /// under the folder holding its oldest event Pickadee made (imports put theirs at the
    /// top), else its oldest event.
    pub fn follow_root(&self, root: &Path) -> Result<Option<RootMoved>> {
        let to = trimmed(path_text(root)?);
        let from = match self.library_root()? {
            Some(r) => r,
            None => match self.guessed_root()? {
                Some(r) => r,
                None => {
                    self.record_root(&self.conn, to)?;
                    return Ok(None);
                }
            },
        };
        let from = trimmed(path_text(&from)?).to_owned();
        if from.eq_ignore_ascii_case(to) {
            self.record_root(&self.conn, to)?;
            return Ok(None);
        }

        let tx = self.conn.unchecked_transaction()?;
        let events: Vec<(i64, String, String)> = tx
            .prepare("SELECT id, folder, origin FROM events ORDER BY id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        // The old events by where they will be.
        let moving: HashMap<String, i64> = events
            .iter()
            .filter_map(|(id, folder, _)| Some((rebased(folder, &from, to)?.to_lowercase(), *id)))
            .collect();
        let mut dropped = 0;
        for (id, folder, origin) in &events {
            let Some(&original) = moving.get(&folder.to_lowercase()) else { continue };
            if under(folder, &from).is_some() {
                continue;
            }
            if origin != "found" {
                bail!(
                    "{folder} is in the catalog twice, at the old library folder {from} and at {to}: \
                     the catalog was left as it was"
                );
            }
            drop_event(&tx, *id, original)?;
            dropped += 1;
        }
        let mut moved_events = 0;
        for (table, column) in PATH_COLUMNS.iter().chain(MOVED_FOLDERS) {
            let rows: Vec<(i64, String)> = tx
                .prepare(&format!("SELECT rowid, {column} FROM {table} WHERE {column} IS NOT NULL"))?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut update = tx.prepare(&format!("UPDATE {table} SET {column} = ?1 WHERE rowid = ?2"))?;
            for (rowid, value) in rows {
                if let Some(new) = rebased(&value, &from, to) {
                    update.execute(params![new, rowid])?;
                    if *table == "events" {
                        moved_events += 1;
                    }
                }
            }
        }
        self.record_root(&tx, to)?;
        tx.commit()?;
        Ok(Some(RootMoved { from: PathBuf::from(from), events: moved_events, dropped }))
    }

    fn record_root(&self, conn: &rusqlite::Connection, root: &str) -> Result<()> {
        conn.execute(
            "INSERT INTO catalog_info (key, value) VALUES ('library_root', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [root],
        )?;
        Ok(())
    }

    fn guessed_root(&self) -> Result<Option<PathBuf>> {
        let folder: Option<String> = self
            .conn
            .query_row("SELECT folder FROM events ORDER BY origin = 'imported' DESC, created_at, id LIMIT 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(folder.and_then(|f| Path::new(&f).parent().map(Path::to_path_buf)))
    }
}

/// Drops the found event `dup`, the same folder as `original`, and every row of its photos and
/// clips; its open tab, if `original` has none, becomes `original`'s.
pub(crate) fn drop_event(tx: &Transaction, dup: i64, original: i64) -> Result<()> {
    for table in PHOTO_TABLES {
        tx.execute(
            &format!("DELETE FROM {table} WHERE photo_id IN (SELECT id FROM photos WHERE event_id = ?1)"),
            [dup],
        )?;
    }
    for table in VIDEO_TABLES {
        tx.execute(
            &format!("DELETE FROM {table} WHERE video_id IN (SELECT id FROM videos WHERE event_id = ?1)"),
            [dup],
        )?;
    }
    tx.execute(
        "UPDATE open_tabs SET active = 1 WHERE event_id = ?2 AND EXISTS (SELECT 1 FROM open_tabs WHERE event_id = ?1 AND active = 1)",
        [dup, original],
    )?;
    tx.execute("UPDATE OR IGNORE open_tabs SET event_id = ?2 WHERE event_id = ?1", [dup, original])?;
    tx.execute("DELETE FROM photos WHERE event_id = ?1", [dup])?;
    tx.execute("DELETE FROM videos WHERE event_id = ?1", [dup])?;
    for table in EVENT_TABLES {
        tx.execute(&format!("DELETE FROM {table} WHERE event_id = ?1"), [dup])?;
    }
    tx.execute("DELETE FROM events WHERE id = ?1", [dup])?;
    Ok(())
}

pub(crate) fn trimmed(path: &str) -> &str {
    let t = path.trim_end_matches(['\\', '/']);
    // A drive's root keeps its separator (`D:\`); a bare `\\` too.
    if t.is_empty() || t.ends_with(':') { path } else { t }
}

/// What follows `root` in `path` (empty for the folder itself), when `path` is under it. Windows
/// paths: the case of the letters doesn't matter.
pub(crate) fn under<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    let head = path.get(..root.len())?;
    if !head.eq_ignore_ascii_case(root) {
        return None;
    }
    let rest = &path[root.len()..];
    (rest.is_empty() || rest.starts_with(['\\', '/']) || root.ends_with(['\\', '/'])).then_some(rest)
}

/// `path` moved from under `from` to under `to`.
pub(crate) fn rebased(path: &str, from: &str, to: &str) -> Option<String> {
    let rest = under(path, from)?;
    // The new folder's own separator: `/` for a macOS mount (`/Volumes/media/events`).
    let sep = if to.contains('/') && !to.contains('\\') { '/' } else { '\\' };
    let rest = rest.replace(['\\', '/'], &sep.to_string());
    Some(match (to.ends_with(['\\', '/']), rest.starts_with(sep)) {
        (true, true) => format!("{to}{}", &rest[1..]),
        (false, false) if !rest.is_empty() => format!("{to}{sep}{rest}"),
        _ => format!("{to}{rest}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::OpenTabs;
    use chrono::NaiveDate;

    const OLD: &str = r"\\192.0.2.127\media\events";
    const NEW: &str = r"\\198.51.100.127\media\events";

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, 29).unwrap()
    }

    fn folder(root: &str, name: &str) -> PathBuf {
        PathBuf::from(format!(r"{root}\{name}"))
    }

    #[test]
    fn paths_are_moved_under_another_folder() {
        assert_eq!(rebased(r"\\a\m\ev\X\DSC1.ARW", r"\\a\m\ev", r"\\b\m\ev").as_deref(), Some(r"\\b\m\ev\X\DSC1.ARW"));
        assert_eq!(rebased(r"\\A\M\EV\X", r"\\a\m\ev", r"\\b\m\ev").as_deref(), Some(r"\\b\m\ev\X"), "any case");
        assert_eq!(rebased(r"\\a\m\events2\X", r"\\a\m\ev", r"\\b\m\ev"), None, "a folder only starting alike");
        assert_eq!(rebased(r"D:\lib\X", r"D:\lib", r"E:\").as_deref(), Some(r"E:\X"));
        assert_eq!(rebased(r"E:\X", r"E:\", r"D:\lib").as_deref(), Some(r"D:\lib\X"));
        assert_eq!(
            rebased("/Volumes/media/events/X/DSC1.ARW", "/Volumes/media/events", "/Volumes/media-1/events").as_deref(),
            Some("/Volumes/media-1/events/X/DSC1.ARW"),
            "a macOS mount"
        );
        assert_eq!(trimmed(r"\\b\m\ev\"), r"\\b\m\ev");
        assert_eq!(trimmed(r"E:\"), r"E:\");
    }

    #[test]
    fn a_new_catalog_records_its_folder_and_moves_nothing() {
        let lib = Library::open_in_memory().unwrap();
        assert_eq!(lib.follow_root(Path::new(OLD)).unwrap(), None);
        assert_eq!(lib.library_root().unwrap(), Some(PathBuf::from(OLD)));
        assert_eq!(lib.follow_root(Path::new(&format!(r"{OLD}\"))).unwrap(), None, "the same folder");
    }

    #[test]
    fn every_path_follows_the_new_address() {
        let lib = Library::open_in_memory().unwrap();
        lib.follow_root(Path::new(OLD)).unwrap();
        let e = lib.create_event("HaiBin", &folder(OLD, "2026-11-29_HaiBin"), day(), day()).unwrap();
        let p = crate::testutil::add(&lib, e, &folder(OLD, r"2026-11-29_HaiBin\camera"), "DSC1.ARW", None, None);
        let moved = lib.follow_root(Path::new(NEW)).unwrap().unwrap();
        assert_eq!(moved, RootMoved { from: PathBuf::from(OLD), events: 1, dropped: 0 });
        assert_eq!(lib.event(e).unwrap().folder, folder(NEW, "2026-11-29_HaiBin"));
        assert_eq!(lib.photo(p).unwrap().path, folder(NEW, r"2026-11-29_HaiBin\camera\2026-05-23_DSC1.ARW"));
        assert_eq!(lib.library_root().unwrap(), Some(PathBuf::from(NEW)));
        assert_eq!(lib.follow_root(Path::new(NEW)).unwrap(), None, "once");
    }

    #[test]
    fn the_folders_found_again_at_the_new_address_go_and_the_originals_stay() {
        let lib = Library::open_in_memory().unwrap();
        // A catalog from before the folder was recorded: guessed from its oldest event of Pickadee's.
        let own = lib.create_event("HaiBin", &folder(OLD, "2026-11-29_HaiBin"), day(), day()).unwrap();
        let kept = crate::testutil::add(&lib, own, &folder(OLD, r"2026-11-29_HaiBin\camera"), "DSC1.ARW", None, None);
        // The NAS look on the new address, before the catalog followed it.
        let dup = lib.create_event("HaiBin", &folder(NEW, "2026-11-29_HaiBin"), day(), day()).unwrap();
        lib.conn.execute("UPDATE events SET origin = 'found' WHERE id = ?1", [dup.0]).unwrap();
        crate::testutil::add(&lib, dup, &folder(NEW, r"2026-11-29_HaiBin\camera"), "DSC1.ARW", None, None);
        // Both open, the copy on screen.
        lib.save_open_tabs(&OpenTabs { events: vec![own, dup], active: Some(dup) }).unwrap();

        let moved = lib.follow_root(Path::new(NEW)).unwrap().unwrap();
        assert_eq!(moved, RootMoved { from: PathBuf::from(OLD), events: 1, dropped: 1 });
        let events = lib.events().unwrap();
        assert_eq!(events.iter().map(|e| e.id).collect::<Vec<_>>(), vec![own]);
        assert_eq!(lib.photo(kept).unwrap().path, folder(NEW, r"2026-11-29_HaiBin\camera\2026-05-23_DSC1.ARW"));
        assert_eq!(
            lib.open_tabs().unwrap(),
            OpenTabs { events: vec![own], active: Some(own) },
            "the original's tab is the one on screen"
        );
    }

    /// Thumbnails, eye crops, portraits and clip thumbnails are cached by id, so an id
    /// given again showed the dropped photo's picture (HaiBin's bulbul as Elm Park's DSC00284).
    #[test]
    fn the_ids_of_a_dropped_event_are_never_given_again() {
        let lib = Library::open_in_memory().unwrap();
        lib.follow_root(Path::new(OLD)).unwrap();
        let own = lib.create_event("HaiBin", &folder(OLD, "2026-11-29_HaiBin"), day(), day()).unwrap();
        crate::testutil::add(&lib, own, &folder(OLD, r"2026-11-29_HaiBin\camera"), "DSC1.ARW", None, None);
        // The NAS look finds the folder again at the new address while the import is still copying.
        let dup = lib.create_event("HaiBin", &folder(NEW, "2026-11-29_HaiBin"), day(), day()).unwrap();
        lib.conn.execute("UPDATE events SET origin = 'found' WHERE id = ?1", [dup.0]).unwrap();
        let gone = crate::testutil::add(&lib, dup, &folder(NEW, r"2026-11-29_HaiBin\camera"), "DSC1.ARW", None, None);
        let clip = |event, name: &str| crate::NewVideo {
            event,
            path: folder(NEW, &format!(r"2026-11-29_HaiBin\camera\{name}")),
            original_name: name.into(),
            captured: None,
            captured_ms: None,
            camera: None,
            lens: None,
            duration_ms: None,
            size: 1,
            xxh64: 0,
            proxy: None,
            sidecar: None,
        };
        let gone_clip = lib.add_found_video(&clip(dup, "C0001.MP4"), None).unwrap();
        assert_eq!(lib.follow_root(Path::new(NEW)).unwrap().unwrap().dropped, 1);

        // The next card's event, photo and clip.
        let next = lib.create_event("ElmPark", &folder(NEW, "2026-12-05_ElmPark"), day(), day()).unwrap();
        let photo = crate::testutil::add(&lib, next, &folder(NEW, r"2026-12-05_ElmPark\camera"), "DSC284.ARW", None, None);
        let video = lib.add_found_video(&clip(next, "C0002.MP4"), None).unwrap();
        assert!(next.0 > dup.0, "event {} given again", dup.0);
        assert!(photo.0 > gone.0, "photo {} given again", gone.0);
        assert!(video.0 > gone_clip.0, "clip {} given again", gone_clip.0);
    }

    #[test]
    fn an_event_of_pickadees_at_both_addresses_leaves_the_catalog_as_it_was() {
        let lib = Library::open_in_memory().unwrap();
        lib.follow_root(Path::new(OLD)).unwrap();
        let a = lib.create_event("A", &folder(OLD, "A"), day(), day()).unwrap();
        lib.create_event("A", &folder(NEW, "A"), day(), day()).unwrap();
        assert!(lib.follow_root(Path::new(NEW)).is_err());
        assert_eq!(lib.event(a).unwrap().folder, folder(OLD, "A"));
        assert_eq!(lib.library_root().unwrap(), Some(PathBuf::from(OLD)));
    }
}
