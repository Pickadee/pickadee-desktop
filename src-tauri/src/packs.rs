//! Local packs (fast-newest-events spec §6, stage B): the newest events' thumbnails, camera
//! previews and 1:1 eye insets, kept on this computer so an event opens without the library. They are made
//! from bytes somebody already holds where that is possible: by an import from the card (`Packer`),
//! by the engine worker from the raw it analyses (`Packs::for_job`), by the image routes; what is
//! still missing is made in the background (`run`). `Packs` holds the index of them
//! (pickadee_library::copies) with the size the user gave and the disk's free space.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use pickadee_engine::ENGINE;
use pickadee_engine::facts::Facts;
use pickadee_engine::pack::{self, PackJob, Places};
use pickadee_library::copies::{Kind, LocalCopies, Remover, scan};
use pickadee_library::{EngineResult, Event, EventId, Library, Photo};
use tauri::{AppHandle, Manager, Runtime};

use crate::config::Config;
use crate::state::AppState;

pub mod raws;

/// What takes an old copy off the disk, in the order out (spec §7.4 and §8), to stay under the size
/// set in Settings and above the disk's floor. Agreed by the maintainer on 2026-12-15.
const REMOVE: Option<Remover> = Some(pickadee_library::copies::remove_copy);

/// The disk keeps this much free, whatever size the user gave (spec §8).
const FLOOR: u64 = if cfg!(test) { 0 } else { 10_000_000_000 };
/// The part of the size packs may take: the other half is the raws' (spec §6.3, stage C).
const PACKS_SHARE: u64 = 2;

/// Sizes asked for before a picture is made, so nothing is read for a picture there is no room for.
const THUMB_BYTES: u64 = 40_000;
const PREVIEW_BYTES: u64 = 700_000;
const EYE_BYTES: u64 = 60_000;

/// Pictures made at once in the background.
const MAKERS: usize = 2;
/// The builder starts this long after Pickadee does: the first screens come first.
const START: Duration = Duration::from_secs(10);
/// How often the builder looks again whether it may go on.
const POLL: Duration = Duration::from_millis(100);
/// With nothing to make it looks again after this, or when something changed (`wake`).
const IDLE: Duration = Duration::from_secs(30 * 60);
/// The same when photos were left because the library went away.
const LEFT: Duration = Duration::from_secs(60);

pub struct Packs {
    cache: Mutex<PathBuf>,
    gb: AtomicU32,
    /// The index, opened at its first use.
    copies: Mutex<Option<LocalCopies>>,
    /// The index was made to match the cache folder since it was opened.
    matched: AtomicBool,
    /// Photos whose pictures couldn't be made: left alone for this run.
    failed: Mutex<HashSet<i64>>,
    /// Pictures being made for the screen: the builder waits.
    screen: AtomicUsize,
    /// Goes up when the events' order or what is due may have changed: the builder starts over.
    turn: AtomicU64,
    woken: (Mutex<bool>, Condvar),
}

/// What the local copies take, as Settings shows it (the `local_copies` command).
#[derive(Clone, Copy, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InUse {
    /// Bytes the copies take now: pictures and raws.
    pub bytes: u64,
    /// The disk has less than the floor free: no more copies are kept.
    pub low_disk: bool,
}

/// A picture being made for the screen (`Packs::for_screen`).
pub struct Screen<'a>(&'a AtomicUsize);

impl Drop for Screen<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Packs {
    pub fn new(config: &Config) -> Self {
        Self {
            cache: Mutex::new(config.cache()),
            gb: AtomicU32::new(config.local_copies_gb),
            copies: Mutex::new(None),
            matched: AtomicBool::new(false),
            failed: Mutex::default(),
            screen: AtomicUsize::new(0),
            turn: AtomicU64::new(0),
            woken: Default::default(),
        }
    }

    /// The running settings changed: the size, and at the end of a first run the data folder.
    pub fn follow(&self, config: &Config) {
        self.gb.store(config.local_copies_gb, Ordering::SeqCst);
        let mut copies = self.copies.lock().unwrap();
        let mut cache = self.cache.lock().unwrap();
        if *cache != config.cache() {
            *cache = config.cache();
            *copies = None;
            self.matched.store(false, Ordering::SeqCst);
        }
        drop((copies, cache));
        self.wake();
    }

    pub fn places(&self) -> Places {
        Places::new(self.cache.lock().unwrap().clone())
    }

    /// `f` on the index, its limits set as the settings have them now. None when it fails, which is
    /// said on stderr: a picture not kept is only made again.
    fn with<T>(&self, f: impl FnOnce(&mut LocalCopies) -> Result<T>) -> Option<T> {
        let mut held = self.copies.lock().unwrap_or_else(|e| e.into_inner());
        let run = || {
            if held.is_none() {
                *held = Some(LocalCopies::open(&self.cache.lock().unwrap().clone(), REMOVE)?);
            }
            let copies = held.as_mut().expect("just opened");
            let all = u64::from(self.gb.load(Ordering::SeqCst)) * 1_000_000_000;
            copies.set_limits(all / PACKS_SHARE, FLOOR);
            copies.set_raw_budget(all - all / PACKS_SHARE);
            f(copies)
        };
        run().map_err(|e| eprintln!("pickadee: the index of local copies: {e:#}")).ok()
    }

    /// What the copies take now, and whether the disk is below its floor.
    pub fn in_use(&self) -> InUse {
        let free = self.free();
        let bytes = self.with(|c| Ok(c.used())).unwrap_or(0);
        InUse { bytes, low_disk: free.is_some_and(|f| f < FLOOR.max(1)) }
    }

    /// The bytes free on the cache's disk; None when it doesn't say.
    fn free(&self) -> Option<u64> {
        let cache = self.cache.lock().unwrap().clone();
        pickadee_ingest::volumes::disk_space(&cache).ok().map(|d| d.free)
    }

    fn room(&self, kind: Kind, event: i64, bytes: u64) -> bool {
        let free = self.free();
        self.with(|c| c.room(kind, Some(event), bytes, free)).unwrap_or(false)
    }

    /// Keeps a picture just made, if there is room for it, and lists it. False: it is only served.
    pub fn keep(&self, kind: Kind, path: &Path, event: i64, bytes: &[u8]) -> bool {
        if path.exists() {
            return true;
        }
        if !self.room(kind, event, bytes.len() as u64) {
            return false;
        }
        match pack::save(path, bytes) {
            Ok(_) => self.with(|c| c.note(path, Some(event))).is_some(),
            Err(e) => {
                eprintln!("pickadee: a local copy wasn't kept: {e:#}");
                false
            }
        }
    }

    /// Keeps a raw's preview read for the screen, without holding the screen up.
    pub fn keep_preview(self: &Arc<Self>, photo: &Photo, jpeg: Vec<u8>) {
        if is_jpeg(&photo.path) {
            return;
        }
        let (packs, id, event) = (Arc::clone(self), photo.id.0, photo.event.0);
        std::thread::spawn(move || packs.keep(Kind::Preview, &packs.places().preview(id), event, &jpeg));
    }

    /// A raw's preview from its pack.
    pub fn preview(&self, id: i64) -> Option<Vec<u8>> {
        std::fs::read(self.places().preview(id)).ok()
    }

    /// The smaller copy of a photo that is a JPG itself: for when the library is away.
    pub fn small(&self, id: i64) -> Option<Vec<u8>> {
        std::fs::read(self.places().small(id)).ok()
    }

    /// Held while a picture is made for the screen.
    pub fn for_screen(&self) -> Screen<'_> {
        self.screen.fetch_add(1, Ordering::SeqCst);
        Screen(&self.screen)
    }

    /// The user opened `event`: its copies stay longer, and the builder turns to it.
    pub fn opened(&self, event: i64) {
        let day = chrono::Local::now().date_naive().to_string();
        self.with(|c| c.opened(event, &day));
        self.wake();
    }

    /// The order of the events, or what is due, may have changed.
    pub fn wake(&self) {
        self.turn.fetch_add(1, Ordering::SeqCst);
        let (lock, cond) = &self.woken;
        *lock.lock().unwrap() = true;
        cond.notify_all();
    }

    fn sleep(&self, at_most: Duration) {
        let (lock, cond) = &self.woken;
        let (mut woken, _) = cond.wait_timeout_while(lock.lock().unwrap(), at_most, |w| !*w).unwrap();
        *woken = false;
    }

    /// The eye point of `photo` is now `point`: insets at another one go.
    pub fn eye_moved(&self, photo: i64, point: (f64, f64)) {
        let keep = self.places().eye(photo, point);
        self.with(|c| c.forget_eyes(photo, &keep));
    }

    /// What the engine worker is told to keep of a photo it is about to read, when there is room.
    pub fn for_job(&self, id: i64, event: i64, orientation: u16) -> Option<PackJob> {
        let places = self.places();
        let bytes = if places.preview(id).exists() { EYE_BYTES } else { PREVIEW_BYTES + THUMB_BYTES + EYE_BYTES };
        self.room(Kind::Preview, event, bytes).then_some(PackJob { cache: places.cache, orientation })
    }

    /// Lists what the worker kept of photo `id`, its eye at `point`.
    pub fn from_worker(&self, id: i64, event: i64, point: Option<(f64, f64)>) {
        let places = self.places();
        let eye = point.map(|p| places.eye(id, p));
        self.with(|c| {
            for path in [Some(places.thumb(id)), Some(places.preview(id)), eye.clone()].into_iter().flatten() {
                if path.exists() && !c.lists(&path)? {
                    c.note(&path, Some(event))?;
                }
            }
            match &eye {
                Some(eye) if eye.exists() => c.forget_eyes(id, eye),
                _ => Ok(()),
            }
        });
    }

    /// The thumbnail and the preview (a JPG's small copy) of a photo from its file at `path`, on the
    /// card or in the library. What there was no room for is left out: (thumbnail, preview) kept.
    fn small_ones(&self, p: &Wanted, path: &Path) -> Result<(bool, bool)> {
        let places = self.places();
        let jpg = is_jpeg(path);
        let (thumb, other) = (places.thumb(p.id), if jpg { places.small(p.id) } else { places.preview(p.id) });
        let thumb_room = thumb.exists() || self.room(Kind::Thumb, p.event, THUMB_BYTES);
        let other_room = other.exists() || self.room(Kind::Preview, p.event, PREVIEW_BYTES);
        let (make_thumb, make_other) = (thumb_room && !thumb.exists(), other_room && !other.exists());
        if !make_thumb && !make_other {
            return Ok((thumb_room, other_room));
        }
        let jpeg = if jpg { crate::unreadable::read_jpeg(path)? } else { pickadee_raw::read_small_jpeg(path, 1600)? };
        let thumb_kept =
            if make_thumb { self.keep(Kind::Thumb, &thumb, p.event, &pack::thumb(&jpeg, p.orientation)?) } else { thumb_room };
        let other_kept = match make_other {
            true if jpg => self.keep(Kind::Preview, &other, p.event, &pack::small_copy(&jpeg)?),
            true => self.keep(Kind::Preview, &other, p.event, &jpeg),
            false => other_room,
        };
        Ok((thumb_kept, other_kept))
    }
}

fn is_jpeg(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
}

/// A photo to make pictures of.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub id: i64,
    pub event: i64,
    pub path: PathBuf,
    pub orientation: u16,
}

impl From<&Photo> for Wanted {
    fn from(p: &Photo) -> Self {
        Self { id: p.id.0, event: p.event.0, path: p.path.clone(), orientation: p.orientation }
    }
}

/// The photos an import has just brought in, packed from the card's own copies (spec §6.2) until it
/// is over or `stopped`: the pictures are there as soon as the photos are, whatever the library does
/// next. It reads each file's small JPEG, and the whole raw while no other photo waits (spec §7.3):
/// the import, which waits for this to end, is never held up by those copies; the raws left are
/// copied from the library once the event is open (packs/raws.rs). It must end before the card is
/// cleared. One that can't be packed is left to the builder; the import never hears of it.
pub fn pack_arrivals(packs: &Packs, arrivals: std::sync::mpsc::Receiver<Wanted>, stopped: &AtomicBool) {
    use std::sync::mpsc::TryRecvError;
    let mut met = HashSet::new();
    // Photos that came while a raw was copied: they go first.
    let waiting = std::cell::RefCell::new(std::collections::VecDeque::new());
    loop {
        let next = waiting.borrow_mut().pop_front();
        let Some(p) = next.or_else(|| arrivals.recv().ok()) else { return };
        if stopped.load(Ordering::SeqCst) {
            return;
        }
        if met.insert(p.event) {
            // The card's event is wanted from its first photo, before the events are ranked again.
            packs.with(|c| {
                c.first(p.event);
                Ok(())
            });
        }
        if let Err(e) = packs.small_ones(&p, &p.path) {
            eprintln!("pickadee: a photo wasn't packed from the card: {e:#}");
        }
        // The raw too, from the card the import has just read (spec §7.3), while there is room and
        // nothing else waits; a copy under way stops when the next photo comes or the import ends.
        waiting.borrow_mut().extend(arrivals.try_iter());
        if !waiting.borrow().is_empty() {
            continue;
        }
        let keep_going = || {
            !stopped.load(Ordering::SeqCst)
                && match arrivals.try_recv() {
                    Ok(next) => {
                        waiting.borrow_mut().push_back(next);
                        false
                    }
                    Err(TryRecvError::Empty) => true,
                    Err(TryRecvError::Disconnected) => false,
                }
        };
        if let Err(e) = packs.copy_raw(p.id, p.event, &p.path, &keep_going)
            && !e.is::<crate::cache::Stopped>()
        {
            eprintln!("pickadee: a raw wasn't kept from the card: {e:#}");
        }
    }
}

/// The events whose copies are wanted, best first (spec §6.3): the open tabs, then by the later of
/// the event's last day and the day it was last opened. A removed event and one whose folder is gone
/// have none.
pub fn order(events: &[Event], tabs: &[EventId], opened: &HashMap<i64, String>) -> Vec<i64> {
    let mut rows: Vec<(bool, String, i64)> = events
        .iter()
        .filter(|e| e.hidden_at.is_none() && e.missing_at.is_none())
        .map(|e| {
            let last = e.last_day.to_string();
            let day = opened.get(&e.id.0).filter(|o| **o > last).cloned().unwrap_or(last);
            (tabs.contains(&e.id), day, e.id.0)
        })
        .collect();
    rows.sort_by(|a, b| b.cmp(a));
    rows.into_iter().map(|r| r.2).collect()
}

/// The builder's two passes (spec §6.2): small reads for every event first, then the insets, which
/// read each full-size JPEG.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    Small,
    Eyes,
}

/// What one run of the builder did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Built {
    /// Photos whose thumbnail or preview was made.
    pub small: usize,
    pub eyes: usize,
    /// The order changed meanwhile: it starts over.
    pub again: bool,
    /// Photos were left because the library went away.
    pub left: bool,
}

/// Whether the builder may read its next photo now: not while the user moves or the screen reads
/// (as the engine, `engine::may_start`), while a card is importing or while the library is away. The
/// insets also wait until the engine has no photo waiting: it makes its photos' insets itself, from
/// the bytes it reads anyway.
pub fn may(state: &AppState, pass: Pass) -> bool {
    let quiet = *state.engine.quiet_until.lock().unwrap();
    crate::engine::may_start(Instant::now(), quiet, state.raws.reading_for_screen())
        && state.packs.screen.load(Ordering::SeqCst) == 0
        && !state.cards.importing()
        && !state.storage.offline()
        && (pass == Pass::Small || state.engine.status.lock().unwrap().total == 0)
}

/// One run of the builder: the index matched to the folder (once) and to the catalog, the events
/// ranked, copies over the limit taken out, then what is missing made, best event first, until there
/// is no room or the order changes. `may` is asked before each photo.
pub fn build(state: &AppState, may: &(dyn Fn(Pass) -> bool + Sync)) -> Result<Built> {
    let packs = &*state.packs;
    let turn = packs.turn.load(Ordering::SeqCst);
    let catalog = state.config.lock().unwrap().catalog();
    // A connection of its own: an event's list never holds up a screen or an image route.
    let lib = Library::open_reader(&catalog)?;
    let events_of = lib.photo_events()?;
    if packs.matched.load(Ordering::SeqCst) {
        packs.with(|c| c.place(&events_of));
    } else {
        let found = scan(&packs.places().cache)?;
        packs.with(|c| c.sync(found, &events_of));
        packs.matched.store(true, Ordering::SeqCst);
    }
    drop(events_of);
    let opened = packs.with(|c| c.last_opened()).unwrap_or_default();
    let order = order(&lib.events()?, &lib.open_tabs()?.events, &opened);
    let free = packs.free();
    packs.with(|c| {
        c.rank(&order);
        c.trim(free)
    });

    let mut out = Built::default();
    let changed = || packs.turn.load(Ordering::SeqCst) != turn;
    let left = AtomicBool::new(false);
    // Waits for its turn; false when the order changed meanwhile.
    let ready = |pass: Pass| loop {
        if changed() {
            return false;
        }
        if may(pass) {
            return true;
        }
        std::thread::sleep(POLL);
    };
    // A photo that couldn't be made is left for this run, unless it's the library that is away.
    let failed = |id: i64, e: &anyhow::Error| {
        if crate::storage::answers_now(state) {
            eprintln!("pickadee: a photo's local copies can't be made: {e:#}");
            packs.failed.lock().unwrap().insert(id);
        } else {
            left.store(true, Ordering::SeqCst);
        }
    };
    let known_bad = |id: i64| packs.failed.lock().unwrap().contains(&id);
    let places = packs.places();

    // Whether there is still room for thumbnails, and for previews: an event further down has less.
    let (thumbs, previews) = (AtomicBool::new(true), AtomicBool::new(true));
    for event in &order {
        let (t, p) = (thumbs.load(Ordering::SeqCst), previews.load(Ordering::SeqCst));
        if changed() || !(t || p) {
            break;
        }
        let have = packs.with(|c| c.of(*event)).unwrap_or_default();
        let due: Vec<Wanted> = lib
            .photos(EventId(*event))?
            .iter()
            .filter(|photo| {
                let id = photo.id.0;
                let other = if is_jpeg(&photo.path) { places.small(id) } else { places.preview(id) };
                ((t && !have.contains(&places.thumb(id))) || (p && !have.contains(&other))) && !known_bad(id)
            })
            .map(Wanted::from)
            .collect();
        out.small += each(&due, |w| {
            if !(thumbs.load(Ordering::SeqCst) || previews.load(Ordering::SeqCst)) || !ready(Pass::Small) {
                return None;
            }
            match packs.small_ones(w, &w.path) {
                Ok((thumb, preview)) => {
                    thumbs.fetch_and(thumb, Ordering::SeqCst);
                    previews.fetch_and(preview, Ordering::SeqCst);
                    Some(thumb || preview)
                }
                Err(e) => {
                    failed(w.id, &e);
                    Some(false)
                }
            }
        });
    }

    let room = AtomicBool::new(true);
    for event in &order {
        if changed() || !room.load(Ordering::SeqCst) {
            break;
        }
        let have = packs.with(|c| c.of(*event)).unwrap_or_default();
        let results = lib.engine_results(EventId(*event), ENGINE)?;
        let measured = |photo: &Photo| match results.get(&photo.id) {
            Some(EngineResult::Done(facts)) => serde_json::from_str::<Facts>(facts).ok()?.eye,
            _ => None,
        };
        let due: Vec<(Wanted, (f64, f64))> = lib
            .photos_with_decisions(EventId(*event))?
            .iter()
            .filter_map(|(photo, decision)| Some((photo, decision.eye.or_else(|| measured(photo))?)))
            .filter(|(photo, point)| !have.contains(&places.eye(photo.id.0, *point)) && !known_bad(photo.id.0))
            .map(|(photo, point)| (Wanted::from(photo), point))
            .collect();
        out.eyes += each(&due, |(w, point)| {
            if !room.load(Ordering::SeqCst) || !ready(Pass::Eyes) {
                return None;
            }
            if !packs.room(Kind::Eye, w.event, EYE_BYTES) {
                room.store(false, Ordering::SeqCst);
                return None;
            }
            match crate::eyecrop::make(&w.path, w.orientation, *point) {
                Ok(jpeg) => {
                    let kept = packs.keep(Kind::Eye, &places.eye(w.id, *point), w.event, &jpeg);
                    if kept {
                        packs.eye_moved(w.id, *point);
                    }
                    Some(kept)
                }
                Err(e) => {
                    failed(w.id, &e);
                    Some(false)
                }
            }
        });
    }
    out.again = changed();
    out.left = left.load(Ordering::SeqCst);
    Ok(out)
}

/// `make` on each of `due`, in order, on `MAKERS` threads below normal priority, until one answers
/// None. How many answered true.
fn each<T: Sync>(due: &[T], make: impl Fn(&T) -> Option<bool> + Sync) -> usize {
    let (next, made) = (AtomicUsize::new(0), AtomicUsize::new(0));
    if due.is_empty() {
        return 0;
    }
    std::thread::scope(|s| {
        for _ in 0..MAKERS.min(due.len()) {
            s.spawn(|| {
                crate::platform::below_normal();
                while let Some(item) = due.get(next.fetch_add(1, Ordering::SeqCst)) {
                    match make(item) {
                        Some(true) => made.fetch_add(1, Ordering::SeqCst),
                        Some(false) => 0,
                        None => {
                            next.store(due.len(), Ordering::SeqCst);
                            break;
                        }
                    };
                }
            });
        }
    });
    made.load(Ordering::SeqCst)
}

/// The background builder, for as long as Pickadee runs, and the raws' filler (raws.rs).
pub fn run<R: Runtime>(app: AppHandle<R>) {
    let filler = app.clone();
    std::thread::spawn(move || {
        crate::platform::below_normal();
        std::thread::sleep(START);
        raws::fill(&filler.state::<AppState>(), &AtomicBool::new(false));
    });
    std::thread::spawn(move || {
        crate::platform::below_normal();
        std::thread::sleep(START);
        let state = app.state::<AppState>();
        loop {
            let started = Instant::now();
            let built = build(&state, &|pass| may(&state, pass)).unwrap_or_else(|e| {
                eprintln!("pickadee: local copies: {e:#}");
                Built { left: true, ..Built::default() }
            });
            if built.small + built.eyes > 0 {
                eprintln!(
                    "pickadee: local copies of {} photos and {} insets made in {:.1} s, {} MB in use",
                    built.small,
                    built.eyes,
                    started.elapsed().as_secs_f64(),
                    state.packs.with(|c| Ok(c.used())).unwrap_or(0) / 1_000_000
                );
            }
            if !built.again {
                state.packs.sleep(if built.left { LEFT } else { IDLE });
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};
    use pickadee_library::{Change, NewPhoto, PhotoId, Source};

    /// Pickadee on a new data folder, with events of JPG photos (`(name, day of May, photos)`), each
    /// 2000 × 1000, in a library beside it.
    fn with_events(dir: &Path, events: &[(&str, u32, usize)]) -> (AppState, Vec<(EventId, Vec<PhotoId>)>) {
        let state = crate::state::tests::open_in(&dir.join("data"));
        let img = RgbImage::from_pixel(2000, 1000, Rgb([128, 128, 128]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80).encode_image(&img).unwrap();
        let mut out = Vec::new();
        for (name, day, photos) in events {
            let folder = dir.join("library").join(name);
            std::fs::create_dir_all(&folder).unwrap();
            let lib = state.library.lock().unwrap();
            let day = chrono::NaiveDate::from_ymd_opt(2026, 5, *day).unwrap();
            let event = lib.create_event(name, &folder, day, day).unwrap();
            let ids = (0..*photos)
                .map(|n| {
                    let path = folder.join(format!("DSC0000{n}.JPG"));
                    std::fs::write(&path, &jpeg).unwrap();
                    lib.add_photo(&NewPhoto::new(event, path, &format!("DSC0000{n}.JPG"), 1, n as u64)).unwrap()
                })
                .collect();
            out.push((event, ids));
        }
        (state, out)
    }

    fn mark(state: &AppState, photo: PhotoId, point: (f64, f64)) {
        state.library.lock().unwrap().decide(photo, Change::Eye(Some(point)), Source::User).unwrap();
    }

    #[test]
    fn open_tabs_come_first_then_the_later_of_the_last_day_and_the_last_opened() {
        let dir = tempfile::tempdir().unwrap();
        let (state, events) =
            with_events(dir.path(), &[("A", 1, 0), ("B", 2, 0), ("C", 3, 0), ("D", 4, 0), ("E", 5, 0)]);
        let id = |n: usize| events[n].0;
        let lib = state.library.lock().unwrap();
        lib.hide_event(id(4)).unwrap();
        let mut all = lib.events().unwrap();
        assert_eq!(order(&all, &[], &HashMap::new()), [id(3).0, id(2).0, id(1).0, id(0).0], "a removed event has none");
        let opened = HashMap::from([(id(1).0, "2026-06-01".to_string()), (id(3).0, "2026-01-01".to_string())]);
        assert_eq!(order(&all, &[id(0)], &opened), [id(0).0, id(1).0, id(3).0, id(2).0]);
        all.iter_mut().find(|e| e.id == id(3)).unwrap().missing_at = Some("2026-06-01".into());
        assert_eq!(order(&all, &[], &HashMap::new()), [id(2).0, id(1).0, id(0).0], "nor one whose folder is gone");
    }

    #[test]
    fn the_builder_makes_what_is_missing_then_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (state, events) = with_events(dir.path(), &[("Old", 1, 2), ("New", 9, 3)]);
        let marked = events[1].1[1];
        mark(&state, marked, (0.5, 0.4));
        let asked = Mutex::new(Vec::new());
        let built = build(&state, &|pass| {
            asked.lock().unwrap().push(pass);
            true
        });
        assert_eq!(built.unwrap(), Built { small: 5, eyes: 1, ..Built::default() }, "an inset only where an eye is known");
        assert_eq!(asked.lock().unwrap().last(), Some(&Pass::Eyes), "every event's small pictures before any inset");
        let places = state.packs.places();
        for (_, photos) in &events {
            for p in photos {
                assert!(places.thumb(p.0).exists() && places.small(p.0).exists() && !places.preview(p.0).exists());
            }
        }
        assert!(places.eye(marked.0, (0.5, 0.4)).exists());
        let again = build(&state, &|_| panic!("nothing is due"));
        assert_eq!(again.unwrap(), Built::default());
    }

    #[test]
    fn a_photo_that_cant_be_read_is_left_for_the_run_and_the_others_are_made() {
        let dir = tempfile::tempdir().unwrap();
        let (state, events) = with_events(dir.path(), &[("New", 9, 3)]);
        std::fs::write(dir.path().join("library").join("New").join("DSC00001.JPG"), b"not a jpeg").unwrap();
        let built = build(&state, &|_| true).unwrap();
        assert_eq!((built.small, built.left), (2, false));
        assert!(!state.packs.places().thumb(events[0].1[1].0).exists());
        assert_eq!(build(&state, &|_| panic!("left alone")).unwrap(), Built::default());
    }

    #[test]
    fn photos_of_a_library_that_went_away_are_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let (state, _) = with_events(dir.path(), &[("New", 9, 2)]);
        let (here, away) = (dir.path().join("library"), dir.path().join("away"));
        pickadee_library::fsops::move_no_replace(&here, &away).unwrap();
        let built = build(&state, &|_| true).unwrap();
        assert_eq!((built.small, built.left), (0, true));
        pickadee_library::fsops::move_no_replace(&away, &here).unwrap();
        assert_eq!(build(&state, &|_| true).unwrap().small, 2);
    }

    #[test]
    fn the_builder_waits_its_turn_and_starts_over_when_the_order_changes() {
        let dir = tempfile::tempdir().unwrap();
        let (state, _) = with_events(dir.path(), &[("New", 9, 2)]);
        let asked = AtomicUsize::new(0);
        let built = build(&state, &|_| {
            if asked.fetch_add(1, Ordering::SeqCst) == 3 {
                state.packs.wake();
            }
            false
        });
        assert_eq!(built.unwrap(), Built { again: true, ..Built::default() });
        // What it waits for.
        assert!(may(&state, Pass::Small) && may(&state, Pass::Eyes));
        let screen = state.packs.for_screen();
        assert!(!may(&state, Pass::Small), "a picture is made for the screen");
        drop(screen);
        state.engine.status.lock().unwrap().total = 3;
        assert!(may(&state, Pass::Small) && !may(&state, Pass::Eyes), "the engine makes its photos' insets");
        state.engine.moved(Instant::now());
        assert!(!may(&state, Pass::Small), "the user moves");
    }

    #[test]
    fn with_no_room_nothing_is_read_or_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (state, events) = with_events(dir.path(), &[("New", 9, 2)]);
        let photo = events[0].1[0].0;
        mark(&state, events[0].1[0], (0.5, 0.5));
        let config = Config { local_copies_gb: 0, ..state.config.lock().unwrap().clone() };
        state.packs.follow(&config);
        assert_eq!(build(&state, &|_| true).unwrap(), Built::default());
        let places = state.packs.places();
        assert!(!state.packs.keep(Kind::Thumb, &places.thumb(photo), events[0].0.0, b"x"));
        assert!(!places.thumb(photo).exists());
        assert_eq!(state.packs.for_job(photo, events[0].0.0, 1), None, "the worker isn't asked either");
        state.packs.follow(&Config { local_copies_gb: 1, ..config });
        assert!(state.packs.for_job(photo, events[0].0.0, 1).is_some());
        assert_eq!(build(&state, &|_| true).unwrap().small, 2);
    }

    #[test]
    fn a_cards_photos_are_packed_from_the_card() {
        let dir = tempfile::tempdir().unwrap();
        let (state, events) = with_events(dir.path(), &[("New", 9, 2)]);
        let card = dir.path().join("card");
        std::fs::create_dir_all(&card).unwrap();
        let (event, photos) = &events[0];
        let wanted = |n: usize, file: &str| Wanted {
            id: photos[n].0,
            event: event.0,
            path: card.join(file),
            orientation: 1,
        };
        std::fs::copy(dir.path().join("library").join("New").join("DSC00000.JPG"), card.join("DSC00000.JPG")).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        // The first can't be read: the next one is packed all the same.
        tx.send(wanted(1, "gone.JPG")).unwrap();
        tx.send(wanted(0, "DSC00000.JPG")).unwrap();
        drop(tx);
        pack_arrivals(&state.packs, rx, &AtomicBool::new(false));
        let places = state.packs.places();
        assert!(places.thumb(photos[0].0).exists() && places.small(photos[0].0).exists());
        assert!(!places.thumb(photos[1].0).exists());
    }

    /// Stage B's measure on a developer rig (criteria 1 to 3): every photo in the event
    /// folders of `PICKADEE_PACK_RIG` (a library, as a network path, each event's raws in `camera`) asked
    /// of the image routes as a screen asks for it, an eye marked on each: first with nothing kept, so
    /// from the library; then, on a new data folder, once the builder has made the packs; then with
    /// the library away. Prints the times per route and where each picture came from.
    #[test]
    #[ignore = "measures a rig named by PICKADEE_PACK_RIG"]
    fn measure_on_the_rig() {
        let rig = PathBuf::from(std::env::var("PICKADEE_PACK_RIG").expect("PICKADEE_PACK_RIG names a library"));
        let dir = tempfile::tempdir().unwrap();
        let open = |data: &str| {
            let config = Config { data: dir.path().join(data), library: rig.clone(), ..Config::default() };
            let state = AppState::open(config, true).unwrap();
            let mut photos = Vec::new();
            let lib = state.library.lock().unwrap();
            for event in std::fs::read_dir(&rig).unwrap().flatten() {
                let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
                let id = lib.create_event(&event.file_name().to_string_lossy(), &event.path(), day, day).unwrap();
                for raw in std::fs::read_dir(event.path().join("camera")).unwrap().flatten() {
                    let name = raw.file_name().to_string_lossy().into_owned();
                    let p = lib.add_photo(&NewPhoto::new(id, raw.path(), &name, 1, photos.len() as u64)).unwrap();
                    lib.decide(p, Change::Eye(Some((0.5, 0.45))), Source::User).unwrap();
                    photos.push(p.0);
                }
            }
            drop(lib);
            (state, photos)
        };
        let mut times: Vec<(String, Vec<f64>)> = Vec::new();
        let mut ask = |label: &str, state: &AppState, photos: &[i64]| {
            for id in photos {
                for route in ["thumb", "preview", "eye"] {
                    let start = Instant::now();
                    let a = match route {
                        "thumb" => crate::protocol::thumb(state, *id),
                        "preview" => crate::protocol::preview(state, *id),
                        _ => crate::protocol::eye(state, *id, Some("at=0.5000,0.4500")),
                    }
                    .unwrap();
                    let ms = start.elapsed().as_secs_f64() * 1000.0;
                    let from = a.headers().get("X-Source").map_or("-", |s| s.to_str().unwrap()).to_string();
                    let ok = if a.status() == tauri::http::StatusCode::OK { "" } else { " FAILED" };
                    let key = format!("{label:8} {route:8} {from:8}{ok}");
                    match times.iter_mut().find(|(k, _)| *k == key) {
                        Some((_, v)) => v.push(ms),
                        None => times.push((key, vec![ms])),
                    }
                }
            }
        };
        let (first, photos) = open("first");
        ask("library", &first, &photos);
        drop(first);
        let (state, photos) = open("packed");
        let start = Instant::now();
        let built = build(&state, &|_| true).unwrap();
        let used = state.packs.with(|c| Ok(c.used())).unwrap();
        eprintln!(
            "the builder: {} photos, {} insets, {:.1} s, {:.1} MB, {:.0} KB a photo",
            built.small,
            built.eyes,
            start.elapsed().as_secs_f64(),
            used as f64 / 1e6,
            used as f64 / 1e3 / photos.len() as f64
        );
        ask("packed", &state, &photos);
        state.storage.set_offline(true);
        ask("away", &state, &photos);
        for (key, mut v) in times {
            v.sort_by(f64::total_cmp);
            let p95 = v[(v.len() * 95 / 100).min(v.len() - 1)];
            eprintln!("{key}  n={:4}  median {:7.1} ms  p95 {:7.1} ms", v.len(), v[v.len() / 2], p95);
        }
    }

    #[test]
    fn what_the_worker_kept_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let (state, events) = with_events(dir.path(), &[("New", 9, 1)]);
        let (event, photo) = (events[0].0.0, events[0].1[0].0);
        let places = state.packs.places();
        for at in [places.thumb(photo), places.preview(photo), places.eye(photo, (0.5, 0.5))] {
            pack::save(&at, &[0u8; 10]).unwrap();
        }
        state.packs.from_worker(photo, event, Some((0.5, 0.5)));
        state.packs.from_worker(photo, event, Some((0.5, 0.5)));
        assert_eq!(state.packs.with(|c| Ok(c.used())), Some(30), "each once");
    }
}
