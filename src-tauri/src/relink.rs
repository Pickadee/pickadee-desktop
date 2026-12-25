//! Events whose folder moved or was renamed outside Pickadee (spec 2026-12-14 §5 and §6): a look
//! at the library (`nas::look`) gives the events whose folder is gone, and `follow` looks for each in the
//! folders no event has and in the found events made since. When it is certain the event is relinked;
//! when a folder only may be the event's it is offered, and the user says.
//!
//! Folders are listed, and the capture time of a few photos read, without the catalog's lock. What was
//! read is checked again under it before anything is written. Nothing on disk changes.
//!
//! What the user asks for (spec §9) is after it: a folder counted and an event relinked to it by hand, an
//! offer taken or turned down, a relink undone, and where the events are in another library folder. None of
//! it runs while an import does, nor holds the catalog while the storage is asked.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use pickadee_ingest::found::{self, FoundFile};
use pickadee_ingest::found_clips::{self, FoundClip};
use pickadee_library::{Event, EventId, FileKey, FileKind, Fit, Library, Origin, best_folder};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::folders::EventRef;
use crate::nas::{Asks, NasState, norm, tell_screens, under};
use crate::state::AppState;

/// Photos whose capture time is read before an event is relinked by itself (spec §5).
const SAMPLE: usize = 8;

/// What `follow` did.
#[derive(Debug, Default)]
pub(crate) struct Followed {
    /// The events now in another folder.
    pub relinked: Vec<EventId>,
    /// New folders that couldn't be listed, hold nothing outside other events' folders, or changed while
    /// they were read, as `norm` gives them: none becomes an event in this look.
    pub unlisted: HashSet<String>,
    /// Events whose folder isn't surely gone when asked again: none is marked missing.
    pub back: HashSet<EventId>,
    /// Found events that may be a gone one's folder, which can't be told yet: one not read yet isn't read.
    pub waiting: HashSet<EventId>,
    /// An event that would be relinked was seen gone for the first time: the next look is to come soon.
    pub soon: bool,
    /// An import began: the look is to be done again after it.
    pub stopped: bool,
}

/// A photo or clip of a gone event.
struct Lost {
    kind: FileKind,
    key: FileKey,
    /// Its path in the event's folder, as `norm` gives paths.
    rel: String,
    captured_ms: Option<i64>,
    /// A clip whose time is its sidecar's: without one it is its file's, which says nothing.
    timed: bool,
}

/// An event whose folder is gone.
struct Gone<'a> {
    event: &'a Event,
    /// The files that can be found again, those of the events inside it too.
    files: Vec<Lost>,
    keys: Vec<FileKey>,
    /// The events inside its folder: they move with it.
    inside: HashSet<EventId>,
    /// The found events that may be its folder seen again.
    seen_again: Vec<EventId>,
}

impl Gone<'_> {
    /// None when the catalog has no file of it to know it by.
    fn of<'a>(lib: &Library, event: &'a Event, events: &[Event]) -> Result<Option<Gone<'a>>> {
        let inside: HashSet<EventId> =
            events.iter().filter(|e| under(&e.folder, &event.folder)).map(|e| e.id).collect();
        let base = format!("{}\\", norm(&event.folder));
        let mut files = Vec::new();
        for id in inside.iter().copied().chain([event.id]) {
            let timed: HashSet<i64> =
                lib.videos(id)?.into_iter().filter(|v| v.sidecar.is_some()).map(|v| v.id.0).collect();
            for f in lib.event_files(id)? {
                let path = norm(&f.path);
                let Some(rel) = path.strip_prefix(&base) else { continue };
                // The listing leaves out the clips in a rejects folder.
                let rejected = rel.split('\\').any(pickadee_library::is_rejects_dir);
                if f.kind == FileKind::Clip && rejected {
                    continue;
                }
                let timed = f.kind == FileKind::Photo || timed.contains(&f.id);
                files.push(Lost { kind: f.kind, key: f.key(), rel: rel.into(), captured_ms: f.captured_ms, timed });
            }
        }
        files.sort_by(|a, b| (a.captured_ms, &a.rel).cmp(&(b.captured_ms, &b.rel)));
        let keys = files.iter().map(|f| f.key.clone()).collect();
        Ok((!files.is_empty()).then_some(Gone { event, files, keys, inside, seen_again: Vec::new() }))
    }

    /// How many of its files, one for one, are among `there`.
    fn matched<'k>(&self, there: impl Iterator<Item = &'k FileKey>) -> usize {
        let mut left: HashMap<&FileKey, usize> = HashMap::new();
        for key in &self.keys {
            *left.entry(key).or_default() += 1;
        }
        there
            .filter(|key| match left.get_mut(key) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    true
                }
                _ => false,
            })
            .count()
    }

    fn fit(&self, folder: &Path, listing: &Listing) -> Fit {
        let here: Vec<&FileKey> = listing.files.iter().filter(|(p, _)| p.starts_with(folder)).map(|(_, k)| k).collect();
        Fit {
            folder: folder.to_path_buf(),
            matched: self.matched(here.iter().copied()),
            event_total: self.keys.len(),
            folder_total: here.len(),
        }
    }
}

/// The folders of the events below `folder`, as `norm` gives them.
fn below(events: &[Event], folder: &Path) -> HashSet<String> {
    events.iter().filter(|e| under(&e.folder, folder)).map(|e| norm(&e.folder)).collect()
}

/// The photos and clips of a folder, those of the events below it left out.
#[derive(Default)]
struct Listing {
    files: Vec<(PathBuf, FileKey)>,
    photos: HashMap<PathBuf, FoundFile>,
    clips: HashMap<PathBuf, FoundClip>,
}

impl Listing {
    /// `inner` (as `norm` gives paths) isn't looked into. An error when `go` says no on the way.
    fn of(folder: &Path, inner: &HashSet<String>, go: &dyn Fn() -> bool) -> Result<Self> {
        let enter = |dir: &Path| {
            if !go() {
                bail!("the listing isn't waited for any more");
            }
            Ok(!inner.contains(&norm(dir)))
        };
        let mut out = Listing::default();
        for f in found::walk_in(folder, &enter)? {
            out.files.push((f.path.clone(), FileKey::of(&f.path, f.size)));
            out.photos.insert(f.path.clone(), f);
        }
        for c in found_clips::walk_clips_in(folder, &enter)? {
            let size = std::fs::metadata(&c.path).with_context(|| format!("reading {}", c.path.display()))?.len();
            out.files.push((c.path.clone(), FileKey::of(&c.path, size)));
            out.clips.insert(c.path.clone(), c);
        }
        Ok(out)
    }
}

/// A folder a gone event may be in: one no event has, or a found event's.
struct Candidate<'a> {
    folder: &'a Path,
    event: Option<EventId>,
    /// The user decided something in it by hand, or removed it from Pickadee: only they say whether it is
    /// another event.
    touched: bool,
}

/// Where a gone event may be.
struct Place {
    fit: Fit,
    /// Which folder is the event's is plain from where its files are.
    sure: bool,
}

/// The event's folder in the listing of `top`. `best_folder` gives the deepest folder holding its files,
/// which is `Bay\camera` when all are in `camera`: the event's is the one under which the most files are
/// where they were in the event. None when nothing of it is there.
fn place(gone: &Gone, top: &Path, listing: &Listing) -> Option<Place> {
    let best = best_folder(top, &gone.keys, &listing.files)?;
    let mut rels: HashMap<&FileKey, Vec<&str>> = HashMap::new();
    for f in &gone.files {
        rels.entry(&f.key).or_default().push(&f.rel);
    }
    let mut votes: BTreeMap<&Path, usize> = BTreeMap::new();
    for (path, key) in &listing.files {
        let whole = norm(path);
        for rel in rels.get(key).into_iter().flatten() {
            if !whole.strip_suffix(rel).is_some_and(|root| root.ends_with('\\')) {
                continue;
            }
            let root = path.ancestors().nth(rel.split('\\').count());
            if let Some(root) = root.filter(|root| root.starts_with(top)) {
                *votes.entry(root).or_default() += 1;
            }
        }
    }
    let name = |dir: &Path| dir.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let named_alike = |dir: &Path| name(dir) == name(&gone.event.folder);
    let depth = |dir: &Path| dir.components().count();
    // The first by name when nothing else tells: `max_by_key` gives the last.
    let voted = votes
        .iter()
        .rev()
        .max_by_key(|(dir, n)| (**n, named_alike(dir), std::cmp::Reverse(depth(dir))))
        .map(|(dir, _)| *dir);
    // There as a whole more than once.
    let enough = pickadee_library::relink::LIKELY * gone.keys.len() as f64;
    let twice = votes.values().filter(|n| **n as f64 >= enough).count() > 1;
    let mut sure = !twice;
    let parent = |dir: &Path| dir.parent().filter(|p| p.starts_with(top)).map(Path::to_path_buf);
    let mut folder = voted.unwrap_or(&best.folder).to_path_buf();
    if voted.is_none() {
        // Its subfolders were renamed too: how deep its files all were says how far up it is, but not
        // whether they were moved up instead.
        let levels = gone.files.iter().map(|f| f.rel.split('\\').count() - 1).min().unwrap_or(0);
        let holds = |dir: &Path| listing.files.iter().filter(|(p, _)| p.starts_with(dir)).count();
        for _ in 0..levels {
            match parent(&folder) {
                Some(up) if !named_alike(&folder) && holds(&up) == holds(&folder) => folder = up,
                _ => break,
            }
            sure = false;
        }
    }
    // A rejects or a device's folder is never an event's.
    while let Some(up) = parent(&folder) {
        let name = name(&folder);
        let rejects = pickadee_library::is_rejects_dir(&name);
        if !(rejects || pickadee_library::is_device_dir(&name) || found::is_skipped_dir(&name)) {
            break;
        }
        sure &= rejects;
        folder = up;
    }
    // `2026\Bali` alone in a new `2026` is either an event in a year folder or an event's subfolder.
    let fit = gone.fit(&folder, listing);
    if folder != top && !named_alike(&folder) {
        sure &= gone.fit(folder.parent().unwrap_or(top), listing).folder_total > fit.folder_total;
    }
    if !fit.likely() && best.likely() {
        return Some(Place { fit: best, sure: false });
    }
    Some(Place { fit, sure })
}

/// The files of the event and those of the listing under `folder` that are the same, when only one can be.
fn pairs<'a>(gone: &'a Gone, listing: &'a Listing, folder: &Path) -> Vec<(&'a Lost, &'a Path)> {
    let mut here: HashMap<&FileKey, Vec<&Path>> = HashMap::new();
    for (path, key) in listing.files.iter().filter(|(p, _)| p.starts_with(folder)) {
        here.entry(key).or_default().push(path);
    }
    let mut wanted: HashMap<&FileKey, usize> = HashMap::new();
    gone.keys.iter().for_each(|key| *wanted.entry(key).or_default() += 1);
    let base = format!("{}\\", norm(folder));
    let same_place = |f: &Lost, path: &Path| norm(path).strip_prefix(&base) == Some(f.rel.as_str());
    gone.files
        .iter()
        .filter_map(|f| {
            let paths = here.get(&f.key)?;
            let only = match paths.as_slice() {
                [path] if wanted[&f.key] == 1 => Some(*path),
                _ => None,
            };
            Some((f, paths.iter().copied().find(|path| same_place(f, path)).or(only)?))
        })
        .collect()
}

/// `SAMPLE` of `all`, spread over it.
pub(crate) fn spread<T: Copy>(all: &[T]) -> Vec<T> {
    let n = all.len();
    if n <= SAMPLE { all.to_vec() } else { (0..SAMPLE).map(|i| all[i * (n - 1) / (SAMPLE - 1)]).collect() }
}

/// The files read there were taken when the catalog says: each of the photos sampled, at least one with
/// its camera's time (a file's own says nothing). An event with only clips compares those that have a
/// sidecar here and there; clips without one are known by their name and size.
fn same_times(gone: &Gone, listing: &Listing, folder: &Path) -> bool {
    let pairs = pairs(gone, listing, folder);
    if gone.files.iter().any(|f| f.kind == FileKind::Photo) {
        let photos: Vec<(i64, &FoundFile)> =
            pairs.iter().filter_map(|(f, path)| Some((f.captured_ms?, listing.photos.get(*path)?))).collect();
        let mut by_camera = 0;
        for (ms, file) in spread(&photos) {
            match found::read(file) {
                Ok(s) if s.captured_ms() == ms => by_camera += usize::from(!s.time_from_file),
                _ => return false,
            }
        }
        return by_camera > 0;
    }
    let clips: Vec<(i64, &FoundClip)> = pairs
        .iter()
        .filter(|(f, _)| f.timed)
        .filter_map(|(f, path)| Some((f.captured_ms?, listing.clips.get(*path)?)))
        .filter(|(_, c)| c.sidecar.is_some())
        .collect();
    spread(&clips).into_iter().all(|(ms, c)| found_clips::read_clip(c).is_ok_and(|f| f.captured_ms == Some(ms)))
}

/// Looks for each event of `gone` (their folders aren't there) in the library's top-level folders `tops`
/// no event has and in the found events made after it, and relinks it or offers what may be it. It is
/// relinked by itself only once its folder was gone in an earlier look too (it is marked missing then): one
/// that is away for a moment while a copy of it is there would lose its photos to the copy. `there` tells
/// whether an event's folder is.
pub(crate) fn follow(
    library: &Mutex<Library>,
    root: &Path,
    gone: &[&Event],
    tops: &[PathBuf],
    there: &dyn Fn(&Event) -> bool,
    asks: &Asks,
) -> Result<Followed> {
    let mut out = Followed::default();
    let (events, mut lost, touched) = {
        let lib = library.lock().unwrap();
        let events = lib.events()?;
        let mut lost = Vec::new();
        for e in gone.iter().filter(|e| events.contains(e)) {
            lost.extend(Gone::of(&lib, e, &events)?);
        }
        seen_again(&lib, &mut lost, &events, there)?;
        let mut touched = HashSet::new();
        for id in lost.iter().flat_map(|g| g.seen_again.iter().copied()).collect::<HashSet<_>>() {
            let hidden = events.iter().any(|e| e.id == id && e.hidden_at.is_some());
            if hidden || lib.event_decided_by_hand(id)? {
                touched.insert(id);
            }
        }
        (events, lost, touched)
    };
    if lost.is_empty() {
        return Ok(out);
    }
    // An event holding others goes first: they move with it.
    lost.sort_by_key(|g| (g.event.folder.components().count(), g.event.id));

    let folder_of: HashMap<EventId, &Path> = events.iter().map(|e| (e.id, e.folder.as_path())).collect();
    let known: HashSet<String> = events.iter().map(|e| norm(&e.folder)).collect();
    let free: Vec<&PathBuf> = tops.iter().filter(|top| !known.contains(&norm(top))).collect();
    out.unlisted = crate::nas::without_others(free.iter().copied(), &events);
    let mut candidates: Vec<Candidate> = free
        .into_iter()
        .filter(|top| !out.unlisted.contains(&norm(top)))
        .map(|folder| Candidate { folder, event: None, touched: false })
        .collect();
    let again: HashSet<EventId> = lost.iter().flat_map(|g| g.seen_again.iter().copied()).collect();
    let mut again: Vec<EventId> = again.into_iter().collect();
    again.sort();
    candidates.extend(again.into_iter().map(|id| Candidate {
        folder: folder_of[&id],
        event: Some(id),
        touched: touched.contains(&id),
    }));

    // Each is listed once, whatever the number of gone events. None: it can't be.
    let mut listings: Vec<Option<Listing>> = Vec::new();
    for c in &candidates {
        if !(asks.keep_going)() {
            out.stopped = true;
            return Ok(out);
        }
        let listing = Listing::of(c.folder, &below(&events, c.folder), &|| true).ok();
        if listing.is_none() && c.event.is_none() {
            out.unlisted.insert(norm(c.folder));
        }
        listings.push(listing);
    }

    // Those to be relinked at the next look.
    let mut next: HashSet<EventId> = HashSet::new();
    for g in &lost {
        let with = |o: &Gone| out.relinked.contains(&o.event.id) || next.contains(&o.event.id);
        if lost.iter().any(|o| o.inside.contains(&g.event.id) && with(o)) {
            continue;
        }
        let (mut fits, mut all_listed) = (Vec::new(), true);
        for (c, listing) in candidates.iter().zip(&listings) {
            if c.event.is_some_and(|id| !g.seen_again.contains(&id)) {
                continue;
            }
            let Some(listing) = listing else {
                all_listed = false;
                continue;
            };
            let Some(place) = place(g, c.folder, listing).filter(|p| p.fit.likely()) else { continue };
            if !refused(&library.lock().unwrap(), g.event.id, &place.fit.folder)? {
                fits.push((c, listing, place));
            }
        }
        fits.sort_by_key(|(.., p)| (std::cmp::Reverse(p.fit.matched), p.fit.folder_total, !p.sure));
        let Some((c, listing, place)) = fits.first() else {
            // Nothing is it any more: what was offered isn't either.
            if all_listed {
                library.lock().unwrap().withdraw_offers(g.event.id)?;
            }
            continue;
        };
        let to = &place.fit.folder;
        let rival = |o: &Gone| {
            let family = o.event.id == g.event.id || g.inside.contains(&o.event.id) || o.inside.contains(&g.event.id);
            !family && o.fit(to, listing).likely()
        };
        // Offered inside a new folder, it became an event of its own (`offer`), and which folder is the
        // event's looks plain from there: it isn't more so than it was, and the user is asked already.
        let asked = to.parent().is_none_or(|up| norm(up) != norm(root)) && {
            let offers = library.lock().unwrap().relink_offers()?;
            offers.iter().any(|o| o.event == g.event.id && norm(&o.to) == norm(to))
        };
        // Joined with an event removed from Pickadee, one the user sees would go from the screen unsaid.
        let hides = g.event.hidden_at.is_some() && c.event.is_some();
        let certain = all_listed
            && !asked
            && !hides
            && fits.len() == 1
            && place.sure
            && place.fit.certain()
            && !c.touched
            && !lost.iter().any(rival)
            && same_times(g, listing, to);
        // Read before what follows is known, the folder's own event would take the photos one by one.
        let mut wait = || match c.event {
            None => out.unlisted.insert(norm(c.folder)),
            Some(id) => out.waiting.insert(id),
        };
        if asks.gone(&g.event.folder) != Some(true) {
            wait();
            out.back.insert(g.event.id);
            continue;
        }
        if certain && g.event.missing_at.is_none() {
            wait();
            out.soon = true;
            next.insert(g.event.id);
            continue;
        }
        let done = if certain { relink(library, root, g.event, c, &place.fit, asks) } else { Ok(None) };
        match done {
            Ok(Some(true)) => {
                let (id, fit) = (g.event.id, &place.fit);
                eprintln!("event {} moved: relinked, {} of {} files", id.0, fit.matched, fit.event_total);
                out.relinked.push(g.event.id);
            }
            Ok(Some(false)) => {
                out.stopped = true;
                return Ok(out);
            }
            Ok(None) if certain => drop(wait()),
            Ok(None) => match offer(library, root, g.event, c, &place.fit, asks)? {
                Some(true) => {}
                Some(false) => {
                    out.stopped = true;
                    return Ok(out);
                }
                None => drop(wait()),
            },
            // A third event has one of its paths: it stays gone.
            Err(e) => eprintln!("event {} couldn't be relinked: {e:#}", g.event.id.0),
        }
    }
    Ok(out)
}

/// The found events that may be each gone one's folder seen again (spec §5): made after it, their folder
/// there, not read yet or holding by the catalog as much of it as an offer needs. Asked of the catalog, so
/// an event gone for good doesn't have every other listed at each look.
fn seen_again(lib: &Library, lost: &mut [Gone], events: &[Event], there: &dyn Fn(&Event) -> bool) -> Result<()> {
    let gone: HashSet<EventId> = lost.iter().map(|g| g.event.id).collect();
    let moving = lib.events_being_moved()?;
    for g in lost {
        let sizes: HashSet<u64> = g.keys.iter().map(|k| k.size).collect();
        let mut rows: HashMap<EventId, Vec<FileKey>> = HashMap::new();
        for p in lib.photos_of_sizes(&sizes)?.into_iter().filter(|p| !p.missing) {
            rows.entry(p.event).or_default().push(FileKey::of(&p.path, p.size));
        }
        for v in lib.videos_of_sizes(&sizes)?.into_iter().filter(|v| !v.missing) {
            rows.entry(v.event).or_default().push(FileKey::of(&v.path, v.size));
        }
        let enough = pickadee_library::relink::LIKELY * g.keys.len() as f64;
        g.seen_again = events
            .iter()
            .filter(|e| e.origin == Origin::Found && e.id > g.event.id && !g.inside.contains(&e.id))
            .filter(|e| !gone.contains(&e.id) && !moving.contains(&e.id) && there(e))
            .filter(|e| e.read_at.is_none() || rows.get(&e.id).is_some_and(|r| g.matched(r.iter()) as f64 >= enough))
            .map(|e| e.id)
            .collect();
    }
    Ok(())
}

/// The user said the event isn't in `folder`, or in one holding it.
fn refused(lib: &Library, event: EventId, folder: &Path) -> Result<bool> {
    for dir in folder.ancestors() {
        if lib.relink_refused(event, dir)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The catalog still has the event and the candidate as they were when the folder was read, and the user
/// hasn't said meanwhile that `to` isn't the event's.
fn as_read(lib: &Library, event: &Event, c: &Candidate, to: &Path) -> Result<bool> {
    let events = lib.events()?;
    let there = events.iter().find(|e| norm(&e.folder) == norm(c.folder));
    let touched = match there {
        Some(e) => e.hidden_at.is_some() || lib.event_decided_by_hand(e.id)?,
        None => false,
    };
    let same = events.contains(event) && there.map(|e| e.id) == c.event && touched == c.touched;
    Ok(same && !refused(lib, event.id, to)?)
}

/// Relinks a gone event by itself. None when the catalog changed since the folder was read (the next look
/// tells), false when an import began.
fn relink(
    library: &Mutex<Library>,
    root: &Path,
    event: &Event,
    c: &Candidate,
    fit: &Fit,
    asks: &Asks,
) -> Result<Option<bool>> {
    {
        let lib = library.lock().unwrap();
        if !(asks.keep_going)() {
            return Ok(Some(false));
        }
        if !as_read(&lib, event, c, &fit.folder)? {
            return Ok(None);
        }
    }
    let files = (fit.matched, fit.event_total);
    // Asked again under the lock the relink is written with. The part of a found event made one of its own
    // meanwhile must be untouched as well.
    let still = |lib: &Library| -> Result<bool> {
        let split = lib.events()?.into_iter().find(|e| norm(&e.folder) == norm(&fit.folder));
        Ok(as_read(lib, event, c, &fit.folder)? && !split.map_or(Ok(false), |e| lib.event_decided_by_hand(e.id))?)
    };
    join(library, asks.reads, root, event.id, &event.folder, &fit.folder, true, files, asks.keep_going, &still)
}

/// `folders::add`, after the reads `reads` knows of.
fn split(library: &Mutex<Library>, reads: Option<&NasState>, root: &Path, folder: &Path) -> Result<EventId> {
    crate::folders::add(library, reads.unwrap_or(&NasState::default()), root, folder)
}

/// Relinks `event`, in `from` as far as the catalog knows, to the folder `to`, by itself (`automatic`) or
/// not; `files` of it were found there, of how many. When `to` lies inside a found event that has its photos
/// already (the event was copied into a year folder, then deleted), that part is first made an event of its
/// own, which joins this one: a path is in the catalog once. An event named by its folder takes the new name.
/// None when the event isn't in `from` any more or `still` says no of the catalog right before it is written,
/// false when `keep_going` says no; an error when a third event has one of the new paths.
#[allow(clippy::too_many_arguments)]
fn join(
    library: &Mutex<Library>,
    reads: Option<&NasState>,
    root: &Path,
    event: EventId,
    from: &Path,
    to: &Path,
    automatic: bool,
    files: (usize, usize),
    keep_going: &dyn Fn() -> bool,
    still: &dyn Fn(&Library) -> Result<bool>,
) -> Result<Option<bool>> {
    let inside_found = {
        let lib = library.lock().unwrap();
        let events = lib.events()?;
        let taken = events.iter().any(|e| norm(&e.folder) == norm(to));
        let holder = events.iter().find(|e| e.origin == Origin::Found && e.id != event && under(to, &e.folder));
        match holder {
            Some(h) if !taken => lib.has_files(h.id)?,
            _ => false,
        }
    };
    // A read of the part mustn't add to it while it joins.
    let part = if inside_found { Some(split(library, reads, root, to)?) } else { None };
    let _read = part.zip(reads).map(|(part, reads)| reads.take(part));
    let lib = library.lock().unwrap();
    if !keep_going() {
        return Ok(Some(false));
    }
    let e = lib.event(event)?;
    if e.folder != from || !still(&lib)? {
        return Ok(None);
    }
    lib.relink_event(event, to, automatic, files.0, files.1)?;
    lib.forget_failed_reads(event)?;
    named_by_folder(&lib, event)?;
    Ok(Some(true))
}

/// A found event takes the name of the folder it has now.
fn named_by_folder(lib: &Library, event: EventId) -> Result<()> {
    let e = lib.event(event)?;
    if e.origin == Origin::Found {
        let Some(folder) = e.folder.file_name().and_then(|n| n.to_str()) else { bail!("the folder has no name") };
        let (name, _) = found::parse_folder(folder, e.first_day);
        if name != e.name {
            lib.set_found_event_name(event, &name, None)?;
        }
    }
    Ok(())
}

/// Offers the folder as the gone event's. One inside a new top-level folder becomes a found event here, so
/// that its photos can be seen and that accepting it joins the two; a top-level one becomes it in the look.
/// Answers as `relink` does.
fn offer(
    library: &Mutex<Library>,
    root: &Path,
    event: &Event,
    c: &Candidate,
    fit: &Fit,
    asks: &Asks,
) -> Result<Option<bool>> {
    {
        let lib = library.lock().unwrap();
        if !(asks.keep_going)() {
            return Ok(Some(false));
        }
        if !as_read(&lib, event, c, &fit.folder)? {
            return Ok(None);
        }
        lib.offer_relink(event.id, &fit.folder, fit.matched, fit.event_total)?;
    }
    if c.event.is_none() && fit.folder != c.folder {
        if let Err(e) = split(library, asks.reads, root, &fit.folder) {
            eprintln!("the folder offered to event {} is no event of its own: {e:#}", event.id.0);
        }
    }
    Ok(Some(true))
}

// ----- What the user asks for (spec §9) ------------------------------------------------------------

pub const IMPORTING: &str = "An import is running: try again once it is done.";
const LEFT: &str = "Another folder is being looked at.";
const UNREADABLE: &str = "This folder can't be read (is its drive connected?).";
const NOT_REACHED: &str = "This folder can't be reached.";
const WHOLE_DRIVE: &str = "A whole drive can't be an event's folder: open the one the photos are in.";
const WHOLE_LIBRARY: &str = "The whole library is in this folder: open the one the event's photos are in.";
const NO_FILES: &str = "This event has no photos to look for.";
const NONE_HERE: &str = "None of the event's photos are in this folder.";
const BACK: &str = "The event's folder is back where it was.";
const CHANGED: &str = "The event or the folder has changed meanwhile: try again.";
const NOT_OFFERED: &str = "This folder isn't suggested any more.";
const NOTHING_TO_UNDO: &str = "The event has moved again since: there is nothing to undo.";
/// The catalog's note with the last relink of the line on Home the user closed.
const FOLLOWED_CLOSED: &str = "followed_closed";
/// "library-check" is sent at most this often.
const TELL_EVERY: Duration = Duration::from_millis(100);

/// What relinking by hand keeps between two commands (`AppState::relink`).
#[derive(Default)]
pub struct RelinkState {
    /// One change at a time: it waits for the reads of the events it changes (`NasState::take`).
    pub(crate) one: Mutex<()>,
    /// The number of the last folder opened or counted in "Locate folder", and of the last library folder
    /// checked: one with an older number stops.
    located: AtomicU64,
    checked: AtomicU64,
    elsewhere: Mutex<Option<Elsewhere>>,
}

/// The events the last library check found elsewhere in `root`.
struct Elsewhere {
    root: PathBuf,
    events: Vec<Elsewhen>,
}

/// An event, its folder once the catalog follows the new library folder, and the one it was found in.
type Elsewhen = (EventId, PathBuf, PathBuf);

/// Where an event's folder may be now (a card's "Moved to …?").
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Offer {
    pub id: i64,
    /// Relative to the library when inside it, else whole.
    pub folder: String,
    pub matched: usize,
    pub total: usize,
}

/// An event that followed its folder by itself; `id` is the relink's.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FollowedEvent {
    pub id: i64,
    pub event: i64,
    pub name: String,
    pub folder: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LocateCrumb {
    pub name: String,
    /// None: the list of drives.
    pub path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LocateFolder {
    pub name: String,
    pub path: String,
    pub event: Option<EventRef>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LocateListing {
    pub trail: Vec<LocateCrumb>,
    pub path: Option<String>,
    pub folders: Vec<LocateFolder>,
}

/// How much of an event a folder has.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocateCheck {
    pub photos: usize,
    pub photos_total: usize,
    pub videos: usize,
    pub videos_total: usize,
    /// The event that has this folder already: the two become one.
    pub joins: Option<String>,
    /// Why the event can't be relinked here.
    pub refusal: Option<String>,
}

/// Where the library's events are in another folder.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LibraryCheck {
    pub total: usize,
    pub same: usize,
    pub elsewhere: usize,
    pub missing: Vec<String>,
}

#[derive(Clone, Serialize)]
struct Checking {
    done: usize,
    total: usize,
}

/// An event's name on the screens; its first day when it has none.
fn name_of(e: &Event) -> String {
    if e.name.trim().is_empty() { e.first_day.to_string() } else { e.name.clone() }
}

/// A folder as the screens show it: relative to the library when inside it, else whole.
fn shown(folder: &Path, root: Option<&Path>) -> String {
    match root {
        Some(root) if under(folder, root) => {
            folder.components().skip(root.components().count()).collect::<PathBuf>().display().to_string()
        }
        _ => folder.display().to_string(),
    }
}

/// The folder on offer to each event that isn't found.
pub fn offers(lib: &Library) -> Result<HashMap<EventId, Offer>> {
    let root = lib.library_root()?;
    let offer = |o: pickadee_library::Relink| {
        (o.event, Offer { id: o.id, folder: shown(&o.to, root.as_deref()), matched: o.matched, total: o.total })
    };
    Ok(lib.relink_offers()?.into_iter().map(offer).collect())
}

/// The last relink of the line on Home the user closed.
fn followed_closed(lib: &Library) -> Result<i64> {
    Ok(lib.notes(FOLLOWED_CLOSED)?.get(FOLLOWED_CLOSED).and_then(|n| n.parse().ok()).unwrap_or(0))
}

/// The events that followed their folder by themselves and still are there, newest first, since the user
/// closed the line. Not those removed from Pickadee.
pub fn followed(lib: &Library) -> Result<Vec<FollowedEvent>> {
    let relinks = lib.relinks_followed(followed_closed(lib)?)?;
    if relinks.is_empty() {
        return Ok(Vec::new());
    }
    let (root, events) = (lib.library_root()?, lib.shown_events()?);
    let mut told = HashSet::new();
    let mut out = Vec::new();
    for r in relinks {
        let Some(e) = events.iter().find(|e| e.id == r.event && norm(&e.folder) == norm(&r.to)) else { continue };
        // One that went away and back has two: the last can be undone.
        if told.insert(e.id) {
            let folder = shown(&e.folder, root.as_deref());
            out.push(FollowedEvent { id: r.id, event: e.id.0, name: name_of(e), folder });
        }
    }
    Ok(out)
}

/// The cards of the events whose drive or share didn't answer at the last look say so. Nothing is asked of
/// the storage here.
pub fn mark_away(nas: &NasState, cards: &mut [crate::commands::EventCard]) {
    let away = nas.away.lock().unwrap();
    for c in cards.iter_mut().filter(|c| away.contains(&EventId(c.id))) {
        (c.away, c.missing) = (true, true);
    }
}

/// An error as one sentence.
fn sentence(e: anyhow::Error) -> String {
    let e = format!("{e:#}");
    if e.contains("UNIQUE constraint") {
        return "Another event has photos of this folder already: nothing was changed.".into();
    }
    let mut chars = e.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    format!("{first}{}{}", chars.as_str(), if e.ends_with('.') { "" } else { "." })
}

fn not_importing(state: &AppState) -> Result<(), String> {
    if state.cards.importing() { Err(IMPORTING.into()) } else { Ok(()) }
}

fn library_folder(state: &AppState) -> PathBuf {
    state.config.lock().unwrap().library.clone()
}

/// Refuses a path on the library's storage while that doesn't answer.
fn answers(state: &AppState, path: &Path) -> Result<(), String> {
    if crate::storage::away(state, path) {
        return Err(crate::storage::away_message(&state.storage.status.lock().unwrap()));
    }
    Ok(())
}

/// A whole path, with no `.` or `..` in it.
fn is_plain(path: &Path) -> bool {
    use std::path::Component::{CurDir, ParentDir};
    path.is_absolute() && !path.components().any(|c| matches!(c, CurDir | ParentDir))
}

/// Refuses what is never an event's folder, which isn't worth counting: a drive or a share itself, the
/// library, a folder around it.
fn can_be_picked(root: &Path, path: &Path) -> Result<(), String> {
    if !is_plain(path) {
        return Err(UNREADABLE.into());
    }
    if path.parent().is_none() {
        return Err(WHOLE_DRIVE.into());
    }
    if norm(path) == norm(root) || under(root, path) {
        return Err(WHOLE_LIBRARY.into());
    }
    Ok(())
}

/// What relinking an event to a folder by hand would do, as the catalog has it.
struct Standing {
    event: Event,
    /// The event that has the folder: it joins this one.
    joins: Option<Event>,
    /// The folder is a part of a found event, made one of its own first (`join`).
    splits: bool,
    refusal: Option<String>,
}

/// What `relink_event` refuses is refused here too, before anything is read.
fn standing(lib: &Library, root: &Path, id: EventId, to: &Path) -> Result<Standing> {
    let events = lib.events()?;
    let event = events.iter().find(|e| e.id == id).context("the event isn't in Pickadee any more")?.clone();
    let from = norm(&event.folder);
    let joins = events.iter().find(|e| e.id != id && norm(&e.folder) == norm(to));
    // Those inside the event's folder move with it. Where one goes may be an event found there since.
    let along = |e: &Event| e.id == id || under(&e.folder, &event.folder);
    let goes: HashSet<String> =
        events.iter().filter(|e| along(e)).map(|e| format!("{}{}", norm(to), &norm(&e.folder)[from.len()..])).collect();
    let holds = events.iter().find(|e| {
        under(&e.folder, to) && !along(e) && !(e.origin == Origin::Found && goes.contains(&norm(&e.folder)))
    });
    let holder = events.iter().find(|e| e.id != id && under(to, &e.folder));
    let mut names = to.ancestors().take_while(|dir| under(dir, root)).collect::<Vec<_>>();
    if names.is_empty() {
        names.push(to);
    }
    let no_events = names.iter().filter_map(|dir| dir.file_name()?.to_str()).any(|name| {
        pickadee_library::is_rejects_dir(name) || found::is_skipped_dir(name)
    });
    let title = crate::folders::title;
    let refusal = if no_events {
        Some("This is a rejects, video or system folder: it can't be an event's.".into())
    } else if norm(to) == from {
        Some("This is the event's folder already.".into())
    } else if under(to, &event.folder) {
        Some("This folder is inside the event's own.".into())
    } else if let Some(e) = joins.filter(|e| e.origin != Origin::Found) {
        Some(format!("This folder is the event {}, which Pickadee made: the two can't become one.", title(e)))
    } else if let Some(e) = holds {
        Some(format!("It holds the event {}: an event can't be inside another.", title(e)))
    } else if let Some(e) = holder.filter(|e| e.origin != Origin::Found) {
        Some(format!("It is inside {}, an event Pickadee made: its photos are that event's.", title(e)))
    } else if let Some(e) = holder.filter(|_| joins.is_none() && !under(to, root)) {
        Some(format!("It is inside the event {}: its photos are that event's.", title(e)))
    } else if lib.events_being_moved()?.contains(&id) {
        Some("Photos of this event are being moved to or from its rejects: try again once that is done.".into())
    } else {
        None
    };
    let splits = joins.is_none() && holder.is_some();
    Ok(Standing { joins: joins.cloned(), splits, refusal, event })
}

/// The folders of `path` for "Locate folder": of the library (its own when None, or the nearest folder still
/// there above where the event was), or with `pc` of this computer (its drives when None, and the library's share).
fn folders_at(state: &AppState, event: EventId, path: Option<&Path>, pc: bool) -> Result<LocateListing, String> {
    not_importing(state)?;
    // What is counted now isn't waited for.
    state.relink.located.fetch_add(1, Ordering::SeqCst);
    let root = library_folder(state);
    let crumb = |name: &str, path: Option<&Path>| LocateCrumb {
        name: name.to_string(),
        path: path.map(|p| p.display().to_string()),
    };
    let drive_name = |drive: &Path| drive.display().to_string().trim_end_matches('\\').to_string();
    let events = state.library.lock().unwrap().events().map_err(sentence)?;
    let entry = |(name, path): (String, PathBuf)| LocateFolder {
        name,
        event: events.iter().find(|e| norm(&e.folder) == norm(&path)).map(EventRef::of),
        path: path.display().to_string(),
    };
    if pc && path.is_none() {
        let mut drives = pickadee_ingest::volumes::drives();
        drives.extend(root.ancestors().last().filter(|share| share.starts_with(r"\\")).map(Path::to_path_buf));
        let folders = drives.into_iter().map(|d| entry((drive_name(&d), d))).collect();
        return Ok(LocateListing { trail: vec![crumb("This computer", None)], path: None, folders });
    }
    answers(state, path.unwrap_or(&root))?;
    let dir = match path {
        Some(path) => path.to_path_buf(),
        None => {
            let was = events.iter().find(|e| e.id == event).map(|e| e.folder.clone()).unwrap_or_default();
            let above = was.ancestors().skip(1).take_while(|dir| under(dir, &root)).find(|dir| dir.is_dir());
            above.unwrap_or(&root).to_path_buf()
        }
    };
    let trail = if pc {
        if !is_plain(&dir) {
            return Err(UNREADABLE.into());
        }
        let mut down: Vec<&Path> = dir.ancestors().collect();
        down.reverse();
        let named = |d: &Path| d.file_name().map_or_else(|| drive_name(d), |n| n.to_string_lossy().into_owned());
        std::iter::once(crumb("This computer", None)).chain(down.into_iter().map(|d| crumb(&named(d), Some(d)))).collect()
    } else {
        crate::folders::inside_library(&root, &dir).map_err(|_| "This folder isn't in the library.".to_string())?;
        let crumbs = crate::folders::trail(&root, &dir).into_iter();
        crumbs.map(|c| LocateCrumb { name: c.name, path: Some(c.path) }).collect()
    };
    let mut folders = crate::folders::subfolders(&dir).map_err(|_| UNREADABLE.to_string())?;
    if pc {
        folders.retain(|(_, path)| !is_hidden(path));
    }
    folders.sort_by_key(|(name, _)| name.to_lowercase());
    // The library's names start with their date: the newest first, as in "Add a folder".
    if !pc {
        folders.reverse();
    }
    let folders = folders.into_iter().map(entry).collect();
    Ok(LocateListing { trail, path: Some(dir.display().to_string()), folders })
}

/// A folder Windows hides, as a drive has at its top.
fn is_hidden(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 0x2;
        std::fs::symlink_metadata(path).is_ok_and(|m| m.file_attributes() & HIDDEN != 0)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

/// How much of the event is in the folder `to`, by the names and sizes of its files. Nothing is written.
fn count_in(state: &AppState, id: EventId, to: &Path) -> Result<LocateCheck, String> {
    not_importing(state)?;
    let mine = state.relink.located.fetch_add(1, Ordering::SeqCst) + 1;
    let go = || state.relink.located.load(Ordering::SeqCst) == mine && !state.cards.importing();
    can_be_picked(&library_folder(state), to)?;
    answers(state, to)?;
    let events = state.library.lock().unwrap().events().map_err(sentence)?;
    let (now, gone) = {
        let lib = state.library.lock().unwrap();
        let now = standing(&lib, &library_folder(state), id, to).map_err(sentence)?;
        let event = events.iter().find(|e| e.id == id).ok_or(CHANGED)?;
        (now, Gone::of(&lib, event, &events).map_err(sentence)?.ok_or(NO_FILES)?)
    };
    let listing = Listing::of(to, &below(&events, to), &go).map_err(|_| {
        // Stopped, or it can't be listed.
        not_importing(state).err().unwrap_or_else(|| if go() { UNREADABLE.into() } else { LEFT.into() })
    })?;
    let of = |photo: bool| {
        let there = listing.files.iter().filter(|(path, _)| listing.photos.contains_key(path) == photo);
        let total = gone.files.iter().filter(|f| (f.kind == FileKind::Photo) == photo).count();
        (gone.matched(there.map(|(_, key)| key)), total)
    };
    let ((photos, photos_total), (videos, videos_total)) = (of(true), of(false));
    let joins = now.joins.filter(|_| now.refusal.is_none()).map(|e| name_of(&e));
    Ok(LocateCheck { photos, photos_total, videos, videos_total, joins, refusal: now.refusal })
}

/// Who says that a folder is the event's.
#[derive(Clone, Copy, PartialEq)]
enum Said {
    /// The user, who picked it: any share will do, down to one photo.
    Picked,
    /// The user, who took this offer.
    Offered(i64),
    /// The check of another library folder, which the user saved: as sure as it was then, and undone like
    /// what the app does by itself, since nobody named the folder.
    Checked,
}

/// Relinks the event to `to`: the folder is listed again, and under the catalog's lock the event and the
/// folder must be what they were before. The event is then the next to be read.
fn relink_event(state: &AppState, id: EventId, to: &Path, said: Said) -> Result<(), String> {
    let _one = state.relink.one.lock().unwrap();
    not_importing(state)?;
    let root = library_folder(state);
    can_be_picked(&root, to)?;
    let events = state.library.lock().unwrap().events().map_err(sentence)?;
    let (before, gone) = {
        let lib = state.library.lock().unwrap();
        let before = standing(&lib, &root, id, to).map_err(sentence)?;
        let event = events.iter().find(|e| e.id == id && e.folder == before.event.folder).ok_or(CHANGED)?;
        (before, Gone::of(&lib, event, &events).map_err(sentence)?.ok_or(NO_FILES)?)
    };
    if let Some(why) = before.refusal {
        return Err(why);
    }
    let from = &before.event.folder;
    answers(state, from)?;
    answers(state, to)?;
    let go = || !state.cards.importing();
    let free = |_: &Path| Err(std::io::Error::from(std::io::ErrorKind::Unsupported));
    // A folder that is there isn't gone: what is elsewhere is a copy. The next look puts the card right.
    if Asks::new(&go, &|path| path.try_exists(), &free).gone(from) == Some(false) {
        state.nas.glance();
        return Err(BACK.into());
    }
    let listing = Listing::of(to, &below(&events, to), &go)
        .map_err(|_| not_importing(state).err().unwrap_or_else(|| UNREADABLE.into()))?;
    let fit = gone.fit(to, &listing);
    if fit.matched == 0 || (said == Said::Checked && !(fit.likely() && same_times(&gone, &listing, to))) {
        return Err(NONE_HERE.into());
    }
    // A read of one of these lists the folder it had, and would write what it found there after.
    let touched = |e: &&Event| [from.as_path(), to].iter().any(|f| norm(&e.folder) == norm(f) || under(&e.folder, f));
    let _reads: Vec<_> = events.iter().filter(touched).map(|e| state.nas.take(e.id)).collect();
    let still = |lib: &Library| -> Result<bool> {
        if let Said::Offered(offer) = said {
            if !lib.relink_offers()?.iter().any(|o| o.id == offer && o.event == id && norm(&o.to) == norm(to)) {
                return Ok(false);
            }
        }
        let now = standing(lib, &root, id, to)?;
        let as_before = now.joins.as_ref().map(|e| e.id) == before.joins.as_ref().map(|e| e.id);
        // `join` made the folder an event of its own. One a look made of it may be being read: not that one.
        let part = before.splits && now.joins.is_some_and(|e| e.origin == Origin::Found);
        Ok(now.refusal.is_none() && (as_before || part))
    };
    let files = (fit.matched, fit.event_total);
    let nas = Some(&state.nas);
    match join(&state.library, nas, &root, id, from, to, said == Said::Checked, files, &go, &still) {
        Ok(Some(true)) => {}
        Ok(Some(false)) => return Err(IMPORTING.into()),
        Ok(None) => return Err(CHANGED.into()),
        Err(e) => return Err(sentence(e)),
    }
    state.nas.read_first(id);
    // A look that runs now may still say its old drive doesn't answer: the next one won't.
    if state.nas.away.lock().unwrap().remove(&id) {
        state.nas.glance();
    }
    Ok(())
}

/// The offer as it is; an error when it isn't one any more (the folder came back, or was taken).
fn offered(lib: &Library, id: i64) -> Result<pickadee_library::Relink, String> {
    let offer = lib.relink_offers().map_err(sentence)?.into_iter().find(|o| o.id == id);
    offer.ok_or_else(|| NOT_OFFERED.into())
}

/// "Relink" on a card: the event it was.
fn accept(state: &AppState, id: i64) -> Result<EventId, String> {
    not_importing(state)?;
    let offer = offered(&state.library.lock().unwrap(), id)?;
    relink_event(state, offer.event, &offer.to, Said::Offered(id))?;
    Ok(offer.event)
}

/// "Not this one" on a card. The next look makes an event of the folder.
fn refuse(state: &AppState, id: i64) -> Result<EventId, String> {
    let _one = state.relink.one.lock().unwrap();
    let lib = state.library.lock().unwrap();
    not_importing(state)?;
    let offer = offered(&lib, id)?;
    lib.refuse_relink(id).map_err(sentence)?;
    drop(lib);
    state.nas.glance();
    Ok(offer.event)
}

/// Takes a relink back; the next look tells where the event stands then.
fn undo(state: &AppState, id: i64) -> Result<EventId, String> {
    let _one = state.relink.one.lock().unwrap();
    not_importing(state)?;
    let (relink, touched) = {
        let lib = state.library.lock().unwrap();
        let relink = lib.relink(id).map_err(|_| NOTHING_TO_UNDO)?;
        let ids = |f: &Path, e: &Event| norm(&e.folder) == norm(f) || under(&e.folder, f);
        let events = lib.events().map_err(sentence)?;
        let touched: Vec<EventId> =
            events.iter().filter(|e| ids(&relink.from, e) || ids(&relink.to, e)).map(|e| e.id).collect();
        (relink, touched)
    };
    let _reads: Vec<_> = touched.into_iter().map(|e| state.nas.take(e)).collect();
    {
        let lib = state.library.lock().unwrap();
        not_importing(state)?;
        let done = lib.relink(id).is_ok_and(|r| r.status == pickadee_library::RelinkStatus::Done);
        let there = lib.event(relink.event).is_ok_and(|e| norm(&e.folder) == norm(&relink.to));
        if !done || !there {
            return Err(NOTHING_TO_UNDO.into());
        }
        lib.undo_relink(id).map_err(sentence)?;
        named_by_folder(&lib, relink.event).map_err(sentence)?;
    }
    state.nas.glance();
    Ok(relink.event)
}

/// Closes Home's line for every relink up to this one; during an import too, as only a note is kept.
fn close(state: &AppState, up_to: i64) -> Result<(), String> {
    let lib = state.library.lock().unwrap();
    if up_to > followed_closed(&lib).map_err(sentence)? {
        lib.set_note(FOLLOWED_CLOSED, &up_to.to_string()).map_err(sentence)?;
    }
    Ok(())
}

/// Where the events of the library `old` are in the folder `new`: where they were in the old one, or in
/// another folder of it. Found elsewhere is what is sure but for the shares an event relinked by itself
/// needs: at least half of its files, in one folder that is no other event's, taken when the catalog says.
/// The others count as missing; after Save, the look offers what may be theirs. `progress(done, total)`
/// follows it. Nothing is written.
fn look_in(
    library: &Mutex<Library>,
    old: &Path,
    new: &Path,
    go: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<(LibraryCheck, Vec<Elsewhen>)> {
    let tops = crate::folders::subfolders(new)?;
    let (events, counted) = {
        let lib = library.lock().unwrap();
        let events = lib.events()?;
        let mut counted = HashSet::new();
        for e in events.iter().filter(|e| e.hidden_at.is_none() && under(&e.folder, old)) {
            // Pickadee's own event has no folder until its first photo.
            if e.origin == Origin::Found || lib.has_files(e.id)? {
                counted.insert(e.id);
            }
        }
        (events, counted)
    };
    let there = |e: &Event| new.join(e.folder.components().skip(old.components().count()).collect::<PathBuf>());
    let (mut same, mut others) = (Vec::new(), Vec::new());
    for e in events.iter().filter(|e| counted.contains(&e.id)) {
        if !go() {
            bail!("stopped");
        }
        if there(e).is_dir() { same.push(e) } else { others.push(e) }
    }
    let total = counted.len();
    progress(same.len(), total);
    // The folders that are an event's there.
    let mut taken: HashSet<String> = same.iter().map(|e| norm(&there(e))).collect();
    taken.extend(events.iter().filter(|e| !under(&e.folder, old)).map(|e| norm(&e.folder)));
    // One removed from Pickadee keeps its folder.
    taken.extend(events.iter().filter(|e| e.hidden_at.is_some() && under(&e.folder, old)).map(|e| norm(&there(e))));
    // What the user said of a folder of the old library holds for the same one in the new.
    let said_no = |event: EventId, to: &Path| -> Result<bool> {
        let lib = library.lock().unwrap();
        let was = old.join(to.components().skip(new.components().count()).collect::<PathBuf>());
        Ok(refused(&lib, event, to)? || refused(&lib, event, &was)?)
    };
    let mut lost = Vec::new();
    {
        let lib = library.lock().unwrap();
        for e in &others {
            lost.extend(Gone::of(&lib, e, &events)?);
        }
    }
    let mut places: Vec<(EventId, usize, Place)> = Vec::new();
    let (mut listings, mut all_listed) = (Vec::new(), true);
    for (i, (_, top)) in tops.iter().enumerate() {
        if lost.is_empty() {
            break;
        }
        if !taken.contains(&norm(top)) {
            match Listing::of(top, &taken, go) {
                Ok(listing) => {
                    let before = places.len();
                    for g in &lost {
                        let Some(place) = place(g, top, &listing).filter(|p| p.fit.likely()) else { continue };
                        if !said_no(g.event.id, &place.fit.folder)? {
                            places.push((g.event.id, listings.len(), place));
                        }
                    }
                    if places.len() > before {
                        listings.push(listing);
                    }
                }
                Err(e) if !go() => return Err(e),
                Err(_) => all_listed = false,
            }
        }
        progress(same.len() + others.len() * (i + 1) / tops.len(), total);
    }
    let mut elsewhere: Vec<Elsewhen> = Vec::new();
    for g in &lost {
        if !go() {
            bail!("stopped");
        }
        let mut its = places.iter().filter(|(id, ..)| *id == g.event.id);
        let (Some((_, listing, place)), None) = (its.next(), its.next()) else { continue };
        let (listing, to) = (&listings[*listing], &place.fit.folder);
        let rival = |o: &Gone| {
            let family = o.event.id == g.event.id || g.inside.contains(&o.event.id) || o.inside.contains(&g.event.id);
            !family && o.fit(to, listing).likely()
        };
        if all_listed && place.sure && !lost.iter().any(rival) && same_times(g, listing, to) {
            elsewhere.push((g.event.id, there(g.event), to.clone()));
        }
    }
    // It went away on the way: what wasn't found may be there.
    if !new.is_dir() {
        bail!("{} doesn't answer any more", new.display());
    }
    let missing: Vec<String> =
        others.iter().filter(|e| !elsewhere.iter().any(|(id, ..)| *id == e.id)).map(|e| name_of(e)).collect();
    // An event holding others goes first: they move with it.
    elsewhere.sort_by_key(|(id, from, _)| (from.components().count(), *id));
    Ok((LibraryCheck { total, same: same.len(), elsewhere: elsewhere.len(), missing }, elsewhere))
}

/// `look_in` for Settings, which keeps what it found for `relink_checked`.
fn check(state: &AppState, path: &Path, progress: &mut dyn FnMut(usize, usize)) -> Result<LibraryCheck, String> {
    let mine = state.relink.checked.fetch_add(1, Ordering::SeqCst) + 1;
    *state.relink.elsewhere.lock().unwrap() = None;
    not_importing(state)?;
    if !is_plain(path) {
        return Err(crate::config::LIBRARY_PATH.into());
    }
    let go = || state.relink.checked.load(Ordering::SeqCst) == mine && !state.cards.importing();
    let (check, events) = look_in(&state.library, &library_folder(state), path, &go, progress).map_err(|_| {
        not_importing(state).err().unwrap_or_else(|| if go() { NOT_REACHED.into() } else { LEFT.into() })
    })?;
    let mut elsewhere = state.relink.elsewhere.lock().unwrap();
    if !go() {
        return Err(LEFT.into());
    }
    *elsewhere = Some(Elsewhere { root: path.to_path_buf(), events });
    Ok(check)
}

/// Relinks what the last check of the library folder `path` found elsewhere, now that it is the library: how
/// many. One that isn't as it was then is left to the look.
fn relink_checked(state: &AppState, path: &Path) -> Result<Vec<EventId>, String> {
    not_importing(state)?;
    let is_it = |root: &Path| norm(root) == norm(path);
    let found = state.relink.elsewhere.lock().unwrap().take_if(|e| is_it(&e.root));
    let Some(found) = found.filter(|_| is_it(&library_folder(state))) else { return Ok(Vec::new()) };
    let mut done = Vec::new();
    for (id, from, to) in found.events {
        let now = state.library.lock().unwrap().event(id).map(|e| norm(&e.folder)).unwrap_or_default();
        // It moved with the event around it, or the look was faster.
        if now == norm(&to) {
            done.push(id);
        } else if now == norm(&from) {
            match relink_event(state, id, &to, Said::Checked) {
                Ok(()) => done.push(id),
                Err(why) if why == IMPORTING => break,
                Err(why) => eprintln!("event {} stays not found: {why}", id.0),
            }
        }
    }
    Ok(done)
}

/// Runs `f` off the main thread.
async fn off_main<R: Runtime, T: Send + 'static>(
    app: AppHandle<R>,
    f: impl FnOnce(&AppHandle<R>, &AppState) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || f(&app, &app.state::<AppState>())).await.map_err(|e| e.to_string())?
}

/// `off_main` for what changes an event: the screens showing it read it again.
async fn changing<R: Runtime>(
    app: AppHandle<R>,
    f: impl FnOnce(&AppState) -> Result<EventId, String> + Send + 'static,
) -> Result<(), String> {
    off_main(app, move |app, state| {
        let event = f(state)?;
        tell_screens(app, event, &Default::default());
        Ok(())
    })
    .await
}

/// "Locate folder": the folders under `path`, and the way there.
#[tauri::command]
pub async fn locate_folders<R: Runtime>(
    app: AppHandle<R>,
    event: i64,
    path: Option<String>,
    pc: bool,
) -> Result<LocateListing, String> {
    off_main(app, move |_, state| folders_at(state, EventId(event), path.as_deref().map(Path::new), pc)).await
}

/// "Locate folder": how many of the event's photos and videos the folder has.
#[tauri::command]
pub async fn locate_check<R: Runtime>(app: AppHandle<R>, event: i64, path: String) -> Result<LocateCheck, String> {
    off_main(app, move |_, state| count_in(state, EventId(event), Path::new(&path))).await
}

/// "Locate folder": this folder is the event's.
#[tauri::command]
pub async fn relink_to<R: Runtime>(app: AppHandle<R>, event: i64, path: String) -> Result<(), String> {
    changing(app, move |state| {
        relink_event(state, EventId(event), Path::new(&path), Said::Picked).map(|()| EventId(event))
    })
    .await
}

#[tauri::command]
pub async fn accept_offer<R: Runtime>(app: AppHandle<R>, offer: i64) -> Result<(), String> {
    changing(app, move |state| accept(state, offer)).await
}

#[tauri::command]
pub async fn refuse_offer<R: Runtime>(app: AppHandle<R>, offer: i64) -> Result<(), String> {
    changing(app, move |state| refuse(state, offer)).await
}

#[tauri::command]
pub async fn undo_relink<R: Runtime>(app: AppHandle<R>, id: i64) -> Result<(), String> {
    changing(app, move |state| undo(state, id)).await
}

/// Closes the line of the events that followed their folder, up to this relink.
#[tauri::command]
pub async fn close_followed<R: Runtime>(app: AppHandle<R>, up_to: i64) -> Result<(), String> {
    off_main(app, move |_, state| close(state, up_to)).await
}

/// Settings: where the events are in another library folder. "library-check" tells how far it is.
#[tauri::command]
pub async fn check_library<R: Runtime>(app: AppHandle<R>, path: String) -> Result<LibraryCheck, String> {
    off_main(app, move |app, state| {
        let told: Cell<Option<Instant>> = Cell::new(None);
        check(state, Path::new(&path), &mut |done, total| {
            if told.get().is_none_or(|t| t.elapsed() >= TELL_EVERY) {
                told.set(Some(Instant::now()));
                let _ = app.emit("library-check", Checking { done, total });
            }
        })
    })
    .await
}

/// Settings, once the new library folder is saved: relinks what `check_library` found elsewhere in it.
#[tauri::command]
pub async fn relink_library<R: Runtime>(app: AppHandle<R>, path: String) -> Result<usize, String> {
    off_main(app, move |app, state| {
        let done = relink_checked(state, Path::new(&path))?;
        done.iter().for_each(|e| tell_screens(app, *e, &Default::default()));
        Ok(done.len())
    })
    .await
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::nas::tests::*;
    use crate::nas::{Look, NasState, ReadReport, find, find_with, next_round, read_event};
    use pickadee_ingest::testkit::{sony_sidecar, write};
    use pickadee_library::{Change, PhotoId, Source, Verdict};
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::io;

    /// A look, and the one soon after it when a folder is to be seen gone twice.
    fn looked(root: &Path, library: &Mutex<Library>) -> Look {
        let first = find(library, root, GO).unwrap();
        if !first.soon {
            return first;
        }
        let mut second = find(library, root, GO).unwrap();
        assert!(!second.soon, "twice is enough");
        second.relinked.splice(0..0, first.relinked);
        second
    }

    /// The look and the round after it, as the background thread runs them; nothing on disk may change.
    fn round(root: &Path, library: &Mutex<Library>) -> (Look, BTreeMap<EventId, ReadReport>) {
        let before = tree(root);
        let look = looked(root, library);
        let order = next_round(&library.lock().unwrap(), &look, &[], true).unwrap();
        let first: HashSet<_> = order.iter().take(look.relinked.len()).copied().collect();
        let shown = look.relinked.iter().copied().filter(|e| look.present.contains(e)).collect::<HashSet<_>>();
        assert!(first.is_superset(&shown), "what was relinked is read first");
        let reads = order.into_iter().map(|e| (e, read_event(library, e, &mut |_, _| {}, GO).unwrap())).collect();
        assert_eq!(tree(root), before, "a round changed something on disk");
        (look, reads)
    }

    /// A round that finds everything as the catalog has it.
    fn settled(root: &Path, library: &Mutex<Library>) {
        let before = library.lock().unwrap().events().unwrap();
        let (look, reads) = round(root, library);
        assert_eq!((look.relinked.len(), look.again), (0, false));
        for (event, r) in reads {
            assert_eq!(r, ReadReport::default(), "event {}", event.0);
        }
        let after = library.lock().unwrap().events().unwrap();
        assert_eq!(after.len(), before.len());
        for (a, b) in after.iter().zip(&before) {
            assert_eq!((a.id, &a.folder, &a.name, &a.missing_at), (b.id, &b.folder, &b.name, &b.missing_at));
        }
    }

    fn event(library: &Mutex<Library>, id: EventId) -> Event {
        library.lock().unwrap().event(id).unwrap()
    }

    fn count(library: &Mutex<Library>) -> usize {
        library.lock().unwrap().events().unwrap().len()
    }

    fn at(library: &Mutex<Library>, folder: &Path) -> Option<EventId> {
        library.lock().unwrap().event_by_folder(folder).unwrap()
    }

    fn missing(library: &Mutex<Library>, id: EventId) -> bool {
        event(library, id).missing_at.is_some()
    }

    fn offers(library: &Mutex<Library>) -> Vec<(EventId, PathBuf, usize, usize)> {
        let offers = library.lock().unwrap().relink_offers().unwrap();
        offers.into_iter().map(|o| (o.event, o.to, o.matched, o.total)).collect()
    }

    fn ids(library: &Mutex<Library>, event: EventId) -> Vec<PhotoId> {
        by_rel(&library.lock().unwrap(), event).into_values().map(|v| v.0).collect()
    }

    /// `n` photos in `folder` of the library, of sizes of their own, from second `from` on.
    fn shoot(root: &Path, folder: &str, from: u32, n: u32) {
        for s in from..from + n {
            write(root, &format!("{folder}/DSC{s:05}.ARW"), &shot(s, 200 + s as usize));
        }
    }

    fn copy(root: &Path, from: &str, to: &str) {
        let from = root.join(from);
        for (path, file) in tree(&from) {
            if let Some((bytes, _)) = file {
                write(&root.join(to), &path.strip_prefix(&from).unwrap().to_string_lossy().replace('\\', "/"), &bytes);
            }
        }
    }

    /// What the user does with a folder they don't want any more: it leaves the library.
    fn delete(root: &Path, folder: &str) {
        let away = root.join("_trash");
        std::fs::create_dir_all(&away).unwrap();
        let n = std::fs::read_dir(&away).unwrap().count();
        rename(root, folder, &format!("_trash/{n}"));
    }

    fn read_all(root: &Path, library: &Mutex<Library>) {
        round(root, library);
    }

    #[test]
    fn a_renamed_event_is_the_same_event_imported_and_found_alike() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "2026-11-15_Bay/camera", 1, 6);
        write(r, "2026-11-15_Bay/camera/Video/C0001.MP4", b"a clip");
        shoot(r, "2026-11-16_Dunes", 11, 4);
        let imported = own(r, &library, "2026-11-15_Bay");
        read_all(r, &library);
        let found = at(&library, &r.join("2026-11-16_Dunes")).unwrap();
        library.lock().unwrap().set_event_analyse(found, true).unwrap();
        let had = [ids(&library, imported), ids(&library, found)];
        had.iter().flatten().for_each(|id| work_on(&library, *id));
        settled(r, &library);

        rename(r, "2026-11-15_Bay", "2026-11-15_The Bay");
        rename(r, "2026-11-16_Dunes", "2026-11-16_High dunes");
        let (look, reads) = round(r, &library);
        assert_eq!((look.relinked.len(), count(&library)), (2, 2), "no new event");
        assert_eq!(reads[&imported], ReadReport::default(), "the camera's folder isn't taken for the event's");
        assert_eq!(reads[&found], ReadReport::default());
        assert_eq!([ids(&library, imported), ids(&library, found)], had);
        assert!(had.iter().flatten().all(|id| has_work(&library, *id)));
        let (bay, dunes) = (event(&library, imported), event(&library, found));
        assert_eq!((bay.name.as_str(), bay.folder), ("2026-11-15_Bay", r.join("2026-11-15_The Bay")), "keeps its name");
        assert_eq!((dunes.name.as_str(), dunes.folder), ("High dunes", r.join("2026-11-16_High dunes")));
        assert_eq!((bay.missing_at, dunes.missing_at, dunes.analyse), (None, None, true));
        in_order(&library, imported);
        settled(r, &library);

        // Taken back: that folder is never the event's by itself again, and becomes one of its own.
        let relink = library.lock().unwrap().relink(1).unwrap();
        assert!(relink.automatic && relink.matched == relink.total);
        library.lock().unwrap().undo_relink(1).unwrap();
        let back = relink.event;
        let (look, _) = round(r, &library);
        assert_eq!((look.relinked.len(), count(&library), offers(&library).len()), (0, 3, 0));
        assert!(missing(&library, back));
        let kept = if back == imported { &had[0] } else { &had[1] };
        assert_eq!(&ids(&library, back), kept);
        settled(r, &library);
    }

    #[test]
    fn events_moved_into_a_year_folder_are_followed_and_the_year_is_no_event() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay/camera", 1, 5);
        shoot(r, "Dunes", 11, 5);
        let bay = own(r, &library, "Bay");
        read_all(r, &library);
        let dunes = at(&library, &r.join("Dunes")).unwrap();
        std::fs::create_dir(r.join("2026")).unwrap();
        rename(r, "Bay", "2026/Bay");
        rename(r, "Dunes", "2026/High dunes");
        let (look, _) = round(r, &library);
        assert_eq!((look.relinked.len(), count(&library)), (2, 2));
        assert_eq!(event(&library, bay).folder, r.join("2026").join("Bay"));
        assert_eq!(event(&library, dunes).folder, r.join("2026").join("High dunes"));
        assert_eq!(event(&library, dunes).name, "High dunes");
        settled(r, &library);

        // They are still read, and noticed when they move on or go.
        shoot(r, "2026/Bay/camera", 6, 1);
        assert_eq!(round(r, &library).1[&bay].added, 1);
        rename(r, "2026/Bay", "Bay");
        assert_eq!(round(r, &library).0.relinked, [bay]);
        assert_eq!(event(&library, bay).folder, r.join("Bay"));
        delete(r, "2026/High dunes");
        round(r, &library);
        assert!(missing(&library, dunes));
        // Photos put beside the events make the year one.
        rename(r, "Bay", "2026/Bay");
        shoot(r, "2026/Loose", 31, 1);
        let (look, _) = round(r, &library);
        assert_eq!((look.relinked, count(&library)), (vec![bay], 3));
        assert_eq!(names(&library, at(&library, &r.join("2026")).unwrap()), ["Loose/DSC00031.ARW"]);
    }

    #[test]
    fn an_event_alone_in_a_new_year_folder_under_another_name_is_offered() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay/camera", 1, 5);
        let bay = own(r, &library, "Bay");
        read_all(r, &library);
        let had = ids(&library, bay);
        std::fs::create_dir(r.join("2026")).unwrap();
        rename(r, "Bay", "2026/The bay");
        let (look, _) = round(r, &library);
        let to = r.join("2026").join("The bay");
        assert_eq!((look.relinked.len(), offers(&library)), (0, vec![(bay, to.clone(), 5, 5)]));
        assert!(missing(&library, bay));
        assert_eq!(ids(&library, bay), had);
        // Its photos are seen meanwhile, in an event at the very folder offered.
        let seen = at(&library, &to).unwrap();
        assert_eq!((count(&library), ids(&library, seen).len()), (2, 5));
        settled(r, &library);
        // Accepted, the two are one again.
        let done = join(&library, None, r, bay, &r.join("Bay"), &to, false, (5, 5), GO, &|_| Ok(true)).unwrap();
        assert_eq!((done, count(&library), offers(&library).len()), (Some(true), 1, 0));
        settled(r, &library);
        assert_eq!(names(&library, bay).len(), 5);
    }

    #[test]
    fn an_event_renamed_with_a_subfolder_renamed_too_is_followed() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 4);
        shoot(r, "Bay/others", 5, 3);
        read_all(r, &library);
        let bay = at(&library, &r.join("Bay")).unwrap();
        let had = ids(&library, bay);
        rename(r, "Bay/others", "Bay/_Rejects");
        rename(r, "Bay", "Bay 2026");
        let (look, reads) = round(r, &library);
        assert_eq!((look.relinked, reads[&bay].moved, reads[&bay].to_rejects), (vec![bay], 3, 3));
        let mut now = ids(&library, bay);
        now.sort();
        let mut had = had;
        had.sort();
        assert_eq!(now, had);
        let rejected = id_of(&library, bay, "_Rejects/DSC00005.ARW");
        assert_eq!(library.lock().unwrap().decision(rejected).unwrap().verdict, Verdict::Reject);
        settled(r, &library);
    }

    #[test]
    fn photos_deleted_during_the_move_are_missing_after_and_too_many_make_it_an_offer() {
        for (kept, certain) in [(19, true), (12, false), (9, false)] {
            let (root, library) = shelf();
            let r = root.path();
            shoot(r, "Bay", 1, 20);
            read_all(r, &library);
            let bay = at(&library, &r.join("Bay")).unwrap();
            let had = ids(&library, bay);
            had.iter().for_each(|id| work_on(&library, *id));
            std::fs::create_dir(r.join("_trash")).unwrap();
            for s in kept + 1..=20 {
                rename(r, &format!("Bay/DSC{s:05}.ARW"), &format!("_trash/{s}"));
            }
            rename(r, "Bay", "Bay 2");
            let (look, reads) = round(r, &library);
            assert!(had.iter().all(|id| has_work(&library, *id)), "{kept}");
            if certain {
                assert_eq!((look.relinked, reads[&bay].missing, ids(&library, bay)), (vec![bay], 1, had));
            } else if kept == 12 {
                assert_eq!((look.relinked.len(), offers(&library)), (0, vec![(bay, r.join("Bay 2"), 12, 20)]));
                assert_eq!(ids(&library, bay), had, "it keeps its photos until the user says");
                assert_eq!(ids(&library, at(&library, &r.join("Bay 2")).unwrap()).len(), 12);
                // The offer stands, once, and goes when the folder is back.
                settled(r, &library);
                assert_eq!(offers(&library).len(), 1);
                rename(r, "Bay 2", "Bay");
                round(r, &library);
                assert_eq!((offers(&library).len(), missing(&library, bay)), (0, false));
            } else {
                // Less than half: only photos that moved, each followed by itself.
                assert_eq!((look.relinked.len(), offers(&library).len()), (0, 0));
                assert_eq!(reads[&at(&library, &r.join("Bay 2")).unwrap()].from_events, 9);
                assert!(missing(&library, bay));
            }
        }
    }

    #[test]
    fn a_folder_with_much_that_isnt_the_events_is_offered() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 8);
        read_all(r, &library);
        let bay = at(&library, &r.join("Bay")).unwrap();
        rename(r, "Bay", "Bay 2");
        shoot(r, "Bay 2", 21, 3);
        let (look, _) = round(r, &library);
        assert_eq!((look.relinked.len(), offers(&library)), (0, vec![(bay, r.join("Bay 2"), 8, 8)]));
    }

    #[test]
    fn a_copy_beside_the_original_is_an_event_of_its_own() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 5);
        read_all(r, &library);
        copy(r, "Bay", "Bay copy");
        let (look, _) = round(r, &library);
        assert_eq!((look.relinked.len(), count(&library), offers(&library).len()), (0, 2, 0));
        settled(r, &library);
    }

    #[test]
    fn a_copy_seen_before_its_original_went_joins_it_unless_the_user_decided_in_it() {
        for (decided, year) in [(false, false), (true, false), (false, true)] {
            let (root, library) = shelf();
            let r = root.path();
            shoot(r, "Bay/camera", 1, 5);
            let bay = own(r, &library, "Bay");
            read_all(r, &library);
            let had = ids(&library, bay);
            had.iter().for_each(|id| work_on(&library, *id));
            let to = if year { "2026/Bay" } else { "Bay copy" };
            copy(r, "Bay", to);
            read_all(r, &library);
            let copied = at(&library, &r.join(if year { "2026" } else { to })).unwrap();
            let theirs = ids(&library, copied);
            assert_eq!(theirs.len(), 5);
            if decided {
                library.lock().unwrap().decide(theirs[0], Change::Stars(2), Source::User).unwrap();
            }
            delete(r, "Bay");
            let (look, _) = round(r, &library);
            let to = to.split('/').fold(r.to_path_buf(), |dir, name| dir.join(name));
            if decided {
                assert_eq!((look.relinked.len(), offers(&library)), (0, vec![(bay, to, 5, 5)]));
                assert_eq!((count(&library), ids(&library, bay)), (2, had));
                continue;
            }
            assert_eq!((look.relinked, event(&library, bay).folder), (vec![bay], to), "year: {year}");
            assert_eq!(ids(&library, bay), had);
            assert!(had.iter().all(|id| has_work(&library, *id)));
            assert_eq!(count(&library), if year { 2 } else { 1 }, "the copy's event joined it");
            in_order(&library, bay);
            settled(r, &library);
        }
    }

    #[test]
    fn a_copy_removed_from_the_app_is_only_offered() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 5);
        read_all(r, &library);
        let bay = at(&library, &r.join("Bay")).unwrap();
        copy(r, "Bay", "Bay copy");
        read_all(r, &library);
        let copied = at(&library, &r.join("Bay copy")).unwrap();
        library.lock().unwrap().hide_event(copied).unwrap();
        delete(r, "Bay");
        let (look, _) = round(r, &library);
        assert_eq!((look.relinked.len(), offers(&library)), (0, vec![(bay, r.join("Bay copy"), 5, 5)]));
    }

    #[test]
    fn an_older_event_is_never_taken_for_a_gone_one() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Backup", 1, 5);
        read_all(r, &library);
        copy(r, "Backup", "Bay");
        read_all(r, &library);
        let bay = at(&library, &r.join("Bay")).unwrap();
        delete(r, "Bay");
        let (look, _) = round(r, &library);
        assert_eq!((look.relinked.len(), offers(&library).len(), missing(&library, bay)), (0, 0, true));
    }

    #[test]
    fn two_photos_are_enough_and_the_same_names_and_sizes_at_other_times_are_not() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 2);
        // Uncompressed raws: one size.
        for s in 1..=9 {
            write(r, &format!("Dunes/DSC{s:05}.ARW"), &shot(s, 500));
        }
        read_all(r, &library);
        let (bay, dunes) = (at(&library, &r.join("Bay")).unwrap(), at(&library, &r.join("Dunes")).unwrap());
        let had = ids(&library, dunes);
        rename(r, "Bay", "Bay 2");
        delete(r, "Dunes");
        for s in 1..=9 {
            // Only one of them was taken at another time.
            write(r, &format!("Heath/DSC{s:05}.ARW"), &shot(if s == 5 { 50 } else { s }, 500));
        }
        let (look, _) = round(r, &library);
        assert_eq!(look.relinked, [bay]);
        assert_eq!((missing(&library, dunes), ids(&library, dunes)), (true, had));
        assert_eq!(ids(&library, at(&library, &r.join("Heath")).unwrap()).len(), 9);
        assert_eq!(offers(&library), [(dunes, r.join("Heath"), 9, 9)]);
    }

    #[test]
    fn a_removed_event_is_followed_and_stays_removed() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 5);
        read_all(r, &library);
        let bay = at(&library, &r.join("Bay")).unwrap();
        library.lock().unwrap().hide_event(bay).unwrap();
        rename(r, "Bay", "Bay 2");
        let look = looked(r, &library);
        assert_eq!((look.relinked, look.present, count(&library)), (vec![bay], vec![], 1));
        let e = event(&library, bay);
        assert!(e.hidden_at.is_some() && e.folder == r.join("Bay 2"));
    }

    #[test]
    fn a_removed_event_doesnt_take_one_on_screen_with_it() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 5);
        read_all(r, &library);
        let bay = at(&library, &r.join("Bay")).unwrap();
        // Renamed under an older version, its folder is an event of its own; the user removed the dead card.
        rename(r, "Bay", "Bay 2");
        let again = {
            let lib = library.lock().unwrap();
            lib.hide_event(bay).unwrap();
            let day = lib.event(bay).unwrap().first_day;
            lib.create_found_event(&r.join("Bay 2"), "Bay 2", day, day).unwrap()
        };
        for _ in 0..3 {
            round(r, &library);
        }
        assert_eq!(at(&library, &r.join("Bay 2")), Some(again));
        assert_eq!((event(&library, again).hidden_at, names(&library, again).len()), (None, 5));
        assert_eq!(event(&library, bay).folder, r.join("Bay"));
    }

    #[test]
    fn a_folder_refused_while_it_is_looked_at_is_neither_offered_nor_taken() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 10);
        read_all(r, &library);
        let bay = event(&library, at(&library, &r.join("Bay")).unwrap());
        let to = r.join("Bay 2");
        let lib = library.lock().unwrap();
        let c = Candidate { folder: &to, event: None, touched: false };
        assert!(as_read(&lib, &bay, &c, &to).unwrap());
        let offer = lib.offer_relink(bay.id, &to, 10, 10).unwrap();
        lib.refuse_relink(offer).unwrap();
        assert!(!as_read(&lib, &bay, &c, &to).unwrap());
    }

    #[test]
    fn a_folder_the_user_refused_stays_refused() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 10);
        read_all(r, &library);
        let bay = at(&library, &r.join("Bay")).unwrap();
        rename(r, "Bay", "Bay 2");
        shoot(r, "Bay 2", 21, 5);
        round(r, &library);
        let offer = library.lock().unwrap().relink_offers().unwrap()[0].id;
        library.lock().unwrap().refuse_relink(offer).unwrap();
        // Even once it holds nothing else.
        for s in 21..26 {
            delete(r, &format!("Bay 2/DSC{s:05}.ARW"));
        }
        for _ in 0..2 {
            let (look, _) = round(r, &library);
            assert_eq!((look.relinked.len(), offers(&library).len(), count(&library)), (0, 0, 2));
            assert!(missing(&library, bay));
        }
    }

    #[test]
    fn an_empty_library_is_taken_for_one_that_doesnt_answer() {
        let (root, library) = shelf();
        let r = root.path();
        assert_eq!(find(&library, r, GO).unwrap(), Look::default(), "nothing is expected in a new one");
        shoot(r, "Bay", 1, 3);
        read_all(r, &library);
        let before = library.lock().unwrap().events().unwrap();
        rename(r, "Bay", "_away");
        write(r, "loose.txt", b"a file");
        assert!(find(&library, r, GO).is_err());
        assert_eq!(library.lock().unwrap().events().unwrap(), before);
        // With any folder there, it answers.
        std::fs::create_dir(r.join("Other")).unwrap();
        assert!(!find(&library, r, GO).unwrap().again);
        assert!(missing(&library, before[0].id));
    }

    #[test]
    fn a_folder_that_cant_be_listed_becomes_no_event_in_that_look() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 3);
        read_all(r, &library);
        let bay = at(&library, &r.join("Bay")).unwrap();
        rename(r, "Bay", "Bay 2");
        // It goes right before it is listed: asked once by the look, then before each listing.
        let asked = Cell::new(0);
        let go = || {
            asked.set(asked.get() + 1);
            if asked.get() == 2 {
                rename(r, "Bay 2", "_away");
            }
            true
        };
        let look = find(&library, r, &go).unwrap();
        assert_eq!((look.present.len(), look.relinked.len(), count(&library)), (0, 0, 1));
        assert!(missing(&library, bay));
        rename(r, "_away", "Bay 2");
        assert_eq!(round(r, &library).0.relinked, [bay]);
    }

    #[test]
    fn nothing_is_decided_while_an_import_runs_and_the_look_is_done_again_after() {
        // From which question on the import runs: before the look, before the listing, before the write,
        // and before what is left is marked.
        for from in 1..=5 {
            let (root, library) = shelf();
            let r = root.path();
            shoot(r, "Bay", 1, 3);
            shoot(r, "Dunes", 11, 3);
            read_all(r, &library);
            let (bay, dunes) = (at(&library, &r.join("Bay")).unwrap(), at(&library, &r.join("Dunes")).unwrap());
            rename(r, "Bay", "Bay 2");
            // Seen gone once already.
            assert!(find(&library, r, GO).unwrap().soon);
            delete(r, "Dunes");
            shoot(r, "Other", 21, 1);
            let before = library.lock().unwrap().events().unwrap();
            let asked = Cell::new(0);
            let go = || {
                asked.set(asked.get() + 1);
                asked.get() < from
            };
            let look = find(&library, r, &go).unwrap();
            assert!(look.again, "{from}");
            assert!(!missing(&library, dunes) && offers(&library).is_empty(), "{from}");
            if look.relinked.is_empty() {
                assert_eq!(library.lock().unwrap().events().unwrap(), before, "{from}: no new event either");
            }
            let look = round(r, &library).0;
            assert!(!look.again && missing(&library, dunes));
            assert_eq!((event(&library, bay).folder, count(&library)), (r.join("Bay 2"), 3), "{from}");
        }
        // Nothing gone: an import holds nothing up.
        let (root, library) = shelf();
        shoot(root.path(), "Bay", 1, 3);
        let look = find(&library, root.path(), &|| false).unwrap();
        assert_eq!((look.present.len(), look.again), (1, false));
    }

    #[test]
    fn a_copy_not_read_yet_isnt_read_while_the_look_waits_for_an_import() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 3);
        read_all(r, &library);
        copy(r, "Bay", "Bay copy");
        find(&library, r, GO).unwrap();
        let copied = at(&library, &r.join("Bay copy")).unwrap();
        delete(r, "Bay");
        assert_eq!(find(&library, r, &|| false).unwrap().present, []);
        let (look, _) = round(r, &library);
        assert_eq!((look.relinked.len(), count(&library)), (1, 1));
        assert!(library.lock().unwrap().event(copied).is_err());
    }

    #[test]
    fn what_changed_while_the_folder_was_read_is_left_for_the_next_look() {
        for change in 0..4 {
            let (root, library) = shelf();
            let r = root.path();
            shoot(r, "Bay", 1, 3);
            read_all(r, &library);
            let bay = at(&library, &r.join("Bay")).unwrap();
            if change == 2 {
                copy(r, "Bay", "Bay 2");
                read_all(r, &library);
                delete(r, "Bay");
            } else {
                rename(r, "Bay", "Bay 2");
            }
            // The look that may relink it: it was seen gone once. In the last case it wasn't.
            if change != 3 {
                assert!(find(&library, r, GO).unwrap().soon);
            }
            let (asked, d) = (Cell::new(0), day(2026, 11, 1));
            // Asked for the last time right before the write: the catalog's lock isn't held then.
            let exists = |p: &Path| {
                let lib = library.try_lock().expect("the storage was asked while the catalog was held");
                if p.ends_with("Bay") {
                    asked.set(asked.get() + 1);
                    match change {
                        0 => drop(lib.set_event_analyse(bay, true).unwrap()),
                        1 => drop(lib.create_found_event(&r.join("Bay 2"), "Bay 2", d, d).unwrap()),
                        2 => {
                            let theirs = lib.event_by_folder(&r.join("Bay 2")).unwrap().unwrap();
                            let photo = lib.photos(theirs).unwrap()[0].id;
                            lib.decide(photo, Change::Stars(1), Source::User).unwrap();
                        }
                        _ => return Ok(true),
                    }
                }
                p.try_exists()
            };
            let free = |_: &Path| Ok(u64::MAX);
            let look = find_with(&library, r, &Asks::new(GO, &exists, &free)).unwrap();
            assert!(asked.get() > 0 && look.relinked.is_empty(), "{change}");
            assert_eq!(missing(&library, bay), change != 3, "{change}: there again when asked once more");
            assert_eq!((event(&library, bay).folder, offers(&library).len()), (r.join("Bay"), 0), "{change}");
            let expected = if change == 0 || change == 3 { 1 } else { 2 };
            assert_eq!(count(&library), expected, "{change}: its new folder waits too");
            let (look, _) = round(r, &library);
            assert_eq!(look.relinked.len(), usize::from(change != 2), "{change}");
        }
    }

    #[test]
    fn an_event_with_only_clips_is_followed_by_their_names_sizes_and_times() {
        for (sidecars, other_time) in [(true, false), (true, true), (false, false)] {
            let (root, library) = shelf();
            let r = root.path();
            let clips = |folder: &str, hour: u32| {
                for n in 1..=3 {
                    write(r, &format!("{folder}/CLIP/C000{n}.MP4"), format!("clip {}", "x".repeat(n)).as_bytes());
                    if sidecars {
                        let xml = sony_sidecar(&format!("2026-11-26T{hour:02}:0{n}:24+08:00"), 456, "50p");
                        write(r, &format!("{folder}/CLIP/C000{n}M01.XML"), xml.as_bytes());
                    }
                }
            };
            clips("Bay", 9);
            read_all(r, &library);
            let bay = at(&library, &r.join("Bay")).unwrap();
            let had: Vec<_> = library.lock().unwrap().videos(bay).unwrap().iter().map(|v| v.id).collect();
            if other_time {
                delete(r, "Bay");
                clips("Bay 2", 10);
            } else {
                rename(r, "Bay", "Bay 2");
            }
            let (look, _) = round(r, &library);
            assert_eq!(look.relinked.len(), usize::from(!other_time), "sidecars: {sidecars}");
            assert_eq!(offers(&library).len(), usize::from(other_time));
            let now: Vec<_> = library.lock().unwrap().videos(bay).unwrap().iter().map(|v| v.id).collect();
            assert_eq!(now, had);
            settled(r, &library);
        }
    }

    #[test]
    fn a_photo_whose_time_is_only_its_files_makes_nothing_certain() {
        let (root, library) = shelf();
        let r = root.path();
        for n in 1..=3 {
            write(r, &format!("Scans/scan{n}.JPG"), "no camera".repeat(n).as_bytes());
        }
        read_all(r, &library);
        rename(r, "Scans", "Old scans");
        let (look, _) = round(r, &library);
        assert_eq!((look.relinked.len(), offers(&library).len()), (0, 1));
    }

    #[test]
    fn two_gone_events_alike_or_two_folders_alike_are_offered() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 4);
        read_all(r, &library);
        copy(r, "Bay", "Backup");
        read_all(r, &library);
        let (bay, backup) = (at(&library, &r.join("Bay")).unwrap(), at(&library, &r.join("Backup")).unwrap());
        rename(r, "Bay", "Which");
        delete(r, "Backup");
        assert_eq!(round(r, &library).0.relinked, []);
        assert_eq!(offers(&library).iter().map(|o| o.0).collect::<Vec<_>>(), [bay, backup]);

        for inside in [false, true] {
            let (root, library) = shelf();
            let r = root.path();
            shoot(r, "Bay", 1, 4);
            read_all(r, &library);
            let (one, two) = if inside { ("2026/One", "2026/Two") } else { ("One", "Two") };
            copy(r, "Bay", one);
            copy(r, "Bay", two);
            delete(r, "Bay");
            let (look, _) = round(r, &library);
            assert_eq!((look.relinked.len(), offers(&library).len()), (0, 1), "inside: {inside}");
            assert!(offers(&library)[0].1.ends_with("One"));
        }
    }

    #[test]
    fn a_third_events_path_leaves_the_event_gone_and_the_look_goes_on() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 3);
        shoot(r, "Dunes", 11, 3);
        read_all(r, &library);
        let (bay, dunes) = (at(&library, &r.join("Bay")).unwrap(), at(&library, &r.join("Dunes")).unwrap());
        // An event elsewhere has a photo where one of Bay's will be.
        let other = found_event(r, &library, "Other");
        let path = r.join("Bay 2").join("DSC00002.ARW");
        let taken = pickadee_library::NewPhoto::new(other, path, "DSC00002.ARW", 1, 0);
        library.lock().unwrap().add_found_photo(&taken, pickadee_library::Location::Event, None).unwrap();
        rename(r, "Bay", "Bay 2");
        rename(r, "Dunes", "Dunes 2");
        let look = looked(r, &library);
        assert_eq!(look.relinked, [dunes]);
        assert_eq!((event(&library, bay).folder, missing(&library, bay)), (r.join("Bay"), true));
        assert_eq!(names(&library, bay).len(), 3);
    }

    /// Bay with work on it, and a copy of it no look has seen, or that a look has seen but no read.
    fn copied(seen: bool) -> (tempfile::TempDir, Mutex<Library>, EventId, Vec<PhotoId>) {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 5);
        shoot(r, "Other", 21, 1);
        read_all(r, &library);
        let bay = at(&library, &r.join("Bay")).unwrap();
        let had = ids(&library, bay);
        had.iter().for_each(|id| work_on(&library, *id));
        copy(r, "Bay", "Bay copy");
        if seen {
            find(&library, r, GO).unwrap();
        }
        (root, library, bay, had)
    }

    #[test]
    fn a_folder_away_for_a_moment_is_not_taken_for_its_copy() {
        for seen in [false, true] {
            let (root, library, bay, had) = copied(seen);
            let r = root.path();
            rename(r, "Bay", "_away");
            let first = find(&library, r, GO).unwrap();
            assert!(first.soon && !first.again && first.relinked.is_empty() && missing(&library, bay));
            let copied = at(&library, &r.join("Bay copy"));
            assert_eq!(copied.is_some(), seen, "no event is made of it meanwhile");
            assert!(copied.is_none_or(|e| !first.present.contains(&e)), "nor is it read");
            let order = next_round(&library.lock().unwrap(), &first, &[], true).unwrap();
            assert_eq!(order, [at(&library, &r.join("Other")).unwrap()]);
            assert_eq!((ids(&library, bay), event(&library, bay).folder), (had.clone(), r.join("Bay")));

            rename(r, "_away", "Bay");
            let (second, _) = round(r, &library);
            assert_eq!((second.soon, second.relinked.len(), missing(&library, bay)), (false, 0, false));
            assert_eq!((count(&library), offers(&library).len()), (3, 0));
            assert_eq!(ids(&library, bay), had);
            assert!(had.iter().all(|id| has_work(&library, *id)));
            assert_eq!(ids(&library, at(&library, &r.join("Bay copy")).unwrap()).len(), 5);
            settled(r, &library);
        }
    }

    #[test]
    fn a_folder_gone_twice_is_relinked_and_one_marked_gone_before_at_the_first_look() {
        for (seen, marked) in [(false, false), (true, false), (false, true)] {
            let (root, library, bay, had) = copied(seen);
            let r = root.path();
            delete(r, "Bay");
            if marked {
                // By an earlier run, before the copy could be read.
                library.lock().unwrap().set_event_missing(bay, true).unwrap();
            } else {
                let first = find(&library, r, GO).unwrap();
                assert!(first.soon && first.relinked.is_empty());
            }
            let look = find(&library, r, GO).unwrap();
            assert_eq!((look.soon, look.relinked, count(&library)), (false, vec![bay], 2), "{seen} {marked}");
            assert_eq!((ids(&library, bay), missing(&library, bay)), (had, false));
            settled(r, &library);
        }
    }

    #[test]
    fn an_event_inside_a_folder_seen_gone_once_waits_with_it() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "2019/Ecuador", 1, 6);
        shoot(r, "2019/Alaska", 11, 6);
        read_all(r, &library);
        let year = at(&library, &r.join("2019")).unwrap();
        let folder = r.join("2019").join("Ecuador");
        let ecuador = crate::folders::add(&library, &NasState::default(), r, &folder).unwrap();
        // Marked gone before, when only it was away.
        library.lock().unwrap().set_event_missing(ecuador, true).unwrap();
        rename(r, "2019", "2019 trips");
        let first = find(&library, r, GO).unwrap();
        assert!(first.soon && first.relinked.is_empty() && offers(&library).is_empty());
        assert_eq!(event(&library, ecuador).folder, folder);
        assert_eq!(find(&library, r, GO).unwrap().relinked, [year]);
        assert_eq!(event(&library, ecuador).folder, r.join("2019 trips").join("Ecuador"));
        assert!(!missing(&library, ecuador));
    }

    #[test]
    fn an_event_inside_another_moves_with_it() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "2019/Ecuador", 1, 6);
        shoot(r, "2019/Alaska", 11, 2);
        read_all(r, &library);
        let year = at(&library, &r.join("2019")).unwrap();
        let ecuador =
            crate::folders::add(&library, &NasState::default(), r, &r.join("2019").join("Ecuador")).unwrap();
        settled(r, &library);
        rename(r, "2019", "2019 trips");
        let (look, _) = round(r, &library);
        assert_eq!((look.relinked, count(&library)), (vec![year], 2));
        assert_eq!(event(&library, ecuador).folder, r.join("2019 trips").join("Ecuador"));
        assert_eq!((names(&library, year).len(), names(&library, ecuador).len()), (2, 6));
        settled(r, &library);
        // By itself, when only it moves.
        rename(r, "2019 trips/Ecuador", "Ecuador");
        assert_eq!(round(r, &library).0.relinked, [ecuador]);
        settled(r, &library);
    }

    #[test]
    fn an_event_outside_the_library_is_asked_for_only_when_its_drive_answers() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 3);
        read_all(r, &library);
        let away = PathBuf::from(r"Q:\photos\Heath");
        let heath = {
            let lib = library.lock().unwrap();
            let e = lib.create_event("Heath", &away, day(2026, 11, 1), day(2026, 11, 1)).unwrap();
            let photo = pickadee_library::NewPhoto::new(e, away.join("DSC1.ARW"), "DSC1.ARW", 1, 0);
            lib.add_photo(&photo).unwrap();
            e
        };
        let free = |_: &Path| Ok(u64::MAX);
        let answers = Cell::new(false);
        let asked = Cell::new(0);
        let exists = |p: &Path| {
            if !p.starts_with(r"Q:\") {
                return p.try_exists();
            }
            asked.set(asked.get() + 1);
            if answers.get() { Ok(p != away) } else { Err(io::Error::from(io::ErrorKind::TimedOut)) }
        };
        let look = |keep: &dyn Fn() -> bool| find_with(&library, r, &Asks::new(keep, &exists, &free)).unwrap();
        assert!(!look(GO).present.contains(&heath));
        assert_eq!((asked.get(), missing(&library, heath)), (1, false), "the drive, once");
        answers.set(true);
        look(GO);
        assert!(missing(&library, heath));
        answers.set(false);
        look(GO);
        assert!(missing(&library, heath), "no answer says nothing either way");
    }

    #[test]
    fn an_event_without_photos_is_never_gone() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 1);
        let folder = r.join("2026-12-30_Heath");
        let d = day(2026, 12, 30);
        let empty = library.lock().unwrap().create_event("Heath", &folder, d, d).unwrap();
        round(r, &library);
        assert!(!missing(&library, empty));
        // Once it has photos it is as any other.
        shoot(r, "2026-12-30_Heath", 11, 2);
        round(r, &library);
        delete(r, "2026-12-30_Heath");
        round(r, &library);
        assert!(missing(&library, empty));
    }

    #[test]
    fn an_event_back_in_its_folder_is_there_again_and_its_failed_photos_wait() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 2);
        shoot(r, "Other", 11, 1);
        let bay = own(r, &library, "Bay");
        read_all(r, &library);
        let failed = |library: &Mutex<Library>| {
            let lib = library.lock().unwrap();
            for id in lib.photos(bay).unwrap().iter().map(|p| p.id) {
                let why = pickadee_library::EngineResult::Failed("reading DSC: not found".into());
                lib.save_engine_result(id, ENGINE, &why, None).unwrap();
            }
        };
        let waiting = |library: &Mutex<Library>| library.lock().unwrap().waiting_count(ENGINE).unwrap();
        rename(r, "Bay", "_away");
        failed(&library);
        let days = event(&library, bay).first_day;
        assert_eq!(library.lock().unwrap().event_for_day(days).unwrap(), Some(bay));
        round(r, &library);
        assert_eq!((missing(&library, bay), waiting(&library)), (true, 0));
        assert_eq!(library.lock().unwrap().event_for_day(days).unwrap(), None, "no card goes into it");
        rename(r, "_away", "Bay");
        round(r, &library);
        assert_eq!((missing(&library, bay), waiting(&library)), (false, 2));
        failed(&library);
        rename(r, "Bay", "Bay 2");
        assert_eq!((round(r, &library).0.relinked, waiting(&library)), (vec![bay], 2));
    }

    /// Two events swap their folders' names: both folders are there, so no event is gone and none is
    /// relinked. What each folder holds is read into the event that has the folder.
    #[test]
    fn two_events_that_swap_names_swap_their_photos_which_keep_their_decisions() {
        let (root, library) = shelf();
        let r = root.path();
        shoot(r, "Bay", 1, 3);
        shoot(r, "Dunes", 11, 3);
        read_all(r, &library);
        let (bay, dunes) = (at(&library, &r.join("Bay")).unwrap(), at(&library, &r.join("Dunes")).unwrap());
        let had = [ids(&library, bay), ids(&library, dunes)];
        had.iter().flatten().for_each(|id| work_on(&library, *id));
        rename(r, "Bay", "_swap");
        rename(r, "Dunes", "Bay");
        rename(r, "_swap", "Dunes");
        let (look, _) = round(r, &library);
        assert_eq!((look.relinked.len(), offers(&library).len(), count(&library)), (0, 0, 2));
        assert_eq!([ids(&library, dunes), ids(&library, bay)], had);
        assert!(had.iter().flatten().all(|id| has_work(&library, *id)));
        settled(r, &library);
    }

    /// The same when both events have photos of the same names: every path is still there, but the file at it
    /// is another photo's.
    #[test]
    fn events_that_swap_names_with_the_same_file_names_swap_their_photos_too() {
        let (root, library) = shelf();
        let r = root.path();
        for s in 1..=3 {
            write(r, &format!("Bay/DSC{s:05}.ARW"), &shot(s, 300));
            write(r, &format!("Dunes/DSC{s:05}.ARW"), &shot(s + 10, 400));
        }
        read_all(r, &library);
        let (bay, dunes) = (at(&library, &r.join("Bay")).unwrap(), at(&library, &r.join("Dunes")).unwrap());
        let had = [ids(&library, bay), ids(&library, dunes)];
        had[0].iter().for_each(|id| work_on(&library, *id));
        rename(r, "Bay", "_swap");
        rename(r, "Dunes", "Bay");
        rename(r, "_swap", "Dunes");
        let (_, reads) = round(r, &library);
        assert_eq!((reads[&bay].changed, reads[&dunes].changed), (0, 0));
        assert_eq!([ids(&library, dunes), ids(&library, bay)], had);
        assert!(had[0].iter().all(|id| has_work(&library, *id)));
        [bay, dunes].iter().for_each(|e| in_order(&library, *e));
        settled(r, &library);
    }

    /// Known limit: when the photos have one size as well (uncompressed raws), nothing in a listing says that
    /// they changed places. A decision stays with the name, and is on the other event's photo until the
    /// folders are named back. None is lost.
    #[test]
    fn events_that_swap_names_with_files_of_one_size_keep_every_decision_by_name() {
        let (root, library) = shelf();
        let r = root.path();
        for s in 1..=3 {
            write(r, &format!("Bay/DSC{s:05}.ARW"), &shot(s, 300));
            write(r, &format!("Dunes/DSC{s:05}.ARW"), &shot(s + 10, 300));
        }
        read_all(r, &library);
        let (bay, dunes) = (at(&library, &r.join("Bay")).unwrap(), at(&library, &r.join("Dunes")).unwrap());
        let had = [ids(&library, bay), ids(&library, dunes)];
        had[0].iter().for_each(|id| work_on(&library, *id));
        rename(r, "Bay", "_swap");
        rename(r, "Dunes", "Bay");
        rename(r, "_swap", "Dunes");
        settled(r, &library);
        assert_eq!([ids(&library, bay), ids(&library, dunes)], had);
        assert!(had[0].iter().all(|id| has_work(&library, *id)));
    }

    /// `place` for an event of `files` (their paths in it) whose files are now `there` (under `top`).
    fn placed(files: &[&str], top: &str, there: &[&str]) -> Option<(String, bool)> {
        let lib = Library::open_in_memory().unwrap();
        let base = Path::new(r"C:\lib");
        let e = lib.create_event("Bay", &base.join("Bay"), day(2026, 11, 1), day(2026, 11, 1)).unwrap();
        for f in files {
            let path = base.join("Bay").join(f);
            let name = path.file_name().unwrap().to_str().unwrap().to_string();
            lib.add_photo(&pickadee_library::NewPhoto::new(e, path, &name, 1, 0)).unwrap();
        }
        let events = lib.events().unwrap();
        let gone = Gone::of(&lib, &events[0], &events).unwrap().unwrap();
        let files = there.iter().map(|f| base.join(f)).map(|p| (p.clone(), FileKey::of(&p, 1))).collect();
        let p = place(&gone, &base.join(top), &Listing { files, ..Default::default() })?;
        Some((p.fit.folder.strip_prefix(base).unwrap().to_string_lossy().into_owned(), p.sure))
    }

    #[test]
    fn the_events_folder_is_told_from_the_ones_in_it() {
        let two = [r"camera\1.ARW", r"camera\2.ARW"];
        let is = |folder: &str, sure: bool| Some((folder.to_string(), sure));
        assert_eq!(placed(&two, "Bay 2", &[r"Bay 2\camera\1.ARW", r"Bay 2\camera\2.ARW"]), is("Bay 2", true));
        assert_eq!(placed(&two, "2026", &[r"2026\bay\camera\1.ARW", r"2026\bay\camera\2.ARW"]), is(r"2026\bay", true));
        // Its folder renamed as well: `cam` may be the event in a new year folder.
        assert_eq!(placed(&two, "Bay 2", &[r"Bay 2\cam\1.ARW", r"Bay 2\cam\2.ARW"]), is("Bay 2", false));
        assert_eq!(placed(&two, "2026", &[r"2026\Bay\1.ARW", r"2026\Bay\2.ARW"]), is(r"2026\Bay", true), "moved up");
        // Sorted into a device's or the rejects folder.
        let flat = ["1.ARW", "2.ARW"];
        assert_eq!(placed(&flat, "Bay 2", &[r"Bay 2\camera\1.ARW", r"Bay 2\camera\2.ARW"]), is("Bay 2", false));
        assert_eq!(placed(&flat, "Bay 2", &[r"Bay 2\_Rejects\1.ARW", r"Bay 2\_Rejects\2.ARW"]), is("Bay 2", true));
        // In a new year folder: plain with others there, or under its own name.
        let there = [r"2026\Sea\1.ARW", r"2026\Sea\2.ARW", r"2026\Hill\9.ARW"];
        assert_eq!(placed(&flat, "2026", &there), is(r"2026\Sea", true));
        assert_eq!(placed(&flat, "2026", &there[..2]), is(r"2026\Sea", false));
        // A backup inside it.
        let there = [r"Bay 2\1.ARW", r"Bay 2\2.ARW", r"Bay 2\backup\1.ARW", r"Bay 2\backup\2.ARW"];
        assert_eq!(placed(&flat, "Bay 2", &there), is("Bay 2", false));
        // Part of it went.
        let split = [r"camera\1.ARW", r"camera\2.ARW", r"camera\3.ARW", r"gopro\4.JPG"];
        let there = [r"Bay 2\camera\1.ARW", r"Bay 2\camera\2.ARW", r"Bay 2\camera\3.ARW"];
        assert_eq!(placed(&split, "Bay 2", &there), is("Bay 2", true));
        assert_eq!(placed(&flat, "Bay 2", &[r"Bay 2\9.ARW"]), None);
    }

    #[test]
    fn the_sample_is_spread_from_the_first_to_the_last() {
        assert_eq!(spread(&[1, 2, 3]), [1, 2, 3]);
        let all: Vec<usize> = (0..100).collect();
        assert_eq!(spread(&all), [0, 14, 28, 42, 56, 70, 84, 99]);
    }

    /// Every photo the user decided by hand: its row's id, its file's name and size, its decision.
    fn by_hand(lib: &Library) -> Vec<(PhotoId, FileKey, pickadee_library::Decision)> {
        let mut out = Vec::new();
        for e in lib.events().unwrap() {
            for p in lib.known_photos(e.id).unwrap() {
                if lib.decided_by_hand(p.id).unwrap() {
                    out.push((p.id, FileKey::of(&p.path, p.size), lib.decision(p.id).unwrap()));
                }
            }
        }
        out
    }

    /// Of the photos decided by hand `before`, those that aren't decided so any more. A photo whose row went
    /// into another's is looked for there: the same file, decided by hand and alike.
    fn lost(lib: &Library, before: &[(PhotoId, FileKey, pickadee_library::Decision)]) -> Vec<PhotoId> {
        let mut out = Vec::new();
        for (id, key, decision) in before {
            let alike = |id: PhotoId| lib.decided_by_hand(id).unwrap() && lib.decision(id).unwrap() == *decision;
            let kept = match lib.known_photo(*id).unwrap() {
                Some(_) => alike(*id),
                None => {
                    let same = lib.photos_of_sizes(&HashSet::from([key.size])).unwrap();
                    same.iter().any(|p| FileKey::of(&p.path, p.size).name == key.name && alike(p.id))
                }
            };
            if !kept {
                out.push(*id);
            }
        }
        out
    }

    /// Two looks at the library `root`, each with the round after it, on the catalog `copy`, which they
    /// change. Tells what each event became, with ids and counts only: no name and no path. Gives the
    /// photos whose decision by hand was lost, and how many events the second round changed.
    fn two_rounds(copy: &Path, root: &Path) -> (Vec<PhotoId>, usize) {
        let library = Mutex::new(Library::open(copy).unwrap());
        let decided = by_hand(&library.lock().unwrap());
        println!("{} events, {} photos decided by hand", count(&library), decided.len());
        let mut changed = 0;
        for nth in ["first", "second"] {
            let before: HashMap<EventId, Event> =
                library.lock().unwrap().events().unwrap().into_iter().map(|e| (e.id, e)).collect();
            let start = std::time::Instant::now();
            let look = looked(root, &library);
            let found_in = start.elapsed();
            let order = next_round(&library.lock().unwrap(), &look, &[], true).unwrap();
            let mut reads = BTreeMap::new();
            for e in order {
                match read_event(&library, e, &mut |_, _| {}, GO) {
                    Ok(r) => drop(reads.insert(e, r)),
                    // Its text has a path.
                    Err(_) => println!("  event {} couldn't be read", e.0),
                }
            }
            println!("{nth}: look {found_in:.1?}, whole round {:.1?}, {} events read", start.elapsed(), reads.len());
            let offered: HashMap<EventId, (usize, usize)> =
                offers(&library).into_iter().map(|(e, _, matched, total)| (e, (matched, total))).collect();
            let after = library.lock().unwrap().events().unwrap();
            changed = 0;
            for id in before.keys().filter(|id| !after.iter().any(|e| e.id == **id)) {
                println!("  event {} joined another", id.0);
                changed += 1;
            }
            for e in &after {
                let mut what = Vec::new();
                let was = before.get(&e.id);
                if was.is_none() {
                    what.push("new event".to_string());
                }
                if was.is_some_and(|w| w.folder != e.folder) {
                    let how = if look.relinked.contains(&e.id) { "relinked" } else { "with the event around it" };
                    what.push(format!("folder moved, {how}"));
                }
                if was.is_some_and(|w| w.missing_at.is_none()) && e.missing_at.is_some() {
                    what.push("folder gone".into());
                }
                if was.is_some_and(|w| w.missing_at.is_some()) && e.missing_at.is_none() {
                    what.push("folder back".into());
                }
                let r = reads.get(&e.id).cloned().unwrap_or_default();
                for (n, name) in [
                    (r.moved, "moved"),
                    (r.from_events, "from other events"),
                    (r.renamed, "renamed"),
                    (r.merged, "merged"),
                    (r.copies, "copies"),
                    (r.added, "new"),
                    (r.missing, "missing"),
                    (r.returned, "back"),
                    (r.changed, "changed"),
                    (r.conflicts, "conflicts"),
                    (r.unreadable, "unreadable"),
                    (r.videos_added, "clips new"),
                    (r.videos_moved, "clips moved"),
                    (r.videos_missing, "clips missing"),
                    (r.videos_returned, "clips back"),
                ] {
                    if n > 0 {
                        what.push(format!("{n} {name}"));
                    }
                }
                if what.is_empty() {
                    continue;
                }
                // Copies left out and conflicts are told by every read: they change nothing.
                let nothing = ReadReport { copies: r.copies, conflicts: r.conflicts, ..Default::default() };
                changed += usize::from(r != nothing
                    || was.is_none_or(|w| (&w.folder, w.missing_at.is_some()) != (&e.folder, e.missing_at.is_some())));
                if let Some((matched, total)) = offered.get(&e.id) {
                    what.push(format!("another folder is offered: {matched} of {total} files"));
                }
                println!("  event {}: {}", e.id.0, what.join(", "));
            }
        }
        let lib = library.lock().unwrap();
        let lost = lost(&lib, &decided);
        println!("{} decisions by hand lost, {changed} events changed by the second round", lost.len());
        (lost, changed)
    }

    /// Run by hand on a copy of a real catalog, which it changes, and the library folder, which it only reads:
    /// `PICKADEE_CATALOG_COPY=<copy.sqlite> PICKADEE_LIBRARY_READ=<folder> cargo test -p pickadee-app
    /// a_real_catalog_copy_relinks -- --ignored --nocapture`. The copy's name must have "copy" in it, so that
    /// the app's own catalog isn't given by mistake.
    #[test]
    #[ignore = "changes the catalog copy named by PICKADEE_CATALOG_COPY, reads PICKADEE_LIBRARY_READ"]
    fn a_real_catalog_copy_relinks() {
        let given = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} isn't set")));
        let (copy, root) = (given("PICKADEE_CATALOG_COPY"), given("PICKADEE_LIBRARY_READ"));
        let name = copy.file_name().unwrap().to_string_lossy().to_lowercase();
        assert!(name.contains("copy"), "the catalog copy's file name must have \"copy\" in it");
        assert!(copy.is_file() && root.is_dir(), "the copy or the library isn't there");
        let (lost, changed) = two_rounds(&copy, &root);
        assert_eq!((lost, changed), (vec![], 0));
    }

    #[test]
    fn the_check_on_a_catalog_copy_works_on_a_made_up_library() {
        let (root, dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (r, copy) = (root.path(), dir.path().join("copy.sqlite"));
        let library = Mutex::new(Library::open(&copy).unwrap());
        shoot(r, "Bay/camera", 1, 5);
        shoot(r, "Dunes", 11, 5);
        shoot(r, "Heath", 21, 5);
        let bay = own(r, &library, "Bay");
        read_all(r, &library);
        for name in ["Dunes", "Heath"] {
            let e = at(&library, &r.join(name)).unwrap();
            ids(&library, e).into_iter().for_each(|id| work_on(&library, id));
        }
        ids(&library, bay).into_iter().for_each(|id| work_on(&library, id));
        let decided = by_hand(&library.lock().unwrap());
        assert_eq!(decided.len(), 15);
        drop(library);
        rename(r, "Bay", "Bay 2");
        std::fs::create_dir(r.join("Best")).unwrap();
        rename(r, "Dunes/DSC00011.ARW", "Best/DSC00011.ARW");
        delete(r, "Heath");
        let before = tree(r);
        assert_eq!(two_rounds(&copy, r), (vec![], 0));
        assert_eq!(tree(r), before);
        // And it tells a decision that is lost.
        let lib = Library::open(&copy).unwrap();
        lib.decide(decided[0].0, Change::Stars(1), Source::User).unwrap();
        assert_eq!(lost(&lib, &decided), [decided[0].0]);
    }

    // ----- What the user asks for (spec §9) --------------------------------------------------------

    type App = tauri::App<tauri::test::MockRuntime>;

    /// Pickadee on an empty library folder.
    fn pickadee() -> (tempfile::TempDir, App, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library");
        std::fs::create_dir(&library).unwrap();
        let app = tauri::test::mock_app();
        app.manage(crate::state::tests::open_in(&dir.path().join("data")));
        (dir, app, library)
    }

    fn wait<T>(f: impl Future<Output = T>) -> T {
        tauri::async_runtime::block_on(f)
    }

    fn text(path: &Path) -> String {
        path.display().to_string()
    }

    /// What the catalog says of every event, to see that nothing was written.
    fn events_of(library: &Mutex<Library>) -> Vec<(EventId, String, PathBuf, bool, usize)> {
        let events = library.lock().unwrap().events().unwrap();
        let of = |e: Event| (e.id, e.name, e.folder, e.missing_at.is_some(), ids(library, e.id).len());
        events.into_iter().map(of).collect()
    }

    #[test]
    fn a_folder_the_user_picked_is_counted_then_the_event_is_in_it() {
        let (_dir, app, r) = pickadee();
        let (r, state, h) = (r.as_path(), app.state::<AppState>(), app.handle());
        shoot(r, "Bay", 1, 4);
        write(r, "Bay/C0001.MP4", b"a clip");
        round(r, &state.library);
        let bay = at(&state.library, &r.join("Bay")).unwrap();
        let first = id_of(&state.library, bay, "DSC00001.ARW");
        work_on(&state.library, first);
        // One photo and the clip are left, in a part of a year folder that is an event by then.
        copy(r, "Bay", "2026/Shore");
        for n in 2..5 {
            delete(r, &format!("2026/Shore/DSC0000{n}.ARW"));
        }
        shoot(r, "2026/Shore", 31, 2);
        shoot(r, "2026/Loose", 41, 1);
        round(r, &state.library);
        delete(r, "Bay");
        let year = at(&state.library, &r.join("2026")).unwrap();
        let (before, disk, shore) = (events_of(&state.library), tree(r), r.join("2026").join("Shore"));

        let check = wait(locate_check(h.clone(), bay.0, text(&shore))).unwrap();
        let counted = serde_json::json!({
            "photos": 1, "photosTotal": 4, "videos": 1, "videosTotal": 1, "joins": null, "refusal": null,
        });
        assert_eq!(serde_json::to_value(check).unwrap(), counted);
        assert_eq!(events_of(&state.library), before, "counting writes nothing");

        wait(relink_to(h.clone(), bay.0, text(&shore))).unwrap();
        assert_eq!((event(&state.library, bay).folder, missing(&state.library, bay)), (shore.clone(), false));
        assert!(has_work(&state.library, first), "its decision is where it was");
        round(r, &state.library);
        let there = ["-DSC00002.ARW", "-DSC00003.ARW", "-DSC00004.ARW", "DSC00001.ARW", "DSC00031.ARW", "DSC00032.ARW"];
        let mut has = names(&state.library, bay);
        has.sort();
        assert_eq!(has, there);
        assert_eq!(id_of(&state.library, bay, "DSC00001.ARW"), first);
        assert_eq!(names(&state.library, year), ["Loose/DSC00041.ARW"]);
        assert_eq!(tree(r), disk, "nothing on disk changes");
        settled(r, &state.library);
        // By hand: Home's line of what followed by itself doesn't tell of it.
        assert!(followed(&state.library.lock().unwrap()).unwrap().is_empty());
    }

    #[test]
    fn a_folder_that_is_another_event_joins_and_says_so() {
        let (_dir, app, r) = pickadee();
        let (r, state, h) = (r.as_path(), app.state::<AppState>(), app.handle());
        shoot(r, "Bay", 1, 3);
        round(r, &state.library);
        let bay = at(&state.library, &r.join("Bay")).unwrap();
        copy(r, "Bay", "Shore");
        round(r, &state.library);
        let shore = at(&state.library, &r.join("Shore")).unwrap();
        // Decided in the copy: only by hand do the two become one.
        work_on(&state.library, id_of(&state.library, shore, "DSC00002.ARW"));
        delete(r, "Bay");
        round(r, &state.library);
        let check = wait(locate_check(h.clone(), bay.0, text(&r.join("Shore")))).unwrap();
        assert_eq!((check.photos, check.joins.as_deref(), check.refusal), (3, Some("Shore"), None));
        wait(relink_to(h.clone(), bay.0, text(&r.join("Shore")))).unwrap();
        assert_eq!((count(&state.library), event(&state.library, bay).folder), (1, r.join("Shore")));
        let lib = state.library.lock().unwrap();
        assert_eq!(lib.decision(by_rel(&lib, bay)["DSC00002.ARW"].0).unwrap().stars, 4);
    }

    #[test]
    fn a_folder_that_cant_be_the_events_is_refused_when_counted_and_when_relinked() {
        let (dir, app, r) = pickadee();
        let (r, state, h) = (r.as_path(), app.state::<AppState>(), app.handle());
        for (folder, from) in [("Bay", 1), ("Dunes", 11), ("Heath/in", 21), ("2026/Fens", 31)] {
            shoot(r, folder, from, 2);
        }
        own(r, &state.library, "Heath");
        round(r, &state.library);
        let bay = at(&state.library, &r.join("Bay")).unwrap();
        crate::folders::add(&state.library, &state.nas, r, &r.join("2026").join("Fens")).unwrap();
        rename(r, "Bay", "../away");
        std::fs::create_dir(r.join("Dunes").join("_Rejects")).unwrap();
        std::fs::create_dir(r.join("Empty")).unwrap();
        round(r, &state.library);
        let before = events_of(&state.library);
        let drive = r.ancestors().last().unwrap().to_path_buf();
        let refused = [
            (r.to_path_buf(), WHOLE_LIBRARY),
            (dir.path().to_path_buf(), WHOLE_LIBRARY),
            (drive, WHOLE_DRIVE),
            (r.join("Dunes").join("..").join("Empty"), UNREADABLE),
            (PathBuf::from("Dunes"), UNREADABLE),
            (r.join("Dunes").join("_Rejects"), "This is a rejects, video or system folder: it can't be an event's."),
            (r.join("Bay"), "This is the event's folder already."),
            (r.join("Bay").join("in"), "This folder is inside the event's own."),
            (r.join("Heath"), "This folder is the event “Heath”, which Pickadee made: the two can't become one."),
            (r.join("Heath").join("in"), "It is inside “Heath”, an event Pickadee made: its photos are that event's."),
            (r.join("2026"), "It holds the event “Fens”: an event can't be inside another."),
        ];
        for (path, why) in refused {
            // Refused before the folder is read, or with what was counted; one that isn't there can't be.
            match wait(locate_check(h.clone(), bay.0, text(&path))) {
                Ok(check) => assert_eq!(check.refusal.as_deref(), Some(why), "{path:?}"),
                Err(e) => assert!(e == why || !path.exists(), "{path:?}: {e}"),
            }
            assert_eq!(wait(relink_to(h.clone(), bay.0, text(&path))).unwrap_err(), why, "{path:?}");
        }
        assert_eq!(wait(relink_to(h.clone(), bay.0, text(&r.join("Empty")))).unwrap_err(), NONE_HERE);
        assert_eq!(wait(relink_to(h.clone(), bay.0, text(&r.join("Gone")))).unwrap_err(), UNREADABLE);
        // Back where it was, it has no other folder.
        rename(r, "../away", "Bay");
        copy(r, "Bay", "Empty");
        assert_eq!(wait(relink_to(h.clone(), bay.0, text(&r.join("Empty")))).unwrap_err(), BACK);
        assert_eq!(events_of(&state.library), before);
    }

    #[test]
    fn a_later_folder_stops_the_count_of_the_one_before() {
        let (_dir, app, r) = pickadee();
        let (r, state, h) = (r.as_path(), app.state::<AppState>(), app.handle());
        shoot(r, "Bay", 1, 2);
        round(r, &state.library);
        let bay = at(&state.library, &r.join("Bay")).unwrap();
        rename(r, "Bay", "Shore");
        std::fs::create_dir(r.join("Empty")).unwrap();
        let until = |n: u64, counter: &AtomicU64| {
            while counter.load(Ordering::SeqCst) < n {
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        // Both wait for the catalog, so the first can't be done before the second is asked.
        let held = state.library.lock().unwrap();
        let start = |path: &str| tauri::async_runtime::spawn(locate_check(h.clone(), bay.0, text(&r.join(path))));
        let first = start("Empty");
        until(1, &state.relink.located);
        let second = start("Shore");
        until(2, &state.relink.located);
        drop(held);
        assert_eq!(wait(first).unwrap().unwrap_err(), LEFT);
        assert_eq!(wait(second).unwrap().unwrap().photos, 2);

        let other = r.with_file_name("other");
        std::fs::create_dir(&other).unwrap();
        let held = state.library.lock().unwrap();
        let start = |path: &Path| tauri::async_runtime::spawn(check_library(h.clone(), text(path)));
        let first = start(&other);
        until(1, &state.relink.checked);
        let second = start(r);
        until(2, &state.relink.checked);
        drop(held);
        assert_eq!(wait(first).unwrap().unwrap_err(), LEFT);
        assert_eq!(wait(second).unwrap().unwrap().elsewhere, 1);
        let kept = state.relink.elsewhere.lock().unwrap();
        assert_eq!(kept.as_ref().map(|e| e.root.clone()), Some(r.to_path_buf()), "the last one's is kept");
    }

    /// An event moved alone into a year folder under another name: its folder is on offer.
    fn with_an_offer() -> (tempfile::TempDir, App, PathBuf, EventId, i64) {
        let (dir, app, r) = pickadee();
        let state = app.state::<AppState>();
        shoot(&r, "Bay", 1, 5);
        round(&r, &state.library);
        let bay = at(&state.library, &r.join("Bay")).unwrap();
        work_on(&state.library, id_of(&state.library, bay, "DSC00003.ARW"));
        std::fs::create_dir(r.join("2026")).unwrap();
        rename(&r, "Bay", "2026/The bay");
        round(&r, &state.library);
        let offer = state.library.lock().unwrap().relink_offers().unwrap()[0].id;
        (dir, app, r, bay, offer)
    }

    #[test]
    fn an_offer_is_on_the_card_and_taken_then_undone() {
        let (_dir, app, r, bay, offer) = with_an_offer();
        let (r, state, h) = (r.as_path(), app.state::<AppState>(), app.handle());
        let photo = id_of(&state.library, bay, "DSC00003.ARW");
        let card = || crate::commands::event_card(&state.library.lock().unwrap(), bay, &state.geo()).unwrap();
        let on_card = serde_json::to_value(card()).unwrap();
        let folder = Path::new("2026").join("The bay");
        let offered = serde_json::json!({ "id": offer, "folder": text(&folder), "matched": 5, "total": 5 });
        assert_eq!((&on_card["offer"], &on_card["away"], &on_card["missing"]), (&offered, &false.into(), &true.into()));
        let home = crate::commands::home_cards(&state.library.lock().unwrap(), &state.geo()).unwrap();
        assert_eq!(home.iter().filter(|c| c.offer.is_some()).map(|c| c.id).collect::<Vec<_>>(), [bay.0]);

        wait(accept_offer(h.clone(), offer)).unwrap();
        assert_eq!((count(&state.library), card().offer, card().missing), (1, None, false));
        assert_eq!(event(&state.library, bay).folder, r.join(&folder));
        assert!(has_work(&state.library, photo));
        assert_eq!(wait(accept_offer(h.clone(), offer)).unwrap_err(), NOT_OFFERED);
        settled(r, &state.library);

        let done = offer + 1;
        assert_eq!(wait(undo_relink(h.clone(), offer)).unwrap_err(), NOTHING_TO_UNDO, "the offer is no more");
        wait(undo_relink(h.clone(), done)).unwrap();
        assert_eq!(event(&state.library, bay).folder, r.join("Bay"));
        assert!(has_work(&state.library, photo));
        assert_eq!(wait(undo_relink(h.clone(), done)).unwrap_err(), NOTHING_TO_UNDO);
        assert_eq!(wait(undo_relink(h.clone(), 999)).unwrap_err(), NOTHING_TO_UNDO);
        // The folder isn't taken for the event's again by itself, nor offered.
        round(r, &state.library);
        assert!(missing(&state.library, bay) && offers(&state.library).is_empty());
        assert!(has_work(&state.library, photo));
    }

    #[test]
    fn an_offer_is_refused_or_gone_when_its_event_or_its_photos_are_elsewhere() {
        let (_dir, app, r, bay, offer) = with_an_offer();
        let (r, state, h) = (r.as_path(), app.state::<AppState>(), app.handle());
        // The folder was emptied since: nothing changes.
        let before = events_of(&state.library);
        rename(r, "2026/The bay", "2026/_Rejects");
        std::fs::create_dir(r.join("2026").join("The bay")).unwrap();
        assert_eq!(wait(accept_offer(h.clone(), offer)).unwrap_err(), NONE_HERE);
        assert_eq!(events_of(&state.library), before);
        // The event is back: the look takes the offer back, also under a card that still shows it.
        rename(r, "2026/_Rejects", "Bay");
        assert_eq!(wait(accept_offer(h.clone(), offer)).unwrap_err(), BACK);
        round(r, &state.library);
        assert!(!missing(&state.library, bay));
        assert_eq!(wait(accept_offer(h.clone(), offer)).unwrap_err(), NOT_OFFERED);
        assert_eq!(wait(refuse_offer(h.clone(), offer)).unwrap_err(), NOT_OFFERED);

        let (_dir, app, r, bay, offer) = with_an_offer();
        let (state, h) = (app.state::<AppState>(), app.handle());
        wait(refuse_offer(h.clone(), offer)).unwrap();
        assert!(offers(&state.library).is_empty() && missing(&state.library, bay));
        round(&r, &state.library);
        assert!(offers(&state.library).is_empty(), "never offered again");
    }

    #[test]
    fn events_that_followed_are_told_until_closed_and_again_after_a_newer_one() {
        let (_dir, app, r) = pickadee();
        let (r, state, h) = (r.as_path(), app.state::<AppState>(), app.handle());
        for (folder, from) in [("Bay", 1), ("Dunes", 11), ("Fens", 21)] {
            shoot(r, folder, from, 3);
        }
        round(r, &state.library);
        let id = |folder: &str| at(&state.library, &r.join(folder)).unwrap();
        let (bay, dunes, fens) = (id("Bay"), id("Dunes"), id("Fens"));
        let told = || followed(&state.library.lock().unwrap()).unwrap();
        let who = || told().iter().map(|f| EventId(f.event)).collect::<Vec<_>>();
        rename(r, "Bay", "Bay 1");
        round(r, &state.library);
        rename(r, "Dunes", "Dunes 1");
        round(r, &state.library);
        assert_eq!(who(), [dunes, bay], "the newest first");
        let line = serde_json::to_value(&told()[0]).unwrap();
        let last = told()[0].id;
        assert_eq!(line, serde_json::json!({ "id": last, "event": dunes.0, "name": "Dunes 1", "folder": "Dunes 1" }));
        // Moved twice, it is told once; undone, not at all.
        rename(r, "Bay 1", "Bay 2");
        round(r, &state.library);
        assert_eq!((who(), told()[0].folder.as_str()), (vec![bay, dunes], "Bay 2"));
        wait(undo_relink(h.clone(), last)).unwrap();
        assert_eq!(event(&state.library, dunes).name, "Dunes", "its name goes back with its folder");
        assert_eq!(who(), [bay]);
        let newest = told()[0].id;
        wait(close_followed(h.clone(), newest)).unwrap();
        wait(close_followed(h.clone(), last)).unwrap();
        assert!(told().is_empty(), "a lower one doesn't open it again");
        rename(r, "Fens", "Fens 1");
        round(r, &state.library);
        assert_eq!(who(), [fens]);
        state.library.lock().unwrap().hide_event(fens).unwrap();
        assert!(told().is_empty(), "removed from Pickadee");
    }

    #[test]
    fn a_card_says_when_its_drive_didnt_answer() {
        let (_dir, app, r) = pickadee();
        let (r, state) = (r.as_path(), app.state::<AppState>());
        shoot(r, "Bay", 1, 2);
        round(r, &state.library);
        let bay = at(&state.library, &r.join("Bay")).unwrap();
        let outside = Path::new(r"Q:\photos\Heath");
        let heath = {
            let lib = state.library.lock().unwrap();
            let e = lib.create_event("Heath", outside, day(2026, 11, 1), day(2026, 11, 1)).unwrap();
            let photo = pickadee_library::NewPhoto::new(e, outside.join("DSC1.ARW"), "DSC1.ARW", 1, 0);
            lib.add_photo(&photo).unwrap();
            e
        };
        let exists = |p: &Path| {
            if p.starts_with(r"Q:\") { Err(io::Error::from(io::ErrorKind::TimedOut)) } else { p.try_exists() }
        };
        let free = |_: &Path| Ok(u64::MAX);
        let look = find_with(&state.library, r, &Asks::new(GO, &exists, &free)).unwrap();
        assert_eq!(look.away, HashSet::from([heath]));
        *state.nas.away.lock().unwrap() = look.away;
        let mut cards = crate::commands::home_cards(&state.library.lock().unwrap(), &state.geo()).unwrap();
        mark_away(&state.nas, &mut cards);
        let said = |id: EventId| cards.iter().find(|c| c.id == id.0).map(|c| (c.away, c.missing));
        assert_eq!((said(heath), said(bay)), (Some((true, true)), Some((false, false))));
        // Its photos are in the library now: picked there, it is no more on that drive.
        write(r, "Shore/DSC1.ARW", b"x");
        wait(relink_to(app.handle().clone(), heath.0, text(&r.join("Shore")))).unwrap();
        assert!(state.nas.away.lock().unwrap().is_empty());
        assert_eq!(event(&state.library, heath).folder, r.join("Shore"));
    }

    #[test]
    fn folders_are_listed_in_the_library_and_on_the_pc() {
        let (dir, app, r) = pickadee();
        let (r, state, h) = (r.as_path(), app.state::<AppState>(), app.handle());
        shoot(r, "2026/Bay", 1, 2);
        shoot(r, "2025", 11, 2);
        for skipped in ["_Rejects", "2026/@eaDir", "2026/Fens"] {
            std::fs::create_dir_all(r.join(skipped)).unwrap();
        }
        round(r, &state.library);
        let bay = crate::folders::add(&state.library, &state.nas, r, &r.join("2026").join("Bay")).unwrap();
        delete(r, "2026/Bay");
        let list = |path: Option<&Path>, pc: bool| wait(locate_folders(h.clone(), bay.0, path.map(text), pc));
        let names = |l: &LocateListing| l.folders.iter().map(|f| f.name.clone()).collect::<Vec<_>>();
        let trail = |l: &LocateListing| l.trail.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        // Where it was is gone: the folder above.
        let near = list(None, false).unwrap();
        assert_eq!((near.path.clone(), names(&near)), (Some(text(&r.join("2026"))), vec!["Fens".to_string()]));
        assert_eq!(trail(&near), ["library", "2026"]);
        let root = serde_json::to_value(list(Some(r), false).unwrap()).unwrap();
        let folders = root["folders"].as_array().unwrap();
        assert_eq!((&folders[0]["name"], &folders[1]["name"]), (&"_trash".into(), &"2026".into()));
        assert_eq!(folders[2]["event"]["id"], at(&state.library, &r.join("2025")).unwrap().0);
        assert_eq!(folders[2]["path"], text(&r.join("2025")));
        assert_eq!(root["trail"], serde_json::json!([{ "name": "library", "path": text(r) }]));
        assert!(list(Some(dir.path()), false).is_err(), "outside the library");

        let drives = list(None, true).unwrap();
        assert_eq!((drives.path.clone(), trail(&drives)), (None, vec!["This computer".to_string()]));
        assert_eq!(drives.trail[0].path, None);
        let drive = r.ancestors().last().unwrap();
        assert!(drives.folders.iter().any(|d| Path::new(&d.path) == drive), "{:?}", drives.folders);
        let here = list(Some(dir.path()), true).unwrap();
        assert_eq!(names(&here), ["data", "library"]);
        assert_eq!((here.trail.len(), &here.trail[1].path), (dir.path().components().count(), &Some(text(drive))));
        assert_eq!(list(Some(&dir.path().join("gone")), true).unwrap_err(), UNREADABLE);
    }

    #[test]
    fn nothing_is_asked_or_changed_while_an_import_runs_or_the_library_is_away() {
        let (_dir, app, r, bay, offer) = with_an_offer();
        let (state, h) = (app.state::<AppState>(), app.handle());
        let before = events_of(&state.library);
        let shore = || text(&r.join("2026").join("The bay"));
        state.storage.set_offline(true);
        let away = crate::storage::away_message(&state.storage.status.lock().unwrap());
        assert_eq!(wait(locate_folders(h.clone(), bay.0, None, false)).unwrap_err(), away);
        assert_eq!(wait(locate_check(h.clone(), bay.0, shore())).unwrap_err(), away);
        assert_eq!(wait(relink_to(h.clone(), bay.0, shore())).unwrap_err(), away);
        assert_eq!(wait(accept_offer(h.clone(), offer)).unwrap_err(), away);
        state.storage.set_offline(false);
        state.cards.set_importing();
        let said = [
            wait(locate_folders(h.clone(), bay.0, None, false)).unwrap_err(),
            wait(locate_check(h.clone(), bay.0, shore())).unwrap_err(),
            wait(relink_to(h.clone(), bay.0, shore())).unwrap_err(),
            wait(accept_offer(h.clone(), offer)).unwrap_err(),
            wait(refuse_offer(h.clone(), offer)).unwrap_err(),
            wait(undo_relink(h.clone(), offer)).unwrap_err(),
            wait(check_library(h.clone(), text(&r))).unwrap_err(),
            wait(relink_library(h.clone(), text(&r))).unwrap_err(),
        ];
        assert_eq!(said, [IMPORTING; 8]);
        // Home's line only keeps a note: it closes all the same.
        wait(close_followed(h.clone(), offer)).unwrap();
        assert_eq!((events_of(&state.library), offers(&state.library).len()), (before, 1));
    }

    #[test]
    fn a_refused_or_removed_folder_isnt_found_elsewhere_in_another_library() {
        let (dir, app, r) = pickadee();
        let (r, state) = (r.as_path(), app.state::<AppState>());
        for (folder, from) in [("Bay", 1), ("Dunes", 11), ("Fens", 21)] {
            shoot(r, folder, from, 4);
        }
        round(r, &state.library);
        let new = dir.path().join("new");
        for folder in ["Bay", "Dunes", "Fens"] {
            copy(r, folder, &format!("../new/{folder} 2"));
        }
        let (bay, dunes) = (at(&state.library, &r.join("Bay")).unwrap(), at(&state.library, &r.join("Dunes")).unwrap());
        {
            // Bay isn't in Bay 2, the user said; Dunes 2 is an event they removed.
            let lib = state.library.lock().unwrap();
            let offer = lib.offer_relink(bay, &r.join("Bay 2"), 4, 4).unwrap();
            lib.refuse_relink(offer).unwrap();
            let day = lib.event(dunes).unwrap().first_day;
            let removed = lib.create_found_event(&r.join("Dunes 2"), "Dunes 2", day, day).unwrap();
            lib.hide_event(removed).unwrap();
        }
        let (mut check, _) = look_in(&state.library, r, &new, &|| true, &mut |_, _| {}).unwrap();
        check.missing.sort();
        assert_eq!((check.elsewhere, check.missing), (1, vec!["Bay".to_string(), "Dunes".to_string()]));
    }

    #[test]
    fn another_library_folder_is_checked_then_its_events_are_relinked() {
        use tauri::Listener;
        let (dir, app, r) = pickadee();
        let (r, state, h) = (r.as_path(), app.state::<AppState>(), app.handle());
        for (folder, from) in [("Bay", 1), ("Dunes", 11), ("Fens", 21), ("Heath", 31), ("Twin", 41)] {
            shoot(r, folder, from, 4);
        }
        round(r, &state.library);
        let id = |folder: &str| at(&state.library, &r.join(folder)).unwrap();
        let (bay, dunes, fens, heath) = (id("Bay"), id("Dunes"), id("Fens"), id("Heath"));
        let photo = id_of(&state.library, dunes, "DSC00012.ARW");
        work_on(&state.library, photo);
        // The copy of the library has Bay in its place, two in a year folder, one of them under another name,
        // Heath nowhere, and Twin in two places.
        let new = dir.path().join("new");
        copy(r, "Bay", "../new/Bay");
        copy(r, "Dunes", "../new/2026/Dunes");
        copy(r, "Fens", "../new/2026/The fens");
        copy(r, "Twin", "../new/Twin 1");
        copy(r, "Twin", "../new/Twin 2");
        let (before, disk) = (events_of(&state.library), tree(dir.path().join("new").as_path()));
        let heard: std::sync::Arc<Mutex<Vec<serde_json::Value>>> = Default::default();
        let hears = std::sync::Arc::clone(&heard);
        app.listen_any("library-check", move |e| {
            hears.lock().unwrap().push(serde_json::from_str(e.payload()).unwrap());
        });
        assert_eq!(wait(check_library(h.clone(), text(&dir.path().join("none")))).unwrap_err(), NOT_REACHED);
        assert_eq!(wait(check_library(h.clone(), "new".into())).unwrap_err(), crate::config::LIBRARY_PATH);
        let mut check = wait(check_library(h.clone(), text(&new))).unwrap();
        check.missing.sort();
        let found = serde_json::json!({ "total": 5, "same": 1, "elsewhere": 2, "missing": ["Heath", "Twin"] });
        assert_eq!(serde_json::to_value(check).unwrap(), found);
        assert_eq!(heard.lock().unwrap()[0], serde_json::json!({ "done": 1, "total": 5 }));
        assert_eq!(events_of(&state.library), before, "checking writes nothing");
        // Not saved yet, or another folder: nothing is relinked.
        assert_eq!(wait(relink_library(h.clone(), text(r))).unwrap(), 0);
        let config = crate::config::Config { library: new.clone(), ..state.config.lock().unwrap().clone() };
        state.save_settings(&dir.path().join("config.toml"), config).unwrap();
        // Emptied since it was checked: left to the look.
        rename(&new, "2026/The fens", "2026/_Rejects");
        assert_eq!(wait(relink_library(h.clone(), text(&new))).unwrap(), 1);
        rename(&new, "2026/_Rejects", "2026/The fens");
        assert_eq!(event(&state.library, bay).folder, new.join("Bay"));
        assert_eq!(event(&state.library, dunes).folder, new.join("2026").join("Dunes"));
        assert_eq!(event(&state.library, fens).folder, new.join("Fens"));
        assert_eq!(event(&state.library, heath).folder, new.join("Heath"));
        assert!(has_work(&state.library, photo));
        assert_eq!(wait(relink_library(h.clone(), text(&new))).unwrap(), 0, "once");
        assert_eq!(tree(&new), disk, "nothing on disk changes");
        // Nobody named that folder: Home tells of it, with its Undo.
        let told = followed(&state.library.lock().unwrap()).unwrap();
        assert_eq!(told.iter().map(|f| f.event).collect::<Vec<_>>(), [dunes.0]);
        round(&new, &state.library);
        assert_eq!((names(&state.library, dunes).len(), has_work(&state.library, photo)), (4, true));
    }
}
