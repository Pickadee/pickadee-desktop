//! The import run (spec §6.3, §6.4): shoot days go to new or joined events, every photo (and its
//! companion JPG) is copied into the card's device folder of the event (`camera`, `gopro`; the
//! event folder itself for an event laid out the old way), then every clip into that folder's
//! `Video`, its proxy in `Video\Proxy` and its sidecar beside it, each file verified. Files keep
//! their names: one whose name a different file holds goes to the device's next folder (`camera-2`,
//! see `naming::Home`). The photos
//! given the most stars in the camera are copied first: 5 stars, then 4, 3, 2 and 1, then the
//! photos without stars, in capture order within each. A photo is
//! read back on a checker thread while the next one copies, and registered in the catalog, in its
//! burst, as soon as it is verified; a clip once its original, proxy and sidecar all are. Photos
//! and clips the catalog already has are skipped. An event's folder is created when its first photo
//! is copied.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail};
use chrono::NaiveDate;
use pickadee_library::{
    EventId, Library, NewPhoto, NewVideo, PROXY_DIR, PhotoId, Step, VIDEO_DIR, VideoId, is_rejects_dir,
};

use crate::clips::ScannedClip;
use crate::copy::{
    CopyError, CopyIo, CopyRequest, Copied, Written, check_part, copy_verified_timed, discard_part, nowhere_else,
    part_path, write_part,
};
use crate::days::shoot_day;
use crate::device::Device;
use crate::naming::{Home, Together, free_event_folder};
use crate::scan::ScannedPhoto;
use crate::speed::{SlowSide, SpeedMeter, SpeedTag, Timing, slow_side, speed_tag};
use crate::volumes::{UsbLink, usb_link};

/// Where some of a card's shoot days go: a new event with `name`, or the existing event `join`.
/// Days no choice covers become one-day events without a name. A day that already belongs to an
/// event shot with the card's camera goes back into that event (`match_day`); one whose events
/// were all shot with other cameras (someone else's card of that day) gets its own event unless
/// a choice joins it.
#[derive(Clone, Debug, PartialEq)]
pub struct EventChoice {
    pub days: Vec<NaiveDate>,
    pub name: String,
    pub join: Option<EventId>,
}

/// What a card holds for the import: its photos, its clips (none when Import videos is off) and
/// the device it is from, which names its folder in the event.
#[derive(Clone, Debug, PartialEq)]
pub struct CardContents {
    pub photos: Vec<ScannedPhoto>,
    pub clips: Vec<ScannedClip>,
    pub device: Device,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    /// The event the file is copying into.
    pub event: EventId,
    pub file: usize,
    pub files: usize,
    /// While the clips copy, which one (1-based) of how many; 0 of N while the photos copy.
    pub video: usize,
    pub videos: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current: String,
    /// The speed over the last few seconds, in MB/s (None for the first two seconds).
    pub mbs: Option<f64>,
    pub speed: Option<SpeedTag>,
    /// What holds a slow import back, when it can be told.
    pub slow_side: Option<SlowSide>,
}

/// While a file copies, progress goes out at most this often (and every file's start goes out).
pub const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// True when a progress last sent at `last` may be followed by another at `now`.
fn due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|l| now.saturating_duration_since(l) >= PROGRESS_EVERY)
}

/// The import's progress and its speed: every file's start, and a throttled update while it copies.
struct Ticker<'a> {
    progress: &'a mut dyn FnMut(Progress),
    meter: SpeedMeter,
    /// Unknown until `usb_answer` brings the link.
    usb: UsbLink,
    usb_answer: Option<mpsc::Receiver<UsbLink>>,
    last: Option<Instant>,
}

/// `usb_link(path)` on a thread of its own; its answer comes on the receiver. None when no thread
/// can be started (the link stays Unknown).
fn ask_usb_link(path: PathBuf) -> Option<mpsc::Receiver<UsbLink>> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("usb-link".into())
        .spawn(move || {
            let _ = tx.send(usb_link(&path));
        })
        .ok()?;
    Some(rx)
}

impl Ticker<'_> {
    /// Takes the reader's link once it has come; a thread that died leaves it Unknown.
    fn take_usb_answer(&mut self) {
        let Some(rx) = &self.usb_answer else { return };
        match rx.try_recv() {
            Ok(link) => {
                self.usb = link;
                self.usb_answer = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.usb_answer = None,
        }
    }

    fn send(&mut self, now: Instant, mut p: Progress) {
        self.take_usb_answer();
        if let Some(r) = self.meter.reading(now) {
            let tag = speed_tag(r.mbs);
            p.mbs = Some(r.mbs);
            p.speed = Some(tag);
            p.slow_side = slow_side(r.mbs, r.card_mbs, r.library_mbs, self.usb);
        }
        (self.progress)(p);
        // From when the listener is done with it: a slow listener isn't sent one after another.
        self.last = Some(Instant::now());
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportReport {
    pub imported: usize,
    /// Photos the catalog already had.
    pub skipped: usize,
    /// Clips copied and registered.
    pub videos_imported: usize,
    /// Clips the catalog already had.
    pub videos_skipped: usize,
    pub failed: Vec<(PathBuf, String)>,
    /// Why the import stopped early: the card was pulled, the NAS is full, it was cancelled.
    pub stopped: Option<String>,
    pub events: Vec<EventId>,
    /// Photos and clips whose time came from the file, not EXIF or a sidecar.
    pub time_from_file: Vec<PathBuf>,
}

/// What a card's shoot day finds in the catalog (spec §6.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DayMatch {
    /// No event has this day.
    None,
    /// The event the day goes back into: one shot with the card's camera, else one that can't
    /// tell (no photos yet, or the card's or its photos' camera unknown).
    Same(EventId),
    /// Every event of the day was shot with other cameras: the most recent, and its cameras.
    /// The day gets its own event unless the user joins it.
    Other(EventId, Vec<String>),
}

/// The camera models of the card's photos, by shoot day.
pub fn day_cameras(scanned: &[ScannedPhoto]) -> BTreeMap<NaiveDate, BTreeSet<String>> {
    let mut out: BTreeMap<NaiveDate, BTreeSet<String>> = BTreeMap::new();
    for p in scanned {
        let cameras = out.entry(shoot_day(p.local)).or_default();
        if let Some(model) = p.metadata.model.as_ref().filter(|m| !m.trim().is_empty()) {
            cameras.insert(model.clone());
        }
    }
    out
}

/// The camera models of a card's photos and clips, by shoot day: a day of only clips still matches
/// the event shot with its camera.
pub fn card_cameras(card: &CardContents) -> BTreeMap<NaiveDate, BTreeSet<String>> {
    let mut out = day_cameras(&card.photos);
    for c in &card.clips {
        let cameras = out.entry(shoot_day(c.local())).or_default();
        if let Some(model) = c.camera.as_ref().filter(|m| !m.trim().is_empty()) {
            cameras.insert(model.clone());
        }
    }
    out
}

/// Where a card's `day`, shot with `cameras`, goes by default: among the day's events (most recent
/// first), one shot with one of those cameras; else one that can't tell; else none, and the most
/// recent is named as shot with another camera. Only the camera model is compared: two bodies of
/// the same model look like one camera.
pub fn match_day(lib: &Library, day: NaiveDate, cameras: &BTreeSet<String>) -> Result<DayMatch> {
    let mut unknown = None;
    let mut other = None;
    for event in lib.events_for_day(day)? {
        let shot_with = lib.event_cameras(event)?;
        if cameras.is_empty() || shot_with.is_empty() {
            unknown.get_or_insert(event);
        } else if shot_with.iter().any(|c| cameras.contains(c)) {
            return Ok(DayMatch::Same(event));
        } else {
            other.get_or_insert((event, shot_with));
        }
    }
    Ok(match (unknown, other) {
        (Some(e), _) => DayMatch::Same(e),
        (None, Some((e, with))) => DayMatch::Other(e, with),
        (None, None) => DayMatch::None,
    })
}

/// Imports a camera card's photos only (the tests' and older callers' form).
pub fn run_import(
    lib: &Mutex<Library>,
    library_root: &Path,
    scanned: &[ScannedPhoto],
    choices: &[EventChoice],
    io: &dyn CopyIo,
    progress: &mut dyn FnMut(Progress),
    cancel: &AtomicBool,
) -> Result<ImportReport> {
    let card = CardContents { photos: scanned.to_vec(), clips: Vec::new(), device: Device::Camera };
    run_card_import(lib, library_root, &card, choices, io, progress, &mut |_, _| {}, cancel)
}

/// Imports `card` into the library: its photos into its device folder of each shoot day's event,
/// then its clips into that folder's `Video` (video import design, §5). A clip is registered once
/// its original, proxy and sidecar are verified, and `on_clip` hears of it (the app keeps its
/// camera thumbnail). The catalog is locked for one short call at a time, so the app can serve the
/// Cull screen while a card copies.
#[allow(clippy::too_many_arguments)]
pub fn run_card_import(
    lib: &Mutex<Library>,
    library_root: &Path,
    card: &CardContents,
    choices: &[EventChoice],
    io: &dyn CopyIo,
    progress: &mut dyn FnMut(Progress),
    on_clip: &mut dyn FnMut(VideoId, &ScannedClip),
    cancel: &AtomicBool,
) -> Result<ImportReport> {
    run_card_import_with(lib, library_root, card, choices, io, progress, &mut |_, _, _| {}, on_clip, cancel)
}

/// `run_card_import`, telling `on_photo` of each photo once its copy is checked and in the catalog:
/// the app makes the photo's small pictures from the card then (fast-newest-events spec §6.2). It is
/// called on the copying thread and must not hold it up.
#[allow(clippy::too_many_arguments)]
pub fn run_card_import_with(
    lib: &Mutex<Library>,
    library_root: &Path,
    card: &CardContents,
    choices: &[EventChoice],
    io: &dyn CopyIo,
    progress: &mut dyn FnMut(Progress),
    on_photo: &mut dyn FnMut(EventId, PhotoId, &ScannedPhoto),
    on_clip: &mut dyn FnMut(VideoId, &ScannedClip),
    cancel: &AtomicBool,
) -> Result<ImportReport> {
    let scanned = &card.photos;
    let mut report = ImportReport::default();
    let mut todo = Vec::new();
    for photo in scanned {
        if lib.lock().unwrap().find_photo(&photo.original_name, photo.size, Some(photo.captured_ms()))?.is_some() {
            report.skipped += 1;
        } else {
            todo.push(photo);
        }
    }
    // The best photos first: should the import stop early, they are the ones already in the
    // library. The card was read in capture order, and the sort keeps it within each star level.
    todo.sort_by_key(|p| std::cmp::Reverse(p.stars()));
    let mut clips_todo = Vec::new();
    for clip in &card.clips {
        // A clip timed by its file is matched by name and size: a false match only leaves it on the
        // card, where the clear keeps it as differing.
        if lib.lock().unwrap().find_video(&clip.original_name, clip.size, clip.match_ms())?.is_some() {
            report.videos_skipped += 1;
        } else {
            clips_todo.push(clip);
        }
    }
    let files = todo.len();
    let videos = clips_todo.len();
    let bytes_total: u64 = todo.iter().map(|p| p.size).sum::<u64>() + clips_todo.iter().map(|c| c.bytes()).sum::<u64>();
    let mut bytes_done = 0u64;
    let cameras = card_cameras(card);
    let mut events: BTreeMap<NaiveDate, EventId> = BTreeMap::new();
    let mut touched: BTreeSet<EventId> = BTreeSet::new();
    // Events that gained at least one photo in this run.
    let mut gained: BTreeSet<EventId> = BTreeSet::new();
    let existed: BTreeSet<EventId> = lib.lock().unwrap().events()?.iter().map(|e| e.id).collect();
    // Each event's folders for this card, decided once, before the card's first file lands in them.
    let mut homes: BTreeMap<EventId, Home> = BTreeMap::new();
    // The card reader's link, once per import: it names a USB 2 port when the copy is slow. Asked on
    // a thread of its own, so the copy (and Stop) never waits on Windows' device tree.
    let first_file = todo.first().map(|p| p.path.clone()).or_else(|| clips_todo.first().map(|c| c.path.clone()));
    let usb_answer = first_file.and_then(ask_usb_link);
    let mut ticker = Ticker { progress, meter: SpeedMeter::default(), usb: UsbLink::Unknown, usb_answer, last: None };

    // The event of a file shot on `day` and the folders it can go in. A catalog error ends the import
    // (the outer Err); a folder that can't be created stops it (the inner Err says why).
    let mut place = |day: NaiveDate| -> Result<Result<(EventId, Home), String>> {
        let event = match events.get(&day) {
            Some(e) => *e,
            None => {
                let shot_with = cameras.get(&day).cloned().unwrap_or_default();
                let e = event_for(&lib.lock().unwrap(), library_root, day, &shot_with, choices)?;
                for d in choice_days(day, choices) {
                    events.insert(d, e);
                }
                e
            }
        };
        lib.lock().unwrap().extend_event(event, day)?;
        touched.insert(event);
        let home = match homes.get(&event) {
            Some(h) => h.clone(),
            None => {
                let folder = lib.lock().unwrap().event(event)?.folder;
                let h = card_home(&lib.lock().unwrap(), event, folder, card.device)?;
                homes.insert(event, h.clone());
                h
            }
        };
        // A new event's folder doesn't exist until its first file.
        let dir = home.dir(1);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return Ok(Err(format!("creating {}: {e}", dir.display())));
        }
        Ok(Ok((event, home)))
    };

    // Each photo is copied to its `.part`s here and read back on a checker thread while the next one
    // copies: the library's link carries the next photo out while the last one comes back. At most
    // two photos wait for their check (one handed over, one being read back). A photo takes its
    // catalog row here, once it and its companion are checked, in the order they were copied.
    std::thread::scope(|s| -> Result<()> {
        let (to_check, jobs) = mpsc::sync_channel::<Pending>(1);
        let (checked_tx, checked) = mpsc::channel::<Checked>();
        std::thread::Builder::new()
            .name("import-check".into())
            .spawn_scoped(s, move || {
                for job in jobs {
                    // Every photo handed over is checked, even once nobody listens, and a check
                    // that panics keeps the photo out of the library: no `.part` stays.
                    let (index, event, parts) = (job.index, job.event, job.parts());
                    let c = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check_photo(io, job, cancel)))
                        .unwrap_or_else(|_| {
                            parts.iter().for_each(|p| discard_part(p));
                            let why = std::io::Error::other("its check failed unexpectedly");
                            Checked { index, event, raw: Err(CopyError::Dest(why)), companion: None, parts }
                        });
                    let _ = checked_tx.send(c);
                }
            })
            .context("starting the import's checker")?;
        // The `.part`s of photos handed over and not yet checked.
        let mut waiting: Vec<PathBuf> = Vec::new();
        let mut days_met: BTreeSet<NaiveDate> = BTreeSet::new();

        for (i, photo) in todo.iter().enumerate() {
            while let Ok(c) = checked.try_recv() {
                settle(lib, &todo, c, &mut report, &mut gained, &mut waiting, on_photo)?;
            }
            // A shoot day met for the first time finds its event by the cameras the catalog holds
            // for it: every photo before it is checked and in the catalog first, as when photos
            // copied one at a time. A day met again (the stars' order goes back and forth between
            // days) already has its event, and the copy doesn't wait.
            let day = shoot_day(photo.local);
            if days_met.insert(day) {
                while !waiting.is_empty() {
                    let t = Instant::now();
                    let Ok(c) = checked.recv() else { break };
                    ticker.meter.add(Instant::now(), library_wait(t.elapsed()));
                    settle(lib, &todo, c, &mut report, &mut gained, &mut waiting, on_photo)?;
                }
            }
            // A check that failed past its retry stops the import, as a copy that fails does.
            if report.stopped.is_some() {
                break;
            }
            // Stopped between files: no event is made or re-dated for a file that won't copy.
            if cancel.load(Ordering::Relaxed) {
                report.stopped = Some(CopyError::Cancelled.to_string());
                break;
            }
            let (event, home) = match place(day)? {
                Ok(v) => v,
                Err(why) => {
                    report.stopped = Some(why);
                    break;
                }
            };
            let at = |done: u64| Progress {
                event,
                file: i + 1,
                files,
                video: 0,
                videos,
                bytes_done: done,
                bytes_total,
                current: photo.original_name.clone(),
                mbs: None,
                speed: None,
                slow_side: None,
            };
            let now = Instant::now();
            ticker.meter.begin(now);
            ticker.send(now, at(bytes_done));
            // While the file copies (a 97 MB raw at 30 MB/s takes 3 s), its bytes and the speed go
            // out too, at most every PROGRESS_EVERY. A retried copy doesn't count its bytes twice.
            let base = bytes_done;
            let mut in_file = 0u64;
            let mut tick = |t: Timing, ticker: &mut Ticker| {
                let now = Instant::now();
                ticker.meter.add(now, t);
                in_file = (in_file + t.bytes).min(photo.size);
                if due(ticker.last, now) {
                    ticker.send(now, at(base + in_file));
                }
            };
            let files = photo_files(photo);
            let dest = loop {
                let dest = home.first_for(&files).join(&photo.original_name);
                // Two photos of one name: the second waits for the first's check, then looks again
                // for its folder.
                if !waiting.iter().any(|w| shot_of(w) == dest.with_extension("")) {
                    break dest;
                }
                let t = Instant::now();
                let Ok(c) = checked.recv() else { bail!("the import's checker stopped") };
                ticker.meter.add(Instant::now(), library_wait(t.elapsed()));
                settle(lib, &todo, c, &mut report, &mut gained, &mut waiting, on_photo)?;
            };
            let raw_part = part_path(&dest);
            // The companion is written beside its raw; the checker puts it in the raw's final folder.
            let companion = photo.companion.as_ref().map(|jpg| (jpg, part_path(&companion_path(&dest, jpg))));
            if report.stopped.is_some() {
                break;
            }
            let raw = match write_part(io, &photo.path, &raw_part, &mut |_| {}, &mut |t| tick(t, &mut ticker), cancel) {
                Ok(w) => w,
                Err(e) => {
                    // A check stopped before it names the first photo that failed.
                    report.stopped.get_or_insert_with(|| format!("{}: {e}", photo.path.display()));
                    break;
                }
            };
            waiting.push(raw.part.clone());
            let companion = match companion {
                Some((jpg, part)) => {
                    // Its bytes count for the speed, not in the total: the raw stays counted in full.
                    let written = write_part(io, jpg, &part, &mut |_| {}, &mut |t| tick(t, &mut ticker), cancel);
                    if written.is_ok() {
                        waiting.push(part);
                    }
                    Some(PendingCompanion { src: jpg.clone(), mtime: mtime_of(jpg), written })
                }
                None => None,
            };
            // Its bytes have gone out: never go back, whatever its check says.
            bytes_done += photo.size;
            let mtime = mtime_of(&photo.path);
            let pending =
                Pending { index: i, event, src: photo.path.clone(), dest, home, files, mtime, raw, companion };
            let t = Instant::now();
            if to_check.send(pending).is_err() {
                bail!("the import's checker stopped");
            }
            // Handing over waits while two photos are being checked: the library holds the copy back.
            ticker.meter.add(Instant::now(), library_wait(t.elapsed()));
        }
        drop(to_check);
        // The checks still running end the photos.
        for c in checked {
            settle(lib, &todo, c, &mut report, &mut gained, &mut waiting, on_photo)?;
        }
        Ok(())
    })?;

    if report.stopped.is_none() {
        for (j, clip) in clips_todo.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                report.stopped = Some(CopyError::Cancelled.to_string());
                break;
            }
            let (event, home) = match place(shoot_day(clip.local()))? {
                Ok(v) => v,
                Err(why) => {
                    report.stopped = Some(why);
                    break;
                }
            };
            let at = |done: u64| Progress {
                event,
                file: files,
                files,
                video: j + 1,
                videos,
                bytes_done: done,
                bytes_total,
                current: clip.original_name.clone(),
                mbs: None,
                speed: None,
                slow_side: None,
            };
            let now = Instant::now();
            ticker.meter.begin(now);
            ticker.send(now, at(bytes_done));
            // Its original, proxy and sidecar count as one file; a retried copy doesn't count twice.
            let base = bytes_done;
            let cap = clip.bytes();
            let mut in_clip = 0u64;
            let mut tick = |t: Timing, ticker: &mut Ticker| {
                let now = Instant::now();
                ticker.meter.add(now, t);
                in_clip = (in_clip + t.bytes).min(cap);
                if due(ticker.last, now) {
                    ticker.send(now, at(base + in_clip));
                }
            };
            match copy_clip(io, clip, &home, cancel, &mut |t| tick(t, &mut ticker)) {
                Ok(copied) => {
                    // The catalog already holds a clip at this path (its start moved, so it wasn't
                    // found as there): it is that clip, and one clip never ends the import.
                    let id = {
                        let lib = lib.lock().unwrap();
                        match lib.video_by_path(&copied.original.final_path)? {
                            // A read of the folder found the original while the rest was still
                            // copying: the import takes the row over, it is the import's clip.
                            Some(id) if lib.video(id)?.origin == pickadee_library::Origin::Found => {
                                lib.claim_video(id, &new_video(event, clip, &copied))?;
                                Some(id)
                            }
                            Some(_) => None,
                            None => Some(lib.add_video(&new_video(event, clip, &copied))?),
                        }
                    };
                    let Some(id) = id else {
                        report.videos_skipped += 1;
                        bytes_done += cap;
                        continue;
                    };
                    on_clip(id, clip);
                    report.videos_imported += 1;
                    if clip.time_from_file {
                        report.time_from_file.push(clip.path.clone());
                    }
                }
                // Not registered; its bytes may already have gone out while it copied: never go back.
                Err((file, ClipFailure::Copy(CopyError::Mismatch))) => {
                    report.failed.push((file, CopyError::Mismatch.to_string()))
                }
                Err((file, ClipFailure::Taken(why))) => report.failed.push((file, why.to_string())),
                Err((file, ClipFailure::Copy(e))) => {
                    report.stopped = Some(format!("{}: {e}", file.display()));
                    break;
                }
            }
            bytes_done += cap;
        }
    }

    for event in &touched {
        let lib = lib.lock().unwrap();
        lib.regroup_bursts(*event)?;
        if report.failed.is_empty() && report.stopped.is_none() {
            lib.mark_step_done(*event, Step::Import)?;
        }
        // New photos in an event that already existed need culling: reopen its later steps.
        if existed.contains(event) && gained.contains(event) {
            lib.reopen_steps(*event, &[Step::Cull, Step::Rejects])?;
        }
    }
    report.events = touched.into_iter().collect();
    Ok(report)
}

fn copy_one(
    io: &dyn CopyIo,
    src: &Path,
    dest: &Path,
    next: &dyn Fn(&Path) -> Option<PathBuf>,
    cancel: &AtomicBool,
    timing: &mut dyn FnMut(Timing),
) -> Result<crate::copy::Copied, CopyError> {
    let mtime = std::fs::metadata(src).and_then(|m| m.modified()).ok();
    copy_verified_timed(
        io,
        &CopyRequest { src, dest, expect_src_hash: None, mtime, next },
        &mut |_| {},
        &mut |_| {},
        timing,
        cancel,
    )
}

/// A card photo and its companion as they go to the library, under their own names.
fn photo_files(photo: &ScannedPhoto) -> Together {
    let mut files = vec![(PathBuf::from(&photo.original_name), photo.size)];
    if let Some(jpg) = &photo.companion {
        let size = std::fs::metadata(jpg).map_or(0, |m| m.len());
        files.push((companion_path(Path::new(&photo.original_name), jpg), size));
    }
    Together::photo(files)
}

/// The companion `jpg`'s path beside its raw at `raw`.
fn companion_path(raw: &Path, jpg: &Path) -> PathBuf {
    raw.with_extension(jpg.extension().and_then(|e| e.to_str()).unwrap_or("JPG"))
}

/// The photo a `.part` is of: its path without `.part` and its own extension.
fn shot_of(part: &Path) -> PathBuf {
    part.with_extension("").with_extension("")
}

fn mtime_of(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Time the copy spent waiting for the checker: the library's read-back holding it back.
fn library_wait(d: Duration) -> Timing {
    Timing { library: d, ..Timing::default() }
}

/// A photo written to its `.part`s, handed to the checker.
struct Pending {
    /// Its place in the import's list.
    index: usize,
    event: EventId,
    src: PathBuf,
    dest: PathBuf,
    /// The folders it can go in, and the files that go with it: for when `dest` holds a different
    /// photo of the same size.
    home: Home,
    files: Together,
    mtime: Option<SystemTime>,
    raw: Written,
    companion: Option<PendingCompanion>,
}

impl Pending {
    /// The `.part`s it holds: the raw's, and its companion's when that was written.
    fn parts(&self) -> Vec<PathBuf> {
        let companion = self.companion.as_ref().and_then(|c| c.written.as_ref().ok()).map(|w| w.part.clone());
        std::iter::once(self.raw.part.clone()).chain(companion).collect()
    }
}

struct PendingCompanion {
    src: PathBuf,
    mtime: Option<SystemTime>,
    /// Its write's error comes through the check, so it is told with its raw.
    written: Result<Written, CopyError>,
}

/// A photo once checked: in the library, in its final folder, or why not.
struct Checked {
    index: usize,
    event: EventId,
    raw: Result<Copied, CopyError>,
    /// The companion's card file and how its copy went; None without one, or when the raw failed
    /// (the companion is then not in the library either, and only the raw is told).
    companion: Option<(PathBuf, Result<Copied, CopyError>)>,
    /// The `.part`s it held, now gone.
    parts: Vec<PathBuf>,
}

/// The checker's work on one photo: read back the raw and place it, then its companion beside it.
/// A companion whose raw failed is removed.
fn check_photo(io: &dyn CopyIo, p: Pending, cancel: &AtomicBool) -> Checked {
    let mut parts = vec![p.raw.part.clone()];
    let name = p.dest.file_name().map(PathBuf::from).unwrap_or_default();
    let next = |taken: &Path| Some(p.home.after(taken, &name, &p.files));
    let req = CopyRequest { src: &p.src, dest: &p.dest, expect_src_hash: None, mtime: p.mtime, next: &next };
    let raw = check_part(io, p.raw, &req, &mut |_| {}, &mut |_| {}, cancel);
    let companion = p.companion.and_then(|c| {
        if let Ok(w) = &c.written {
            parts.push(w.part.clone());
        }
        match (c.written, &raw) {
            (Ok(w), Ok(copied)) => {
                let dest = companion_path(&copied.final_path, &c.src);
                let req = CopyRequest {
                    src: &c.src,
                    dest: &dest,
                    expect_src_hash: None,
                    mtime: c.mtime,
                    next: &nowhere_else,
                };
                Some((c.src.clone(), check_part(io, w, &req, &mut |_| {}, &mut |_| {}, cancel)))
            }
            (Ok(w), Err(_)) => {
                discard_part(&w.part);
                None
            }
            (Err(e), Ok(_)) => Some((c.src, Err(e))),
            (Err(_), Err(_)) => None,
        }
    });
    Checked { index: p.index, event: p.event, raw, companion, parts }
}

/// A checked photo takes its catalog row and its burst (Cull may be open on the event while the card
/// copies), or its failure goes in the report: a mismatch past the retry fails it, any other error
/// stops the import.
fn settle(
    lib: &Mutex<Library>,
    todo: &[&ScannedPhoto],
    c: Checked,
    report: &mut ImportReport,
    gained: &mut BTreeSet<EventId>,
    waiting: &mut Vec<PathBuf>,
    on_photo: &mut dyn FnMut(EventId, PhotoId, &ScannedPhoto),
) -> Result<()> {
    waiting.retain(|w| !c.parts.contains(w));
    let photo = todo[c.index];
    match c.raw {
        Ok(copied) => {
            let id = {
                let lib = lib.lock().unwrap();
                let id = lib.add_photo(&new_photo(c.event, &copied.final_path, photo, copied.hash))?;
                lib.place_in_burst(id)?;
                id
            };
            on_photo(c.event, id, photo);
            gained.insert(c.event);
            if let Some((jpg, Err(e))) = c.companion {
                report.failed.push((jpg, e.to_string()));
            }
            if photo.time_from_file {
                report.time_from_file.push(photo.path.clone());
            }
            report.imported += 1;
        }
        Err(CopyError::Mismatch) => report.failed.push((photo.path.clone(), CopyError::Mismatch.to_string())),
        Err(e) => {
            report.stopped.get_or_insert_with(|| format!("{}: {e}", photo.path.display()));
        }
    }
    Ok(())
}

/// A clip's files once verified in the library.
struct CopiedClip {
    original: crate::copy::Copied,
    proxy: Option<PathBuf>,
    sidecar: Option<PathBuf>,
}

/// Why a clip's files are not all in the library.
enum ClipFailure {
    Copy(CopyError),
    /// A different file holds its proxy's or sidecar's name beside its original.
    Taken(&'static str),
}

/// Copies a clip's original, proxy and sidecar into one folder of `home`, each verified. The original
/// and its sidecar keep their names; the proxy takes the original's, which is how an editor finds it.
/// The first file that fails comes back with why; the files copied before it stay in the
/// library, and the next import reuses them.
fn copy_clip(
    io: &dyn CopyIo,
    clip: &ScannedClip,
    home: &Home,
    cancel: &AtomicBool,
    timing: &mut dyn FnMut(Timing),
) -> Result<CopiedClip, (PathBuf, ClipFailure)> {
    let name = Path::new(&clip.original_name);
    let stem = name.file_stem().and_then(|s| s.to_str()).unwrap_or(&clip.original_name);
    let proxy_ext = clip.proxy.as_ref().and_then(|(p, _)| p.extension()).and_then(|e| e.to_str()).unwrap_or("MP4");
    let video = Path::new(VIDEO_DIR);
    let (original, sidecar) = (video.join(name), video.join(format!("{stem}M01.XML")));
    let proxy = video.join(PROXY_DIR).join(format!("{stem}.{proxy_ext}"));
    let mut files = vec![(original.clone(), clip.size)];
    if let Some((_, n)) = &clip.sidecar {
        files.push((sidecar.clone(), *n));
    }
    if let Some((_, n)) = &clip.proxy {
        files.push((proxy.clone(), *n));
    }
    let files = Together::clip(files);
    let next = |taken: &Path| Some(home.after(taken, &original, &files));
    let copied = copy_one(io, &clip.path, &home.first_for(&files).join(&original), &next, cancel, timing)
        .map_err(|e| (clip.path.clone(), ClipFailure::Copy(e)))?;
    // The original may have gone on to the next folder (a different clip of its size had the name):
    // its proxy and sidecar follow it, so an editor still finds them.
    let dir = copied.final_path.ancestors().nth(2).unwrap_or(Path::new("")).to_path_buf();
    let proxy = match &clip.proxy {
        Some((p, _)) => {
            Some(copy_named(io, p, &dir.join(&proxy), "its proxy's name is taken in Video\\Proxy", cancel, timing)?)
        }
        None => None,
    };
    let sidecar = match &clip.sidecar {
        Some((p, _)) => {
            Some(copy_named(io, p, &dir.join(&sidecar), "its sidecar's name is taken in Video", cancel, timing)?)
        }
        None => None,
    };
    Ok(CopiedClip { original: copied, proxy, sidecar })
}

/// Copies `src` to `dest`, or fails with `taken` when a different file is there.
fn copy_named(
    io: &dyn CopyIo,
    src: &Path,
    dest: &Path,
    taken: &'static str,
    cancel: &AtomicBool,
    timing: &mut dyn FnMut(Timing),
) -> Result<PathBuf, (PathBuf, ClipFailure)> {
    match copy_one(io, src, dest, &nowhere_else, cancel, timing) {
        Ok(copied) => Ok(copied.final_path),
        Err(CopyError::Taken) => Err((src.to_path_buf(), ClipFailure::Taken(taken))),
        Err(e) => Err((src.to_path_buf(), ClipFailure::Copy(e))),
    }
}

/// The catalog's row for a clip whose files are verified.
fn new_video(event: EventId, clip: &ScannedClip, c: &CopiedClip) -> NewVideo {
    NewVideo {
        event,
        path: c.original.final_path.clone(),
        original_name: clip.original_name.clone(),
        captured: Some(clip.local()),
        captured_ms: Some(clip.captured_ms()),
        camera: clip.camera.clone(),
        lens: clip.lens.clone(),
        duration_ms: clip.duration_ms,
        size: clip.size,
        xxh64: c.original.hash,
        proxy: c.proxy.clone(),
        sidecar: c.sidecar.clone(),
    }
}

/// The days that travel together with `day`: its choice's days, or just itself.
fn choice_days(day: NaiveDate, choices: &[EventChoice]) -> Vec<NaiveDate> {
    choices.iter().find(|c| c.days.contains(&day)).map_or_else(|| vec![day], |c| c.days.clone())
}

/// The event for `day` (its photos shot with `cameras`): the joined one, the day's event shot with
/// the same camera, or a new one in a fresh folder.
fn event_for(
    lib: &Library,
    library_root: &Path,
    day: NaiveDate,
    cameras: &BTreeSet<String>,
    choices: &[EventChoice],
) -> Result<EventId> {
    let choice = choices.iter().find(|c| c.days.contains(&day));
    if let Some(event) = choice.and_then(|c| c.join) {
        return Ok(event);
    }
    // A day that already has an event shot with this camera (a re-inserted card, an import that
    // stopped) goes back into it. Another camera's event of the day is someone else's: not joined
    // unless the user chose it above.
    if let DayMatch::Same(event) = match_day(lib, day, cameras)? {
        return Ok(event);
    }
    let days = choice.map_or_else(|| vec![day], |c| c.days.clone());
    let first = *days.iter().min().unwrap_or(&day);
    let last = *days.iter().max().unwrap_or(&day);
    let name = choice.map_or("", |c| c.name.as_str());
    let folder = free_folder(lib, library_root, first, name)?;
    std::fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;
    lib.create_event(name.trim(), &folder, first, last)
}

/// A new event's folder: free on disk and in the catalog (see `free_event_folder`).
fn free_folder(lib: &Library, root: &Path, day: NaiveDate, name: &str) -> Result<PathBuf> {
    free_event_folder(lib, root, day, name)
}

/// Where a card of `device` puts its photos in the event at `folder`: its device's folders, or the
/// event folder itself first when a camera's card joins an event that already holds photos there (an
/// event laid out the old way keeps its layout; video import design, §2.2).
fn card_home(lib: &Library, event: EventId, folder: PathBuf, device: Device) -> Result<Home> {
    // Paths compare without ASCII case, as Windows names them. An old-layout event whose every
    // photo was rejected holds them in its top `_Rejects`: it is still laid out the old way.
    let same = |a: &Path, b: &Path| a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy());
    let at_top = |dir: &Path| {
        same(dir, &folder)
            || (dir.file_name().and_then(|n| n.to_str()).is_some_and(is_rejects_dir)
                && dir.parent().is_some_and(|d| same(d, &folder)))
    };
    let old_layout = device == Device::Camera && lib.photos(event)?.iter().any(|p| p.path.parent().is_some_and(at_top));
    Ok(Home::new(folder, device, old_layout))
}

/// The catalog's photo for a scanned one at `path` (also used for photos found on the NAS).
pub fn new_photo(event: EventId, path: &Path, p: &ScannedPhoto, hash: u64) -> NewPhoto {
    let m = &p.metadata;
    let mut n = NewPhoto::new(event, path.to_path_buf(), &p.original_name, p.size, hash);
    n.captured = Some(p.local);
    n.captured_ms = Some(p.captured_ms());
    n.camera = m.model.clone();
    n.lens = m.lens.clone();
    n.focal_mm = m.focal_mm;
    n.iso = m.iso;
    n.exposure = m.exposure.map(|(num, den)| {
        if num == 1 || den == 0 { format!("{num}/{den}") } else { format!("{}", f64::from(num) / f64::from(den)) }
    });
    n.f_number = m.f_number;
    n.af = m.af_point.map(|a| a.fraction());
    n.orientation = m.orientation.unwrap_or(1);
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress() -> Progress {
        Progress {
            event: EventId(1),
            file: 1,
            files: 1,
            video: 0,
            videos: 0,
            bytes_done: 0,
            bytes_total: 1,
            current: String::new(),
            mbs: None,
            speed: None,
            slow_side: None,
        }
    }

    #[test]
    fn the_usb_link_is_unknown_until_its_answer_comes() {
        let (tx, rx) = mpsc::channel();
        let mut sent = Vec::new();
        let mut on = |p: Progress| sent.push(p.slow_side);
        let mut t = Ticker {
            progress: &mut on,
            meter: SpeedMeter::default(),
            usb: UsbLink::Unknown,
            usb_answer: Some(rx),
            last: None,
        };
        let t0 = Instant::now();
        t.meter.begin(t0);
        // 30 MB/s, the two sides alike: only a USB 2 link would name a side.
        t.meter.add(
            t0 + Duration::from_secs(3),
            Timing { bytes: 90_000_000, card: Duration::from_secs(1), library: Duration::from_secs(1), cold: true },
        );
        t.send(t0 + Duration::from_secs(3), progress());
        assert_eq!(t.usb, UsbLink::Unknown, "no answer yet: the copy doesn't wait");
        tx.send(UsbLink::Usb2).unwrap();
        t.send(t0 + Duration::from_secs(3), progress());
        assert_eq!(t.usb, UsbLink::Usb2);
        assert!(t.usb_answer.is_none());
        drop(t);
        assert_eq!(sent, [None, Some(SlowSide::Usb2)]);
    }

    #[test]
    fn a_link_thread_that_died_leaves_it_unknown() {
        let (tx, rx) = mpsc::channel::<UsbLink>();
        drop(tx);
        let mut on = |_: Progress| {};
        let mut t = Ticker {
            progress: &mut on,
            meter: SpeedMeter::default(),
            usb: UsbLink::Unknown,
            usb_answer: Some(rx),
            last: None,
        };
        t.send(Instant::now(), progress());
        assert_eq!(t.usb, UsbLink::Unknown);
        assert!(t.usb_answer.is_none());
    }

    #[test]
    fn progress_is_due_every_quarter_second() {
        let t0 = Instant::now();
        assert!(due(None, t0));
        assert!(!due(Some(t0), t0 + Duration::from_millis(249)));
        assert!(due(Some(t0), t0 + PROGRESS_EVERY));
    }
}
