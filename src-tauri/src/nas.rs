//! Events already on the NAS (plan nas-events). A background thread, like `jobs::sidecars`:
//! - **Find:** at start (on a fresh install, once the first run has chosen the library), every 10
//!   minutes and on "Look again", it lists the library's top-level folders. A folder that is no
//!   event of the catalog's (of any origin) becomes a found
//!   event, read only and not analysed. An event whose folder moved is relinked once two looks saw it
//!   gone (the second comes `GONE_WAIT` after the first), or where it may be is offered (`relink.rs`),
//!   before any new folder becomes an event. One whose folder is gone is marked
//!   missing, and one that is back is not. When the NAS can't be listed nothing changes and the status
//!   says it is offline.
//! - **Read:** it then reads the events' photos, one event at a time: never-read found ones first,
//!   newest first, then the ones read longest ago, then those Pickadee imported whose folder
//!   is there. At start and on "Look again" every event is read again (new files are added, vanished
//!   ones marked missing); every 10 minutes only new folders are. An event the user opens goes to
//!   the front. An event a card may be going into waits until no import runs.
//! - **Relink** (spec 2026-12-14): a file new to an event may be a photo the catalog has,
//!   moved from another event or renamed. It keeps its row, and so its decisions (`settle`).
//!
//! Only names and headers are read (512 KB per photo), never a whole raw, and nothing is written
//! to the NAS. The catalog is locked only to write rows, never while the NAS is being read.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use chrono::{DateTime, Local};
use pickadee_ingest::found::{self, FoundFile};
use pickadee_library::{
    Change, Decision, Event, EventId, KnownPhoto, Library, Location, NewPhoto, Origin, PhotoId, Step, Verdict,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

use crate::state::AppState;

/// How often the library's folders are listed again while Pickadee runs.
pub const FIND_EVERY: Duration = Duration::from_secs(10 * 60);
/// Photos read between two progress events (and two catalog writes).
pub const BATCH: usize = 100;
/// How soon the library is looked at again when an event that would be relinked was seen gone for the first
/// time: long enough for a folder being moved, or a share that restarts, to be back.
const GONE_WAIT: Duration = Duration::from_secs(30);
/// The window coming to the front has the library looked at once in this time at most (spec 2026-12-14 §10).
const FRONT_EVERY: Duration = Duration::from_secs(30);
/// How often the reading looks whether the import it waits for is over.
const IMPORT_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub event: i64,
    pub name: String,
    /// New photos read so far, of `total`.
    pub done: usize,
    pub total: usize,
}

/// What Home shows of the NAS: `nas-scan` events carry it, `nas_status` returns it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NasStatus {
    /// The event being read, if any.
    pub reading: Option<Reading>,
    /// Events still to read in this round, and how many the round has.
    pub events_left: usize,
    pub events_total: usize,
    /// The library couldn't be listed: what shows is what Pickadee read last.
    pub offline: bool,
    /// The library's folders are being listed.
    pub looking: bool,
    /// Found events in the catalog.
    pub found: usize,
}

#[derive(Default)]
struct Wake {
    look_again: bool,
    /// A look without a whole round after it (`NasState::glance`).
    glance: bool,
    /// Events opened meanwhile, to read first.
    front: Vec<EventId>,
}

#[derive(Default)]
pub struct NasState {
    wake: Mutex<Wake>,
    bell: Condvar,
    pub status: Mutex<NasStatus>,
    /// Events whose folder is being read now (the background read or a rescan): a second read of
    /// the same event waits for the first, so the two never add the same file twice.
    reading_now: Mutex<HashSet<EventId>>,
    read_done: Condvar,
    /// Events whose folder is about to change by hand: the background read of one stops (`take`).
    wanted: Mutex<HashSet<EventId>>,
    /// Events outside the library whose drive or share didn't answer at the last look.
    pub away: Mutex<HashSet<EventId>>,
    /// When the window coming to the front last had the library looked at.
    fronted: Mutex<Option<Instant>>,
}

/// An event's folder being read; the next read of it may start once this is dropped.
pub struct ReadingEvent<'a> {
    nas: &'a NasState,
    event: EventId,
}

impl Drop for ReadingEvent<'_> {
    fn drop(&mut self) {
        self.nas.reading_now.lock().unwrap().remove(&self.event);
        self.nas.read_done.notify_all();
    }
}

impl NasState {
    /// Waits until no other read of `event`'s folder runs, then marks it being read.
    pub fn begin_read(&self, event: EventId) -> ReadingEvent<'_> {
        let mut now = self.reading_now.lock().unwrap();
        while now.contains(&event) {
            now = self.read_done.wait(now).unwrap();
        }
        now.insert(event);
        ReadingEvent { nas: self, event }
    }

    /// `begin_read` for who changes the event's folder in the catalog: a background read of it, which lists
    /// the folder it had, stops at its next write and is done again after. One caller at a time
    /// (`relink::RelinkState`).
    pub fn take(&self, event: EventId) -> ReadingEvent<'_> {
        self.wanted.lock().unwrap().insert(event);
        let reading = self.begin_read(event);
        self.wanted.lock().unwrap().remove(&event);
        reading
    }

    fn ring(&self, change: impl FnOnce(&mut Wake)) {
        change(&mut self.wake.lock().unwrap());
        self.bell.notify_all();
    }

    /// The library's folders are listed again now and every found event read (Look again, and
    /// the end of the first run).
    pub fn look_again(&self) {
        self.ring(|w| w.look_again = true);
    }

    /// The library's folders are listed again soon, as every 10 minutes: only new folders are read after.
    /// It waits for an import to end, and for the second look at an event just seen gone, which would come
    /// too early.
    pub fn glance(&self) {
        self.ring(|w| w.glance = true);
    }

    /// The window came to the front at `now`: a folder may have been renamed meanwhile. Whether it has the
    /// library looked at.
    pub fn window_front(&self, now: Instant) -> bool {
        let mut last = self.fronted.lock().unwrap();
        if last.is_some_and(|t| now.saturating_duration_since(t) < FRONT_EVERY) {
            return false;
        }
        *last = Some(now);
        self.glance();
        true
    }

    /// An event is read before the others (opened, relinked by hand, or just made from a picked folder).
    pub fn read_first(&self, event: EventId) {
        self.ring(|w| w.front.push(event));
    }
}

/// What the first run's Library step shows of a folder (plan shell-a).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LibraryProbe {
    pub reachable: bool,
    /// Its top-level folders that can be events.
    pub folders: usize,
}

/// Longest a probe may take; a NAS that hasn't answered by then counts as not reachable.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// Probes still listing at most; beyond that a probe answers "not reachable" at once, so a NAS
/// that hangs can't pile up threads.
pub const MAX_PROBES: usize = 4;
static LIVE_PROBES: AtomicUsize = AtomicUsize::new(0);

/// Counts `root`'s event folders with the listing finding the events uses (`list_root`: its top
/// level only, nothing inside read), so the two agree. Not reachable when it can't be listed.
pub fn probe(root: &Path) -> LibraryProbe {
    list_root(root).map(|folders| LibraryProbe { reachable: true, folders: folders.len() }).unwrap_or_default()
}

/// `run` on its own thread, for `timeout` at most: a listing that hangs (a NAS that is asleep or
/// gone) is left to end on its own and reported as not reachable. `MAX_PROBES` at most at a time.
pub fn probe_within(timeout: Duration, run: impl FnOnce() -> LibraryProbe + Send + 'static) -> LibraryProbe {
    probe_capped(&LIVE_PROBES, MAX_PROBES, timeout, run)
}

/// `probe_within` with its count of live probes and their cap given (the tests use their own).
fn probe_capped(
    live: &'static AtomicUsize,
    max: usize,
    timeout: Duration,
    run: impl FnOnce() -> LibraryProbe + Send + 'static,
) -> LibraryProbe {
    if live.fetch_add(1, Ordering::SeqCst) >= max {
        live.fetch_sub(1, Ordering::SeqCst);
        return LibraryProbe::default();
    }
    /// Gives the probe's place back when its thread ends, however it ends.
    struct Place(&'static AtomicUsize);
    impl Drop for Place {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    let place = Place(live);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _place = place;
        let _ = tx.send(run());
    });
    rx.recv_timeout(timeout).unwrap_or_default()
}

fn lower(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// A path compared as Windows and the NAS do: any case, `\` for `/`, no separator at the end.
pub fn norm(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// `path` is inside `folder` (at any depth), not `folder` itself.
pub fn under(path: &Path, folder: &Path) -> bool {
    norm(path).starts_with(&format!("{}\\", norm(folder)))
}

/// A found event whose folder `look`'s listing of the library's top level covers: a top-level
/// folder that can be an event. The others were picked by the user (a folder inside another, or a
/// hidden name) and are looked for one by one.
fn listed_by_find(root: &Path, folder: &Path) -> bool {
    folder.parent().is_some_and(|p| norm(p) == norm(root))
        && folder.file_name().and_then(|n| n.to_str()).is_some_and(found::is_event_folder)
}

/// The library's event folders: (name, path, modified day). An error when it can't be listed.
fn list_root(root: &Path) -> Result<Vec<(String, PathBuf, chrono::NaiveDate)>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(root).with_context(|| format!("listing {}", root.display()))? {
        let entry = entry.with_context(|| format!("listing {}", root.display()))?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
        if !found::is_event_folder(&name) {
            continue;
        }
        let modified = entry.metadata()?.modified()?;
        out.push((name, entry.path(), DateTime::<Local>::from(modified).date_naive()));
    }
    Ok(out)
}

/// What a look at the library found (`look`).
#[derive(Debug, Default, PartialEq)]
pub struct Look {
    /// The events whose folder is there, those removed from Pickadee left out: the found ones, then the
    /// ones Pickadee imported.
    pub present: Vec<EventId>,
    /// Those whose folder had moved and was found again by itself: they are read first.
    pub relinked: Vec<EventId>,
    /// An event's folder is gone and an import runs: nothing was decided, and the look is to be done
    /// again once the import is over.
    pub again: bool,
    /// An event was seen gone for the first time and would be relinked: the next look, soon, does it if the
    /// folder is still gone. The folder it would go to waits.
    pub soon: bool,
    /// The events outside the library whose drive or share doesn't answer.
    pub away: HashSet<EventId>,
}

/// Lists `root` and brings the catalog's events in line with it. An event whose folder moved is relinked
/// (at the second look that finds it gone) or its new folder offered (`relink::follow`) before any folder
/// becomes an event of its own; one whose folder is gone is marked missing, and one that is back is not.
/// Nothing changes when `root` can't be listed, nor when it has no folder at all while events should be in
/// it: a share can answer empty.
/// `keep_going` says no while an import runs: no event is then marked missing, relinked or offered.
/// A folder made an event of its own waits for the reads `nas` knows of (`folders::add`).
pub fn look(library: &Mutex<Library>, root: &Path, nas: &NasState, keep_going: &dyn Fn() -> bool) -> Result<Look> {
    let free = |_: &Path| Err(io::Error::from(io::ErrorKind::Unsupported));
    let asks = Asks { reads: Some(nas), ..Asks::new(keep_going, &|path| path.try_exists(), &free) };
    find_with(library, root, &asks)
}

/// `look` while nothing is read.
#[cfg(test)]
pub(crate) fn find(library: &Mutex<Library>, root: &Path, keep_going: &dyn Fn() -> bool) -> Result<Look> {
    look(library, root, &NasState::default(), keep_going)
}

pub(crate) fn find_with(library: &Mutex<Library>, root: &Path, asks: &Asks) -> Result<Look> {
    // Taken before the listing: an event an import makes meanwhile isn't judged by it. A rename a crash
    // interrupted is settled first, or its folder would be a new one.
    let before = {
        let lib = library.lock().unwrap();
        lib.recover_folder_moves()?;
        lib.events()?
    };
    let listed = list_root(root)?;
    let seen: HashSet<String> = listed.iter().map(|(_, path, _)| lower(path)).collect();
    // Pickadee's own event has no folder until its first photo, so one without files is never gone.
    let (away, elsewhere): (Vec<&Event>, Vec<&Event>) = {
        let lib = library.lock().unwrap();
        let mut can_go = Vec::new();
        for e in before.iter().filter(|e| !listed_by_find(root, &e.folder) || !seen.contains(&lower(&e.folder))) {
            if e.origin == Origin::Found || lib.has_files(e.id)? {
                can_go.push(e);
            }
        }
        can_go.into_iter().partition(|e| listed_by_find(root, &e.folder))
    };
    if listed.is_empty() && away.iter().any(|e| e.missing_at.is_none()) {
        anyhow::bail!("{} has no event folder in it any more", root.display());
    }
    // Events not at the top level: whether their folder is there is asked one by one, without the
    // catalog's lock. None when their storage doesn't answer.
    let elsewhere: HashMap<EventId, Option<bool>> = elsewhere
        .into_iter()
        .map(|e| {
            let answers = under(&e.folder, root) || asks.answers(&e.folder);
            (e.id, if answers { asks.gone(&e.folder) } else { None })
        })
        .collect();
    let mut gone: Vec<&Event> = before
        .iter()
        .filter(|e| elsewhere.get(&e.id) == Some(&Some(true)) || away.iter().any(|a| a.id == e.id))
        .collect();
    let unanswered = |e: &&Event| elsewhere.get(&e.id) == Some(&None) && !under(&e.folder, root);
    let mut look = Look { away: before.iter().filter(unanswered).map(|e| e.id).collect(), ..Look::default() };
    let (mut unlisted, mut there_again, mut waiting) = (HashSet::new(), HashSet::new(), HashSet::new());
    if !gone.is_empty() {
        let moving = library.lock().unwrap().events_being_moved()?;
        gone.retain(|e| !moving.contains(&e.id));
        look.again = !(asks.keep_going)();
    }
    if !gone.is_empty() && !look.again {
        let there = |e: &Event| {
            if listed_by_find(root, &e.folder) {
                seen.contains(&lower(&e.folder))
            } else {
                elsewhere.get(&e.id) == Some(&Some(false))
            }
        };
        let tops: Vec<PathBuf> = listed.iter().map(|(_, path, _)| path.clone()).collect();
        let followed = crate::relink::follow(library, root, &gone, &tops, &there, asks)?;
        (look.relinked, look.again, look.soon) = (followed.relinked, followed.stopped, followed.soon);
        (unlisted, there_again, waiting) = (followed.unlisted, followed.back, followed.waiting);
    }
    let events = library.lock().unwrap().events()?;
    let known: HashSet<String> = events.iter().map(|e| lower(&e.folder)).collect();
    let new = listed.iter().map(|(_, path, _)| path).filter(|path| !known.contains(&lower(path)));
    let no_event = without_others(new, &events);

    let lib = library.lock().unwrap();
    let events = lib.events()?;
    let known: HashMap<String, &Event> = events.iter().map(|e| (lower(&e.folder), e)).collect();
    let back = |e: &Event| -> Result<()> {
        if e.missing_at.is_some() {
            lib.set_event_missing(e.id, false)?;
            lib.withdraw_offers(e.id)?;
            lib.forget_failed_reads(e.id)?;
        }
        Ok(())
    };
    let mut made_here = Vec::new();
    for (name, path, modified) in &listed {
        match known.get(&lower(path)) {
            Some(e) if e.origin == Origin::Found => {
                back(e)?;
                // A found event is named by its folder: one an older Pickadee named otherwise
                // (`2024_04_Maldives` as "04_Maldives") takes the name again, and the name's day
                // while its photos haven't given it theirs.
                let (parsed, day) = found::parse_folder(name, *modified);
                if parsed != e.name {
                    lib.set_found_event_name(e.id, &parsed, e.read_at.is_none().then_some(day))?;
                }
                // Removed from Pickadee: its folder stays known (never found again as a new event),
                // and isn't read.
                if e.hidden_at.is_none() {
                    look.present.push(e.id);
                }
            }
            // Pickadee's own event: the user may have put photos in.
            Some(e) => {
                back(e)?;
                made_here.extend(e.hidden_at.is_none().then_some(e.id));
            }
            // An event's when the look began, which the app renamed meanwhile.
            None if before.iter().any(|e| lower(&e.folder) == lower(path)) => {}
            // It may be where a gone event is now: it waits until that can be told.
            None if look.again || unlisted.contains(&norm(path)) || no_event.contains(&norm(path)) => {}
            None => {
                let (name, day) = found::parse_folder(name, *modified);
                look.present.push(lib.create_found_event(path, &name, day, day)?);
            }
        }
    }
    for e in events.iter().filter(|e| !listed_by_find(root, &e.folder)) {
        let relinked = look.relinked.contains(&e.id);
        // Made meanwhile where a gone event may be (`relink::follow`), or by "Make it an event".
        let new = e.origin == Origin::Found && !before.iter().any(|b| b.id == e.id);
        if relinked || new || elsewhere.get(&e.id) == Some(&Some(false)) {
            back(e)?;
            if e.hidden_at.is_none() {
                if e.origin == Origin::Found { look.present.push(e.id) } else { made_here.push(e.id) }
            }
        }
    }
    look.again |= !gone.is_empty() && !(asks.keep_going)();
    look.present.retain(|id| !waiting.contains(id) || lib.event(*id).is_ok_and(|e| e.read_at.is_some()));
    if look.again {
        // One not read yet may be a gone event's folder: read now, it would take its photos one by one.
        let newer = |id: &EventId| gone.iter().any(|g| g.id < *id);
        look.present.retain(|id| !newer(id) || lib.event(*id).is_ok_and(|e| e.read_at.is_some()));
    } else {
        for g in gone.into_iter().filter(|g| !there_again.contains(&g.id)) {
            let now = events.iter().find(|e| e.id == g.id);
            if now.is_some_and(|e| e.folder == g.folder && e.missing_at.is_none()) {
                lib.set_event_missing(g.id, true)?;
            }
        }
    }
    look.present.extend(made_here);
    Ok(look)
}

/// Those of `folders` no event is to be made of: every photo and clip in them is in the folder of an event
/// below (a year folder, spec 2026-12-14 §9), or that can't be told. One with no event below isn't looked
/// into. As `norm` gives them.
pub(crate) fn without_others<'a>(folders: impl Iterator<Item = &'a PathBuf>, events: &[Event]) -> HashSet<String> {
    let mut out = HashSet::new();
    for folder in folders {
        let inner: Vec<PathBuf> =
            events.iter().filter(|e| under(&e.folder, folder)).map(|e| e.folder.clone()).collect();
        if !inner.is_empty() && !matches!(found::holds_others(folder, &inner), Ok(true)) {
            out.insert(norm(folder));
        }
    }
    out
}

/// The reading order of `events`: never-read found ones first, newest first; then the ones read
/// longest ago; then those Pickadee made, newest first (they have no read time).
pub fn reading_order(lib: &Library, events: &[EventId]) -> Result<Vec<EventId>> {
    let mut rows = Vec::new();
    for id in events {
        let e = lib.event(*id)?;
        rows.push((
            e.origin != Origin::Found,
            e.read_at.is_some(),
            e.read_at.clone(),
            std::cmp::Reverse(e.first_day),
            std::cmp::Reverse(e.id),
            e.id,
        ));
    }
    rows.sort();
    Ok(rows.into_iter().map(|r| r.5).collect())
}

/// Which of the events `look` gave are to read: all of them in a `whole` round (at start and on Look
/// again), else the found ones never read, and those the `round` still has to read.
fn due(lib: &Library, present: Vec<EventId>, round: &[EventId], whole: bool) -> Vec<EventId> {
    let unread = |e: &EventId| lib.event(*e).is_ok_and(|e| e.origin == Origin::Found && e.read_at.is_none());
    present.into_iter().filter(|e| whole || round.contains(e) || unread(e)).collect()
}

/// The round after a look: the events whose folder was found again first, then those `due`.
pub(crate) fn next_round(lib: &Library, look: &Look, round: &[EventId], whole: bool) -> Result<Vec<EventId>> {
    let (first, rest) = look.present.iter().copied().partition::<Vec<_>, _>(|e| look.relinked.contains(e));
    let mut out = reading_order(lib, &first)?;
    out.extend(reading_order(lib, &due(lib, rest, round, whole))?);
    Ok(out)
}

/// A card may be going into the event: one Pickadee made, or a found one it may write into. The two are
/// never read while an import runs, or both could add the same file.
fn takes_cards(e: &Event) -> bool {
    e.origin != Origin::Found || e.writes
}

/// The next event of the round to read; None when those left wait for the import to end.
fn next_to_read(lib: &Library, round: &[EventId], importing: bool) -> Option<EventId> {
    round.iter().copied().find(|e| !importing || !lib.event(*e).is_ok_and(|e| takes_cards(&e)))
}

/// What a read of an event's folder changed (the background read's and "Rescan folders"'s).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadReport {
    /// Known photos found at another path in the folder (a renamed or moved subfolder): same file
    /// name, same size. They keep their id, decision, engine results and burst.
    pub moved: usize,
    /// Of `moved`: into a rejects folder, and out of one.
    pub to_rejects: usize,
    pub out_of_rejects: usize,
    /// Photos of other events found here: they keep all they have, and are this event's now.
    pub from_events: usize,
    /// Missing photos of this event found under another name.
    pub renamed: usize,
    /// Photos the catalog had twice, one missing, made one.
    pub merged: usize,
    /// Files left out: a photo of the event is there under its other name already.
    pub copies: usize,
    /// New photos added.
    pub added: usize,
    /// Photos whose file vanished, marked missing now.
    pub missing: usize,
    /// Missing photos whose file is back where it was.
    pub returned: usize,
    /// Clips found in the folder for the first time.
    pub videos_added: usize,
    /// Clips found at another path (their subfolder renamed, or moved by hand), and clips of other events
    /// found here: they keep their row.
    pub videos_moved: usize,
    /// Found clips whose file is nowhere in the folder any more, and missing ones back.
    pub videos_missing: usize,
    pub videos_returned: usize,
    /// Photos moved into or out of a rejects folder whose decision the user set in Pickadee and which
    /// the folder now contradicts: their decision stays.
    pub conflicts: usize,
    /// Decisions the folder changed (logged with source `folder`).
    #[serde(skip)]
    pub folder_changes: usize,
    /// Of those: rejects taken back by a move out of a rejects folder.
    #[serde(skip)]
    pub taken_out: usize,
    /// Starting decisions taken from sidecars.
    #[serde(skip)]
    pub from_sidecars: usize,
    /// Files that couldn't be read, or whose photo's old place couldn't be asked for (tried again
    /// next time).
    #[serde(skip)]
    pub unreadable: usize,
    /// Known photos whose file has another size now: read again.
    #[serde(skip)]
    pub changed: usize,
    /// The events photos came from.
    #[serde(skip)]
    pub left: BTreeSet<EventId>,
    /// The photos shown changed in a way that moves the bursts and the days.
    #[serde(skip)]
    pub regroup: bool,
    /// An import began: the read stopped with what it had written, and is to be done again.
    #[serde(skip)]
    pub stopped: bool,
}

impl ReadReport {
    /// The screens showing the event have photos to read again.
    fn brought_photos(&self) -> bool {
        self.added + self.from_events + self.renamed + self.merged > 0
    }

    /// What the event shows changed: photos or clips came, went, are back or are elsewhere.
    fn changed_event(&self) -> bool {
        let clips = self.videos_added + self.videos_moved + self.videos_missing + self.videos_returned;
        self.brought_photos() || self.moved + self.missing + self.returned + self.changed + clips > 0
    }
}

/// What a look or a read asks of the outside, given by the tests otherwise.
pub(crate) struct Asks<'a> {
    /// Whether rows may still be written: no while an import runs. Asked under the catalog's lock.
    pub(crate) keep_going: &'a dyn Fn() -> bool,
    exists: &'a dyn Fn(&Path) -> io::Result<bool>,
    /// The bytes free on the disk holding a path.
    free: &'a dyn Fn(&Path) -> io::Result<u64>,
    /// The reads that may run meanwhile, for a look that makes an event of a part of another. None: no other.
    pub(crate) reads: Option<&'a NasState>,
    /// The drives and shares that didn't answer: asking each file of one again would take hours.
    silent: RefCell<HashSet<PathBuf>>,
}

impl<'a> Asks<'a> {
    pub(crate) fn new(
        keep_going: &'a dyn Fn() -> bool,
        exists: &'a dyn Fn(&Path) -> io::Result<bool>,
        free: &'a dyn Fn(&Path) -> io::Result<u64>,
    ) -> Self {
        Asks { keep_going, exists, free, reads: None, silent: RefCell::default() }
    }

    /// Whether a file or folder is gone. None when its storage doesn't answer: Windows says "not there"
    /// of everything on a drive that isn't connected or a server that is off, so a folder above it
    /// must be there.
    pub(crate) fn gone(&self, path: &Path) -> Option<bool> {
        let drive = path.ancestors().last()?;
        if self.silent.borrow().contains(drive) {
            return None;
        }
        let answer = self.look_for(path);
        if answer.is_none() && !matches!((self.exists)(drive), Ok(true)) {
            self.silent.borrow_mut().insert(drive.to_path_buf());
        }
        answer
    }

    /// Whether the drive or share holding `path` answers, asked once.
    fn answers(&self, path: &Path) -> bool {
        let Some(drive) = path.ancestors().last() else { return false };
        if self.silent.borrow().contains(drive) {
            return false;
        }
        let there = matches!((self.exists)(drive), Ok(true));
        if !there {
            self.silent.borrow_mut().insert(drive.to_path_buf());
        }
        there
    }

    fn look_for(&self, path: &Path) -> Option<bool> {
        if (self.exists)(path).ok()? {
            return Some(false);
        }
        for above in path.ancestors().skip(1) {
            if (self.exists)(above).ok()? {
                return Some(true);
            }
        }
        None
    }
}

/// What a photo's sidecar already there says it starts at (its rating and Pickadee's verdict and
/// reasons); None without a sidecar or when it says nothing.
fn sidecar_start(file: &FoundFile) -> Option<Decision> {
    file.sidecar
        .as_ref()
        .and_then(|s| std::fs::read_to_string(s).ok())
        .and_then(|t| pickadee_library::read_fields(&t))
        .and_then(|f| pickadee_library::starting_decision(&f))
}

/// What a found photo starts at: its sidecar's rating and Pickadee's verdict and reasons, and a
/// reject when it is in a rejects folder.
fn start_of(file: &FoundFile) -> (Option<Decision>, bool) {
    let from_sidecar = sidecar_start(file);
    let used = from_sidecar.is_some();
    let start = match (from_sidecar, file.in_rejects) {
        (Some(d), true) if d.verdict != Verdict::Reject => {
            Some(pickadee_library::apply(&d, &Change::Verdict(Verdict::Reject)))
        }
        (None, true) => Some(pickadee_library::apply(&Decision::default(), &Change::Verdict(Verdict::Reject))),
        (d, _) => d,
    };
    (start, used)
}

/// A path's file name, compared ignoring case.
fn file_key(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Pairs vanished photos with files listed where the catalog has no photo: the same photo moved
/// inside the event's folder (a renamed subfolder). Same file name (any case) and same size. When a
/// name and size fit more than one photo or file (a second body's counter), or the size is one of
/// `shared` (an uncompressed raw's fixed size, which says nothing), the files' capture times are read
/// (their first 512 KB) and a pair is made only when exactly one photo and one file share a capture
/// time; anything else is left alone. Returns (vanished index, file index) pairs.
fn match_moves(vanished: &[KnownPhoto], files: &[&FoundFile], shared: &HashSet<u64>) -> Vec<(usize, usize)> {
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, v) in vanished.iter().enumerate() {
        by_name.entry(file_key(&v.path)).or_default().push(i);
    }
    // (name, size) -> (vanished, files)
    let mut groups: HashMap<(String, u64), (Vec<usize>, Vec<usize>)> = HashMap::new();
    for (j, f) in files.iter().enumerate() {
        let name = file_key(&f.path);
        let Some(photos) = by_name.get(&name) else { continue };
        let fits: Vec<usize> = photos.iter().copied().filter(|&i| vanished[i].size == f.size).collect();
        if fits.is_empty() {
            continue;
        }
        let g = groups.entry((name, f.size)).or_insert_with(|| (fits, Vec::new()));
        g.1.push(j);
    }
    let mut pairs = Vec::new();
    for ((_, size), (photos, cands)) in groups {
        if let ([i], [j], false) = (photos.as_slice(), cands.as_slice(), shared.contains(&size)) {
            pairs.push((*i, *j));
            continue;
        }
        // The capture times decide, one to one.
        let times: Vec<(usize, Option<i64>)> =
            cands.iter().map(|&j| (j, found::read(files[j]).ok().map(|s| s.captured_ms()))).collect();
        for &i in &photos {
            let Some(ms) = vanished[i].captured_ms else { continue };
            let same_photos = photos.iter().filter(|&&k| vanished[k].captured_ms == Some(ms)).count();
            let same_files: Vec<usize> = times.iter().filter(|(_, t)| *t == Some(ms)).map(|(j, _)| *j).collect();
            if let (1, [j]) = (same_photos, same_files.as_slice()) {
                pairs.push((i, *j));
            }
        }
    }
    pairs.sort();
    pairs
}

/// A photo moved from `was` to `now`, where its sidecar says `sidecar` (read before the catalog was
/// locked): its decision follows the folder unless the user set it in Pickadee.
/// - Into a rejects folder: a reject (source `folder`), unless it is one already. A verdict the
///   user set by hand that isn't a reject stays, and is a conflict.
/// - Out of one: a reject the folder made is taken back. When the folder's own move rejected it,
///   that action is reverted (what it was before comes back); a photo first found in the rejects
///   folder goes to what its sidecar says, or undecided. A sidecar's reject doesn't count there:
///   with writing on, Pickadee's own sidecar echoes the folder's reject. A reject the user set by hand
///   stays, and is a conflict.
fn follow_folder(
    lib: &Library,
    photo: pickadee_library::PhotoId,
    was: Location,
    now: Location,
    sidecar: Option<&Decision>,
    r: &mut ReadReport,
) -> Result<()> {
    if was == now {
        return Ok(());
    }
    let d = lib.decision(photo)?;
    let last = lib.last_verdict_change(photo)?;
    let by_hand = last.is_some_and(|(_, s)| s.by_hand());
    let into = now == Location::Rejects;
    if into {
        r.to_rejects += 1
    } else {
        r.out_of_rejects += 1
    }
    let agrees = (d.verdict == Verdict::Reject) == into;
    if agrees {
        return Ok(());
    }
    if by_hand {
        r.conflicts += 1;
        return Ok(());
    }
    let action = if into {
        lib.decide(photo, Change::Verdict(Verdict::Reject), pickadee_library::Source::Folder)?
    } else if let Some((action, pickadee_library::Source::Folder)) = last {
        lib.revert(action, pickadee_library::Source::Folder)?
    } else {
        let start = sidecar.filter(|s| s.verdict != Verdict::Reject).cloned().unwrap_or_default();
        let after = Decision { verdict: start.verdict, stars: start.stars, reasons: start.reasons, ..d };
        lib.set_decision(photo, &after, pickadee_library::Source::Folder)?
    };
    if action.is_some() {
        r.folder_changes += 1;
        r.taken_out += usize::from(!into);
    }
    Ok(())
}

/// Reads an event's folder, the listing first and the catalog locked only to write rows:
/// - photos still at their path stay as they are (none of their files is read, unless its size
///   changed), and missing ones whose file is back are not missing any more;
/// - a photo whose path holds another photo's file now (`another`: two bodies' subfolders took each
///   other's names) is looked for as one whose file is gone, and that file as a new one;
/// - photos whose file moved inside the folder (`match_moves`) take their new path and location,
///   keeping their id, decision, engine results and burst, and their decision follows a move into
///   or out of a rejects folder (`follow_folder`);
/// - photos whose file is gone are marked missing, and one that is there as another row is made one
///   with it (`merge_doubles`);
/// - of the files left, those that are photos the catalog has in another event or under another name
///   are followed, copies are left out (`settle`), and the others are added (their first 512 KB read,
///   `BATCH` at a time).
///
/// A folder that can't be listed changes nothing. `progress(done, total)` follows the new photos.
/// `keep_going` is asked under the catalog's lock before every write: once it says no, the read stops
/// with what it has written (`ReadReport::stopped`), to be done again. The background read of every
/// event and "Rescan folders" both run it.
pub fn read_event(
    library: &Mutex<Library>,
    event: EventId,
    progress: &mut dyn FnMut(usize, usize),
    keep_going: &dyn Fn() -> bool,
) -> Result<ReadReport> {
    let free = |path: &Path| pickadee_ingest::volumes::disk_space(path).map(|d| d.free);
    read_with(library, event, progress, &Asks::new(keep_going, &|path| path.try_exists(), &free))
}

fn read_with(
    library: &Mutex<Library>,
    event: EventId,
    progress: &mut dyn FnMut(usize, usize),
    asks: &Asks,
) -> Result<ReadReport> {
    let (e, inner, before) = {
        let lib = library.lock().unwrap();
        let e = lib.event(event)?;
        // Subfolders made events of their own (a picked folder): their photos are theirs.
        let inner: Vec<String> = lib
            .events()?
            .iter()
            .filter(|o| o.id != event && under(&o.folder, &e.folder))
            .map(|o| format!("{}\\", norm(&o.folder)))
            .collect();
        let before: HashMap<PhotoId, PathBuf> = lib.known_photos(event)?.into_iter().map(|p| (p.id, p.path)).collect();
        (e, inner, before)
    };
    let mut files = found::walk(&e.folder)?;
    files.retain(|f| {
        let path = norm(&f.path);
        !inner.iter().any(|i| path.starts_with(i))
    });
    // The clips are listed too before anything changes, so a folder that can't be listed changes
    // nothing.
    let mut clips = pickadee_ingest::found_clips::walk_clips(&e.folder)?;
    clips.retain(|c| {
        let path = norm(&c.path);
        !inner.iter().any(|i| path.starts_with(i))
    });
    let mut report = ReadReport::default();
    let read = read_photos(library, event, &files, &before, progress, asks, &mut report);
    // What was written is put in order even when the read stopped or failed on its way, and before the
    // clips are read, which can take minutes: a photo in no burst isn't shown.
    let ordered = put_in_order(&library.lock().unwrap(), &e, &report);
    let whole = read?;
    ordered?;
    let whole = whole && read_clips(library, event, &clips, asks, &mut report)?;
    report.stopped = !whole;
    if whole && e.origin == Origin::Found {
        library.lock().unwrap().mark_event_read(event)?;
    }
    Ok(report)
}

/// The bursts and days of the event and of those photos left, and its steps to do again.
fn put_in_order(lib: &Library, e: &Event, report: &ReadReport) -> Result<()> {
    // A move alone changes no burst (they are grouped by frame number, time and focal length) and
    // no day, so photos moved inside the event keep their burst as it is. The app may have been stopped
    // between the photos of a read and their bursts: this one groups them.
    let regroup = report.regroup || lib.has_ungrouped(e.id)?;
    for event in report.left.iter().copied().chain(regroup.then_some(e.id)) {
        lib.regroup_bursts(event)?;
        lib.update_event_days(event)?;
    }
    // New photos, or photos the folder took out of the rejects, are to cull again (as a card's
    // photos joining an event, spec §4.2).
    if report.added + report.from_events + report.taken_out > 0 {
        lib.reopen_steps(e.id, &[Step::Cull, Step::Rejects])?;
    }
    Ok(())
}

fn location_of(file: &FoundFile) -> Location {
    if file.in_rejects { Location::Rejects } else { Location::Event }
}

/// The photos of the listed `files` (`read_event`); false when `keep_going` stopped it. `before` is
/// where the event's photos were before the listing: one the app moved or added since isn't judged by it.
fn read_photos(
    library: &Mutex<Library>,
    event: EventId,
    files: &[FoundFile],
    before: &HashMap<PhotoId, PathBuf>,
    progress: &mut dyn FnMut(usize, usize),
    asks: &Asks,
    report: &mut ReadReport,
) -> Result<bool> {
    let listed: HashMap<String, &FoundFile> = files.iter().map(|f| (lower(&f.path), f)).collect();
    let mut vanished: Vec<KnownPhoto> = Vec::new();
    let mut resized: Vec<(KnownPhoto, &FoundFile)> = Vec::new();
    let mut unknown: Vec<&FoundFile> = {
        let lib = library.lock().unwrap();
        if !(asks.keep_going)() {
            return Ok(false);
        }
        take_from_others(&lib, event, files, report)?;
        let mut taken: HashSet<String> = before.values().map(|p| lower(p)).collect();
        for p in lib.known_photos(event)? {
            taken.insert(lower(&p.path));
            match listed.get(&lower(&p.path)) {
                Some(f) if f.size != p.size => resized.push((p, f)),
                Some(_) if p.missing => {
                    lib.set_photo_missing(p.id, false)?;
                    report.returned += 1;
                    report.regroup = true;
                }
                Some(_) => {}
                None if before.get(&p.id) == Some(&p.path) => vanished.push(p),
                None => {}
            }
        }
        files.iter().filter(|f| !taken.contains(&lower(&f.path))).collect()
    };
    let Some(resized) = read_resized(library, event, resized, asks, report)? else { return Ok(false) };
    // A photo whose path is another photo's now is looked for like one whose file is gone, and that file
    // like a new one.
    let mut replaced: Vec<usize> = Vec::new();
    let mut same: Vec<(KnownPhoto, Option<Resized>)> = Vec::new();
    let mut reused = HashSet::new();
    for (p, f, now) in resized {
        match now {
            Now::Another => {
                reused.extend([p.size, f.size]);
                replaced.push(vanished.len());
                vanished.push(p);
                unknown.push(f);
            }
            Now::Unchanged => same.push((p, None)),
            Now::Resized(now) => same.push((p, Some(now))),
        }
    }
    let unsure: HashSet<PhotoId> =
        same.iter().filter(|(_, now)| now.as_ref().is_some_and(|n| n.unsure)).map(|(p, _)| p.id).collect();
    let mut shared: HashSet<u64> = HashSet::new();
    if !vanished.is_empty() {
        let mut n = HashMap::<u64, usize>::new();
        for p in library.lock().unwrap().photos_of_sizes(&unknown.iter().map(|f| f.size).collect())? {
            *n.entry(p.size).or_default() += 1;
        }
        shared = n.into_iter().filter(|(_, n)| *n > 1).map(|(size, _)| size).collect();
        // Where names went from one photo to another, a name and a size aren't enough.
        shared.extend(reused);
    }
    // Capture times and sidecars are read without the catalog's lock.
    let pairs: Vec<(usize, usize, Option<Decision>)> = match_moves(&vanished, &unknown, &shared)
        .into_iter()
        .map(|(i, j)| {
            let out = vanished[i].location == Location::Rejects && !unknown[j].in_rejects;
            (i, j, if out { sidecar_start(unknown[j]) } else { None })
        })
        .collect();
    let taken: HashSet<usize> = pairs.iter().map(|(_, j, _)| *j).collect();
    {
        let lib = library.lock().unwrap();
        if !(asks.keep_going)() {
            return Ok(false);
        }
        // One the app moved meanwhile, or whose event it left, isn't there to follow any more.
        let as_seen = |p: &KnownPhoto| -> Result<bool> { Ok(lib.known_photo(p.id)?.as_ref() == Some(p)) };
        // In one transaction: each photo of a swap waits for the path of another, and one stopped halfway
        // would leave them apart.
        lib.in_one(|| {
            let seen = vanished.iter().map(&as_seen).collect::<Result<Vec<bool>>>()?;
            for &i in replaced.iter().filter(|i| seen[**i]) {
                lib.displace_photo(vanished[i].id)?;
            }
            let mut moved = HashSet::new();
            for (i, j, sidecar) in &pairs {
                let (v, f) = (&vanished[*i], unknown[*j]);
                if !seen[*i] || lib.has_photo_at(&f.path)? {
                    continue;
                }
                lib.relocate_photo(v.id, &f.path, location_of(f))?;
                report.moved += 1;
                // One that was missing is in no burst.
                report.regroup |= v.missing;
                follow_folder(&lib, v.id, v.location, location_of(f), sidecar.as_ref(), report)?;
                moved.insert(*i);
            }
            for (i, v) in vanished.iter().enumerate() {
                if !v.missing && !moved.contains(&i) && seen[i] {
                    lib.set_photo_missing(v.id, true)?;
                    report.missing += 1;
                    report.regroup = true;
                }
            }
            for (p, now) in &same {
                if !as_seen(p)? {
                    continue;
                }
                if p.missing {
                    lib.set_photo_missing(p.id, false)?;
                    report.returned += 1;
                    report.regroup = true;
                }
                if let Some(now) = now {
                    lib.photo_changed(p.id, &now.photo, now.metadata)?;
                    report.changed += 1;
                    report.regroup = true;
                }
            }
            Ok(())
        })?;
    }
    if !merge_doubles(library, event, &unsure, asks, report)? {
        return Ok(false);
    }

    let new: Vec<&FoundFile> =
        unknown.iter().enumerate().filter(|(j, _)| !taken.contains(j)).map(|(_, f)| *f).collect();
    // What a new file may be: a photo of its size that is missing or in another event, or the same
    // photo as another file here, under its other name. Those are settled once all are read.
    let elsewhere: HashSet<(u64, i64)> = {
        let known = library.lock().unwrap().photos_of_sizes(&new.iter().map(|f| f.size).collect())?;
        known.iter().filter(|p| p.missing || p.event != event).filter_map(|p| Some((p.size, p.captured_ms?))).collect()
    };
    let mut named = HashMap::<(String, u64), usize>::new();
    for f in files {
        *named.entry((found::bare_name(&f.path), f.size)).or_default() += 1;
    }
    let total = new.len();
    progress(0, total);
    let mut done = 0;
    let mut held: Vec<Fresh> = Vec::new();
    for batch in new.chunks(BATCH) {
        // The NAS is read without the catalog's lock.
        let mut rows = Vec::new();
        for f in batch {
            let Some(fresh) = Fresh::read(event, f) else {
                report.unreadable += 1;
                continue;
            };
            let twin = named.get(&(found::bare_name(&f.path), f.size)).is_some_and(|n| *n > 1);
            // The capture time tells a photo of the same size from this one: raws of a fixed size
            // would all wait for the end otherwise.
            let hold = fresh.captured_ms().is_some_and(|ms| twin || elsewhere.contains(&(fresh.photo.size, ms)));
            if hold { held.push(fresh) } else { rows.push(fresh) }
        }
        if !add_new(library, &rows.iter().collect::<Vec<_>>(), asks, report)? {
            return Ok(false);
        }
        done += batch.len();
        progress(done, total);
    }
    settle(library, event, &held, asks, report)
}

/// A file new to the event, read: what it is in the catalog if it is a new photo.
struct Fresh<'a> {
    file: &'a FoundFile,
    photo: NewPhoto,
    /// What it starts at (`start_of`), and whether its sidecar said so.
    start: Option<Decision>,
    from_sidecar: bool,
    /// Its capture time is the camera's, not its file's modified time.
    timed: bool,
}

impl<'a> Fresh<'a> {
    fn read(event: EventId, file: &'a FoundFile) -> Option<Self> {
        let scanned = found::read(file).ok()?;
        let photo = pickadee_ingest::import::new_photo(event, &file.path, &scanned, 0);
        let (start, from_sidecar) = start_of(file);
        Some(Fresh { file, photo, start, from_sidecar, timed: !scanned.time_from_file })
    }

    /// None for a photo that doesn't say when it was taken: it is never taken for another.
    fn captured_ms(&self) -> Option<i64> {
        self.photo.captured_ms.filter(|_| self.timed)
    }

    /// What both names of one photo share.
    fn shot(&self) -> Option<Shot> {
        Some((found::bare_name(&self.file.path), self.photo.size, self.captured_ms()?))
    }
}

/// A photo under either of its names: bare name, size, capture time.
type Shot = (String, u64, i64);

/// Adds new photos, `BATCH` to a lock; a path the catalog has by now is skipped. False when stopped.
fn add_new(library: &Mutex<Library>, rows: &[&Fresh], asks: &Asks, report: &mut ReadReport) -> Result<bool> {
    for batch in rows.chunks(BATCH) {
        let lib = library.lock().unwrap();
        if !(asks.keep_going)() {
            return Ok(false);
        }
        for f in batch {
            if lib.has_photo_at(&f.file.path)? {
                continue;
            }
            lib.add_found_photo(&f.photo, location_of(f.file), f.start.as_ref())?;
            report.added += 1;
            report.regroup = true;
            report.from_sidecars += usize::from(f.from_sidecar);
        }
    }
    Ok(true)
}

/// The photos other events have at the very path of one of the event's files: the folder was made an event
/// of its own while the one around it was being read, whose photos there came too late to go with it. They
/// are this event's, with all they have.
fn take_from_others(lib: &Library, event: EventId, files: &[FoundFile], report: &mut ReadReport) -> Result<()> {
    let own: HashSet<PathBuf> = lib.known_photos(event)?.into_iter().map(|p| p.path).collect();
    let folder = lib.event(event)?.folder;
    lib.in_one(|| {
        for f in files.iter().filter(|f| !own.contains(&f.path)) {
            let Some(p) = lib.photo_at(&f.path)?.filter(|p| p.event != event) else { continue };
            if holds(lib, p.event, &folder, &f.path)? {
                continue;
            }
            lib.move_photo_here(p.id, event, &p.path, p.location)?;
            report.from_events += 1;
            report.left.insert(p.event);
            report.regroup = true;
        }
        Ok(())
    })
}

/// Whether `file`, in the event's `folder`, is in that of `other` inside it: made since the listing.
fn holds(lib: &Library, other: EventId, folder: &Path, file: &Path) -> Result<bool> {
    let inner = lib.event(other)?.folder;
    Ok(under(&inner, folder) && under(file, &inner))
}

/// Whether the file at a known photo's path, of another size than the catalog's, is another photo: it says
/// another camera, or another time. `now` is what it says, `timed` whether its time is its camera's. While
/// the catalog has no camera its time may be its file's, and nothing tells: it is the same photo then, as
/// a file still being copied when it was first seen is.
fn another(p: &KnownPhoto, now: &NewPhoto, timed: bool) -> bool {
    let Some(camera) = &p.camera else { return false };
    let other_time = timed && p.captured_ms.is_some() && p.captured_ms != now.captured_ms;
    other_time || now.camera.as_ref().is_some_and(|c| c != camera)
}

/// Whether the file at the photo's path is another photo's now (`another`). Only a file of another size is
/// opened.
pub(crate) fn replaced(p: &KnownPhoto) -> Result<bool> {
    if std::fs::metadata(&p.path)?.len() == p.size {
        return Ok(false);
    }
    let s = pickadee_ingest::scan::scan_one(p.path.clone(), None)?;
    Ok(another(p, &pickadee_ingest::import::new_photo(p.event, &p.path, &s, 0), !s.time_from_file))
}

/// What the file at a known photo's path is, when the listing gives it another size than the catalog's.
enum Now {
    /// The listing's size was an old one.
    Unchanged,
    Another,
    Resized(Resized),
}

/// A photo whose file has another size (spec §7, "Changed size"): what it says now.
struct Resized {
    photo: NewPhoto,
    /// All it says is taken; else only its size, as when it says less than before (no capture time).
    metadata: bool,
    /// Nothing told that it is the photo it was: it is joined with no other row in this read.
    unsure: bool,
}

/// Reads those known photos whose file has another size. One that can't be read stays as it is. None when
/// stopped.
#[allow(clippy::type_complexity)]
fn read_resized<'a>(
    library: &Mutex<Library>,
    event: EventId,
    photos: Vec<(KnownPhoto, &'a FoundFile)>,
    asks: &Asks,
    report: &mut ReadReport,
) -> Result<Option<Vec<(KnownPhoto, &'a FoundFile, Now)>>> {
    let mut out = Vec::new();
    for (i, (p, f)) in photos.into_iter().enumerate() {
        if i % BATCH == 0 {
            let _lib = library.lock().unwrap();
            if !(asks.keep_going)() {
                return Ok(None);
            }
        }
        let Ok(s) = found::read(f) else {
            report.unreadable += 1;
            continue;
        };
        let (photo, timed) = (pickadee_ingest::import::new_photo(event, &f.path, &s, 0), !s.time_from_file);
        let now = if photo.size == p.size {
            Now::Unchanged
        } else if another(&p, &photo, timed) {
            Now::Another
        } else {
            Now::Resized(Resized { photo, metadata: timed, unsure: !timed || p.camera.is_none() })
        };
        out.push((p, f, now));
    }
    // One with no camera in the catalog may be another photo's file as well: when a photo of that size and
    // time is known, this one isn't given them, or the two would pass for one later.
    let sizes: HashSet<u64> = out
        .iter()
        .filter_map(|(_, _, now)| match now {
            Now::Resized(r) if r.metadata && r.unsure => Some(r.photo.size),
            _ => None,
        })
        .collect();
    if !sizes.is_empty() {
        let known = library.lock().unwrap().photos_of_sizes(&sizes)?;
        for (p, _, now) in &mut out {
            let Now::Resized(r) = now else { continue };
            let its = |o: &KnownPhoto| o.id != p.id && o.size == r.photo.size && o.captured_ms == r.photo.captured_ms;
            if r.unsure && known.iter().any(its) {
                r.metadata = false;
            }
        }
    }
    Ok(Some(out))
}

/// Makes one row of a missing photo of the event and a live one that is the same photo (spec §8): the
/// same name, size and capture time, one to one, the missing one's file really gone. An older Pickadee
/// added the photos of a renamed subfolder a second time. Those of `but` aren't looked at. False when
/// stopped.
fn merge_doubles(
    library: &Mutex<Library>,
    event: EventId,
    but: &HashSet<PhotoId>,
    asks: &Asks,
    report: &mut ReadReport,
) -> Result<bool> {
    let mut same: HashMap<(String, u64, i64), (Vec<KnownPhoto>, Vec<KnownPhoto>)> = HashMap::new();
    for p in library.lock().unwrap().known_photos(event)?.into_iter().filter(|p| !but.contains(&p.id)) {
        let Some(ms) = p.captured_ms else { continue };
        let rows = same.entry((file_key(&p.path), p.size, ms)).or_default();
        if p.missing { rows.0.push(p) } else { rows.1.push(p) }
    }
    let mut pairs: Vec<(KnownPhoto, KnownPhoto)> = same
        .into_values()
        .filter_map(|(missing, live)| Some((<[_; 1]>::try_from(missing).ok()?, <[_; 1]>::try_from(live).ok()?)))
        .map(|([missing], [live])| (missing, live))
        .collect();
    pairs.sort_by_key(|(missing, _)| missing.id);
    // The catalog's time may be the file's own, which says nothing: the photo there is asked for its
    // camera's.
    let same_shot = |live: &KnownPhoto| {
        pickadee_ingest::scan::scan_one(live.path.clone(), None)
            .is_ok_and(|s| !s.time_from_file && s.size == live.size && Some(s.captured_ms()) == live.captured_ms)
    };
    for batch in pairs.chunks(BATCH) {
        let sure: Vec<_> = batch
            .iter()
            .filter(|(missing, live)| asks.gone(&missing.path) == Some(true) && same_shot(live))
            .collect();
        if sure.is_empty() {
            continue;
        }
        if !copied_before_repair(library, asks) {
            return Ok(true);
        }
        let lib = library.lock().unwrap();
        if !(asks.keep_going)() {
            return Ok(false);
        }
        for (missing, live) in sure {
            let as_seen = |p: &KnownPhoto| -> Result<bool> { Ok(lib.known_photo(p.id)?.as_ref() == Some(p)) };
            if as_seen(missing)? && as_seen(live)? {
                lib.merge_photos(missing.id, live.id)?;
                report.merged += 1;
                report.regroup = true;
            }
        }
    }
    Ok(true)
}

/// The catalog's note that it was copied before its first repair; its value is the copy's name.
const COPIED_NOTE: &str = "copied_before_relink";
/// Free space the copy must leave.
const COPY_MARGIN: u64 = 1_000_000_000;
/// Catalogs whose copy failed since the app started: the next start tries again.
static COPY_FAILED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// Before the first merge a catalog ever does, it is copied beside itself, once:
/// `catalog-before-relink.sqlite`. False when that can't be, and nothing is to be merged.
fn copied_before_repair(library: &Mutex<Library>, asks: &Asks) -> bool {
    let file = {
        let lib = library.lock().unwrap();
        match lib.notes(COPIED_NOTE) {
            Ok(notes) if notes.contains_key(COPIED_NOTE) => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
        // One in memory (the tests') has nothing to copy.
        let Some(file) = lib.file() else { return true };
        file
    };
    if COPY_FAILED.lock().unwrap().contains(&file) {
        return false;
    }
    let bytes = |path: &Path| std::fs::metadata(path).map_or(0, |m| m.len());
    let mut wal = file.clone().into_os_string();
    wal.push("-wal");
    let needed = bytes(&file) + bytes(Path::new(&wal)) + COPY_MARGIN;
    match (asks.free)(&file) {
        Ok(free) if free >= needed => {}
        Ok(_) => {
            eprintln!("no room to copy the catalog, so no photo it has twice is made one");
            return false;
        }
        Err(e) => {
            eprintln!("the catalog's disk gives no size, so no photo it has twice is made one: {e}");
            return false;
        }
    }
    let copied = free_copy_name(&file).and_then(|to| {
        pickadee_library::copy_catalog(&file, &to)?;
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        library.lock().unwrap().set_note(COPIED_NOTE, &name)
    });
    if let Err(e) = &copied {
        eprintln!("the catalog couldn't be copied, so no photo it has twice is made one: {e:#}");
        COPY_FAILED.lock().unwrap().insert(file);
    }
    copied.is_ok()
}

/// `catalog-before-relink.sqlite` beside the catalog, or the next free name: a copy the app didn't
/// finish may have that one, and it is never written over.
fn free_copy_name(catalog: &Path) -> Result<PathBuf> {
    for n in 1..100 {
        let suffix = if n == 1 { String::new() } else { format!("-{n}") };
        let to = catalog.with_file_name(format!("catalog-before-relink{suffix}.sqlite"));
        if !to.try_exists()? {
            return Ok(to);
        }
    }
    anyhow::bail!("no free name for the catalog's copy")
}

/// Events whose photos stay theirs although their files are elsewhere (spec §7): their whole folder is
/// gone, and where it is now waits for the user's answer, or the user said it isn't here. An event
/// inside another goes by that one's answer too.
struct Waiting {
    offered: HashSet<EventId>,
    /// (event, folder it isn't in)
    refused: HashSet<(EventId, PathBuf)>,
}

impl Waiting {
    fn of<'a>(
        library: &Mutex<Library>,
        events: &BTreeSet<EventId>,
        files: impl Iterator<Item = &'a Path>,
        asks: &Asks,
    ) -> Result<Self> {
        let mut out = Waiting { offered: HashSet::new(), refused: HashSet::new() };
        if events.is_empty() {
            return Ok(out);
        }
        let dirs: HashSet<&Path> = files.flat_map(|f| f.ancestors().skip(1)).collect();
        let mut folders = Vec::new();
        {
            let lib = library.lock().unwrap();
            let (all, offers) = (lib.events()?, lib.relink_offers()?);
            for e in all.iter().filter(|e| events.contains(&e.id)) {
                for owner in all.iter().filter(|o| o.id == e.id || under(&e.folder, &o.folder)) {
                    if offers.iter().any(|offer| offer.event == owner.id) {
                        out.offered.insert(e.id);
                    }
                    for dir in &dirs {
                        if lib.relink_refused(owner.id, dir)? {
                            out.refused.insert((e.id, dir.to_path_buf()));
                        }
                    }
                }
                if out.offered.contains(&e.id) || out.refused.iter().any(|(id, _)| *id == e.id) {
                    folders.push((e.id, e.folder.clone()));
                }
            }
        }
        for (event, folder) in folders {
            if asks.gone(&folder) == Some(false) {
                out.offered.remove(&event);
                out.refused.retain(|(id, _)| *id != event);
            }
        }
        Ok(out)
    }

    fn holds(&self, event: EventId, file: &Path) -> bool {
        self.offered.contains(&event)
            || file.ancestors().skip(1).any(|dir| self.refused.contains(&(event, dir.to_path_buf())))
    }
}

/// Two names of one camera's counter: `DSC00012.ARW` and `DSC00013.ARW` are two frames, not one renamed.
fn other_frame(a: &str, b: &str) -> bool {
    let split = |name: &str| {
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem).to_string();
        let at = stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        (stem[..at].to_string(), stem[at..].to_string())
    };
    let ((prefix_a, n_a), (prefix_b, n_b)) = (split(a), split(b));
    prefix_a == prefix_b && !n_a.is_empty() && n_a.len() == n_b.len() && n_a != n_b
}

/// What a held file is.
#[derive(Clone, Copy, PartialEq)]
enum Fate {
    Open,
    /// The known photo of this index.
    Is(usize),
    /// None the catalog has, or more than one fits.
    New,
    /// The storage didn't say whether the photo's old file is gone: the next read tells.
    Later,
}

/// The files that may be photos the catalog has (spec §7), one to one or not at all:
/// 1. moved here: the name, size and capture time of one photo of another event, its file gone (or
///    another photo's file there now, when that event's folder took the name of another);
/// 2. renamed: the size, capture time and camera of one missing photo of any event, its file gone;
/// 3. a copy: a photo of this event is there under its other name (or the same), so it is left out;
/// 4. new.
///
/// False when stopped.
fn settle(
    library: &Mutex<Library>,
    event: EventId,
    held: &[Fresh],
    asks: &Asks,
    report: &mut ReadReport,
) -> Result<bool> {
    if held.is_empty() {
        return Ok(true);
    }
    let known = library.lock().unwrap().photos_of_sizes(&held.iter().map(|h| h.photo.size).collect())?;
    let mut by_shot: HashMap<(u64, i64), Vec<usize>> = HashMap::new();
    for (k, p) in known.iter().enumerate() {
        if let Some(ms) = p.captured_ms {
            by_shot.entry((p.size, ms)).or_default().push(k);
        }
    }
    // The photos of the file's size and capture time.
    let fits = |h: &Fresh| -> &[usize] {
        h.captured_ms().and_then(|ms| by_shot.get(&(h.photo.size, ms))).map_or(&[], Vec::as_slice)
    };
    let moved_here = |h: &Fresh, k: usize| {
        let p = &known[k];
        p.event != event && file_key(&p.path) == file_key(&h.file.path)
    };
    let renamed = |h: &Fresh, k: usize| {
        let (p, bare) = (&known[k], found::bare_name(&known[k].path));
        p.missing
            && p.camera.is_some()
            && p.camera == h.photo.camera
            && !other_frame(&bare, &found::bare_name(&h.file.path))
            // Another photo of that very instant: the time doesn't say which one it is.
            && fits(h).iter().all(|&o| found::bare_name(&known[o].path) == bare)
    };

    // Their old places, asked without the catalog's lock.
    let asked: BTreeSet<usize> = held
        .iter()
        .flat_map(|h| fits(h).iter().copied().filter(|&k| moved_here(h, k) || renamed(h, k)).collect::<Vec<_>>())
        .collect();
    let left = |p: &KnownPhoto| match asks.gone(&p.path) {
        Some(false) => replaced(p).ok(),
        gone => gone,
    };
    let gone: HashMap<usize, Option<bool>> =
        asked.iter().map(|&k| (k, left(&known[k]))).filter(|(_, g)| *g != Some(false)).collect();
    let owners: BTreeSet<EventId> = gone.keys().map(|k| known[*k].event).filter(|e| *e != event).collect();
    let waiting = Waiting::of(library, &owners, held.iter().map(|h| h.file.path.as_path()), asks)?;

    let mut fates = vec![Fate::Open; held.len()];
    let mut taken: HashSet<usize> = HashSet::new();
    for step in [&moved_here as &dyn Fn(&Fresh, usize) -> bool, &renamed] {
        let photos: Vec<Vec<usize>> = held
            .iter()
            .map(|h| {
                let open = |k: &usize| gone.contains_key(k) && !taken.contains(k) && step(h, *k);
                fits(h).iter().copied().filter(open).collect()
            })
            .collect();
        // How many files not settled fit each photo.
        let mut claims: HashMap<usize, usize> = HashMap::new();
        for (photos, fate) in photos.iter().zip(&fates) {
            if !matches!(fate, Fate::Is(_)) {
                photos.iter().for_each(|k| *claims.entry(*k).or_default() += 1);
            }
        }
        for (j, photos) in photos.iter().enumerate() {
            if fates[j] != Fate::Open || photos.is_empty() {
                continue;
            }
            fates[j] = match photos.as_slice() {
                _ if photos.iter().any(|k| gone[k].is_none()) => Fate::Later,
                [k] if claims[k] == 1 && !waiting.holds(known[*k].event, &held[j].file.path) => {
                    taken.insert(*k);
                    Fate::Is(*k)
                }
                _ => Fate::New,
            };
        }
    }

    let mut later: HashSet<Shot> =
        held.iter().zip(&fates).filter(|(_, f)| **f == Fate::Later).filter_map(|(h, _)| h.shot()).collect();
    report.unreadable += fates.iter().filter(|f| **f == Fate::Later).count();
    let same: Vec<(&Fresh, &KnownPhoto)> = held
        .iter()
        .zip(&fates)
        .filter_map(|(h, f)| if let Fate::Is(k) = f { Some((h, &known[*k])) } else { None })
        .collect();
    for batch in same.chunks(BATCH) {
        let lib = library.lock().unwrap();
        if !(asks.keep_going)() {
            return Ok(false);
        }
        // A photo's path and what its folder makes of its decision are written together.
        lib.in_one(|| {
            for (h, p) in batch {
                // Changed since it was looked at (its own event read, a move made in the app): the next
                // read tells.
                if lib.known_photo(p.id)?.as_ref() != Some(*p) || lib.has_photo_at(&h.file.path)? {
                    later.extend(h.shot());
                    report.unreadable += 1;
                    continue;
                }
                let now = location_of(h.file);
                if p.event == event {
                    lib.relocate_photo(p.id, &h.file.path, now)?;
                    report.renamed += 1;
                } else {
                    lib.move_photo_here(p.id, event, &h.file.path, now)?;
                    report.from_events += 1;
                    report.left.insert(p.event);
                }
                report.regroup = true;
                // Out of a rejects folder, `start` is what the sidecar says (`start_of`). The two counts
                // of rejects are those of `moved`.
                let mut followed = ReadReport::default();
                follow_folder(&lib, p.id, p.location, now, h.start.as_ref(), &mut followed)?;
                report.conflicts += followed.conflicts;
                report.folder_changes += followed.folder_changes;
                report.taken_out += followed.taken_out;
            }
            Ok(())
        })?;
    }

    let here: HashSet<Shot> = library
        .lock()
        .unwrap()
        .known_photos(event)?
        .iter()
        .filter(|p| !p.missing)
        .filter_map(|p| Some((found::bare_name(&p.path), p.size, p.captured_ms?)))
        .collect();
    let mut new = Vec::new();
    for (h, fate) in held.iter().zip(&fates) {
        if !matches!(fate, Fate::Open | Fate::New) {
            continue;
        }
        match h.shot() {
            Some(shot) if here.contains(&shot) => report.copies += 1,
            // The other name of one that waits for the next read: it may be a copy then.
            Some(shot) if later.contains(&shot) => report.unreadable += 1,
            _ => new.push(h),
        }
    }
    add_new(library, &new, asks, report)
}

/// The clips of `clips` the files of `rows` are, one to one: the same name and size, the same capture time
/// when both have a sidecar (without one a clip's time is its file's, which is no capture time), the
/// clip's old file really gone. A rejects folder is never walked, so a clip there isn't listed either, and
/// one still at its place (a copy was made) is no other's old place. The NAS is asked without the
/// catalog's lock.
fn same_clips(
    rows: &[(&pickadee_ingest::found_clips::FoundClip, pickadee_ingest::found_clips::FoundClipFacts)],
    clips: &[pickadee_library::Video],
    asks: &Asks,
) -> Vec<Fate> {
    let same = |row: usize, k: usize| {
        let ((c, f), v) = (&rows[row], &clips[k]);
        let both_timed = c.sidecar.is_some() && v.sidecar.is_some();
        v.size == f.size && file_key(&v.path) == file_key(&c.path) && (!both_timed || v.captured_ms == f.captured_ms)
    };
    let away: HashMap<usize, Option<bool>> = (0..clips.len())
        .filter(|&k| (0..rows.len()).any(|row| same(row, k)))
        .map(|k| (k, asks.gone(&clips[k].path)))
        .filter(|(_, gone)| *gone != Some(false))
        .collect();
    (0..rows.len())
        .map(|row| {
            let fits: Vec<usize> = away.keys().copied().filter(|&k| same(row, k)).collect();
            match fits.as_slice() {
                _ if fits.iter().any(|k| away[k].is_none()) => Fate::Later,
                [k] if (0..rows.len()).filter(|&row| same(row, *k)).count() == 1 => Fate::Is(*k),
                _ => Fate::New,
            }
        })
        .collect()
}

/// The event folder's clips (video review design, §2), after its photos: known ones are found by path, and
/// new ones are added. A new one that is a clip of this event whose file is gone (its subfolder renamed, or
/// moved by hand, say back out of `_Rejects\Video`), or a clip of another event, keeps its row (spec
/// 2026-12-14 §7, `same_clips`). Found clips whose file is nowhere are marked missing, and back again when it
/// returns. `clips` were listed by the caller before anything changed, without the catalog's lock, and leave
/// out the clips of subfolders made events of their own. False when `keep_going` stopped it.
fn read_clips(
    library: &Mutex<Library>,
    event: EventId,
    clips: &[pickadee_ingest::found_clips::FoundClip],
    asks: &Asks,
    report: &mut ReadReport,
) -> Result<bool> {
    let listed: HashSet<String> = clips.iter().map(|c| lower(&c.path)).collect();
    // The event's clips the walk no longer lists, and the files no event has as a clip.
    let (vanished, unknown) = {
        let lib = library.lock().unwrap();
        if !(asks.keep_going)() {
            return Ok(false);
        }
        // Those another event has at their very path, as `take_from_others` does photos.
        let (own, folder) = (lib.video_paths(event)?, lib.event(event)?.folder);
        for c in clips.iter().filter(|c| !own.contains_key(&c.path)) {
            let Some(id) = lib.video_by_path(&c.path)? else { continue };
            let v = lib.video(id)?;
            if v.event != event && !holds(&lib, v.event, &folder, &c.path)? {
                lib.move_video_here(id, event, &v.path, v.location, c.proxy.as_deref(), c.sidecar.as_deref())?;
                report.videos_moved += 1;
            }
        }
        let mut vanished = Vec::new();
        for (path, (id, origin, missing)) in lib.video_paths(event)? {
            if !listed.contains(&lower(&path)) {
                vanished.push(lib.video(id)?);
            } else if missing && origin == Origin::Found {
                lib.set_video_missing(id, false)?;
                report.videos_returned += 1;
            }
        }
        vanished.sort_by_key(|v| v.id.0);
        // A path is registered once, in any event: a clash never fails the read.
        let known = lib.all_video_paths()?;
        (vanished, clips.iter().filter(|c| !known.contains(&lower(&c.path))).collect::<Vec<_>>())
    };
    let mut rows = Vec::new();
    for c in unknown {
        match pickadee_ingest::found_clips::read_clip(c) {
            Ok(f) => rows.push((c, f)),
            Err(_) => report.unreadable += 1,
        }
    }

    // This event's own clips first, then those of other events that are here now.
    let mut here = Vec::new();
    let mut open = Vec::new();
    for (row, fate) in rows.iter().zip(same_clips(&rows, &vanished, asks)) {
        match fate {
            Fate::Is(k) => here.push((row.0, vanished[k].clone())),
            Fate::Later => report.unreadable += 1,
            Fate::Open | Fate::New => open.push(row.clone()),
        }
    }
    let others: Vec<pickadee_library::Video> = {
        let mut all = library.lock().unwrap().videos_of_sizes(&open.iter().map(|(_, f)| f.size).collect())?;
        all.retain(|v| v.event != event);
        all
    };
    let fates = same_clips(&open, &others, asks);
    let owners: BTreeSet<EventId> =
        fates.iter().filter_map(|f| if let Fate::Is(k) = f { Some(others[*k].event) } else { None }).collect();
    let waiting = Waiting::of(library, &owners, open.iter().map(|(c, _)| c.path.as_path()), asks)?;
    let mut new = Vec::new();
    for ((c, f), fate) in open.iter().zip(fates) {
        match fate {
            Fate::Is(k) if !waiting.holds(others[k].event, &c.path) => here.push((*c, others[k].clone())),
            Fate::Later => report.unreadable += 1,
            _ => new.push((*c, f)),
        }
    }

    // All in one transaction, so a read of a big folder takes the catalog's lock once.
    let added: Vec<_> = new
        .into_iter()
        .map(|(c, f)| {
            let v = pickadee_library::NewVideo {
                event,
                path: c.path.clone(),
                original_name: c.path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string(),
                captured: f.capture.map(|t| t.local),
                // The rule an imported clip's start follows, so the two sort alike.
                captured_ms: f.captured_ms,
                camera: f.camera.clone(),
                lens: f.lens.clone(),
                duration_ms: f.duration_ms,
                size: f.size,
                xxh64: 0,
                proxy: c.proxy.clone(),
                sidecar: c.sidecar.clone(),
            };
            (v, c.thumb.clone())
        })
        .collect();
    let lib = library.lock().unwrap();
    if !(asks.keep_going)() {
        return Ok(false);
    }
    // Looked at under the lock: another read may have placed one meanwhile.
    let placed = lib.all_video_paths()?;
    lib.in_one(|| {
        let mut followed = HashSet::new();
        for (c, v) in here {
            followed.insert(v.id);
            let now = lib.video(v.id)?;
            if (&now.path, now.event) != (&v.path, v.event) || placed.contains(&lower(&c.path)) {
                report.unreadable += 1;
                continue;
            }
            lib.move_video_here(v.id, event, &c.path, Location::Event, c.proxy.as_deref(), c.sidecar.as_deref())?;
            report.videos_moved += 1;
        }
        // Pickadee's own clips follow Pickadee's moves, never the walk.
        for v in vanished.iter().filter(|v| v.origin == Origin::Found && !v.missing && !followed.contains(&v.id)) {
            lib.set_video_missing(v.id, true)?;
            report.videos_missing += 1;
        }
        Ok(())
    })?;
    let added: Vec<_> = added.into_iter().filter(|(v, _)| !placed.contains(&lower(&v.path))).collect();
    lib.add_found_videos(&added)?;
    report.videos_added += added.len();
    Ok(true)
}

fn set_status<R: Runtime>(app: &AppHandle<R>, change: impl FnOnce(&mut NasStatus)) {
    let state = app.state::<AppState>();
    let status = {
        let mut s = state.nas.status.lock().unwrap();
        change(&mut s);
        s.clone()
    };
    let _ = app.emit("nas-scan", status);
}

fn found_count(lib: &Library) -> usize {
    lib.shown_events().map(|e| e.iter().filter(|e| e.origin == Origin::Found).count()).unwrap_or(0)
}

#[derive(Clone, Serialize)]
struct Analysed {
    event: i64,
    photo: i64,
}

pub fn run<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || {
        let mut last_find: Option<Instant> = None;
        let mut round: Vec<EventId> = Vec::new();
        // Events read in this round: the progress line counts on through a 10-minute look.
        let mut done_in_round = 0usize;
        // The last look is to be done again once the import that runs is over.
        let mut again = false;
        // When the next look is due, after one that saw an event gone for the first time.
        let mut soon: Option<Instant> = None;
        // A look is asked for (`NasState::glance`).
        let mut glance = false;
        loop {
            let state = app.state::<AppState>();
            // During the first run the library isn't chosen yet: nothing is looked for until it
            // ends (plan shell-a), which rings. Checked under the bell's lock, so that ring can't
            // come between the check and the wait.
            if state.first_run.load(Ordering::SeqCst) {
                let w = state.nas.wake.lock().unwrap();
                if state.first_run.load(Ordering::SeqCst) {
                    let _ = state.nas.bell.wait_timeout(w, Duration::from_secs(1));
                }
                continue;
            }
            let (look_again, front) = {
                let mut w = state.nas.wake.lock().unwrap();
                glance |= std::mem::take(&mut w.glance);
                (std::mem::take(&mut w.look_again), std::mem::take(&mut w.front))
            };
            // The NAS doesn't answer (storage.rs): nothing is looked for or read, which would only
            // wait on the share. Home says so; the NAS coming back rings Look again.
            if state.storage.offline() {
                round.clear();
                (done_in_round, glance) = (0, false);
                if !state.nas.status.lock().unwrap().offline {
                    storage_away(&app);
                }
                let w = state.nas.wake.lock().unwrap();
                if !w.look_again && !w.glance && w.front.is_empty() {
                    let _ = state.nas.bell.wait_timeout(w, crate::storage::AWAY_WAIT);
                }
                continue;
            }
            let import_over = again && !state.cards.importing();
            let gone_twice = soon.is_some_and(|t| Instant::now() >= t);
            let glanced = glance && soon.is_none() && !state.cards.importing();
            let due = last_find.is_none_or(|t| t.elapsed() >= FIND_EVERY);
            if look_again || import_over || gone_twice || glanced || due {
                // A whole round at start and on Look again; in between only new folders.
                let whole = look_again || last_find.is_none();
                (again, soon, glance) = (false, None, false);
                last_find = Some(Instant::now());
                set_status(&app, |s| s.looking = true);
                let root = state.config.lock().unwrap().library.clone();
                match look(&state.library, &root, &state.nas, &|| !state.cards.importing()) {
                    Ok(look) => {
                        again = look.again;
                        soon = look.soon.then(|| Instant::now() + GONE_WAIT);
                        *state.nas.away.lock().unwrap() = look.away.clone();
                        // A folder seen again as an event joined the one it was: its photos may have other
                        // ids there.
                        look.relinked.iter().for_each(|e| tell_screens(&app, *e, &BTreeSet::new()));
                        let lib = state.library.lock().unwrap();
                        round = next_round(&lib, &look, &round, whole).unwrap_or_default();
                        // A whole round starts counting again; the 10-minute look keeps the round going on.
                        if whole || round.is_empty() {
                            done_in_round = 0;
                        }
                        let n = found_count(&lib);
                        drop(lib);
                        set_status(&app, |s| {
                            (s.looking, s.offline, s.found) = (false, false, n);
                            (s.events_left, s.events_total) = (round.len(), done_in_round + round.len());
                        });
                    }
                    Err(_) => {
                        round.clear();
                        done_in_round = 0;
                        let n = found_count(&state.library.lock().unwrap());
                        set_status(&app, |s| {
                            (s.looking, s.offline, s.found, s.reading) = (false, true, n, None);
                            (s.events_left, s.events_total) = (0, 0);
                        });
                    }
                }
            }
            // Opened events go first, read again if they were read already.
            for e in front.into_iter().rev() {
                if state.library.lock().unwrap().event(e).is_ok() {
                    round.retain(|x| *x != e);
                    round.insert(0, e);
                    set_status(&app, |s| (s.events_left, s.events_total) = (round.len(), done_in_round + round.len()));
                }
            }
            let importing = state.cards.importing();
            let next = next_to_read(&state.library.lock().unwrap(), &round, importing);
            if let Some(event) = next {
                set_status(&app, |s| (s.events_left, s.events_total) = (round.len(), done_in_round + round.len()));
                let read = read_one(&app, event);
                round.retain(|x| *x != event);
                if read {
                    done_in_round += 1;
                } else {
                    // An import began, or its folder changes: the event is read again after it.
                    round.push(event);
                }
                set_status(&app, |s| (s.events_left, s.reading) = (round.len(), None));
                continue;
            }
            // Asleep until the next find, Look again or an opened event, or the end of the import the
            // events left wait for. Nothing is being read then, and Home says nothing of it.
            let mut wait = FIND_EVERY.saturating_sub(last_find.map_or(Duration::ZERO, |t| t.elapsed()));
            if again || glance {
                wait = wait.min(IMPORT_WAIT);
            }
            if let Some(t) = soon {
                wait = wait.min(t.saturating_duration_since(Instant::now()));
            }
            if !round.is_empty() {
                wait = wait.min(IMPORT_WAIT);
                if state.nas.status.lock().unwrap().events_left > 0 {
                    set_status(&app, |s| (s.events_left, s.events_total) = (0, 0));
                }
            }
            let w = state.nas.wake.lock().unwrap();
            if !w.look_again && !w.glance && w.front.is_empty() {
                let _ = state.nas.bell.wait_timeout(w, wait.max(Duration::from_secs(1)));
            }
        }
    });
}

/// The screens showing the event, and those its photos came from, read their photos again (`event-read`).
/// The events that are analysed are also told of as when the engine measured a photo.
pub(crate) fn tell_screens<R: Runtime>(app: &AppHandle<R>, event: EventId, left: &BTreeSet<EventId>) {
    let state = app.state::<AppState>();
    for event in left.iter().copied().chain([event]) {
        let _ = app.emit("event-read", serde_json::json!({ "event": event.0 }));
        let photo = {
            let lib = state.library.lock().unwrap();
            if !lib.event(event).is_ok_and(|e| e.analyse) {
                continue;
            }
            lib.photos(event).ok().and_then(|p| p.last().map(|p| p.id.0))
        };
        let _ = app.emit("engine", Analysed { event: event.0, photo: photo.unwrap_or(0) });
    }
}

/// Reads the event in the background; false when it is to be read again, once the import is over or its
/// folder was changed by hand (`NasState::take`).
fn read_one<R: Runtime>(app: &AppHandle<R>, event: EventId) -> bool {
    let state = app.state::<AppState>();
    let Ok(e) = state.library.lock().unwrap().event(event) else { return true };
    if e.missing_at.is_some() || e.hidden_at.is_some() {
        return true;
    }
    let keep_going = || !takes_cards(&e) || !state.cards.importing();
    if !keep_going() {
        return false;
    }
    let name = if e.name.trim().is_empty() { e.first_day.to_string() } else { e.name.clone() };
    let mut progress = |done: usize, total: usize| {
        let reading = Reading { event: event.0, name: name.clone(), done, total };
        set_status(app, |s| s.reading = Some(reading));
    };
    let _reading = state.nas.begin_read(event);
    let keep_going = || keep_going() && !state.nas.wanted.lock().unwrap().contains(&event);
    match read_event(&state.library, event, &mut progress, &keep_going) {
        Ok(r) => {
            if r.changed_event() {
                tell_screens(app, event, &r.left);
            }
            !r.stopped
        }
        Err(_) => {
            // The folder couldn't be listed: offline when the library doesn't answer either (a
            // look of 4 s at most, never the share's own 20 s or more).
            if !crate::storage::recheck(app) {
                set_status(app, |s| s.offline = true);
            }
            true
        }
    }
}

/// The NAS went away (storage.rs): Home says it isn't reachable at once, not at the next look for
/// events, and nothing shows as being read.
pub fn storage_away<R: Runtime>(app: &AppHandle<R>) {
    set_status(app, |s| (s.offline, s.looking, s.reading, s.events_left, s.events_total) = (true, false, None, 0, 0));
}

/// The NAS answers again after it was away: its events are looked for again, a whole round, which
/// clears Home's line. At start it answering is no news: the first round runs anyway.
pub fn storage_back<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    if state.nas.status.lock().unwrap().offline {
        state.nas.look_again();
    }
}

/// Home's "Look again": the library's folders are listed again now and every found event read.
#[tauri::command]
pub fn look_again(state: State<'_, AppState>) {
    state.nas.look_again();
}

/// The first run's check of the library folder it shows (plan shell-a): how many event folders
/// its top level has, off the main thread, 15 s at most.
#[tauri::command]
pub async fn probe_library(path: String) -> Result<LibraryProbe, String> {
    let root = PathBuf::from(path);
    tauri::async_runtime::spawn_blocking(move || probe_within(PROBE_TIMEOUT, move || probe(&root)))
        .await
        .map_err(|e| e.to_string())
}

/// The NAS's status, for Home when it opens.
#[tauri::command]
pub fn nas_status(state: State<'_, AppState>) -> NasStatus {
    state.nas.status.lock().unwrap().clone()
}

/// An event is opened (in Cull): a found one is analysed from now on.
pub fn open_with(library: &Mutex<Library>, event: EventId) -> Result<()> {
    let lib = library.lock().unwrap();
    let e = lib.event(event)?;
    if e.origin == Origin::Found && !e.analyse {
        lib.set_event_analyse(event, true)?;
    }
    Ok(())
}

#[tauri::command]
pub fn open_event(state: State<'_, AppState>, event: i64) -> Result<(), String> {
    open_with(&state.library, EventId(event)).map_err(|e| format!("{e:#}"))?;
    // Its files may have been deleted or moved since the last read.
    state.nas.read_first(EventId(event));
    state.packs.opened(event);
    Ok(())
}

/// Why an event can't be rescanned: its folder isn't made yet, a found event's folder
/// is gone, a folder can't be reached, a card is being imported.
pub const RESCAN_EMPTY: &str = "This event has no photos and no folder yet: there is nothing to rescan.";
pub const RESCAN_MISSING: &str = "This event's folder isn't in the library any more: there is nothing to rescan.";
pub const RESCAN_OFFLINE: &str = "The event's folder can't be reached (is its drive connected?). Nothing was changed.";
pub const RESCAN_IMPORTING: &str = "An import is running: rescan once it is done.";

/// "Rescan folders" on an event's header: its folder is listed again and the catalog follows it
/// (`read_event`), for found events and Pickadee's own alike. Refused for an event whose folder isn't
/// made yet, a found event whose folder is gone, a folder that can't be reached, and while `keep_going` says
/// no (nothing changes then). An import that begins meanwhile stops it with what it has written.
pub fn rescan(library: &Mutex<Library>, event: EventId, keep_going: &dyn Fn() -> bool) -> Result<ReadReport> {
    let (folder, empty) = {
        let lib = library.lock().unwrap();
        let e = lib.event(event)?;
        if e.missing_at.is_some() {
            anyhow::bail!(RESCAN_MISSING);
        }
        (e.folder, e.origin == Origin::Imported && !lib.has_media(event)?)
    };
    // Asked without the catalog's lock: an offline NAS can take a while to say so.
    if !folder.is_dir() {
        anyhow::bail!(if empty { RESCAN_EMPTY } else { RESCAN_OFFLINE });
    }
    if !keep_going() {
        anyhow::bail!(RESCAN_IMPORTING);
    }
    let report = read_event(library, event, &mut |_, _| {}, keep_going)
        .map_err(|e| if folder.is_dir() { e } else { anyhow::anyhow!(RESCAN_OFFLINE) })?;
    if report.stopped {
        anyhow::bail!(RESCAN_IMPORTING);
    }
    Ok(report)
}

/// The event header's "Rescan folders": off the main thread, after any read of the event already
/// running. Returns what changed; the engine hears of new photos as after a background read.
#[tauri::command]
pub async fn rescan_event(app: AppHandle, event: i64) -> Result<ReadReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let id = EventId(event);
        // The NAS doesn't answer (storage.rs): said at once, not after the share gives up.
        let e = state.library.lock().unwrap().event(id).map_err(|e| format!("{e:#}"))?;
        if crate::storage::away(&state, &e.folder) {
            return Err(RESCAN_OFFLINE.to_string());
        }
        let keep_going = || !takes_cards(&e) || !state.cards.importing();
        let read = {
            let _reading = state.nas.begin_read(id);
            rescan(&state.library, id, &keep_going).map_err(|e| format!("{e:#}"))
        };
        match &read {
            Ok(r) if r.brought_photos() => tell_screens(&app, id, &r.left),
            // Stopped on its way: it may have added some.
            Err(e) if e == RESCAN_IMPORTING => tell_screens(&app, id, &BTreeSet::new()),
            _ => {}
        }
        read
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use pickadee_ingest::testkit::{synth_jpeg, synth_raw, write};
    use std::sync::atomic::Ordering::SeqCst;

    const LIGHTROOM: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/"
   xmp:CreatorTool="Adobe Photoshop Lightroom Classic 13.0 (Windows)"
   xmp:Rating="4">
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;

    pub(crate) fn day(y: i32, m: u32, d: u32) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    /// A small NAS: two found folders, a skipped one, Pickadee's own event and
    /// one with no photo.
    fn nas() -> (tempfile::TempDir, Mutex<Library>) {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        let raw = |at: &str| synth_raw(at, "000", 600, 200);
        write(r, "2025-04_RajaAmpat/DSC00001.ARW", &raw("2025:04:05 07:10:00"));
        write(r, "2025-04_RajaAmpat/DSC00001.xmp", LIGHTROOM.as_bytes());
        write(r, "2025-04_RajaAmpat/DSC00002.ARW", &raw("2025:04:05 07:10:01"));
        write(r, "2025-04_RajaAmpat/DSC00002.JPG", &synth_jpeg("2025:04:05 07:10:01", "000"));
        write(r, "2025-04_RajaAmpat/others/DSC00003.ARW", &raw("2025:04:07 16:00:00"));
        write(r, "2024_Pyrenees/_app_rejected/DSC00009.ARW", &raw("2024:06:01 09:00:00"));
        write(r, "2024_Pyrenees/CLIP/C0001.MP4", b"video");
        write(r, "2024_Pyrenees/THMBNL/C0001.JPG", &synth_jpeg("2024:06:01 09:00:00", "000"));
        write(r, "2024_Pyrenees/DSC00010-DxO_DeepPRIME XD3.dng", &raw("2024:06:01 09:00:00"));
        write(r, "_scratch/DSC1.ARW", &raw("2024:06:01 09:00:00"));
        write(r, "2026-05-23_Mangrove egrets/2026-05-23_094305_DSC03933.ARW", &raw("2026:05:23 09:43:05"));
        write(r, "loose file.txt", b"not a folder");
        let lib = Library::open_in_memory().unwrap();
        lib.create_event("Mangrove egrets", &r.join("2026-05-23_Mangrove egrets"), day(2026, 5, 23), day(2026, 5, 23))
            .unwrap();
        let reserved = r.join("2026-11-10_Le Teich");
        lib.create_event("Le Teich", &reserved, day(2026, 11, 10), day(2026, 11, 10)).unwrap();
        // The user made the folder by hand: it stays that event's.
        std::fs::create_dir_all(&reserved).unwrap();
        (root, Mutex::new(lib))
    }

    fn by_name(lib: &Library, name: &str) -> pickadee_library::Event {
        lib.events().unwrap().into_iter().find(|e| e.name == name).unwrap()
    }

    #[test]
    fn finds_the_users_folders_and_reads_their_photos() {
        let (root, library) = nas();
        let present = find(&library, root.path()).unwrap();
        let lib = library.lock().unwrap();
        let names: Vec<String> = present.iter().map(|e| lib.event(*e).unwrap().name).collect();
        assert_eq!(names.len(), 4, "{names:?}");
        let raja = by_name(&lib, "RajaAmpat");
        assert_eq!((raja.origin, raja.writes, raja.analyse), (Origin::Found, false, false));
        assert_eq!(raja.first_day, day(2025, 4, 1));
        let pyrenees = by_name(&lib, "Pyrenees");
        assert_eq!(pyrenees.first_day, day(2024, 1, 1));
        assert_eq!(lib.events().unwrap().len(), 4, "Pickadee's events stay as they were; _scratch is skipped");
        assert_eq!(reading_order(&lib, &present).unwrap()[..2], [raja.id, pyrenees.id], "newest first");
        drop(lib);
        assert_eq!(find(&library, root.path()).unwrap().len(), 4, "found once");

        let mut seen = Vec::new();
        let r = read_event(&library, raja.id, &mut |d, t| seen.push((d, t)), GO).unwrap();
        assert_eq!((r.added, r.from_sidecars, r.missing), (3, 1, 0));
        assert_eq!(seen, vec![(0, 3), (3, 3)]);
        let lib = library.lock().unwrap();
        let photos = lib.photos(raja.id).unwrap();
        assert_eq!(
            photos.iter().map(|p| p.original_name.as_str()).collect::<Vec<_>>(),
            ["DSC00001.ARW", "DSC00002.ARW", "DSC00003.ARW"]
        );
        let rated = lib.decision(photos[0].id).unwrap();
        assert_eq!((rated.verdict, rated.stars), (Verdict::Keep, 4), "from the Lightroom sidecar");
        let raja = lib.event(raja.id).unwrap();
        assert_eq!((raja.first_day, raja.last_day), (day(2025, 4, 5), day(2025, 4, 7)), "the shoot days");
        assert!(raja.read_at.is_some());
        assert_eq!(lib.bursts(raja.id).unwrap().len(), 2);
        assert_eq!(lib.pending_sidecars().unwrap().len(), 0);
        drop(lib);

        read_event(&library, pyrenees.id, &mut |_, _| {}, GO).unwrap();
        let lib = library.lock().unwrap();
        let photos = lib.photos(pyrenees.id).unwrap();
        assert_eq!(photos.len(), 1, "no video, no DxO output");
        assert_eq!(photos[0].location, Location::Rejects);
        assert_eq!(lib.decision(photos[0].id).unwrap().verdict, Verdict::Reject);
        assert_eq!(lib.event_counts(pyrenees.id).unwrap().rejects_moved, 1);
    }

    #[test]
    fn a_reread_adds_new_files_marks_vanished_ones_and_a_failed_listing_changes_nothing() {
        let (root, library) = nas();
        find(&library, root.path()).unwrap();
        let raja = by_name(&library.lock().unwrap(), "RajaAmpat").id;
        read_event(&library, raja, &mut |_, _| {}, GO).unwrap();
        // A file the catalog has that the folder no longer does (moved away by the user).
        let ghost = root.path().join("2025-04_RajaAmpat").join("DSC00099.ARW");
        let ghost_id = library
            .lock()
            .unwrap()
            .add_found_photo(
                &pickadee_library::NewPhoto::new(raja, ghost.clone(), "DSC00099.ARW", 1, 0),
                Location::Event,
                None,
            )
            .unwrap();
        write(root.path(), "2025-04_RajaAmpat/DSC00004.ARW", &synth_raw("2025:04:08 07:00:00", "000", 600, 200));
        let r = read_event(&library, raja, &mut |_, _| {}, GO).unwrap();
        assert_eq!((r.added, r.missing, r.returned, r.moved), (1, 1, 0, 0));
        let lib = library.lock().unwrap();
        assert_eq!(lib.photos(raja).unwrap().len(), 4);
        assert_eq!(lib.found_photo_paths(raja).unwrap()[&ghost], (ghost_id, true), "kept, marked missing");
        drop(lib);
        write(root.path(), "2025-04_RajaAmpat/DSC00099.ARW", &synth_raw("2025:04:08 07:00:01", "000", 600, 200));
        let r = read_event(&library, raja, &mut |_, _| {}, GO).unwrap();
        assert_eq!((r.added, r.returned), (0, 1), "back again");

        // A folder that can't be listed: an error, and nothing changes.
        let gone = library
            .lock()
            .unwrap()
            .create_found_event(&root.path().join("not there"), "not there", day(2020, 1, 1), day(2020, 1, 1))
            .unwrap();
        let before = library.lock().unwrap().event(gone).unwrap();
        assert!(read_event(&library, gone, &mut |_, _| {}, GO).is_err());
        assert_eq!(library.lock().unwrap().event(gone).unwrap(), before);
    }

    #[test]
    fn a_found_event_named_by_an_older_pickadee_takes_its_name_again() {
        let (root, library) = nas();
        // Pickadee before 0.25.2 read `2024_04_Maldives` as the year and "04_Maldives" on 1 January.
        let folder = root.path().join("2024_04_Maldives");
        write(root.path(), "2024_04_Maldives/DSC1.JPG", &synth_jpeg("2024:04:12 10:00:00", "000"));
        let old = library
            .lock()
            .unwrap()
            .create_found_event(&folder, "04_Maldives", day(2024, 1, 1), day(2024, 1, 1))
            .unwrap();
        find(&library, root.path()).unwrap();
        let e = library.lock().unwrap().event(old).unwrap();
        assert_eq!(e.name, "Maldives");
        assert_eq!((e.first_day, e.last_day), (day(2024, 4, 1), day(2024, 4, 1)), "not read yet: the name's day");
        // Once read, its days are its photos' and a look again leaves them.
        read_event(&library, old, &mut |_, _| {}, GO).unwrap();
        find(&library, root.path()).unwrap();
        let e = library.lock().unwrap().event(old).unwrap();
        assert_eq!((e.name.as_str(), e.first_day), ("Maldives", day(2024, 4, 12)));
    }

    #[test]
    fn a_gone_folder_is_missing_and_comes_back() {
        let (root, library) = nas();
        find(&library, root.path()).unwrap();
        // An event found earlier whose folder isn't on the NAS any more (renamed by the user).
        let old = root.path().join("Hong Kong 2023");
        let hk = library
            .lock()
            .unwrap()
            .create_found_event(&old, "Hong Kong 2023", day(2023, 3, 1), day(2023, 3, 1))
            .unwrap();
        find(&library, root.path()).unwrap();
        assert!(library.lock().unwrap().event(hk).unwrap().missing_at.is_some());
        write(root.path(), "Hong Kong 2023/DSC1.JPG", &synth_jpeg("2023:03:02 10:00:00", "000"));
        let present = find(&library, root.path()).unwrap();
        assert!(present.contains(&hk));
        assert_eq!(library.lock().unwrap().event(hk).unwrap().missing_at, None);
        // Pickadee's own events never go missing this way, nor do those whose folder isn't made.
        let lib = library.lock().unwrap();
        assert!(lib.events().unwrap().iter().filter(|e| e.origin == Origin::Imported).all(|e| e.missing_at.is_none()));
        drop(lib);

        // An unreachable library changes nothing.
        let before = library.lock().unwrap().events().unwrap();
        assert!(find(&library, &root.path().join("offline")).is_err());
        assert_eq!(library.lock().unwrap().events().unwrap(), before);
    }

    #[test]
    fn a_probe_counts_the_event_folders_at_the_top_and_reads_nothing_else() {
        let (root, _library) = nas();
        // RajaAmpat, Pyrenees, Mangrove egrets and Le Teich's reserved folder; not _scratch, nor
        // the loose file.
        assert_eq!(probe(root.path()), LibraryProbe { reachable: true, folders: 4 });
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(probe(empty.path()), LibraryProbe { reachable: true, folders: 0 });
        assert_eq!(probe(&root.path().join("not there")), LibraryProbe { reachable: false, folders: 0 });
        assert_eq!(
            probe(&root.path().join("loose file.txt")),
            LibraryProbe { reachable: false, folders: 0 },
            "a file is no library"
        );
    }

    #[test]
    fn a_probe_that_takes_too_long_is_not_reachable() {
        let slow = probe_within(Duration::from_millis(50), || {
            std::thread::sleep(Duration::from_millis(200));
            LibraryProbe { reachable: true, folders: 9 }
        });
        assert_eq!(slow, LibraryProbe { reachable: false, folders: 0 });
        let quick = probe_within(Duration::from_secs(5), || LibraryProbe { reachable: true, folders: 3 });
        assert_eq!(quick, LibraryProbe { reachable: true, folders: 3 });
    }

    #[test]
    fn probes_still_listing_are_capped() {
        // Its own count, so the other probe tests can't fill it.
        static LIVE: AtomicUsize = AtomicUsize::new(0);
        let slow = || {
            std::thread::sleep(Duration::from_millis(400));
            LibraryProbe { reachable: true, folders: 1 }
        };
        // Four listings that hang (a NAS asleep): each gives up after 10 ms, its thread lives on.
        for _ in 0..MAX_PROBES {
            assert_eq!(probe_capped(&LIVE, MAX_PROBES, Duration::from_millis(10), slow), LibraryProbe::default());
        }
        assert_eq!(LIVE.load(SeqCst), MAX_PROBES);
        // A fifth isn't started: not reachable at once.
        let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let r = std::sync::Arc::clone(&ran);
        let started = Instant::now();
        let fifth = probe_capped(&LIVE, MAX_PROBES, Duration::from_secs(5), move || {
            r.store(true, SeqCst);
            LibraryProbe { reachable: true, folders: 2 }
        });
        assert_eq!(fifth, LibraryProbe::default());
        assert!(started.elapsed() < Duration::from_millis(100) && !ran.load(SeqCst), "answered at once, never run");
        // Once they end, probes run again.
        let until = Instant::now() + Duration::from_secs(5);
        while LIVE.load(SeqCst) > 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(LIVE.load(SeqCst), 0, "each thread gives its place back");
        let again =
            probe_capped(&LIVE, MAX_PROBES, Duration::from_secs(5), || LibraryProbe { reachable: true, folders: 2 });
        assert_eq!(again, LibraryProbe { reachable: true, folders: 2 });
    }

    #[test]
    fn opening_a_found_event_analyses_it() {
        let (root, library) = nas();
        find(&library, root.path()).unwrap();
        let raja = by_name(&library.lock().unwrap(), "RajaAmpat").id;
        open_with(&library, raja).unwrap();
        assert!(library.lock().unwrap().event(raja).unwrap().analyse);
        let pickadees = by_name(&library.lock().unwrap(), "Mangrove egrets").id;
        open_with(&library, pickadees).unwrap();
        assert!(library.lock().unwrap().event(pickadees).unwrap().analyse, "Pickadee's own events are analysed anyway");
        let pyrenees = by_name(&library.lock().unwrap(), "Pyrenees");
        assert!(!pyrenees.analyse, "the others aren't");
    }

    // ----- Rescan: renamed subfolders ------------------------------------------------------------

    pub(crate) const ENGINE: &str = "test-engine";

    fn raw(at: &str) -> Vec<u8> {
        synth_raw(at, "000", 600, 200)
    }

    /// The fake NAS with RajaAmpat read: DSC00001 (4★ from Lightroom) and DSC00002 at its root,
    /// DSC00003 and DSC00005 in `others`, each photo with an engine result.
    fn read_raja() -> (tempfile::TempDir, Mutex<Library>, EventId) {
        let (root, library) = nas();
        write(root.path(), "2025-04_RajaAmpat/others/DSC00005.ARW", &raw("2025:04:07 16:00:01"));
        find(&library, root.path()).unwrap();
        let raja = by_name(&library.lock().unwrap(), "RajaAmpat").id;
        read_event(&library, raja, &mut |_, _| {}, GO).unwrap();
        let lib = library.lock().unwrap();
        for p in lib.photos(raja).unwrap() {
            lib.save_engine_result(
                p.id,
                ENGINE,
                &pickadee_library::EngineResult::Done(format!("{{\"photo\":{}}}", p.id.0)),
                None,
            )
            .unwrap();
        }
        drop(lib);
        (root, library, raja)
    }

    /// The event's photos (missing ones too) by their path relative to `folder`, with `/`.
    pub(crate) fn by_rel(lib: &Library, event: EventId) -> std::collections::BTreeMap<String, (pickadee_library::PhotoId, bool)> {
        let folder = lib.event(event).unwrap().folder;
        lib.found_photo_paths(event)
            .unwrap()
            .into_iter()
            .map(|(p, v)| (p.strip_prefix(&folder).unwrap().to_string_lossy().replace('\\', "/"), v))
            .collect()
    }

    /// What the user does in Explorer: a folder or file renamed or moved (never replacing one).
    pub(crate) fn rename(root: &Path, from: &str, to: &str) {
        pickadee_library::fsops::move_no_replace(&root.join(from), &root.join(to)).unwrap();
    }

    #[test]
    fn a_read_finds_clips_marks_them_missing_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("2026-11-24_Bay");
        let clip = folder.join(r"camera\CLIP\C0412.MP4");
        std::fs::create_dir_all(clip.parent().unwrap()).unwrap();
        std::fs::write(&clip, b"clip").unwrap();
        let library = Mutex::new(Library::open_in_memory().unwrap());
        let event = {
            let lib = library.lock().unwrap();
            let d = chrono::NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
            lib.create_found_event(&folder, "Bay", d, d).unwrap()
        };
        let r = read_event(&library, event, &mut |_, _| {}, GO).unwrap();
        assert_eq!(r.videos_added, 1);
        assert_eq!(library.lock().unwrap().video_count(event).unwrap(), 1);
        assert_eq!(read_event(&library, event, &mut |_, _| {}, GO).unwrap().videos_added, 0, "known by path");

        // The user moves it out of the folder and back.
        let away = folder.join(r"camera\C0412.MP4.away");
        pickadee_library::fsops::move_no_replace(&clip, &away).unwrap();
        assert_eq!(read_event(&library, event, &mut |_, _| {}, GO).unwrap().videos_missing, 1);
        assert_eq!(library.lock().unwrap().video_count(event).unwrap(), 0);
        pickadee_library::fsops::move_no_replace(&away, &clip).unwrap();
        assert_eq!(read_event(&library, event, &mut |_, _| {}, GO).unwrap().videos_returned, 1);
    }

    #[test]
    fn a_pickadee_clip_stays_as_it_is_and_one_moved_by_hand_keeps_its_row() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("2026-11-24_Bay");
        let video = folder.join(r"camera\Video");
        let rejects = folder.join(r"camera\_Rejects\Video");
        std::fs::create_dir_all(&video).unwrap();
        std::fs::create_dir_all(&rejects).unwrap();
        let in_rejects = rejects.join("2026-11-24_090000_C0001.MP4");
        std::fs::write(&in_rejects, b"clip").unwrap();
        let library = Mutex::new(Library::open_in_memory().unwrap());
        let (event, id) = {
            let lib = library.lock().unwrap();
            let d = chrono::NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
            let event = lib.create_found_event(&folder, "Bay", d, d).unwrap();
            let id = lib
                .add_video(&pickadee_library::NewVideo {
                    event,
                    path: in_rejects.clone(),
                    original_name: "C0001.MP4".into(),
                    captured: None,
                    captured_ms: Some(1),
                    camera: None,
                    lens: None,
                    duration_ms: None,
                    size: 4,
                    xxh64: 7,
                    proxy: None,
                    sidecar: None,
                })
                .unwrap();
            lib.relocate_video(id, &in_rejects, Location::Rejects, None, None).unwrap();
            assert_eq!(lib.video(id).unwrap().location, Location::Rejects);
            (event, id)
        };
        for _ in 0..2 {
            let r = read_event(&library, event, &mut |_, _| {}, GO).unwrap();
            assert_eq!((r.videos_added, r.videos_missing, r.videos_moved), (0, 0, 0), "{r:?}");
        }
        assert_eq!(library.lock().unwrap().video_count(event).unwrap(), 1);

        // The user takes it back to Video in Explorer: the same row, not a second one.
        let back = video.join("2026-11-24_090000_C0001.MP4");
        pickadee_library::fsops::move_no_replace(&in_rejects, &back).unwrap();
        let r = read_event(&library, event, &mut |_, _| {}, GO).unwrap();
        assert_eq!((r.videos_added, r.videos_moved), (0, 1), "{r:?}");
        let v = library.lock().unwrap().video(id).unwrap();
        assert_eq!((v.path.as_path(), v.location, v.xxh64), (back.as_path(), Location::Event, 7));
        assert_eq!(library.lock().unwrap().videos(event).unwrap().len(), 1);
        let r = read_event(&library, event, &mut |_, _| {}, GO).unwrap();
        assert_eq!((r.videos_added, r.videos_moved, r.videos_missing), (0, 0, 0), "{r:?}");
    }

    #[test]
    fn a_rejected_clip_copied_out_is_a_new_found_clip_not_a_move() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("2026-11-24_Bay");
        let rejects = folder.join(r"camera\_Rejects\Video");
        std::fs::create_dir_all(&rejects).unwrap();
        std::fs::create_dir_all(folder.join(r"camera\Video")).unwrap();
        let in_rejects = rejects.join("2026-11-24_090000_C0001.MP4");
        std::fs::write(&in_rejects, b"clip").unwrap();
        let library = Mutex::new(Library::open_in_memory().unwrap());
        let (event, id) = {
            let lib = library.lock().unwrap();
            let d = chrono::NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
            let event = lib.create_found_event(&folder, "Bay", d, d).unwrap();
            let id = lib
                .add_video(&pickadee_library::NewVideo {
                    event,
                    path: in_rejects.clone(),
                    original_name: "C0001.MP4".into(),
                    captured: None,
                    captured_ms: Some(1),
                    camera: None,
                    lens: None,
                    duration_ms: None,
                    size: 4,
                    xxh64: 7,
                    proxy: None,
                    sidecar: None,
                })
                .unwrap();
            lib.relocate_video(id, &in_rejects, Location::Rejects, None, None).unwrap();
            (event, id)
        };
        let copy = folder.join(r"camera\Video\2026-11-24_090000_C0001.MP4");
        std::fs::copy(&in_rejects, &copy).unwrap();
        let r = read_event(&library, event, &mut |_, _| {}, GO).unwrap();
        assert_eq!((r.videos_added, r.videos_moved), (1, 0), "{r:?}");
        let lib = library.lock().unwrap();
        let v = lib.video(id).unwrap();
        assert_eq!((v.path.as_path(), v.location), (in_rejects.as_path(), Location::Rejects));
        assert_eq!(lib.videos(event).unwrap().len(), 2);
    }

    fn summary(r: &ReadReport) -> [usize; 7] {
        [r.moved, r.to_rejects, r.out_of_rejects, r.added, r.missing, r.returned, r.conflicts]
    }

    #[test]
    fn others_renamed_to_rejects_keeps_the_photos_and_rejects_them() {
        let (root, library, raja) = read_raja();
        let before = by_rel(&library.lock().unwrap(), raja);
        let (others3, others5) = (before["others/DSC00003.ARW"].0, before["others/DSC00005.ARW"].0);
        let bursts_before = {
            let lib = library.lock().unwrap();
            (lib.photo(others3).unwrap().burst, lib.photo(others5).unwrap().burst)
        };
        rename(root.path(), "2025-04_RajaAmpat/others", "2025-04_RajaAmpat/_Rejects");

        let r = rescan(&library, raja, GO).unwrap();
        assert_eq!(summary(&r), [2, 2, 0, 0, 0, 0, 0], "{r:?}");
        let lib = library.lock().unwrap();
        let after = by_rel(&lib, raja);
        assert_eq!(after.len(), 4, "no duplicates: {after:?}");
        assert_eq!(after["_Rejects/DSC00003.ARW"], (others3, false), "the same id, not missing");
        assert_eq!(after["_Rejects/DSC00005.ARW"], (others5, false));
        for id in [others3, others5] {
            let p = lib.photo(id).unwrap();
            assert_eq!(p.location, Location::Rejects);
            assert_eq!(lib.decision(id).unwrap().verdict, Verdict::Reject);
            assert_eq!(lib.last_verdict_change(id).unwrap().map(|a| a.1), Some(pickadee_library::Source::Folder));
            let kept = lib.engine_result(id, ENGINE).unwrap();
            assert_eq!(
                kept,
                Some(pickadee_library::EngineResult::Done(format!("{{\"photo\":{}}}", id.0))),
                "engine result kept"
            );
        }
        assert_eq!(
            (lib.photo(others3).unwrap().burst, lib.photo(others5).unwrap().burst),
            bursts_before,
            "their burst"
        );
        assert!(lib.waiting_for_engine(ENGINE, Some(raja), 10).unwrap().is_empty(), "nothing to analyse again");
        assert_eq!(lib.event_counts(raja).unwrap().rejects_moved, 2);
        drop(lib);
        assert_eq!(summary(&rescan(&library, raja, GO).unwrap()), [0; 7], "a second rescan finds nothing");
    }

    #[test]
    fn rejects_renamed_back_out_take_their_reject_back() {
        let (root, library, raja) = read_raja();
        rename(root.path(), "2025-04_RajaAmpat/others", "2025-04_RajaAmpat/_Rejects");
        rescan(&library, raja, GO).unwrap();
        rename(root.path(), "2025-04_RajaAmpat/_Rejects", "2025-04_RajaAmpat/birds");
        let r = rescan(&library, raja, GO).unwrap();
        assert_eq!(summary(&r), [2, 0, 2, 0, 0, 0, 0], "{r:?}");
        let lib = library.lock().unwrap();
        let after = by_rel(&lib, raja);
        assert_eq!(after.len(), 4);
        let id = after["birds/DSC00003.ARW"].0;
        assert_eq!(lib.photo(id).unwrap().location, Location::Event);
        assert_eq!(lib.decision(id).unwrap().verdict, Verdict::Undecided, "the folder's reject taken back");
        // Logged as the folder's, so it isn't taken for the user's own decision.
        assert_eq!(lib.last_verdict_change(id).unwrap().map(|a| a.1), Some(pickadee_library::Source::Folder));
        assert!(!lib.verdict_set_by_hand(id).unwrap());
        drop(lib);

        // A photo first found in a rejects folder, with a Lightroom sidecar: out of it, what its
        // sidecar says.
        let pyr = root.path().join("2024_Pyrenees");
        std::fs::write(pyr.join("_app_rejected/DSC00009.xmp"), LIGHTROOM).unwrap();
        let pyrenees = by_name(&library.lock().unwrap(), "Pyrenees").id;
        read_event(&library, pyrenees, &mut |_, _| {}, GO).unwrap();
        let id = library.lock().unwrap().photos(pyrenees).unwrap()[0].id;
        assert_eq!(library.lock().unwrap().decision(id).unwrap().verdict, Verdict::Reject, "found in _app_rejected");
        rename(&pyr, "_app_rejected", "keepers");
        let r = rescan(&library, pyrenees, GO).unwrap();
        assert_eq!(summary(&r), [1, 0, 1, 0, 0, 0, 0], "{r:?}");
        let d = library.lock().unwrap().decision(id).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Keep, 4), "the sidecar's 4 stars");
    }

    #[test]
    fn a_keep_set_by_hand_stays_a_keep_in_rejects_and_is_a_conflict() {
        let (root, library, raja) = read_raja();
        let id = by_rel(&library.lock().unwrap(), raja)["others/DSC00003.ARW"].0;
        library.lock().unwrap().decide(id, Change::Stars(5), pickadee_library::Source::User).unwrap();
        rename(root.path(), "2025-04_RajaAmpat/others", "2025-04_RajaAmpat/_Rejects");
        let r = rescan(&library, raja, GO).unwrap();
        assert_eq!(summary(&r), [2, 2, 0, 0, 0, 0, 1], "{r:?}");
        let lib = library.lock().unwrap();
        let d = lib.decision(id).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Keep, 5), "never overridden");
        assert_eq!(lib.photo(id).unwrap().location, Location::Rejects, "it is in the rejects folder all the same");
        assert_eq!(lib.last_verdict_change(id).unwrap().map(|a| a.1), Some(pickadee_library::Source::User));
    }

    /// The open event is told when photos only went, or came back.
    #[test]
    fn a_read_that_only_finds_photos_gone_or_back_changed_the_event() {
        let (root, library, raja) = read_raja();
        let read = || read_event(&library, raja, &mut |_, _| {}, GO).unwrap();
        assert!(!read().changed_event(), "nothing moved");
        rename(root.path(), "2025-04_RajaAmpat/DSC00002.ARW", "DSC00002.ARW");
        let r = read();
        assert!(r.missing == 1 && r.changed_event(), "{r:?}");
        rename(root.path(), "DSC00002.ARW", "2025-04_RajaAmpat/DSC00002.ARW");
        let r = read();
        assert!(r.returned == 1 && r.changed_event(), "{r:?}");
    }

    #[test]
    fn a_new_file_and_a_missing_one() {
        let (root, library, raja) = read_raja();
        let ev = root.path().join("2025-04_RajaAmpat");
        // DSC00002 taken out of the event's folder (with its JPG) by the user.
        rename(root.path(), "2025-04_RajaAmpat/DSC00002.ARW", "DSC00002.ARW");
        rename(root.path(), "2025-04_RajaAmpat/DSC00002.JPG", "DSC00002.JPG");
        write(&ev, "others/DSC00007.ARW", &raw("2025:04:07 16:30:00"));
        let r = rescan(&library, raja, GO).unwrap();
        assert_eq!(summary(&r), [0, 0, 0, 1, 1, 0, 0], "{r:?}");
        let lib = library.lock().unwrap();
        let after = by_rel(&lib, raja);
        assert!(after["DSC00002.ARW"].1, "missing");
        assert!(!after["others/DSC00007.ARW"].1);
        assert_eq!(lib.photos(raja).unwrap().len(), 4);
    }

    #[test]
    fn same_names_in_two_subfolders_are_told_apart_by_their_capture_time() {
        let (root, library) = nas();
        let ev = root.path().join("2025-04_RajaAmpat");
        // Two bodies' DSC00050, same size; and two copies of DSC00060, same time too.
        write(&ev, "others/a/DSC00050.ARW", &raw("2025:04:08 07:00:00"));
        write(&ev, "others/b/DSC00050.ARW", &raw("2025:04:08 09:30:00"));
        write(&ev, "others/a/DSC00060.ARW", &raw("2025:04:08 10:00:00"));
        write(&ev, "others/b/DSC00060.ARW", &raw("2025:04:08 10:00:00"));
        assert_eq!(
            std::fs::metadata(ev.join("others/a/DSC00050.ARW")).unwrap().len(),
            std::fs::metadata(ev.join("others/b/DSC00050.ARW")).unwrap().len()
        );
        find(&library, root.path()).unwrap();
        let raja = by_name(&library.lock().unwrap(), "RajaAmpat").id;
        read_event(&library, raja, &mut |_, _| {}, GO).unwrap();
        let before = by_rel(&library.lock().unwrap(), raja);
        rename(root.path(), "2025-04_RajaAmpat/others", "2025-04_RajaAmpat/_Rejects");

        let r = rescan(&library, raja, GO).unwrap();
        // DSC00003 and the two DSC00050 move; the two identical DSC00060 can't be told apart: they
        // are left missing, and their files come in as new photos.
        assert_eq!(summary(&r), [3, 3, 0, 2, 2, 0, 0], "{r:?}");
        let after = by_rel(&library.lock().unwrap(), raja);
        assert_eq!(after["_Rejects/a/DSC00050.ARW"].0, before["others/a/DSC00050.ARW"].0);
        assert_eq!(after["_Rejects/b/DSC00050.ARW"].0, before["others/b/DSC00050.ARW"].0);
        assert!(after["others/a/DSC00060.ARW"].1 && after["others/b/DSC00060.ARW"].1);
    }

    #[test]
    fn the_background_read_follows_a_renamed_folder_too() {
        let (root, library, raja) = read_raja();
        let ids: Vec<_> = by_rel(&library.lock().unwrap(), raja).values().map(|v| v.0).collect();
        rename(root.path(), "2025-04_RajaAmpat/others", "2025-04_RajaAmpat/_app_rejected");
        // What the background thread runs at start, on Look again and when the event is opened.
        let r = read_event(&library, raja, &mut |_, _| {}, GO).unwrap();
        assert_eq!(summary(&r), [2, 2, 0, 0, 0, 0, 0], "{r:?}");
        let after = by_rel(&library.lock().unwrap(), raja);
        assert_eq!(after.len(), 4);
        assert_eq!(after.values().map(|v| v.0).collect::<Vec<_>>().iter().filter(|i| ids.contains(i)).count(), 4);
        assert!(after.values().all(|v| !v.1), "none missing");
    }

    #[test]
    fn a_rescan_takes_pickadees_own_events_and_refuses_plans_gone_folders_and_an_offline_nas() {
        let (root, library) = nas();
        find(&library, root.path()).unwrap();
        // Pickadee's own event: its folder's photo comes in; a Pickadee event has no read time.
        let pickadees = by_name(&library.lock().unwrap(), "Mangrove egrets").id;
        let r = rescan(&library, pickadees, GO).unwrap();
        assert_eq!(r.added, 1);
        assert_eq!(library.lock().unwrap().event(pickadees).unwrap().read_at, None);
        let err = |e: EventId| rescan(&library, e, GO).unwrap_err().to_string();
        // An empty event's folder isn't there until its card is imported; made by hand, it is read.
        let empty = by_name(&library.lock().unwrap(), "Le Teich").id;
        assert_eq!(rescan(&library, empty, GO).unwrap(), ReadReport::default());
        rename(root.path(), "2026-11-10_Le Teich", "_aside");
        assert_eq!(err(empty), RESCAN_EMPTY);
        rename(root.path(), "_aside", "2026-11-10_Le Teich");
        let gone = library
            .lock()
            .unwrap()
            .create_found_event(&root.path().join("Hong Kong 2023"), "Hong Kong 2023", day(2023, 3, 1), day(2023, 3, 1))
            .unwrap();
        find(&library, root.path()).unwrap();
        assert_eq!(err(gone), RESCAN_MISSING);
        let raja = by_name(&library.lock().unwrap(), "RajaAmpat").id;
        read_event(&library, raja, &mut |_, _| {}, GO).unwrap();
        rename(root.path(), "2025-04_RajaAmpat", "elsewhere");
        let before = by_rel(&library.lock().unwrap(), raja);
        assert_eq!(err(raja), RESCAN_OFFLINE);
        assert_eq!(by_rel(&library.lock().unwrap(), raja), before, "nothing changed");

        // An event whose card held only clips is imported: it rescans.
        let folder = library.lock().unwrap().event(empty).unwrap().folder;
        std::fs::create_dir_all(folder.join("camera").join("Video")).unwrap();
        library
            .lock()
            .unwrap()
            .add_video(&pickadee_library::NewVideo {
                event: empty,
                path: folder.join("camera").join("Video").join("C0001.MP4"),
                original_name: "C0001.MP4".into(),
                captured: None,
                captured_ms: Some(1),
                camera: None,
                lens: None,
                duration_ms: None,
                size: 1,
                xxh64: 1,
                proxy: None,
                sidecar: None,
            })
            .unwrap();
        assert!(rescan(&library, empty, GO).is_ok(), "an event with clips is not refused");
    }

    #[test]
    fn a_second_read_of_an_event_waits_for_the_first() {
        let nas = std::sync::Arc::new(NasState::default());
        let first = nas.begin_read(EventId(1));
        let other = nas.begin_read(EventId(2));
        drop(other);
        let (n, started) = (std::sync::Arc::clone(&nas), Instant::now());
        let waiter = std::thread::spawn(move || {
            let _second = n.begin_read(EventId(1));
            started.elapsed()
        });
        std::thread::sleep(Duration::from_millis(150));
        drop(first);
        assert!(waiter.join().unwrap() >= Duration::from_millis(140));
    }

    #[test]
    fn a_read_of_an_event_that_is_taken_is_told_to_stop() {
        let nas = NasState::default();
        let reading = nas.begin_read(EventId(1));
        let wanted = |event: i64| nas.wanted.lock().unwrap().contains(&EventId(event));
        std::thread::scope(|s| {
            let taken = s.spawn(|| drop(nas.take(EventId(1))));
            while !wanted(1) {
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(!wanted(2) && !taken.is_finished(), "it waits for the read to end");
            drop(reading);
        });
        assert!(!wanted(1), "the next read goes on");
    }

    #[test]
    fn the_window_in_front_has_the_library_looked_at_once_in_30_s() {
        let nas = NasState::default();
        let now = Instant::now();
        let rung = |after: u64| {
            let rang = nas.window_front(now + Duration::from_secs(after));
            let mut wake = nas.wake.lock().unwrap();
            assert!(!wake.look_again, "never a whole round");
            assert_eq!(std::mem::take(&mut wake.glance), rang);
            rang
        };
        assert_eq!([0, 1, 29, 30, 45, 60].map(rung), [true, false, false, true, false, true]);
    }

    // ----- Relinking (spec 2026-12-14 §7 and §8) ---------------------------------------------------

    pub(crate) const GO: &dyn Fn() -> bool = &|| true;

    /// A look while no import runs: the events whose folder is there.
    fn find(library: &Mutex<Library>, root: &Path) -> Result<Vec<EventId>> {
        super::find(library, root, GO).map(|look| look.present)
    }

    /// A library on disk with nothing in it yet, and its catalog.
    pub(crate) fn shelf() -> (tempfile::TempDir, Mutex<Library>) {
        (tempfile::tempdir().unwrap(), Mutex::new(Library::open_in_memory().unwrap()))
    }

    /// An event Pickadee imported, its folder made.
    pub(crate) fn own(root: &Path, library: &Mutex<Library>, folder: &str) -> EventId {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        library.lock().unwrap().create_event(folder, &root.join(folder), day(2026, 11, 1), day(2026, 11, 1)).unwrap()
    }

    pub(crate) fn found_event(root: &Path, library: &Mutex<Library>, folder: &str) -> EventId {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        let lib = library.lock().unwrap();
        lib.create_found_event(&root.join(folder), folder, day(2026, 11, 1), day(2026, 11, 1)).unwrap()
    }

    /// A raw taken at second `s` of a minute, `pad` making its size.
    pub(crate) fn shot(s: u32, pad: usize) -> Vec<u8> {
        synth_raw(&format!("2026:11:15 09:35:{s:02}"), "120", 600, pad)
    }

    /// Reads the event; nothing on disk may change by it.
    pub(crate) fn read(root: &Path, library: &Mutex<Library>, event: EventId) -> ReadReport {
        let before = tree(root);
        let r = read_event(library, event, &mut |_, _| {}, GO).unwrap();
        assert_eq!(tree(root), before, "a read changed something on disk");
        assert!(!r.stopped);
        r
    }

    /// Every file and folder under `root`, with its bytes and modified time.
    pub(crate) fn tree(root: &Path) -> std::collections::BTreeMap<PathBuf, Option<(Vec<u8>, std::time::SystemTime)>> {
        fn walk(dir: &Path, out: &mut std::collections::BTreeMap<PathBuf, Option<(Vec<u8>, std::time::SystemTime)>>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    out.insert(path.clone(), None);
                    walk(&path, out);
                } else {
                    let changed = std::fs::metadata(&path).unwrap().modified().unwrap();
                    out.insert(path.clone(), Some((std::fs::read(&path).unwrap(), changed)));
                }
            }
        }
        let mut out = std::collections::BTreeMap::new();
        walk(root, &mut out);
        out
    }

    pub(crate) fn id_of(library: &Mutex<Library>, event: EventId, rel: &str) -> PhotoId {
        by_rel(&library.lock().unwrap(), event).get(rel).unwrap_or_else(|| panic!("no {rel}")).0
    }

    /// The names under which the event has photos, the missing ones with a `-` before.
    pub(crate) fn names(library: &Mutex<Library>, event: EventId) -> Vec<String> {
        let rows = by_rel(&library.lock().unwrap(), event);
        rows.into_iter().map(|(name, (_, missing))| format!("{}{name}", if missing { "-" } else { "" })).collect()
    }

    /// Gives the photo 4 stars by hand and an engine result.
    pub(crate) fn work_on(library: &Mutex<Library>, photo: PhotoId) {
        let lib = library.lock().unwrap();
        lib.decide(photo, Change::Stars(4), pickadee_library::Source::User).unwrap();
        let facts = pickadee_library::EngineResult::Done(format!("{{\"photo\":{}}}", photo.0));
        lib.save_engine_result(photo, ENGINE, &facts, None).unwrap();
    }

    pub(crate) fn has_work(library: &Mutex<Library>, photo: PhotoId) -> bool {
        let lib = library.lock().unwrap();
        let facts = pickadee_library::EngineResult::Done(format!("{{\"photo\":{}}}", photo.0));
        lib.decision(photo).unwrap().stars == 4 && lib.engine_result(photo, ENGINE).unwrap() == Some(facts)
    }

    /// The event's bursts are those of a regroup, every photo shown in one, and its days its photos'.
    pub(crate) fn in_order(library: &Mutex<Library>, event: EventId) {
        let lib = library.lock().unwrap();
        let bursts = || -> Vec<Vec<PhotoId>> {
            lib.bursts(event).unwrap().iter().map(|b| lib.burst_photos(b.id).unwrap()).collect()
        };
        let (was, days) = (bursts(), lib.event(event).map(|e| (e.first_day, e.last_day)).unwrap());
        assert_eq!(was.iter().map(Vec::len).sum::<usize>(), lib.photos(event).unwrap().len(), "every photo in a burst");
        lib.regroup_bursts(event).unwrap();
        lib.update_event_days(event).unwrap();
        assert_eq!(bursts(), was);
        assert_eq!(lib.event(event).map(|e| (e.first_day, e.last_day)).unwrap(), days);
    }

    #[test]
    fn photos_put_by_hand_into_pickadees_events_show_after_a_round_and_a_look_reads_new_folders_only() {
        let (root, library) = nas();
        let (imported, empty) = {
            let lib = library.lock().unwrap();
            (by_name(&lib, "Mangrove egrets").id, by_name(&lib, "Le Teich").id)
        };
        write(root.path(), "2026-11-10_Le Teich/DSC00001.ARW", &shot(1, 200));
        let present = find(&library, root.path()).unwrap();
        let round = {
            let lib = library.lock().unwrap();
            let round = reading_order(&lib, &due(&lib, present.clone(), &[], true)).unwrap();
            assert_eq!(round[2..], [empty, imported], "after the found ones, newest first");
            assert!(round[..2].iter().all(|e| lib.event(*e).unwrap().origin == Origin::Found));
            round
        };
        for e in &round {
            read(root.path(), &library, *e);
        }
        assert_eq!(names(&library, imported), ["2026-05-23_094305_DSC03933.ARW"]);
        assert_eq!(names(&library, empty), ["DSC00001.ARW"]);
        let lib = library.lock().unwrap();
        assert_eq!(lib.event(empty).unwrap().first_day, day(2026, 11, 15), "on the day of its photos");
        assert!(lib.event(imported).unwrap().read_at.is_none());
        // The look every 10 minutes: only new folders, and what the round still has to read.
        assert_eq!(due(&lib, present.clone(), &[], false), []);
        assert_eq!(due(&lib, present.clone(), &[imported], false), [imported]);
        // Removed from Pickadee: not read at all.
        lib.hide_event(imported).unwrap();
        drop(lib);
        write(root.path(), "2026-12-01_New/DSC1.ARW", &shot(9, 200));
        let present = find(&library, root.path()).unwrap();
        assert!(!present.contains(&imported) && present.contains(&empty));
        let lib = library.lock().unwrap();
        assert_eq!(due(&lib, present, &[], false), [by_name(&lib, "New").id]);
    }

    #[test]
    fn an_event_a_card_may_go_into_waits_for_the_import() {
        let (root, library) = shelf();
        let (imported, found) = (own(root.path(), &library, "Bay"), found_event(root.path(), &library, "Bali"));
        let lib = library.lock().unwrap();
        assert_eq!(next_to_read(&lib, &[imported, found], false), Some(imported));
        assert_eq!(next_to_read(&lib, &[imported, found], true), Some(found));
        assert_eq!(next_to_read(&lib, &[imported], true), None);
        lib.set_event_writes(found, true).unwrap();
        assert_eq!(next_to_read(&lib, &[imported, found], true), None, "a card may join it once it is written to");
    }

    #[test]
    fn photos_moved_to_another_event_keep_all_they_have_whichever_is_read_first() {
        for giver_first in [false, true] {
            let (root, library) = shelf();
            let r = root.path();
            let (from, to) = (own(r, &library, "Bay"), found_event(r, &library, "Bali"));
            for s in 1..=5 {
                write(r, &format!("Bay/camera/DSC0000{s}.ARW"), &shot(s, 200 + s as usize));
            }
            write(r, "Bali/DSC00020.ARW", &synth_raw("2026:11:20 07:00:00", "000", 600, 90));
            read(r, &library, from);
            read(r, &library, to);
            let ids: Vec<_> = [2, 3].map(|s| id_of(&library, from, &format!("camera/DSC0000{s}.ARW"))).into();
            ids.iter().for_each(|id| work_on(&library, *id));
            library.lock().unwrap().mark_step_done(to, Step::Cull).unwrap();
            rename(r, "Bay/camera/DSC00002.ARW", "Bali/DSC00002.ARW");
            std::fs::create_dir_all(r.join("Bali/_Rejects")).unwrap();
            rename(r, "Bay/camera/DSC00003.ARW", "Bali/_Rejects/DSC00003.ARW");

            let got = if giver_first {
                assert_eq!(read(r, &library, from).missing, 2);
                read(r, &library, to)
            } else {
                let got = read(r, &library, to);
                let after = read(r, &library, from);
                assert_eq!((after.missing, after.regroup), (0, false), "nothing left to do");
                got
            };
            assert_eq!((got.from_events, got.added, got.moved), (2, 0, 0), "{got:?}");
            assert_eq!((got.to_rejects, got.conflicts), (0, 1), "{got:?}");
            assert_eq!(got.left, BTreeSet::from([from]));
            assert_eq!(names(&library, to), ["DSC00002.ARW", "DSC00020.ARW", "_Rejects/DSC00003.ARW"]);
            assert_eq!(names(&library, from), ["camera/DSC00001.ARW", "camera/DSC00004.ARW", "camera/DSC00005.ARW"]);
            assert_eq!(
                [id_of(&library, to, "DSC00002.ARW"), id_of(&library, to, "_Rejects/DSC00003.ARW")],
                ids[..],
                "the same rows"
            );
            assert!(ids.iter().all(|id| has_work(&library, *id)), "giver first: {giver_first}");
            assert_eq!(library.lock().unwrap().photo(ids[1]).unwrap().location, Location::Rejects);
            in_order(&library, from);
            in_order(&library, to);
            let lib = library.lock().unwrap();
            assert_eq!(lib.event(to).unwrap().first_day, day(2026, 11, 15));
            assert!(lib.steps_done(to).unwrap().is_empty(), "to cull again");
            drop(lib);
            assert_eq!(read(r, &library, to), ReadReport::default(), "nothing the second time");
        }
    }

    #[test]
    fn a_folders_reject_moved_out_to_another_event_is_what_its_sidecar_says() {
        let (root, library) = shelf();
        let r = root.path();
        let (from, to) = (found_event(r, &library, "Bay"), found_event(r, &library, "Bali"));
        write(r, "Bay/_Rejects/DSC00001.ARW", &shot(1, 200));
        write(r, "Bay/_Rejects/DSC00001.xmp", LIGHTROOM.as_bytes());
        read(r, &library, from);
        let id = id_of(&library, from, "_Rejects/DSC00001.ARW");
        rename(r, "Bay/_Rejects/DSC00001.ARW", "Bali/DSC00001.ARW");
        rename(r, "Bay/_Rejects/DSC00001.xmp", "Bali/DSC00001.xmp");
        assert_eq!(read(r, &library, to).from_events, 1);
        let d = library.lock().unwrap().decision(id).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Keep, 4));
    }

    #[test]
    fn a_copy_in_another_event_is_a_photo_of_its_own() {
        let (root, library) = shelf();
        let r = root.path();
        let (from, to) = (own(r, &library, "Bay"), found_event(r, &library, "Backup"));
        write(r, "Bay/DSC00001.ARW", &shot(1, 200));
        read(r, &library, from);
        let id = id_of(&library, from, "DSC00001.ARW");
        work_on(&library, id);
        write(r, "Backup/DSC00001.ARW", &shot(1, 200));
        let got = read(r, &library, to);
        assert_eq!((got.added, got.from_events, got.copies), (1, 0, 0), "{got:?}");
        assert_eq!(id_of(&library, from, "DSC00001.ARW"), id);
        assert!(has_work(&library, id));
        assert_ne!(id_of(&library, to, "DSC00001.ARW"), id);
        // The first one's file goes: it is missing, and doesn't take the copy's row.
        rename(r, "Bay/DSC00001.ARW", "gone.ARW");
        assert_eq!(read(r, &library, from).missing, 1);
        assert_eq!(read(r, &library, to), ReadReport::default());
    }

    #[test]
    fn two_bodies_photos_of_one_name_and_size_are_told_apart_by_time() {
        let (root, library) = shelf();
        let r = root.path();
        let (a, b, c) = (own(r, &library, "A"), own(r, &library, "B"), own(r, &library, "C"));
        write(r, "A/DSC00050.ARW", &shot(1, 200));
        write(r, "B/DSC00050.ARW", &shot(2, 200));
        for e in [a, b] {
            read(r, &library, e);
        }
        let (in_a, in_b) = (id_of(&library, a, "DSC00050.ARW"), id_of(&library, b, "DSC00050.ARW"));
        // Swapped: each file has the name and size of the photo its new event just lost.
        rename(r, "A/DSC00050.ARW", "swap.ARW");
        rename(r, "B/DSC00050.ARW", "A/x.ARW");
        std::fs::create_dir_all(r.join("A/inner")).unwrap();
        std::fs::create_dir_all(r.join("B/inner")).unwrap();
        rename(r, "A/x.ARW", "A/inner/DSC00050.ARW");
        rename(r, "swap.ARW", "B/inner/DSC00050.ARW");
        for e in [a, b] {
            let got = read(r, &library, e);
            assert_eq!((got.from_events, got.moved, got.added), (1, 0, 0), "{got:?}");
        }
        assert_eq!(id_of(&library, a, "inner/DSC00050.ARW"), in_b, "not the one of its name it lost");
        assert_eq!(id_of(&library, b, "inner/DSC00050.ARW"), in_a);

        // Both into a third event, under two folders.
        std::fs::create_dir_all(r.join("C/one")).unwrap();
        std::fs::create_dir_all(r.join("C/two")).unwrap();
        rename(r, "A/inner/DSC00050.ARW", "C/one/DSC00050.ARW");
        rename(r, "B/inner/DSC00050.ARW", "C/two/DSC00050.ARW");
        assert_eq!(read(r, &library, c).from_events, 2);
        assert_eq!((id_of(&library, c, "one/DSC00050.ARW"), id_of(&library, c, "two/DSC00050.ARW")), (in_b, in_a));
    }

    /// The event as an older Pickadee left it after `others` was renamed: each photo missing under
    /// `others`, and there again under `_Rejects`. Returns the missing rows.
    fn doubled(root: &Path, library: &Mutex<Library>, event: EventId, n: u32) -> Vec<PhotoId> {
        let folder = library.lock().unwrap().event(event).unwrap().folder;
        let name = folder.file_name().unwrap().to_str().unwrap().to_string();
        for s in 1..=n {
            write(&folder, &format!("others/DSC0000{s}.ARW"), &shot(s, 200));
        }
        read(root, library, event);
        let olds: Vec<_> = (1..=n).map(|s| id_of(library, event, &format!("others/DSC0000{s}.ARW"))).collect();
        rename(root, &format!("{name}/others"), &format!("{name}/_Rejects"));
        let lib = library.lock().unwrap();
        for f in found::walk(&folder).unwrap() {
            let fresh = Fresh::read(event, &f).unwrap();
            lib.add_found_photo(&fresh.photo, Location::Rejects, fresh.start.as_ref()).unwrap();
        }
        olds.iter().for_each(|id| lib.set_photo_missing(*id, true).unwrap());
        lib.regroup_bursts(event).unwrap();
        olds
    }

    #[test]
    fn photos_an_old_rename_doubled_are_one_again() {
        let (root, library) = shelf();
        let r = root.path();
        let e = own(r, &library, "Tanzania");
        let olds = doubled(r, &library, e, 4);
        work_on(&library, olds[0]);
        // The fourth's old file is there after all, somewhere the listing doesn't look.
        let kept_apart = r.join("Tanzania/@old/DSC00004.ARW");
        write(r, "Tanzania/@old/DSC00004.ARW", &shot(4, 200));
        library.lock().unwrap().relocate_photo(olds[3], &kept_apart, Location::Event).unwrap();
        library.lock().unwrap().set_photo_missing(olds[3], true).unwrap();

        let got = read(r, &library, e);
        assert_eq!((got.merged, got.added, got.missing, got.moved, got.copies), (3, 0, 0, 0, 0), "{got:?}");
        assert_eq!(
            names(&library, e),
            [
                "-@old/DSC00004.ARW",
                "_Rejects/DSC00001.ARW",
                "_Rejects/DSC00002.ARW",
                "_Rejects/DSC00003.ARW",
                "_Rejects/DSC00004.ARW"
            ]
        );
        assert_eq!(id_of(&library, e, "_Rejects/DSC00001.ARW"), olds[0]);
        assert!(has_work(&library, olds[0]));
        in_order(&library, e);
        assert_eq!(read(r, &library, e), ReadReport::default(), "nothing the second time");
    }

    #[test]
    fn a_time_that_is_only_the_files_makes_no_two_photos_one() {
        let (root, library) = shelf();
        let r = root.path();
        let e = own(r, &library, "Scans");
        write(r, "Scans/a/scan.JPG", b"no capture time in here");
        read(r, &library, e);
        let old = id_of(&library, e, "a/scan.JPG");
        std::fs::create_dir_all(r.join("Scans/b")).unwrap();
        rename(r, "Scans/a/scan.JPG", "Scans/b/scan.JPG");
        {
            let lib = library.lock().unwrap();
            let f = &found::walk(&r.join("Scans")).unwrap()[0];
            lib.add_found_photo(&Fresh::read(e, f).unwrap().photo, Location::Event, None).unwrap();
            lib.set_photo_missing(old, true).unwrap();
            let rows = lib.known_photos(e).unwrap();
            assert_eq!(rows[0].captured_ms, rows[1].captured_ms, "the file's time went with it");
        }
        assert_eq!(read(r, &library, e).merged, 0);
        // Nor is the one photo of an event, moved to another, taken for the file there.
        let (alone, other) = (own(r, &library, "Alone"), own(r, &library, "Other"));
        write(r, "Alone/page.JPG", b"no capture time here either");
        read(r, &library, alone);
        rename(r, "Alone/page.JPG", "Other/page.JPG");
        let got = read(r, &library, other);
        assert_eq!((got.added, got.from_events), (1, 0), "{got:?}");
    }

    #[test]
    fn the_catalog_is_copied_beside_itself_once_before_the_first_merge() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let r = root.path();
        let library = Mutex::new(Library::open(&data.path().join("catalog.sqlite")).unwrap());
        let e = own(r, &library, "Tanzania");
        let olds = doubled(r, &library, e, 2);
        let copies = || {
            let mut names: Vec<String> = std::fs::read_dir(data.path())
                .unwrap()
                .map(|f| f.unwrap().file_name().into_string().unwrap())
                .filter(|n| n.starts_with("catalog-before") && n.ends_with(".sqlite"))
                .collect();
            names.sort();
            names
        };
        let exists = |p: &Path| p.try_exists();
        let merged = |free: u64| {
            let free = move |_: &Path| Ok(free);
            read_with(&library, e, &mut |_, _| {}, &Asks::new(GO, &exists, &free)).unwrap().merged
        };
        // No room for the copy and 1 GB more: nothing is merged, nothing written.
        assert_eq!((merged(COPY_MARGIN), copies()), (0, vec![]));
        assert_eq!(names(&library, e).len(), 4);
        // A file of that name (a copy the app didn't finish) is left as it is.
        write(data.path(), "catalog-before-relink.sqlite", b"half a copy");
        assert_eq!(merged(u64::MAX), 2);
        assert_eq!(copies(), ["catalog-before-relink-2.sqlite", "catalog-before-relink.sqlite"]);
        assert_eq!(std::fs::read(data.path().join("catalog-before-relink.sqlite")).unwrap(), b"half a copy");
        let copy = Library::open(&data.path().join("catalog-before-relink-2.sqlite")).unwrap();
        assert_eq!(copy.known_photos(e).unwrap().len(), 4, "from before the merge");
        assert!(copy.known_photo(olds[0]).unwrap().unwrap().missing);
        // Once: the next merge makes no other copy, room or not.
        let second = own(r, &library, "Kenya");
        doubled(r, &library, second, 1);
        let free = |_: &Path| Ok(0);
        let got = read_with(&library, second, &mut |_, _| {}, &Asks::new(GO, &exists, &free)).unwrap();
        assert_eq!((got.merged, copies().len()), (1, 2));
    }

    #[test]
    fn an_empty_events_folder_with_both_names_takes_the_missing_photos_and_leaves_the_copies_out() {
        let (root, library) = shelf();
        let r = root.path();
        let bay = own(r, &library, "Bay");
        let dated = |s: u32| format!("2026-11-15_0935{s:02}_DSC0000{s}.ARW");
        for s in 1..=4 {
            write(r, &format!("Bay/{}", dated(s)), &shot(s, 200));
        }
        read(r, &library, bay);
        let ids: Vec<_> = (1..=3).map(|s| id_of(&library, bay, &dated(s))).collect();
        ids.iter().for_each(|id| work_on(&library, *id));
        let boo = {
            let lib = library.lock().unwrap();
            lib.create_event("Boo", &r.join("Boo"), day(2026, 11, 15), day(2026, 11, 15)).unwrap()
        };
        assert_eq!(rescan(&library, boo, GO).unwrap_err().to_string(), RESCAN_EMPTY, "no folder yet");
        std::fs::create_dir_all(r.join("Boo")).unwrap();
        for s in 1..=3 {
            rename(r, &format!("Bay/{}", dated(s)), &format!("Boo/{}", dated(s)));
            write(r, &format!("Boo/DSC0000{s}.ARW"), &shot(s, 200));
        }
        let before = tree(r);
        let got = rescan(&library, boo, GO).unwrap();
        assert_eq!((got.from_events, got.copies, got.added, got.renamed), (3, 3, 0, 0), "{got:?}");
        assert_eq!((1..=3).map(|s| id_of(&library, boo, &dated(s))).collect::<Vec<_>>(), ids);
        assert!(ids.iter().all(|id| has_work(&library, *id)));
        assert_eq!(names(&library, boo).len(), 3);
        assert_eq!(names(&library, bay), [dated(4)]);
        in_order(&library, bay);
        in_order(&library, boo);
        let again = rescan(&library, boo, GO).unwrap();
        assert_eq!(again, ReadReport { copies: 3, ..ReadReport::default() }, "nothing but the copies left out");
        assert_eq!(tree(r), before);
    }

    #[test]
    fn renamed_files_are_followed_when_one_photo_and_one_file_agree() {
        let (root, library) = shelf();
        let r = root.path();
        let (e, other) = (own(r, &library, "Bay"), own(r, &library, "Best"));
        for s in 1..=3 {
            write(r, &format!("Bay/DSC0000{s}.ARW"), &shot(s, 200));
        }
        // Two frames the camera gave one time and size.
        write(r, "Bay/DSC00008.ARW", &shot(8, 200));
        write(r, "Bay/DSC00009.ARW", &shot(8, 200));
        read(r, &library, e);
        let [one, two] = [1, 2].map(|s| id_of(&library, e, &format!("DSC0000{s}.ARW")));
        [one, two].iter().for_each(|id| work_on(&library, *id));
        rename(r, "Bay/DSC00001.ARW", "Bay/kingfisher.ARW");
        rename(r, "Bay/DSC00002.ARW", "Best/heron.ARW");
        rename(r, "Bay/DSC00008.ARW", "Bay/egret a.ARW");
        rename(r, "Bay/DSC00009.ARW", "Bay/egret b.ARW");
        let got = read(r, &library, e);
        assert_eq!((got.renamed, got.missing, got.added, got.from_events), (1, 4, 2, 0), "{got:?}");
        assert_eq!(id_of(&library, e, "kingfisher.ARW"), one);
        assert_eq!(
            names(&library, e),
            [
                "-DSC00002.ARW",
                "DSC00003.ARW",
                "-DSC00008.ARW",
                "-DSC00009.ARW",
                "egret a.ARW",
                "egret b.ARW",
                "kingfisher.ARW"
            ]
        );
        let got = read(r, &library, other);
        assert_eq!((got.renamed, got.from_events), (0, 1), "renamed on its way to another event");
        assert_eq!(id_of(&library, other, "heron.ARW"), two);
        assert!(has_work(&library, one) && has_work(&library, two));
        in_order(&library, e);
        in_order(&library, other);
    }

    #[test]
    fn the_next_frame_of_a_burst_is_not_the_one_deleted_renamed() {
        let (root, library) = shelf();
        let r = root.path();
        let e = own(r, &library, "Bay");
        // A camera that gives no fraction of a second, and raws of one size.
        write(r, "Bay/DSC00011.ARW", &shot(1, 200));
        read(r, &library, e);
        rename(r, "Bay/DSC00011.ARW", "deleted.ARW");
        write(r, "Bay/DSC00012.ARW", &shot(1, 200));
        let got = read(r, &library, e);
        assert_eq!((got.renamed, got.added, got.missing), (0, 1, 1), "{got:?}");
        // Nor does a new name tell which of the two it is.
        write(r, "Bay/heron.ARW", &shot(1, 200));
        let got = read(r, &library, e);
        assert_eq!((got.renamed, got.added), (0, 1), "{got:?}");
        assert!(other_frame("dsc00011.arw", "dsc00012.arw"));
        for (a, b) in [("dsc00011.arw", "heron 012.arw"), ("dsc00011.arw", "dsc00011.arw"), ("a.arw", "b.arw")] {
            assert!(!other_frame(a, b), "{a} {b}");
        }
    }

    #[test]
    fn two_photos_or_two_files_that_fit_are_left_as_they_are() {
        let (root, library) = shelf();
        let r = root.path();
        let (a, b, c) = (own(r, &library, "A"), own(r, &library, "B"), own(r, &library, "C"));
        for e in ["A", "B"] {
            write(r, &format!("{e}/DSC00001.ARW"), &shot(1, 200));
        }
        read(r, &library, a);
        read(r, &library, b);
        rename(r, "A/DSC00001.ARW", "C/DSC00001.ARW");
        rename(r, "B/DSC00001.ARW", "gone.ARW");
        // Only A's is known to be missing: B's is gone too, so there are two.
        read(r, &library, a);
        let got = read(r, &library, c);
        assert_eq!((got.added, got.from_events), (1, 0), "{got:?}");

        write(r, "A/DSC00002.ARW", &shot(2, 200));
        read(r, &library, a);
        rename(r, "A/DSC00002.ARW", "C/DSC00002.ARW");
        write(r, "C/again/DSC00002.ARW", &shot(2, 200));
        write(r, "C/heron.ARW", &shot(2, 200));
        read(r, &library, a);
        let got = read(r, &library, c);
        assert_eq!((got.added, got.from_events), (3, 0), "{got:?}");
    }

    #[test]
    fn an_import_that_begins_stops_the_read_and_a_later_one_ends_it_without_a_double() {
        let (root, library) = shelf();
        let r = root.path();
        let (e, from) = (own(r, &library, "Bay"), own(r, &library, "Old"));
        write(r, "Old/DSC00001.ARW", &shot(1, 200));
        read(r, &library, from);
        let id = id_of(&library, from, "DSC00001.ARW");
        rename(r, "Old/DSC00001.ARW", "Bay/DSC00001.ARW");
        write(r, "Bay/2026-11-15_093501_DSC00001.ARW", &shot(1, 200));
        for i in 0..BATCH + 20 {
            let raw = synth_raw("2026:11:16 08:00:00", &format!("{i:03}"), 600, 90);
            write(r, &format!("Bay/new/DSC1{i:04}.ARW"), &raw);
        }
        // However many writes it is let do, the event ends the same.
        for writes in 0usize..7 {
            let left = std::cell::Cell::new(writes);
            let keep_going = || {
                // Asked under the catalog's lock.
                assert!(library.try_lock().is_err());
                left.replace(left.get().saturating_sub(1)) > 0
            };
            let got = read_event(&library, e, &mut |_, _| {}, &keep_going).unwrap();
            assert!(got.stopped || writes >= 4, "after {writes} writes: {got:?}");
            in_order(&library, e);
            if writes == 0 {
                assert_eq!(names(&library, e), [""; 0]);
                assert_eq!(rescan(&library, e, &|| false).unwrap_err().to_string(), RESCAN_IMPORTING);
            }
        }
        // One that begins while new files are read: none of them is added.
        write(r, "Late/DSC00001.ARW", &shot(40, 200));
        let late = own(r, &library, "Late");
        let begun = std::cell::Cell::new(false);
        let got = read_event(&library, late, &mut |_, _| begun.set(true), &|| !begun.get()).unwrap();
        assert_eq!((got.stopped, got.added), (true, 0), "{got:?}");
        assert_eq!(names(&library, late), [""; 0]);

        read(r, &library, e);
        assert_eq!(names(&library, e).len(), BATCH + 21);
        assert_eq!(id_of(&library, e, "DSC00001.ARW"), id);
        // An import that ends just before a write: its photo isn't added again.
        write(r, "Bay/DSC20000.ARW", &shot(30, 90));
        let imported = std::cell::Cell::new(false);
        let file = r.join("Bay/DSC20000.ARW");
        let mut progress = |_, total| {
            if total > 0 && !imported.replace(true) {
                let f = found::walk(&r.join("Bay")).unwrap().into_iter().find(|f| f.path == file).unwrap();
                library.lock().unwrap().add_photo(&Fresh::read(e, &f).unwrap().photo).unwrap();
            }
        };
        assert_eq!(read_event(&library, e, &mut progress, GO).unwrap().added, 0);
        assert!(imported.get());
        assert_eq!(names(&library, e).len(), BATCH + 22);
    }

    #[test]
    fn a_photo_the_app_moves_during_the_listing_is_not_judged_by_it() {
        let (root, library) = shelf();
        let r = root.path();
        let e = own(r, &library, "Bay");
        write(r, "Bay/DSC00001.ARW", &shot(1, 200));
        read(r, &library, e);
        let id = id_of(&library, e, "DSC00001.ARW");
        // Listed at its old place, then moved into `_Rejects` by the app.
        let files = found::walk(&r.join("Bay")).unwrap();
        let before = HashMap::from([(id, files[0].path.clone())]);
        library.lock().unwrap().decide(id, Change::Verdict(Verdict::Reject), pickadee_library::Source::User).unwrap();
        library.lock().unwrap().confirm_rejects(e).unwrap();
        let (exists, free) = (|p: &Path| p.try_exists(), |_: &Path| Ok(u64::MAX));
        let mut got = ReadReport::default();
        read_photos(&library, e, &files, &before, &mut |_, _| {}, &Asks::new(GO, &exists, &free), &mut got).unwrap();
        assert_eq!(got, ReadReport::default());
        assert_eq!(names(&library, e), ["_Rejects/DSC00001.ARW"]);
    }

    #[test]
    fn an_event_whose_folder_waits_for_an_answer_keeps_its_photos() {
        let (root, library) = shelf();
        let r = root.path();
        let old = own(r, &library, "Bay");
        for s in 1..=3 {
            write(r, &format!("Bay/DSC0000{s}.ARW"), &shot(s, 200));
        }
        write(r, "Bay/C0001.MP4", b"a clip");
        read(r, &library, old);
        let had: Vec<_> = by_rel(&library.lock().unwrap(), old).into_values().map(|v| v.0).collect();
        let clip = library.lock().unwrap().videos(old).unwrap()[0].id;
        rename(r, "Bay", "Bay 2026");
        let stays = |event: EventId, why: &str| {
            let got = read(r, &library, event);
            assert_eq!((got.added, got.from_events), (3, 0), "{why}: {got:?}");
            assert_eq!((got.videos_added, got.videos_moved), (1, 0), "{why}: {got:?}");
            let now: Vec<_> = by_rel(&library.lock().unwrap(), old).into_values().map(|v| v.0).collect();
            assert_eq!(now, had, "{why}");
            assert_eq!(library.lock().unwrap().video(clip).unwrap().event, old, "{why}");
        };
        let offer = library.lock().unwrap().offer_relink(old, &r.join("Bay 2026"), 3, 3).unwrap();
        stays(found_event(r, &library, "Bay 2026"), "offered");

        library.lock().unwrap().refuse_relink(offer).unwrap();
        write(r, "Bay 2026/DSC00004.ARW", &shot(4, 200));
        let e = library.lock().unwrap().event_by_folder(&r.join("Bay 2026")).unwrap().unwrap();
        assert_eq!(read(r, &library, e).added, 1, "refused: only what is new");

        // Refused before any read of the folder, then undone after a relink.
        let (root, library) = shelf();
        let r = root.path();
        for undone in [false, true] {
            let folder = if undone { "B" } else { "A" };
            let old = own(r, &library, folder);
            write(r, &format!("{folder}/DSC00001.ARW"), &shot(if undone { 2 } else { 1 }, 200));
            read(r, &library, old);
            let id = id_of(&library, old, "DSC00001.ARW");
            let to = format!("{folder} moved");
            rename(r, folder, &to);
            {
                let lib = library.lock().unwrap();
                if undone {
                    let relink = lib.relink_event(old, &r.join(&to), true, 1, 1).unwrap();
                    lib.undo_relink(relink).unwrap();
                } else {
                    let offer = lib.offer_relink(old, &r.join(&to), 1, 1).unwrap();
                    lib.refuse_relink(offer).unwrap();
                }
            }
            let new = found_event(r, &library, &to);
            let got = read(r, &library, new);
            assert_eq!((got.added, got.from_events), (1, 0), "undone: {undone}");
            assert_eq!(id_of(&library, old, "DSC00001.ARW"), id);
        }
    }

    #[test]
    fn a_refusal_holds_for_the_folder_said_inside_the_event_read_too() {
        let (root, library) = shelf();
        let r = root.path();
        let old = own(r, &library, "Bay");
        write(r, "Bay/DSC00001.ARW", &shot(1, 200));
        write(r, "Bay/DSC00002.ARW", &shot(2, 200));
        read(r, &library, old);
        std::fs::create_dir_all(r.join("2026/elsewhere")).unwrap();
        rename(r, "Bay/DSC00002.ARW", "2026/elsewhere/DSC00002.ARW");
        rename(r, "Bay", "2026/Bay");
        let offer = library.lock().unwrap().offer_relink(old, &r.join("2026").join("Bay"), 1, 2).unwrap();
        library.lock().unwrap().refuse_relink(offer).unwrap();
        let year = found_event(r, &library, "2026");
        let got = read(r, &library, year);
        assert_eq!((got.added, got.from_events), (1, 1), "the one outside that folder is followed: {got:?}");
        assert_eq!(names(&library, old), ["DSC00001.ARW"]);
    }

    #[test]
    fn an_event_split_between_two_folders_gives_them_its_photos() {
        let (root, library) = shelf();
        let r = root.path();
        let old = own(r, &library, "Bay");
        for s in 1..=4 {
            write(r, &format!("Bay/DSC0000{s}.ARW"), &shot(s, 200));
        }
        read(r, &library, old);
        let ids: Vec<_> = by_rel(&library.lock().unwrap(), old).into_values().map(|v| v.0).collect();
        ids.iter().for_each(|id| work_on(&library, *id));
        let halves = [found_event(r, &library, "Morning"), found_event(r, &library, "Evening")];
        for s in 1..=4 {
            let to = if s <= 2 { "Morning" } else { "Evening" };
            rename(r, &format!("Bay/DSC0000{s}.ARW"), &format!("{to}/DSC0000{s}.ARW"));
        }
        rename(r, "Bay", "_empty");
        for half in halves {
            assert_eq!(read(r, &library, half).from_events, 2);
            in_order(&library, half);
        }
        assert!(ids.iter().all(|id| has_work(&library, *id)));
        assert_eq!(names(&library, old), [""; 0]);
    }

    #[test]
    fn a_file_whose_old_place_doesnt_answer_waits_for_the_next_read() {
        let (root, library) = shelf();
        let r = root.path();
        let (from, to) = (own(r, &library, "Bay"), own(r, &library, "Bali"));
        write(r, "Bay/2026-11-15_093501_DSC00001.ARW", &shot(1, 200));
        write(r, "Bay/C0001.MP4", b"a clip");
        read(r, &library, from);
        rename(r, "Bay/2026-11-15_093501_DSC00001.ARW", "Bali/2026-11-15_093501_DSC00001.ARW");
        rename(r, "Bay/C0001.MP4", "Bali/C0001.MP4");
        write(r, "Bali/DSC00001.ARW", &shot(1, 200));
        write(r, "Bali/DSC00002.ARW", &shot(2, 200));
        let free = |_: &Path| Ok(u64::MAX);
        let error = |_: &Path| Err(io::Error::from(io::ErrorKind::TimedOut));
        // What Windows says of a drive that isn't connected: nothing is there, its root neither.
        let unplugged = |_: &Path| Ok(false);
        for exists in [&error as &dyn Fn(&Path) -> io::Result<bool>, &unplugged] {
            let got = read_with(&library, to, &mut |_, _| {}, &Asks::new(GO, exists, &free)).unwrap();
            assert_eq!((got.from_events, got.renamed, got.copies, got.videos_moved, got.videos_added), (0, 0, 0, 0, 0));
            assert_eq!(got.unreadable, 3, "both names of the photo, and the clip");
        }
        assert_eq!(names(&library, to), ["DSC00002.ARW"], "a photo that can't be another comes in");
        assert_eq!(names(&library, from), ["2026-11-15_093501_DSC00001.ARW"], "still there as far as is known");
        let got = read(r, &library, to);
        assert_eq!((got.from_events, got.copies, got.videos_moved, got.unreadable), (1, 1, 1, 0), "{got:?}");
    }

    #[test]
    fn one_error_doesnt_silence_a_drive_that_answers() {
        let asked = std::cell::Cell::new(0);
        let exists = |p: &Path| {
            asked.set(asked.get() + 1);
            match p.file_name().and_then(|n| n.to_str()) {
                Some("denied") => Err(io::Error::from(io::ErrorKind::PermissionDenied)),
                Some("gone") => Ok(false),
                _ => Ok(!p.starts_with(r"Z:\")),
            }
        };
        let free = |_: &Path| Ok(0);
        let asks = Asks::new(GO, &exists, &free);
        assert_eq!(asks.gone(Path::new(r"D:\a\denied")), None);
        assert_eq!(asks.gone(Path::new(r"D:\a\gone")), Some(true));
        assert_eq!(asks.gone(Path::new(r"D:\a\there")), Some(false));
        assert_eq!(asks.gone(Path::new(r"Z:\a\gone")), None);
        let before = asked.get();
        assert_eq!(asks.gone(Path::new(r"Z:\a\there")), None);
        assert_eq!(asked.get(), before, "not asked again");
    }

    #[test]
    fn a_file_that_grew_is_read_again() {
        let (root, library) = shelf();
        let r = root.path();
        let e = own(r, &library, "Bay");
        let whole = shot(7, 5_000);
        // Still being copied: its first bytes say nothing yet.
        write(r, "Bay/DSC00001.ARW", &[0u8; 300]);
        write(r, "Bay/DSC00002.ARW", &shot(8, 200));
        read(r, &library, e);
        let id = id_of(&library, e, "DSC00001.ARW");
        let failed = pickadee_library::EngineResult::Failed("decoding".into());
        library.lock().unwrap().save_engine_result(id, ENGINE, &failed, None).unwrap();
        std::fs::write(r.join("Bay/DSC00001.ARW"), &whole).unwrap();
        let got = read(r, &library, e);
        assert_eq!((got.changed, got.added, got.missing), (1, 0, 0), "{got:?}");
        let p = library.lock().unwrap().photo(id).unwrap();
        assert_eq!((p.size, p.camera.as_deref()), (whole.len() as u64, Some("ILCE-6700")));
        assert_eq!(library.lock().unwrap().engine_result(id, ENGINE).unwrap(), None, "analysed again");
        in_order(&library, e);
        assert_eq!(read(r, &library, e), ReadReport::default());
    }

    #[test]
    fn doubled_photos_of_a_catalog_on_disk_are_one_again() {
        let (root, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let r = root.path();
        let library = Mutex::new(Library::open(&data.path().join("catalog.sqlite")).unwrap());
        let e = own(r, &library, "Tanzania");
        let olds = doubled(r, &library, e, 3);
        work_on(&library, olds[0]);
        // As the app reads it: the disk itself is asked for its free space.
        assert_eq!(read(r, &library, e).merged, 3);
        assert_eq!(names(&library, e), [1, 2, 3].map(|s| format!("_Rejects/DSC0000{s}.ARW")));
        assert_eq!(id_of(&library, e, "_Rejects/DSC00001.ARW"), olds[0]);
        assert!(has_work(&library, olds[0]));
        assert!(data.path().join("catalog-before-relink.sqlite").is_file());
        assert_eq!(read(r, &library, e), ReadReport::default());
    }

    /// An event of two bodies with files of the same names, their subfolders renamed `from` -> `to` in that
    /// order: the photo of each body, both worked on.
    fn bodies(renames: &[(&str, &str)]) -> (tempfile::TempDir, Mutex<Library>, EventId, [PhotoId; 2]) {
        let (root, library) = shelf();
        let r = root.path();
        let e = own(r, &library, "Bay");
        write(r, "Bay/camera/DSC00050.ARW", &shot(1, 300));
        write(r, "Bay/camera-2/DSC00050.ARW", &shot(2, 400));
        write(r, "Bay/DSC00001.ARW", &shot(3, 200));
        read(r, &library, e);
        let ids = ["camera/DSC00050.ARW", "camera-2/DSC00050.ARW"].map(|rel| id_of(&library, e, rel));
        work_on(&library, ids[0]);
        let reject = Change::Verdict(Verdict::Reject);
        library.lock().unwrap().decide(ids[1], reject, pickadee_library::Source::User).unwrap();
        for (from, to) in renames {
            rename(r, &format!("Bay/{from}"), &format!("Bay/{to}"));
        }
        (root, library, e, ids)
    }

    #[test]
    fn photos_whose_folders_take_each_others_names_keep_their_own_decisions() {
        let chain: &[(&str, &str)] = &[("camera", "body1"), ("camera-2", "camera")];
        let swap: &[(&str, &str)] = &[("camera", "_c"), ("camera-2", "camera"), ("_c", "camera-2")];
        for (renames, first) in [(chain, "body1"), (swap, "camera-2")] {
            let (root, library, e, ids) = bodies(renames);
            let r = root.path();
            // Stopped before it writes, the read leaves all as it was.
            let was = by_rel(&library.lock().unwrap(), e);
            for writes in 0usize..3 {
                let left = std::cell::Cell::new(writes);
                let keep_going = || left.replace(left.get().saturating_sub(1)) > 0;
                assert!(read_event(&library, e, &mut |_, _| {}, &keep_going).unwrap().stopped);
                let now = by_rel(&library.lock().unwrap(), e);
                assert!(now == was, "{first}, after {writes}: {now:?}");
            }
            let got = read(r, &library, e);
            assert_eq!((got.moved, got.changed, got.added, got.missing), (2, 0, 0, 0), "{first}: {got:?}");
            assert_eq!(id_of(&library, e, &format!("{first}/DSC00050.ARW")), ids[0]);
            assert_eq!(id_of(&library, e, "camera/DSC00050.ARW"), ids[1]);
            assert!(has_work(&library, ids[0]));
            assert_eq!(library.lock().unwrap().decision(ids[1]).unwrap().verdict, Verdict::Reject);
            in_order(&library, e);
            assert_eq!(read(r, &library, e), ReadReport::default(), "{first}: nothing the second time");
        }
    }

    #[test]
    fn a_photo_whose_path_is_anothers_and_whose_file_is_nowhere_is_missing_until_it_is_back() {
        let (root, library, e, ids) = bodies(&[("camera", "_away"), ("camera-2", "camera")]);
        let r = root.path();
        // Out of the event for now.
        rename(r, "Bay/_away", "_away");
        let got = read(r, &library, e);
        assert_eq!((got.moved, got.changed, got.added, got.missing), (1, 0, 0, 1), "{got:?}");
        let replaced = format!("-camera/.replaced-{}/DSC00050.ARW", ids[0].0);
        assert_eq!(names(&library, e), ["DSC00001.ARW", replaced.as_str(), "camera/DSC00050.ARW"].map(String::from));
        assert_eq!(id_of(&library, e, "camera/DSC00050.ARW"), ids[1]);
        assert!(has_work(&library, ids[0]));
        assert_eq!(read(r, &library, e), ReadReport::default());
        // Back in the event, or in another.
        let other = own(r, &library, "Dunes");
        rename(r, "_away", "Dunes/body1");
        assert_eq!(read(r, &library, other).from_events, 1);
        assert_eq!(id_of(&library, other, "body1/DSC00050.ARW"), ids[0]);
        assert!(has_work(&library, ids[0]));
        // A new photo at a known photo's path, whose own file is gone: it comes in with nothing decided.
        rename(r, "Dunes/body1/DSC00050.ARW", "gone.ARW");
        write(r, "Dunes/body1/DSC00050.ARW", &shot(40, 700));
        let got = read(r, &library, other);
        assert_eq!((got.added, got.missing, got.changed), (1, 1, 0), "{got:?}");
        let new = id_of(&library, other, "body1/DSC00050.ARW");
        assert!(new != ids[0] && library.lock().unwrap().decision(new).unwrap() == Decision::default());
        assert!(has_work(&library, ids[0]));
        in_order(&library, other);
    }

    #[test]
    fn a_file_that_cant_be_told_from_the_one_before_gives_its_size_only_and_joins_no_photo() {
        let (root, library) = shelf();
        let r = root.path();
        let e = own(r, &library, "Bay");
        // The first is no photo yet to go by: its time in the catalog is its file's.
        write(r, "Bay/a/DSC00001.ARW", &[0u8; 300]);
        write(r, "Bay/b/DSC00001.ARW", &shot(5, 400));
        read(r, &library, e);
        let [a, b] = ["a/DSC00001.ARW", "b/DSC00001.ARW"].map(|rel| id_of(&library, e, rel));
        work_on(&library, a);
        let time = library.lock().unwrap().known_photo(a).unwrap().unwrap().captured_ms;
        rename(r, "Bay/a", "gone");
        rename(r, "Bay/b", "Bay/a");
        for nth in [1, 0] {
            let got = read(r, &library, e);
            assert_eq!((got.changed, got.missing, got.merged, got.added), (nth, nth, 0, 0), "{got:?}");
            let lib = library.lock().unwrap();
            let (now, other) = (lib.known_photo(a).unwrap().unwrap(), lib.known_photo(b).unwrap().unwrap());
            assert_eq!((now.size, now.captured_ms, now.camera), (shot(5, 400).len() as u64, time, None));
            assert!(other.missing && !now.missing);
        }
    }

    #[test]
    fn photos_of_events_renamed_in_a_chain_go_with_their_files_whichever_is_read_first() {
        for order in [[0, 1, 2], [2, 1, 0], [1, 0, 2], [1, 2, 0]] {
            let (root, library) = shelf();
            let r = root.path();
            let (a, b) = (own(r, &library, "A"), own(r, &library, "B"));
            for s in 1..=2 {
                write(r, &format!("A/DSC0000{s}.ARW"), &shot(s, 300));
                write(r, &format!("B/DSC0000{s}.ARW"), &shot(s + 10, 400));
            }
            read(r, &library, a);
            read(r, &library, b);
            let of = |event: EventId| [1, 2].map(|s| id_of(&library, event, &format!("DSC0000{s}.ARW")));
            let (was_a, was_b) = (of(a), of(b));
            was_a.iter().chain(&was_b).for_each(|id| work_on(&library, *id));
            rename(r, "B", "C");
            rename(r, "A", "B");
            std::fs::create_dir(r.join("A")).unwrap();
            let c = own(r, &library, "C");
            for _ in 0..2 {
                order.iter().for_each(|&i| drop(read(r, &library, [a, b, c][i])));
            }
            assert_eq!((of(b), of(c)), (was_a, was_b), "{order:?}");
            assert_eq!(names(&library, a), [""; 0]);
            assert!(was_a.iter().chain(&was_b).all(|id| has_work(&library, *id)));
            [b, c].iter().for_each(|e| in_order(&library, *e));
        }
    }

    #[test]
    fn a_file_another_event_has_at_its_very_path_comes_with_all_it_has() {
        let (root, library) = shelf();
        let r = root.path();
        let year = found_event(r, &library, "2026");
        write(r, "2026/DSC00001.ARW", &shot(1, 200));
        write(r, "2026/Bay/DSC00002.ARW", &shot(2, 200));
        write(r, "2026/Bay/_Rejects/DSC00003.ARW", &shot(3, 200));
        write(r, "2026/Bay/CLIP/C0001.MP4", b"a clip");
        read(r, &library, year);
        let ids = ["Bay/DSC00002.ARW", "Bay/_Rejects/DSC00003.ARW"].map(|rel| id_of(&library, year, rel));
        ids.iter().for_each(|id| work_on(&library, *id));
        let clip = library.lock().unwrap().videos(year).unwrap()[0].id;
        // Made an event while the year was being read: its rows stayed the year's.
        let bay = found_event(&r.join("2026"), &library, "Bay");
        let got = read(r, &library, bay);
        assert_eq!((got.from_events, got.added, got.videos_moved, got.videos_added), (2, 0, 1, 0), "{got:?}");
        assert_eq!(got.left, BTreeSet::from([year]));
        assert_eq!(["DSC00002.ARW", "_Rejects/DSC00003.ARW"].map(|rel| id_of(&library, bay, rel)), ids);
        assert!(ids.iter().all(|id| has_work(&library, *id)));
        assert_eq!(library.lock().unwrap().photo(ids[1]).unwrap().location, Location::Rejects);
        assert_eq!(library.lock().unwrap().video(clip).unwrap().event, bay);
        [year, bay].iter().for_each(|e| in_order(&library, *e));
        assert_eq!(read(r, &library, bay), ReadReport::default());
        assert_eq!(read(r, &library, year), ReadReport::default());
    }

    #[test]
    fn photos_a_stopped_app_left_in_no_burst_are_grouped_by_the_next_read_before_its_clips() {
        let (root, library) = shelf();
        let r = root.path();
        let e = found_event(r, &library, "Bay");
        write(r, "Bay/DSC00001.ARW", &shot(1, 200));
        write(r, "Bay/C0001.MP4", b"a clip");
        read(r, &library, e);
        write(r, "Bay/DSC00002.ARW", &shot(2, 200));
        {
            let lib = library.lock().unwrap();
            let files = found::walk(&r.join("Bay")).unwrap();
            let f = files.iter().find(|f| f.path.ends_with("DSC00002.ARW")).unwrap();
            lib.add_found_photo(&Fresh::read(e, f).unwrap().photo, Location::Event, None).unwrap();
        }
        rename(r, "Bay/C0001.MP4", "gone.MP4");
        write(r, "Bay/new/C0001.MP4", b"a clip");
        // The clip's old place is asked for: by then the photos are in order.
        let asked = std::cell::Cell::new(false);
        let exists = |p: &Path| {
            if p.ends_with("C0001.MP4") {
                asked.set(true);
                in_order(&library, e);
            }
            p.try_exists()
        };
        let free = |_: &Path| Ok(u64::MAX);
        read_with(&library, e, &mut |_, _| {}, &Asks::new(GO, &exists, &free)).unwrap();
        assert!(asked.get());
        in_order(&library, e);
    }

    #[test]
    fn a_found_clip_in_a_renamed_subfolder_keeps_its_row() {
        let (root, library) = shelf();
        let r = root.path();
        let e = found_event(r, &library, "Bay");
        let at = |day: u32| format!("2026-11-{day}T09:04:24+08:00");
        let xml = |day: u32| pickadee_ingest::testkit::sony_sidecar(&at(day), 456, "50p");
        write(r, "Bay/one/C0001.MP4", b"a clip");
        // Two of one name and size, told by their time.
        for (body, day) in [("one", 11), ("two", 12)] {
            write(r, &format!("Bay/{body}/C0002.MP4"), b"clip");
            write(r, &format!("Bay/{body}/C0002M01.XML"), xml(day).as_bytes());
        }
        // Two that nothing tells apart.
        write(r, "Bay/one/C0003.MP4", b"same");
        write(r, "Bay/two/C0003.MP4", b"same");
        read(r, &library, e);
        let clip = |rel: &str| {
            let path = r.join("Bay").join(rel.replace('/', "\\"));
            library.lock().unwrap().video_by_path(&path).unwrap().unwrap_or_else(|| panic!("no {rel}"))
        };
        let had = ["one/C0001.MP4", "one/C0002.MP4", "two/C0002.MP4"].map(clip);
        for id in had {
            let stars = pickadee_library::VideoChange::Stars(4);
            library.lock().unwrap().decide_video(id, stars, pickadee_library::Source::User).unwrap();
        }
        rename(r, "Bay/one", "Bay/body 1");
        rename(r, "Bay/two", "Bay/body 2");
        let got = read(r, &library, e);
        assert_eq!((got.videos_moved, got.videos_missing, got.videos_added), (3, 2, 2), "{got:?}");
        assert_eq!(["body 1/C0001.MP4", "body 1/C0002.MP4", "body 2/C0002.MP4"].map(clip), had);
        let sidecar = library.lock().unwrap().video(had[1]).unwrap().sidecar;
        assert_eq!(sidecar, Some(r.join("Bay").join("body 1").join("C0002M01.XML")));
        assert_eq!(read(r, &library, e), ReadReport::default());

        // One marked missing before is followed as well.
        rename(r, "Bay/body 1/C0001.MP4", "away.MP4");
        assert_eq!(read(r, &library, e).videos_missing, 1);
        std::fs::create_dir(r.join("Bay/new")).unwrap();
        rename(r, "away.MP4", "Bay/new/C0001.MP4");
        let got = read(r, &library, e);
        assert_eq!((got.videos_moved, got.videos_missing, got.videos_added), (1, 0, 0), "{got:?}");
        assert_eq!(clip("new/C0001.MP4"), had[0]);
        let lib = library.lock().unwrap();
        assert!(had.iter().all(|id| lib.video_decision(*id).unwrap().stars == 4 && !lib.video(*id).unwrap().missing));
    }

    #[test]
    fn a_clip_moved_to_another_event_keeps_its_row() {
        let (root, library) = shelf();
        let r = root.path();
        let (from, to) = (own(r, &library, "Bay"), found_event(r, &library, "Bali"));
        let xml = |at: &str| pickadee_ingest::testkit::sony_sidecar(at, 456, "50p");
        write(r, "Bay/CLIP/C0001.MP4", b"one");
        write(r, "Bay/CLIP/C0002.MP4", b"two");
        write(r, "Bay/CLIP/C0002M01.XML", xml("2026-11-26T09:04:24+08:00").as_bytes());
        write(r, "Bay/CLIP/C0003.MP4", b"three");
        read(r, &library, from);
        let id = |event: EventId, name: &str| {
            let clips = library.lock().unwrap().videos(event).unwrap();
            clips.into_iter().find(|v| v.original_name == name).unwrap().id
        };
        let (one, two, three) = (id(from, "C0001.MP4"), id(from, "C0002.MP4"), id(from, "C0003.MP4"));
        let keep = pickadee_library::VideoChange::Verdict(Verdict::Keep);
        library.lock().unwrap().decide_video(one, keep, pickadee_library::Source::User).unwrap();
        std::fs::create_dir_all(r.join("Bali/CLIP")).unwrap();
        rename(r, "Bay/CLIP/C0001.MP4", "Bali/CLIP/C0001.MP4");
        // Another clip of the second's name and size, by its time; the third is copied.
        rename(r, "Bay/CLIP/C0002.MP4", "gone.MP4");
        write(r, "Bali/CLIP/C0002.MP4", b"TWO");
        write(r, "Bali/CLIP/C0002M01.XML", xml("2026-11-27T10:00:00+08:00").as_bytes());
        write(r, "Bali/CLIP/C0003.MP4", b"three");
        let got = read(r, &library, to);
        assert_eq!((got.videos_moved, got.videos_added), (1, 2), "{got:?}");
        assert_eq!(id(to, "C0001.MP4"), one);
        assert_eq!(library.lock().unwrap().video_decision(one).unwrap().verdict, Verdict::Keep);
        assert_ne!(id(to, "C0002.MP4"), two);
        assert_ne!(id(to, "C0003.MP4"), three);
        assert_eq!(library.lock().unwrap().videos(from).unwrap().len(), 2);
        assert_eq!(read(r, &library, to), ReadReport::default());
    }
}
