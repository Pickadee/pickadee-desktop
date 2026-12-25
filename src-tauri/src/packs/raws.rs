//! Raws kept on this computer (fast-newest-events spec §7, plan 2026-12-15-raw-read-ahead): copies of the
//! originals, byte for byte, in the cache's `raws` folder, so a raw is read from the local disk in a
//! few hundredths of a second instead of most of a second over the library's link. They take the
//! half of Local copies the packs leave. A copy is used only while its original still has the size
//! and modified time it had when copied; with the library away, as it is (originals never change).
//!
//! Copies come from three places: a raw the viewer read from the library (`keep_raw`), the open
//! event's raws copied ahead of the user (`fill`), and a fresh card's files during an import.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context, Result};
use pickadee_library::{Library, PhotoId};

use super::{Packs, pack};
use crate::state::AppState;

/// The size and modified time (nanoseconds since 1970) of a file.
pub fn stamp(meta: &std::fs::Metadata) -> Option<(u64, i64)> {
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((meta.len(), i64::try_from(modified.as_nanos()).ok()?))
}

impl Packs {
    /// Whether a raw copy of photo `id`, `bytes` long, may be kept: room is made from copies further
    /// from the user (copies.rs `raw_room`).
    fn raw_room(&self, id: i64, bytes: u64) -> bool {
        let free = self.free();
        self.with(|c| c.raw_room(id, bytes, free)).unwrap_or(false)
    }

    /// The photos ahead of the user, nearest first: their copies stay longest.
    pub fn rank_raws(&self, ahead: &[i64]) {
        self.with(|c| {
            c.rank_raws(ahead);
            Ok(())
        });
    }

    /// The copy of photo `id` to read instead of its original at `original`, when there is a good
    /// one. `online`: the library answers, so the original is looked at once (its size and time);
    /// one that changed drops the copy. A look that fails (the share just went away) keeps it.
    pub fn local_raw(&self, id: i64, original: &Path, online: bool) -> Option<PathBuf> {
        let place = self.places().raw(id, original)?;
        let copy = std::fs::metadata(&place).ok()?;
        let (size, modified) = self.with(|c| c.original(id))??;
        if copy.len() != size {
            return None;
        }
        if online
            && let Ok(meta) = std::fs::metadata(original)
            && stamp(&meta) != Some((size, modified))
        {
            self.with(|c| c.distrust(id));
            return None;
        }
        Some(place)
    }

    /// Keeps `bytes`, all of photo `id`'s original at `original` just read, as its copy, if there
    /// is room and the original still is what was read. False: not kept.
    pub fn keep_raw(&self, id: i64, event: i64, original: &Path, bytes: &[u8]) -> bool {
        let Some(place) = self.places().raw(id, original) else { return false };
        if self.local_raw(id, original, false).is_some() {
            return true;
        }
        let Some((size, modified)) = std::fs::metadata(original).ok().as_ref().and_then(stamp) else { return false };
        if size != bytes.len() as u64 || !self.raw_room(id, size) {
            return false;
        }
        match pack::save(&place, bytes) {
            Ok(_) => self.with(|c| c.note_raw(&place, Some(event), size, modified)).is_some(),
            Err(e) => {
                eprintln!("pickadee: a raw wasn't kept on this computer: {e:#}");
                false
            }
        }
    }

    /// Copies photo `id`'s original at `original` (on the card or in the library), if there is
    /// room, in pieces, stopping once `keep_going` says so. True: there is a copy now.
    pub fn copy_raw(&self, id: i64, event: i64, original: &Path, keep_going: &dyn Fn() -> bool) -> Result<bool> {
        if self.local_raw(id, original, true).is_some() {
            return Ok(true);
        }
        let file = std::fs::File::open(original).with_context(|| format!("reading {}", original.display()))?;
        let size = file.metadata()?.len();
        if self.places().raw(id, original).is_none() || !self.raw_room(id, size) {
            return Ok(false);
        }
        let bytes = crate::state::read_in_pieces(file.take(size + 1), size, keep_going)?;
        Ok(self.keep_raw(id, event, original, &bytes))
    }
}

/// How long the filler waits when it has nothing to do, or no room.
const REST: Duration = Duration::from_secs(5);

/// Copies the open event's raws to this computer ahead of the user, from the photo on screen on in
/// capture order; one at a time, and only while no raw is being read for the screen or the memory
/// read-ahead, which come first. Those ahead are ranked so, nearest first: copies behind the user
/// make room first, and one further ahead never takes the room of a nearer one.
pub fn fill(state: &AppState, stopped: &AtomicBool) {
    let mut done: Option<(i64, usize)> = None;
    while !stopped.load(Ordering::SeqCst) {
        let Some(current) = *state.raws_focus.lock().unwrap() else {
            std::thread::sleep(REST);
            continue;
        };
        if state.storage.offline() || state.raws.busy() {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        let photos = match ahead_of(&state.paths, current) {
            Ok(p) => p,
            Err(_) => {
                std::thread::sleep(REST);
                continue;
            }
        };
        if !matches!(done, Some((at, _)) if at == current) {
            state.packs.rank_raws(&photos.iter().map(|p| p.0).collect::<Vec<_>>());
        }
        // The next one without a copy; each is looked at once per photo on screen.
        let from = match done {
            Some((at, n)) if at == current => n,
            _ => 0,
        };
        let Some((n, (id, event, path))) = photos.iter().enumerate().skip(from).find(|(_, (id, _, path))| {
            state.packs.local_raw(*id, path, false).is_none() && !state.raws.contains(id)
        }) else {
            done = Some((current, photos.len()));
            std::thread::sleep(REST);
            continue;
        };
        done = Some((current, n + 1));
        let keep_going = || {
            !stopped.load(Ordering::SeqCst)
                && *state.raws_focus.lock().unwrap() == Some(current)
                && !state.raws.reading_for_screen()
        };
        match state.packs.copy_raw(*id, *event, path, &keep_going) {
            // No room: wait for the user to move, or for room.
            Ok(false) => {
                done = Some((current, photos.len()));
                std::thread::sleep(REST);
            }
            Ok(true) => {}
            Err(e) if e.is::<crate::cache::Stopped>() => done = None,
            Err(_) => {}
        }
    }
}

/// The photos of `current`'s event in capture order from `current` on: (id, event, path).
fn ahead_of(paths: &std::sync::Mutex<Library>, current: i64) -> Result<Vec<(i64, i64, PathBuf)>> {
    let lib = paths.lock().unwrap();
    let event = lib.photo(PhotoId(current))?.event;
    let all: Vec<(i64, i64, PathBuf)> = lib.photos(event)?.into_iter().map(|p| (p.id.0, p.event.0, p.path)).collect();
    drop(lib);
    let at = all.iter().position(|p| p.0 == current).unwrap_or(0);
    Ok(all[at..].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn packs_in(dir: &Path, gb: u32) -> Packs {
        let config = Config { data: dir.join("data"), local_copies_gb: gb, ..Config::default() };
        Packs::new(&config)
    }

    #[test]
    fn a_raw_read_is_kept_used_and_dropped_once_its_original_changes() {
        let dir = tempfile::tempdir().unwrap();
        let packs = packs_in(dir.path(), 2);
        let original = dir.path().join("DSC0001.ARW");
        std::fs::write(&original, vec![7u8; 5000]).unwrap();
        assert_eq!(packs.local_raw(1, &original, true), None, "none yet");
        assert!(packs.keep_raw(1, 10, &original, &std::fs::read(&original).unwrap()));
        let copy = packs.local_raw(1, &original, true).expect("kept");
        assert!(copy.ends_with("raws/1.arw") || copy.ends_with(r"raws\1.arw"));
        assert_eq!(std::fs::read(&copy).unwrap(), std::fs::read(&original).unwrap(), "byte for byte");
        // The original changes (not by Pickadee): its copy isn't used any more.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&original, vec![8u8; 5001]).unwrap();
        assert_eq!(packs.local_raw(1, &original, true), None, "the size differs");
        assert_eq!(packs.local_raw(1, &original, false), None, "and it stays dropped, library or not");
    }

    #[test]
    fn with_the_library_away_a_copy_is_used_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let packs = packs_in(dir.path(), 2);
        let original = dir.path().join("lib").join("DSC0002.ARW");
        std::fs::create_dir_all(original.parent().unwrap()).unwrap();
        std::fs::write(&original, vec![1u8; 3000]).unwrap();
        assert!(packs.copy_raw(2, 10, &original, &|| true).unwrap());
        pickadee_library::fsops::move_no_replace(original.parent().unwrap(), &dir.path().join("away")).unwrap();
        assert!(packs.local_raw(2, &original, false).is_some(), "away: the copy serves");
        assert!(packs.local_raw(2, &original, true).is_some(), "a look that fails keeps it");
    }

    #[test]
    fn no_raw_is_kept_past_its_half_of_local_copies() {
        let dir = tempfile::tempdir().unwrap();
        // 0 GB: no room at all.
        let packs = packs_in(dir.path(), 0);
        let original = dir.path().join("DSC0003.ARW");
        std::fs::write(&original, vec![1u8; 3000]).unwrap();
        assert!(!packs.copy_raw(3, 10, &original, &|| true).unwrap());
        assert!(!packs.keep_raw(3, 10, &original, &std::fs::read(&original).unwrap()));
        assert_eq!(packs.local_raw(3, &original, true), None);
    }

    #[test]
    fn a_copy_stops_when_told() {
        let dir = tempfile::tempdir().unwrap();
        let packs = packs_in(dir.path(), 2);
        let original = dir.path().join("DSC0004.ARW");
        std::fs::write(&original, vec![1u8; 3000]).unwrap();
        let e = packs.copy_raw(4, 10, &original, &|| false).unwrap_err();
        assert!(e.is::<crate::cache::Stopped>());
        assert_eq!(packs.local_raw(4, &original, true), None);
    }
}
