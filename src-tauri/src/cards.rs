//! Cards (spec §6): a watcher thread that tells the page when a card comes or goes, the scan
//! behind the card banner and import panel, and the import thread. Cards import one after another, in
//! the order Import was pressed (`queue.rs`); the page hears of it by `import-queue`.
//! Cards are only read, until a whole import is done: then, with Clear the card after import on,
//! the photos whose library copy reads back the same are removed from it (spec §6.5), each one
//! logged in `card-clear.log` in the data folder. Only the root of a removable drive is cleared.
//! A developer run leaves real cards alone: its library may be thrown away, and the photos with it.
//! There, only `PICKADEE_DEV_CARD=<folder with a DCIM inside>` is reported as a card, and it is
//! cleared only with `PICKADEE_DEV_CLEAR=1` as well.
//! The drawer shows a few of each day's new photos (`CardState::thumb`), read from the card one at a time.
//! The same thread tells the page about cameras plugged in by USB in a mode with no drive (MTP,
//! PTP), which can't be read (`usb-cameras`). `PICKADEE_DEV_USB_CAMERA=<name>` reports one
//! whose maker has a Mass Storage mode, `PICKADEE_DEV_USB_CAMERA=reader:<name>` one whose maker hasn't.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use chrono::NaiveDate;
use pickadee_ingest::clear::{ClearProgress, ClearReport, Cleared, clear_card, clear_clips};
use pickadee_ingest::copy::FsIo;
use pickadee_ingest::days::shoot_day;
use pickadee_ingest::import::{
    CardContents, DayMatch, EventChoice, ImportReport, card_cameras, match_day, run_card_import_with,
};
use pickadee_ingest::room::{Fit, photo_bytes, what_fits};
use pickadee_ingest::scan::scan_card;
use pickadee_ingest::watch::{CardWatcher, MARKERS, POLL_EVERY};
use pickadee_library::{EventId, Library};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::queue::Queue;
use crate::state::AppState;

/// What a card's import needs: what was read on it, and where its days go.
pub struct Job {
    contents: CardContents,
    picks: Vec<EventChoice>,
}

/// Locks what the import's worker needs between two cards, whatever a card's import left behind: a
/// panic must not end the cards after it.
fn hold<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
pub struct CardState {
    pub present: Mutex<Vec<PathBuf>>,
    /// Cameras plugged in by USB that can't be read (MTP, PTP).
    pub cameras: Mutex<Vec<UsbCamera>>,
    scans: Mutex<HashMap<PathBuf, Scan>>,
    /// Held while a photo of a card is read for its thumbnail: a card reader is slower at several at once.
    reading: Mutex<()>,
    queue: Mutex<Queue<Job>>,
    /// Photos the running import has still to copy, for the analysis count.
    to_come: AtomicUsize,
}

/// A card as last read.
#[derive(Clone)]
struct Scan {
    /// When, in microseconds since 1970: no two scans share it, in this run or another, so the page may
    /// keep the thumbnails asked for by it.
    id: i64,
    contents: CardContents,
}

/// Photos taken this close to each other are one moment of a day's strip, as frames are one burst.
const MOMENT: chrono::TimeDelta = chrono::TimeDelta::seconds(2);

impl CardState {
    /// The thumbnail of the photo at `index` of the scan `id`: the page names a photo the app found on a
    /// card, never a path. The card is only read.
    pub fn thumb(&self, id: i64, index: usize) -> Result<Vec<u8>> {
        let photo = hold(&self.scans).values().find(|s| s.id == id).and_then(|s| s.contents.photos.get(index).cloned());
        let photo = photo.context("this photo isn't in the card's last scan")?;
        let _one = hold(&self.reading);
        crate::thumbs::made(&photo.path, photo.metadata.orientation.unwrap_or(1))
    }

    /// An import is copying from a card, or clearing it after, or other cards wait for their turn.
    pub fn importing(&self) -> bool {
        hold(&self.queue).busy()
    }

    /// An import that never ends, for the tests of what waits for one.
    #[cfg(test)]
    pub fn set_importing(&self) {
        let contents = CardContents { photos: vec![], clips: vec![], device: pickadee_ingest::device::Device::Camera };
        hold(&self.queue).add("card".into(), Job { contents, picks: vec![] }).unwrap();
    }

    /// Photos the running import has still to copy: the engine will have them to analyse too.
    /// None without an import, whatever the last one left.
    pub fn photos_to_come(&self) -> usize {
        if self.importing() { self.to_come.load(Ordering::SeqCst) } else { 0 }
    }
}

/// The photos an import at `p` has still to copy: the one copying and those after it; none once
/// its clips copy (they come after the photos).
fn photos_to_come(p: &pickadee_ingest::import::Progress) -> usize {
    if p.video > 0 { 0 } else { p.files.saturating_sub(p.file.saturating_sub(1)) }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DaySummary {
    pub day: String,
    pub photos: usize,
    pub new_photos: usize,
    pub videos: usize,
    pub new_videos: usize,
    /// The new photos' and clips' bytes.
    pub bytes: u64,
    /// The event this day already belongs to (shot with the card's camera): its new photos go
    /// back there.
    pub event: Option<i64>,
    pub event_name: Option<String>,
    /// The day's event when it was shot with other cameras (someone else's card, maybe): the day
    /// is offered as a new event, and joining that event is the user's choice.
    pub other_camera: Option<OtherCamera>,
    /// When the first and the last of its new photos were taken, in the camera's time
    /// ("2026-05-23T09:43:05"). None without one.
    pub first: Option<String>,
    pub last: Option<String>,
    /// Up to eight of its new photos, spread over the day, a burst counting once.
    pub samples: Vec<CardSample>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardSample {
    /// Its place in the scan: `/card/<scan>/<index>` is its thumbnail.
    pub index: usize,
    pub captured: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherCamera {
    pub id: i64,
    pub name: String,
    /// The cameras its photos were shot with ("ILCE-1").
    pub cameras: Vec<String>,
    /// The card's cameras that day.
    pub card_cameras: Vec<String>,
}

/// A camera plugged in by USB in a mode Pickadee can't read (MTP, PTP): the page says what to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsbCamera {
    /// As Windows names it: the camera's model ("ILCE-1M2").
    pub name: String,
    /// Tells one camera from another of the same model.
    pub id: String,
    /// Its maker's cameras have a mode that makes them a drive (Mass Storage): the page offers
    /// that before a card reader.
    pub mass_storage: bool,
}

/// The cameras to tell the page about: those plugged in now, and the developer's made-up one
/// (`PICKADEE_DEV_USB_CAMERA=<name>`, or `reader:<name>` for a maker with no Mass Storage) after them.
pub fn usb_cameras(found: Vec<pickadee_ingest::cameras::UsbCamera>, dev: Option<String>) -> Vec<UsbCamera> {
    let mut out: Vec<UsbCamera> = found
        .into_iter()
        .map(|c| UsbCamera { name: c.name, id: c.id, mass_storage: c.mass_storage })
        .collect();
    if let Some(dev) = dev {
        let (name, mass_storage) = match dev.trim().strip_prefix("reader:") {
            Some(name) => (name.trim().to_string(), false),
            None => (dev.trim().to_string(), true),
        };
        if !name.is_empty() {
            out.push(UsbCamera { id: format!("dev:{name}"), name, mass_storage });
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardScan {
    /// The scan the days' samples are in; 0 for a summary of none.
    pub id: i64,
    pub path: String,
    pub camera: Option<String>,
    pub photos: usize,
    pub new_photos: usize,
    /// The card's clips (none read when Import videos is off), and those the library hasn't.
    pub videos: usize,
    pub new_videos: usize,
    /// The new photos' and clips' bytes.
    pub new_bytes: u64,
    /// What they take in the library: the photos' companion JPGs with them.
    pub needed_bytes: u64,
    /// What clearing the card after the import will read of it; 0 when it won't be cleared. The
    /// page counts it in the time a card waiting its turn will take.
    pub clear_bytes: u64,
    pub days: Vec<DaySummary>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub days: Vec<String>,
    pub name: String,
    pub join: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportProgress {
    pub card: String,
    /// The event the file is copying into (Cull open on it reads its photos again).
    pub event: i64,
    pub file: usize,
    pub files: usize,
    /// While the clips copy, which one (1-based) of how many; 0 of N while the photos copy.
    pub video: usize,
    pub videos: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current: String,
    /// MB/s (1,000,000 bytes) over the last few seconds; null for the first two seconds.
    pub mbs: Option<f64>,
    /// "fast", "medium" or "slow".
    pub speed: Option<&'static str>,
    /// What holds a slow import back: "usb2", "card" or "library"; null when it can't be told.
    pub slow_side: Option<&'static str>,
    /// Since the import of this card began.
    pub elapsed_ms: u64,
    /// What clearing the card will read of it once the copy is over; 0 when it won't be cleared.
    pub clear_bytes: u64,
}

/// The clear after an import: which photo is being checked.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardClear {
    pub card: String,
    pub file: usize,
    pub files: usize,
    pub current: String,
    /// The card's bytes before this file, in all, and this file's: it is read in one go.
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub file_bytes: u64,
    /// Since the import of this card began, and when its copy was over.
    pub elapsed_ms: u64,
    pub copied_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportDone {
    pub card: String,
    pub imported: usize,
    pub skipped: usize,
    /// Clips copied and registered, and those the library already had.
    pub videos_imported: usize,
    pub videos_skipped: usize,
    pub failed: Vec<String>,
    pub stopped: Option<String>,
    pub events: Vec<i64>,
    /// True when every file is verified in the library: the card can be removed.
    pub safe_to_eject: bool,
    /// Photos removed from the card after the import; None when the card wasn't cleared.
    pub cleared: Option<usize>,
    /// Clips removed from the card after the import; None when the card wasn't cleared.
    pub videos_cleared: Option<usize>,
    /// Photos and clips left on the card by the clear, with why.
    pub kept_on_card: Vec<String>,
    /// Why the clear stopped early, or couldn't start.
    pub clear_stopped: Option<String>,
    /// New photos and clips that stayed on the card: the library's disk had no room for them.
    pub photos_left: usize,
    pub videos_left: usize,
}

/// A card is cleared only after a whole import: none stopped it and none cancelled it. Photos
/// that failed to copy aren't in the library, so the clear keeps them.
pub fn should_clear(on: bool, report: &ImportReport, cancelled: bool) -> bool {
    on && report.stopped.is_none() && !cancelled
}

/// Opens `card-clear.log` in the data folder for appending, creating the folder if needed.
pub fn open_clear_log(data: &Path) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(data)?;
    std::fs::OpenOptions::new().create(true).append(true).open(data.join("card-clear.log"))
}

/// Writes a file removed from a card to the clear log: when, the card file, its library copy,
/// bytes and xxh64; a clip's thumbnail, which has no copy, names its clip and ends with
/// `thumbnail of clip`.
pub fn log_cleared(log: &mut impl std::io::Write, c: &Cleared) -> std::io::Result<()> {
    writeln!(
        log,
        "{}\t{}\t{}\t{}\t{:016x}{}",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        c.card_file.display(),
        c.library_file.display(),
        c.bytes,
        c.hash,
        if c.no_copy { "\tthumbnail of clip" } else { "" }
    )
}

/// What the page is told about the clear: photos and clips removed (None when the card wasn't
/// cleared), files kept with why, and why it stopped or couldn't start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClearOutcome {
    pub cleared: Option<usize>,
    pub videos_cleared: Option<usize>,
    pub kept: Vec<String>,
    pub stopped: Option<String>,
}

/// Why a card that isn't a removable drive's root is not cleared.
pub const NOT_REMOVABLE: &str = "the card isn't a removable drive";
/// Why a developer run doesn't clear a card.
pub const DEVELOPER: &str = "a developer run clears only PICKADEE_DEV_CARD, with PICKADEE_DEV_CLEAR=1";

/// Whether `card` may be cleared at all. Import reads any drive with a camera folder, but only the
/// root of a removable drive is cleared: a fixed disk holding old card dumps never is. The one
/// exception is the developer card folder (`PICKADEE_DEV_CARD`), and only with `PICKADEE_DEV_CLEAR=1`:
/// a `developer` run clears nothing else.
pub fn clear_allowed(
    card: &Path,
    removable: bool,
    developer: bool,
    dev_card: Option<&Path>,
    dev_clear: bool,
) -> Result<(), String> {
    use pickadee_ingest::volumes::is_under;
    let is_dev_card = dev_card.is_some_and(|d| is_under(card, d) && is_under(d, card));
    if (removable && !developer) || (dev_clear && is_dev_card) {
        Ok(())
    } else {
        Err(if developer { DEVELOPER } else { NOT_REMOVABLE }.to_string())
    }
}

/// The cards to report: the real ones (`real`), but none of them in a `developer` run; then the
/// developer card folder.
fn cards_here(developer: bool, real: impl FnOnce() -> Vec<PathBuf>, dev_card: Option<PathBuf>) -> Vec<PathBuf> {
    let mut cards = if developer { Vec::new() } else { real() };
    cards.extend(dev_card);
    cards
}

fn dev_card() -> Option<PathBuf> {
    std::env::var_os("PICKADEE_DEV_CARD").map(PathBuf::from)
}

/// Why a clear (or an import) that panicked stopped, with the panic's message when it has one.
fn panic_reason(what: &str, panic: &(dyn std::any::Any + Send)) -> String {
    let msg = panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned());
    match msg {
        Some(m) => format!("the {what} failed unexpectedly: {m}"),
        None => format!("the {what} failed unexpectedly"),
    }
}

/// The clear's two steps: the photos, then the clips (None when the card has none) unless the
/// photos' clear stopped. The photos' error is the clear's; a clips clear that errs or panics keeps
/// the photos' report, and the clips' report says why it stopped.
pub fn clear_both(
    photos: impl FnOnce() -> Result<ClearReport>,
    clips: Option<impl FnOnce() -> Result<ClearReport>>,
) -> Result<(ClearReport, Option<ClearReport>)> {
    let photos = photos()?;
    let Some(clips) = clips.filter(|_| photos.stopped.is_none()) else { return Ok((photos, None)) };
    let clips = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(clips)) {
        Ok(Ok(report)) => report,
        Ok(Err(e)) => ClearReport { stopped: Some(format!("{e:#}")), ..Default::default() },
        Err(panic) => ClearReport { stopped: Some(panic_reason("clear", &*panic)), ..Default::default() },
    };
    Ok((photos, Some(clips)))
}

/// Decides and maps the clear after an import. `clear` runs only after a whole import with the
/// setting on and no cancel, on a card `allowed` to be cleared; an import that errored, stopped or
/// was cancelled leaves the card alone. `clear` gives the photos' report, and the clips' when it
/// cleared clips too. A clear that panics still reports, as stopped.
pub fn after_import(
    result: &Result<ImportReport>,
    on: bool,
    cancelled: bool,
    allowed: Result<(), String>,
    clear: impl FnOnce() -> Result<(ClearReport, Option<ClearReport>)>,
) -> ClearOutcome {
    match result {
        Ok(r) if should_clear(on, r, cancelled) => {
            if let Err(why) = allowed {
                return ClearOutcome { stopped: Some(why), ..Default::default() };
            }
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(clear)) {
                Ok(Ok((photos, clips))) => {
                    let line = |(p, why): &(PathBuf, String)| format!("{}: {why}", p.display());
                    let mut kept: Vec<String> = photos.kept.iter().map(line).collect();
                    let mut stopped = photos.stopped;
                    if let Some(c) = &clips {
                        kept.extend(c.kept.iter().map(line));
                        stopped = stopped.or_else(|| c.stopped.clone());
                    }
                    ClearOutcome {
                        cleared: Some(photos.cleared),
                        videos_cleared: clips.map(|c| c.cleared),
                        kept,
                        stopped,
                    }
                }
                Ok(Err(e)) => ClearOutcome { stopped: Some(format!("{e:#}")), ..Default::default() },
                Err(panic) => ClearOutcome { stopped: Some(panic_reason("clear", &*panic)), ..Default::default() },
            }
        }
        _ => ClearOutcome::default(),
    }
}

/// Whether `card` may be cleared, as this computer sees it now.
fn clear_allowed_now(card: &Path) -> Result<(), String> {
    clear_allowed(
        card,
        pickadee_ingest::volumes::is_removable_root(card),
        crate::config::dev_overrides(|k| std::env::var(k).ok()),
        dev_card().as_deref(),
        std::env::var("PICKADEE_DEV_CLEAR").is_ok_and(|v| v == "1"),
    )
}

/// What the clear reads of each of a card's files, in its order: the photos (a raw with its
/// companion JPG), then the clips.
fn clear_sizes(contents: &CardContents) -> Vec<u64> {
    contents.photos.iter().map(photo_bytes).chain(contents.clips.iter().map(|c| c.bytes())).collect()
}

/// What clearing `card` would read of it; 0 when it wouldn't be cleared.
fn clear_bytes(state: &AppState, card: &Path, contents: &CardContents) -> u64 {
    let on = state.config.lock().unwrap().clear_card_after_import;
    if on && clear_allowed_now(card).is_ok() { clear_sizes(contents).iter().sum() } else { 0 }
}

fn empty_day(day: NaiveDate) -> DaySummary {
    DaySummary {
        day: day.to_string(),
        photos: 0,
        new_photos: 0,
        videos: 0,
        new_videos: 0,
        bytes: 0,
        event: None,
        event_name: None,
        other_camera: None,
        first: None,
        last: None,
        samples: Vec::new(),
    }
}

/// Summarises a read card against the catalog: its photos and clips per shoot day, and what the
/// library hasn't yet.
pub fn summarize(lib: &Library, card: &Path, contents: &CardContents) -> Result<CardScan> {
    let mut days: BTreeMap<NaiveDate, DaySummary> = BTreeMap::new();
    // Each day's new photos, as places in the card's, which are in the order they were taken.
    let mut fresh: BTreeMap<NaiveDate, Vec<usize>> = BTreeMap::new();
    let (mut new_photos, mut new_bytes, mut needed_bytes) = (0, 0, 0);
    for (index, p) in contents.photos.iter().enumerate() {
        let day = shoot_day(p.local);
        let is_new = lib.find_photo(&p.original_name, p.size, Some(p.captured_ms()))?.is_none();
        let entry = days.entry(day).or_insert_with(|| empty_day(day));
        entry.photos += 1;
        if is_new {
            fresh.entry(day).or_default().push(index);
            entry.new_photos += 1;
            entry.bytes += p.size;
            new_photos += 1;
            new_bytes += p.size;
            needed_bytes += photo_bytes(p);
        }
    }
    for (day, new) in fresh {
        let summary = days.entry(day).or_insert_with(|| empty_day(day));
        let taken = |i: &usize| contents.photos[*i].local.format("%Y-%m-%dT%H:%M:%S").to_string();
        (summary.first, summary.last) = (new.first().map(taken), new.last().map(taken));
        // The middle frame of each moment.
        let moments = new.chunk_by(|a, b| contents.photos[*b].local - contents.photos[*a].local <= MOMENT);
        let moments: Vec<usize> = moments.map(|m| m[(m.len() - 1) / 2]).collect();
        let shown = crate::relink::spread(&moments);
        summary.samples = shown.into_iter().map(|i| CardSample { index: i, captured: taken(&i) }).collect();
    }
    let (mut videos, mut new_videos) = (0, 0);
    for c in &contents.clips {
        let day = shoot_day(c.local());
        // Matched as the import matches it: a Sony clip whose sidecar is gone by name and size.
        let is_new = lib.find_video(&c.original_name, c.size, c.match_ms())?.is_none();
        let entry = days.entry(day).or_insert_with(|| empty_day(day));
        entry.videos += 1;
        videos += 1;
        if is_new {
            entry.new_videos += 1;
            entry.bytes += c.bytes();
            new_videos += 1;
            new_bytes += c.bytes();
            needed_bytes += c.bytes();
        }
    }
    // The days' cameras count the clips' too, as the import does.
    let cameras = card_cameras(contents);
    for (day, summary) in days.iter_mut() {
        let shot_with = cameras.get(day).cloned().unwrap_or_default();
        match match_day(lib, *day, &shot_with)? {
            DayMatch::Same(event) => {
                summary.event = Some(event.0);
                summary.event_name = Some(lib.event(event)?.name);
            }
            DayMatch::Other(event, with) => {
                // The safe default is an event of its own.
                summary.other_camera = Some(OtherCamera {
                    id: event.0,
                    name: lib.event(event)?.name,
                    cameras: with,
                    card_cameras: shot_with.into_iter().collect(),
                });
            }
            DayMatch::None => {}
        }
    }
    Ok(CardScan {
        id: 0,
        path: card.display().to_string(),
        camera: contents
            .photos
            .iter()
            .find_map(|p| p.metadata.model.clone())
            .or_else(|| contents.clips.iter().find_map(|c| c.camera.clone())),
        photos: contents.photos.len(),
        new_photos,
        videos,
        new_videos,
        new_bytes,
        needed_bytes,
        clear_bytes: 0,
        days: days.into_values().collect(),
    })
}

/// Turns the page's choices into import choices; bad dates are an error.
pub fn choices(input: &[Choice]) -> Result<Vec<EventChoice>> {
    input
        .iter()
        .map(|c| {
            let days = c
                .days
                .iter()
                .map(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").map_err(|e| anyhow::anyhow!("bad day {d}: {e}")))
                .collect::<Result<Vec<_>>>()?;
            Ok(EventChoice { days, name: c.name.trim().to_string(), join: c.join.map(EventId) })
        })
        .collect()
}

/// Polls for cards every 2 s and emits `cards` (the list of card paths) when it changes; with
/// them, `usb-cameras` (the cameras that can't be read) when those change.
pub fn watch<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || {
        let mut watcher = CardWatcher::default();
        let markers: Vec<String> = MARKERS.iter().map(|m| m.to_string()).collect();
        pickadee_ingest::volumes::init();
        loop {
            let state = app.state::<AppState>();
            let cameras =
                usb_cameras(pickadee_ingest::cameras::unreadable_cameras(), std::env::var("PICKADEE_DEV_USB_CAMERA").ok());
            let changed = {
                let mut known = state.cards.cameras.lock().unwrap();
                let changed = *known != cameras;
                if changed {
                    *known = cameras.clone();
                }
                changed
            };
            if changed {
                let _ = app.emit("usb-cameras", &cameras);
            }
            let library = state.config.lock().unwrap().library.clone();
            let real = || pickadee_ingest::volumes::candidate_cards(&markers, &[library]);
            let changes = watcher.update(cards_here(state.settings_locked, real, dev_card()));
            if !changes.is_empty() {
                let present = watcher.present();
                *state.cards.present.lock().unwrap() = present.clone();
                let _ = app.emit("cards", present.iter().map(|p| p.display().to_string()).collect::<Vec<_>>());
                // A card inserted while Pickadee is in the tray brings the window, with its import drawer.
                let inserted = changes.iter().any(|c| matches!(c, pickadee_ingest::watch::CardEvent::Inserted(_)));
                // A card pulled out while it waits leaves the queue: the next one in that reader
                // may be another card. What was read on it goes too.
                for c in &changes {
                    if let pickadee_ingest::watch::CardEvent::Removed(card) = c {
                        hold(&state.cards.scans).remove(card);
                        let mut queue = hold(&state.cards.queue);
                        if queue.leave(card) {
                            let _ = app.emit("import-queue", queue.view());
                        }
                    }
                }
                if inserted && crate::shell::hidden(&app) {
                    crate::shell::show(&app);
                }
            }
            std::thread::sleep(POLL_EVERY);
        }
    });
}

/// Reads a card for the import: its photos, its clips when Import videos is on, its device.
pub fn read_card(card: &Path, videos: bool) -> Result<CardContents> {
    Ok(CardContents {
        photos: scan_card(card)?,
        clips: if videos { pickadee_ingest::clips::scan_clips(card)? } else { Vec::new() },
        device: pickadee_ingest::device::card_device(card),
    })
}

/// Scans a card (reads only) and remembers the result for the import. Import videos is read here,
/// when the card is read: the drawer shows what will be imported, and the import copies just that.
pub fn scan(state: &AppState, card: &Path) -> Result<CardScan> {
    let videos = state.config.lock().unwrap().import_videos;
    let scan = Scan { id: chrono::Utc::now().timestamp_micros(), contents: read_card(card, videos)? };
    let summary = told(state, card, &scan)?;
    hold(&state.cards.scans).insert(card.to_path_buf(), scan);
    Ok(summary)
}

/// What the page is told of a read card: its summary, with what clearing it would read.
fn told(state: &AppState, card: &Path, Scan { id, contents }: &Scan) -> Result<CardScan> {
    let summary = summarize(&state.library.lock().unwrap(), card, contents)?;
    Ok(CardScan { id: *id, clear_bytes: clear_bytes(state, card, contents), ..summary })
}

/// The other cards read, counted again against the library an import just added to: two cards can
/// hold the same photos. The cards aren't read again. Each goes to the page as `card-scan`.
fn count_again<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    let cards: Vec<(PathBuf, Scan)> =
        hold(&state.cards.scans).iter().map(|(card, scan)| (card.clone(), scan.clone())).collect();
    for (card, scan) in cards {
        if let Ok(scan) = told(&state, &card, &scan) {
            let _ = app.emit("card-scan", scan);
        }
    }
}

/// Starts importing a scanned card in the background, or puts it after the cards importing already.
/// `import-queue` says where each card stands, `import-progress` how the running one goes, and
/// `import-done` how each one ended.
pub fn start<R: Runtime>(app: AppHandle<R>, card: PathBuf, input: Vec<Choice>) -> Result<()> {
    start_with(app, card, input, crate::storage::free_now)
}

/// Reads the free bytes of the library's disk; None when they can't be read.
type Free = fn(&AppState) -> Option<u64>;

/// `start`, with the free space as `free` reads it.
fn start_with<R: Runtime>(app: AppHandle<R>, card: PathBuf, input: Vec<Choice>, free: Free) -> Result<()> {
    let state = app.state::<AppState>();
    let picks = choices(&input)?;
    let contents = hold(&state.cards.scans).get(&card).map(|s| s.contents.clone());
    let Some(contents) = contents else { bail!("scan the card before importing it") };
    let first = {
        let mut queue = hold(&state.cards.queue);
        let first = queue.add(card, Job { contents, picks })?;
        let _ = app.emit("import-queue", queue.view());
        first
    };
    if first {
        let app = app.clone();
        std::thread::spawn(move || work(&app, free));
    }
    Ok(())
}

/// The import thread: the queue's cards, one after another. A card that fails, is stopped or
/// panics ends with its own result, and the next one starts.
fn work<R: Runtime>(app: &AppHandle<R>, free: Free) {
    let state = app.state::<AppState>();
    loop {
        let next = {
            let mut queue = hold(&state.cards.queue);
            let next = queue.take();
            let _ = app.emit("import-queue", queue.view());
            next
        };
        let Some((card, job, cancel)) = next else { return };
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| import_card(app, &card, &job, &cancel, free)))
            .unwrap_or_else(|panic| import_panicked(&card, &*panic));
        state.cards.to_come.store(0, Ordering::SeqCst);
        hold(&state.cards.scans).remove(&card);
        hold(&state.cards.queue).finish();
        let _ = app.emit("import-done", done);
        // Counting the others again must not end the queue either.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| count_again(app)));
    }
}

/// What the page is told of an import that panicked, with the panic's message when it has one.
fn import_panicked(card: &Path, panic: &(dyn std::any::Any + Send)) -> ImportDone {
    let why = panic_reason("import", panic);
    ImportDone {
        card: card.display().to_string(),
        imported: 0,
        skipped: 0,
        videos_imported: 0,
        videos_skipped: 0,
        failed: vec![why.clone()],
        stopped: Some(why),
        events: vec![],
        safe_to_eject: false,
        cleared: None,
        videos_cleared: None,
        kept_on_card: vec![],
        clear_stopped: None,
        photos_left: 0,
        videos_left: 0,
    }
}

/// Milliseconds since `t`.
fn since(t: Instant) -> u64 {
    t.elapsed().as_millis() as u64
}

/// Imports one card, then clears it when that is on, telling the page as it goes.
fn import_card<R: Runtime>(
    app: &AppHandle<R>,
    card: &Path,
    job: &Job,
    cancel: &Arc<AtomicBool>,
    free: Free,
) -> ImportDone {
    let state = app.state::<AppState>();
    let started = Instant::now();
    let contents = &job.contents;
    let library_root = state.config.lock().unwrap().library.clone();
    let catalog = Arc::clone(&state.library);
    let name = card.display().to_string();
    // Each clip's camera thumbnail is kept in the cache once the clip is registered.
    let thumbs = state.config.lock().unwrap().thumbs();
    let mut keep_thumb = |id: pickadee_library::VideoId, clip: &pickadee_ingest::clips::ScannedClip| {
        if let Some(t) = &clip.thumb {
            // One that can't be kept is logged; the import goes on.
            crate::thumbs::keep_video_thumb(&thumbs, id.0, t);
        }
    };
    // The free space is read again now, at the card's turn, not when the drawer opened: the cards
    // before it took their room. Only what fits is copied, and the rest stays on the card. A disk that gives no size: everything is tried.
    let fit = match free(&state) {
        Some(bytes) => what_fits(&catalog.lock().unwrap(), contents, bytes),
        None => Ok(Fit { contents: contents.clone(), photos_left: 0, videos_left: 0 }),
    };
    let (photos_left, videos_left) = fit.as_ref().map_or((0, 0), |f| (f.photos_left, f.videos_left));
    let to_clear = if photos_left + videos_left == 0 { clear_bytes(&state, card, contents) } else { 0 };
    let mut progress = |p: pickadee_ingest::import::Progress| {
        state.cards.to_come.store(photos_to_come(&p), Ordering::SeqCst);
        let _ = app.emit("import-progress", import_progress(&name, p, since(started), to_clear));
    };
    // Each photo's small pictures are made from the card as soon as its copy is checked (packs.rs).
    // The scope ends with the thread that reads the card for them: the clear finds nobody on it.
    let result = std::thread::scope(|s| {
        let (arrived, arrivals) = std::sync::mpsc::channel();
        let packer = s.spawn(|| crate::packs::pack_arrivals(&state.packs, arrivals, cancel));
        let mut on_photo = |event: EventId, id: pickadee_library::PhotoId, photo: &pickadee_ingest::scan::ScannedPhoto| {
            let _ = arrived.send(crate::packs::Wanted {
                id: id.0,
                event: event.0,
                path: photo.path.clone(),
                orientation: photo.metadata.orientation.unwrap_or(1),
            });
        };
        let result = fit.and_then(|fit| {
            run_card_import_with(
                &catalog,
                &library_root,
                &fit.contents,
                &job.picks,
                &FsIo,
                &mut progress,
                &mut on_photo,
                &mut keep_thumb,
                cancel,
            )
        });
        drop(arrived);
        // A panic there loses pictures only: the builder makes them.
        if packer.join().is_err() {
            eprintln!("pickadee: packing a card's photos stopped");
        }
        result
    });
    state.packs.wake();
    // The copy is over, however it ended: nothing more comes for the engine.
    state.cards.to_come.store(0, Ordering::SeqCst);
    // The title bar shows the disk as the import left it.
    state.storage.check_soon();
    let copied_ms = since(started);
    let running = state.config.lock().unwrap().clone();
    let allowed = clear_allowed_now(card);
    // A card that keeps photos for want of room isn't cleared.
    let clear_on = running.clear_card_after_import && photos_left + videos_left == 0;
    let outcome = after_import(&result, clear_on, cancel.load(Ordering::SeqCst), allowed, || {
        let log = std::cell::RefCell::new(
            open_clear_log(&running.data).map_err(|e| anyhow::anyhow!("card-clear.log can't be written: {e}"))?,
        );
        // A removal that can't be logged stops the clear; its reason says so.
        let logged = |c: &Cleared| log_cleared(&mut *log.borrow_mut(), c);
        // One bar runs through the photos, then the clips.
        let sizes = clear_sizes(contents);
        let bar = |file: usize, current: String| {
            let _ = app.emit("card-clear", card_clear(&name, file, current, &sizes, since(started), copied_ms));
        };
        let photos = || {
            clear_card(
                &catalog,
                card,
                &library_root,
                &contents.photos,
                &mut |p: ClearProgress| bar(p.file, p.current),
                &mut |c: &Cleared| logged(c),
                cancel,
            )
        };
        let base = contents.photos.len();
        let clips = (!contents.clips.is_empty()).then_some(|| {
            clear_clips(
                &catalog,
                card,
                &library_root,
                &contents.clips,
                &mut |p: ClearProgress| bar(base + p.file, p.current),
                &mut |c: &Cleared| logged(c),
                cancel,
            )
        });
        clear_both(photos, clips)
    });
    let ClearOutcome { cleared, videos_cleared, kept: kept_on_card, stopped: clear_stopped } = outcome;
    match result {
        Ok(r) => ImportDone {
            card: name.clone(),
            imported: r.imported,
            skipped: r.skipped,
            videos_imported: r.videos_imported,
            videos_skipped: r.videos_skipped,
            failed: r.failed.iter().map(|(p, why)| format!("{}: {why}", p.display())).collect(),
            safe_to_eject: r.failed.is_empty() && r.stopped.is_none(),
            stopped: r.stopped,
            events: r.events.iter().map(|e| e.0).collect(),
            cleared,
            videos_cleared,
            kept_on_card,
            clear_stopped,
            photos_left,
            videos_left,
        },
        Err(e) => ImportDone {
            card: name.clone(),
            imported: 0,
            skipped: 0,
            videos_imported: 0,
            videos_skipped: 0,
            failed: vec![format!("{e:#}")],
            stopped: Some(format!("{e:#}")),
            events: vec![],
            safe_to_eject: false,
            cleared,
            videos_cleared,
            kept_on_card,
            clear_stopped,
            photos_left,
            videos_left,
        },
    }
}

/// The `import-progress` event for the card `card`.
fn import_progress(card: &str, p: pickadee_ingest::import::Progress, elapsed_ms: u64, clear_bytes: u64) -> ImportProgress {
    ImportProgress {
        card: card.to_string(),
        event: p.event.0,
        file: p.file,
        files: p.files,
        video: p.video,
        videos: p.videos,
        bytes_done: p.bytes_done,
        bytes_total: p.bytes_total,
        current: p.current,
        mbs: p.mbs,
        speed: p.speed.map(|s| s.as_str()),
        slow_side: p.slow_side.map(|s| s.as_str()),
        elapsed_ms,
        clear_bytes,
    }
}

/// The `card-clear` event for the card's `file` (1-based), `sizes` being all its files' bytes.
fn card_clear(card: &str, file: usize, current: String, sizes: &[u64], elapsed_ms: u64, copied_ms: u64) -> CardClear {
    let before = file.saturating_sub(1).min(sizes.len());
    CardClear {
        card: card.to_string(),
        file,
        files: sizes.len(),
        current,
        bytes_done: sizes[..before].iter().sum(),
        bytes_total: sizes.iter().sum(),
        file_bytes: sizes.get(before).copied().unwrap_or(0),
        elapsed_ms,
        copied_ms,
    }
}

/// Stops the import of `card` after the file it is on; a card waiting its turn leaves the queue.
pub fn cancel<R: Runtime>(app: &AppHandle<R>, card: &Path) {
    let state = app.state::<AppState>();
    let mut queue = hold(&state.cards.queue);
    if queue.stop(card) {
        let _ = app.emit("import-queue", queue.view());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pickadee_ingest::import::run_card_import;

    #[test]
    fn import_progress_carries_the_speed_in_camel_case() {
        use pickadee_ingest::import::Progress;
        use pickadee_ingest::speed::{SlowSide, SpeedTag};
        let p = Progress {
            event: EventId(3),
            file: 2,
            files: 9,
            video: 0,
            videos: 0,
            bytes_done: 10,
            bytes_total: 90,
            current: "DSC04512.ARW".into(),
            mbs: None,
            speed: None,
            slow_side: None,
        };
        // Before the warm-up: the three fields are there, and null.
        let json = serde_json::to_value(import_progress("E:\\", p.clone(), 1500, 70)).unwrap();
        assert_eq!(json["bytesDone"], 10);
        assert!(json["mbs"].is_null() && json["speed"].is_null() && json["slowSide"].is_null(), "{json}");
        assert!(json.as_object().unwrap().contains_key("slowSide"));
        let slow = Progress { mbs: Some(32.5), speed: Some(SpeedTag::Slow), slow_side: Some(SlowSide::Usb2), ..p };
        let json = serde_json::to_value(import_progress("E:\\", slow, 1500, 70)).unwrap();
        assert_eq!(
            (json["mbs"].as_f64(), &json["speed"], &json["slowSide"]),
            (Some(32.5), &"slow".into(), &"usb2".into())
        );
        assert_eq!(json["card"], "E:\\");
        assert_eq!((json["elapsedMs"].as_u64(), json["clearBytes"].as_u64()), (Some(1500), Some(70)));
    }

    #[test]
    fn the_clear_says_how_far_it_is_in_bytes() {
        let sizes = [30, 50, 20];
        let at = |file| card_clear("E:\\", file, "DSC04512.ARW".into(), &sizes, 9000, 4000);
        assert_eq!((at(1).bytes_done, at(1).file_bytes, at(1).bytes_total, at(1).files), (0, 30, 100, 3));
        assert_eq!((at(2).bytes_done, at(2).file_bytes), (30, 50));
        assert_eq!((at(3).bytes_done, at(3).file_bytes), (80, 20));
        assert_eq!((at(4).bytes_done, at(4).file_bytes), (100, 0), "past the last one: nothing more");
        let json = serde_json::to_value(at(2)).unwrap();
        assert_eq!((json["elapsedMs"].as_u64(), json["copiedMs"].as_u64()), (Some(9000), Some(4000)));
        assert_eq!((json["bytesDone"].as_u64(), json["fileBytes"].as_u64()), (Some(30), Some(50)));
    }

    #[test]
    fn the_photos_still_to_come_are_the_one_copying_and_those_after_it() {
        use pickadee_ingest::import::Progress;
        let at = |file, video| Progress {
            event: EventId(3),
            file,
            files: 9,
            video,
            videos: 2,
            bytes_done: 0,
            bytes_total: 90,
            current: String::new(),
            mbs: None,
            speed: None,
            slow_side: None,
        };
        assert_eq!(photos_to_come(&at(1, 0)), 9, "the first photo copying: all nine");
        assert_eq!(photos_to_come(&at(9, 0)), 1, "the last one copying");
        assert_eq!(photos_to_come(&at(9, 1)), 0, "the clips copy after the photos");
        assert_eq!(photos_to_come(&at(0, 0)), 9);
        // Only a running import has photos to come, whatever the last one left behind.
        let cards = CardState::default();
        cards.to_come.store(5, Ordering::SeqCst);
        assert_eq!((cards.importing(), cards.photos_to_come()), (false, 0));
        let contents = CardContents { photos: vec![], clips: vec![], device: pickadee_ingest::device::Device::Camera };
        hold(&cards.queue).add("E:\\".into(), Job { contents, picks: vec![] }).unwrap();
        assert_eq!((cards.importing(), cards.photos_to_come()), (true, 5));
    }

    #[test]
    fn clearing_follows_only_a_whole_import() {
        use pickadee_ingest::import::ImportReport;
        let whole = ImportReport { imported: 3, ..Default::default() };
        assert!(should_clear(true, &whole, false));
        assert!(!should_clear(false, &whole, false), "the setting is off");
        assert!(!should_clear(true, &whole, true), "cancelled");
        let stopped = ImportReport { stopped: Some("the NAS is full".into()), ..Default::default() };
        assert!(!should_clear(true, &stopped, false));
        let some_failed = ImportReport { failed: vec![(PathBuf::from("x"), "mismatch".into())], ..Default::default() };
        assert!(should_clear(true, &some_failed, false), "the failed photo isn't in the library, so it stays");
    }

    fn whole() -> Result<ImportReport> {
        Ok(ImportReport { imported: 1, ..Default::default() })
    }

    #[test]
    fn the_clear_does_not_run_unless_the_import_was_whole() {
        let boom = || -> Result<(ClearReport, Option<ClearReport>)> { panic!("the clear must not run") };
        let none = ClearOutcome::default();
        assert_eq!(after_import(&Err(anyhow::anyhow!("x")), true, false, Ok(()), boom), none);
        let stopped = Ok(ImportReport { stopped: Some("full".into()), ..Default::default() });
        assert_eq!(after_import(&stopped, true, false, Ok(()), boom), none);
        assert_eq!(after_import(&whole(), true, true, Ok(()), boom), none, "cancelled");
        assert_eq!(after_import(&whole(), false, false, Ok(()), boom), none, "setting off");
    }

    #[test]
    fn the_clear_report_is_mapped() {
        let report = ClearReport {
            cleared: 4,
            kept: vec![(PathBuf::from("a.ARW"), "read-only".into())],
            stopped: Some("card pulled".into()),
        };
        let got = after_import(&whole(), true, false, Ok(()), || Ok((report, None)));
        assert_eq!(got.cleared, Some(4));
        assert_eq!(got.videos_cleared, None, "no clips cleared");
        assert_eq!(got.kept, vec!["a.ARW: read-only".to_string()]);
        assert_eq!(got.stopped.as_deref(), Some("card pulled"));
        let got = after_import(&whole(), true, false, Ok(()), || Err(anyhow::anyhow!("no log")));
        assert_eq!(got, ClearOutcome { stopped: Some("no log".to_string()), ..Default::default() });
    }

    #[test]
    fn the_clips_clear_is_reported_beside_the_photos() {
        let photos =
            ClearReport { cleared: 4, kept: vec![(PathBuf::from("a.ARW"), "read-only".into())], stopped: None };
        let clips = ClearReport {
            cleared: 2,
            kept: vec![(PathBuf::from("C0398.MP4"), "differs from the library copy".into())],
            stopped: Some("card pulled".into()),
        };
        let got = after_import(&whole(), true, false, Ok(()), || Ok((photos, Some(clips))));
        assert_eq!(
            got,
            ClearOutcome {
                cleared: Some(4),
                videos_cleared: Some(2),
                kept: vec!["a.ARW: read-only".into(), "C0398.MP4: differs from the library copy".into()],
                stopped: Some("card pulled".into()),
            }
        );
    }

    #[test]
    fn only_a_removable_card_is_cleared() {
        let card = Path::new(r"E:\");
        assert_eq!(clear_allowed(card, true, false, None, false), Ok(()));
        let no = Err(NOT_REMOVABLE.to_string());
        assert_eq!(clear_allowed(card, false, false, None, false), no, "a fixed drive: a backup disk of old cards");
        assert_eq!(NOT_REMOVABLE, "the card isn't a removable drive");

        // The developer card folder, only with PICKADEE_DEV_CLEAR=1 too.
        let dev = Path::new(r"D:\dev\card");
        let no = Err(DEVELOPER.to_string());
        assert_eq!(clear_allowed(dev, false, true, Some(dev), false), no);
        assert_eq!(clear_allowed(dev, false, true, Some(dev), true), Ok(()));
        assert_eq!(clear_allowed(Path::new(r"d:\DEV\card\"), false, true, Some(dev), true), Ok(()), "the same folder");
        assert_eq!(clear_allowed(Path::new(r"D:\dumps\card"), false, true, Some(dev), true), no, "another folder");
        assert_eq!(clear_allowed(card, true, true, Some(dev), true), no, "a real card, in a developer run");
    }

    #[test]
    fn a_developer_run_sees_no_real_card() {
        let real = || vec![PathBuf::from(r"E:\")];
        let dev = PathBuf::from(r"D:\dev\card");
        assert_eq!(cards_here(false, real, None), real());
        assert_eq!(cards_here(true, real, None), Vec::<PathBuf>::new());
        assert_eq!(cards_here(true, real, Some(dev.clone())), vec![dev]);
    }

    #[test]
    fn a_card_that_may_not_be_cleared_is_left_alone_and_says_why() {
        let boom = || -> Result<(ClearReport, Option<ClearReport>)> { panic!("the clear must not run") };
        let got = after_import(&whole(), true, false, Err(NOT_REMOVABLE.into()), boom);
        assert_eq!(got, ClearOutcome { stopped: Some(NOT_REMOVABLE.to_string()), ..Default::default() });
        let off = after_import(&whole(), false, false, Err(NOT_REMOVABLE.into()), boom);
        assert_eq!(off, ClearOutcome::default(), "with the setting off there's nothing to explain");
    }

    #[test]
    fn a_clear_that_panics_still_reports() {
        let got = after_import(&whole(), true, false, Ok(()), || -> Result<(ClearReport, Option<ClearReport>)> {
            panic!("catalog gone")
        });
        assert_eq!((got.cleared, got.videos_cleared), (None, None));
        assert_eq!(got.stopped.as_deref(), Some("the clear failed unexpectedly: catalog gone"));
        let got = after_import(&whole(), true, false, Ok(()), || -> Result<(ClearReport, Option<ClearReport>)> {
            std::panic::panic_any(7);
        });
        assert_eq!(got.stopped.as_deref(), Some("the clear failed unexpectedly"));
    }

    #[test]
    fn an_import_that_panics_ends_as_stopped() {
        let panic = std::panic::catch_unwind(|| panic!("catalog gone")).unwrap_err();
        let done = import_panicked(Path::new("F:\\"), &*panic);
        assert_eq!((done.card.as_str(), done.imported, done.safe_to_eject), ("F:\\", 0, false));
        assert_eq!(done.stopped.as_deref(), Some("the import failed unexpectedly: catalog gone"));
    }

    /// Stage B (criterion 4): an import packs each photo from the card. Once it is over, the
    /// library taken away, every photo's thumbnail and preview still come, from this computer. With real raws
    /// from `samples\` (skipped without them); prints how long the import took.
    #[test]
    fn an_imported_cards_pictures_come_without_the_library() {
        let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples");
        let raws: Vec<PathBuf> = ["best__DSC03743.ARW", "best__DSC03766.ARW", "best__DSC03933.ARW"]
            .iter()
            .map(|n| samples.join(n))
            .collect();
        if !raws.iter().all(|r| r.exists()) {
            eprintln!("samples missing, skipping");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (card, library, data) = (dir.path().join("card"), dir.path().join("library"), dir.path().join("data"));
        let folder = card.join("DCIM").join("100MSDCF");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(&library).unwrap();
        for (n, raw) in raws.iter().enumerate() {
            std::fs::copy(raw, folder.join(format!("DSC0000{n}.ARW"))).unwrap();
        }
        let app = tauri::test::mock_app();
        let config = crate::config::Config { library: library.clone(), data, clear_card_after_import: false, ..Default::default() };
        app.manage(AppState::open(config, true).unwrap());
        let state = app.state::<AppState>();
        assert_eq!(scan(&state, &card).unwrap().new_photos, 3);
        let days = scan_days(&state, &card);
        let began = Instant::now();
        start(app.handle().clone(), card.clone(), vec![Choice { days, name: "Kites".into(), join: None }]).unwrap();
        let until = Instant::now() + std::time::Duration::from_secs(120);
        while state.cards.importing() && Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        eprintln!("3 raws imported and packed in {} ms", began.elapsed().as_millis());
        let ids: Vec<i64> = {
            let lib = state.library.lock().unwrap();
            let event = lib.events().unwrap()[0].id;
            lib.photos(event).unwrap().iter().map(|p| p.id.0).collect()
        };
        assert_eq!(ids.len(), 3);
        pickadee_library::fsops::move_no_replace(&library, &dir.path().join("away")).unwrap();
        state.storage.set_offline(true);
        for id in ids {
            for answer in [crate::protocol::thumb(&state, id).unwrap(), crate::protocol::preview(&state, id).unwrap()] {
                assert_eq!(answer.status(), tauri::http::StatusCode::OK, "photo {id}");
            }
            assert_eq!(&crate::protocol::preview(&state, id).unwrap().headers()["X-Source"], "pack");
        }
    }

    /// Four cards through the app's own queue, with the events the page gets: one whose files are
    /// gone when its turn comes, one that imports, one with the same photos, and one taken out
    /// while it waits.
    #[test]
    fn the_queue_goes_on_whatever_becomes_of_a_card() {
        use tauri::Listener;
        let pulled = tempfile::tempdir().unwrap();
        let gone = pulled.path().to_path_buf();
        let folders: Vec<_> = (0..5).map(|_| tempfile::tempdir().unwrap()).collect();
        let [first, same, out, library, data] = [0, 1, 2, 3, 4].map(|i| folders[i].path().to_path_buf());
        let app = tauri::test::mock_app();
        let config = crate::config::Config { library, data, clear_card_after_import: false, ..Default::default() };
        app.manage(AppState::open(config, true).unwrap());
        let state = app.state::<AppState>();
        let heard: Arc<Mutex<Vec<(&str, serde_json::Value)>>> = Arc::default();
        for event in ["import-queue", "import-done", "card-scan"] {
            let heard = Arc::clone(&heard);
            app.listen_any(event, move |e| {
                heard.lock().unwrap().push((event, serde_json::from_str(e.payload()).unwrap()));
            });
        }
        for card in [&gone, &first, &same, &out] {
            pickadee_ingest::testkit::sony_card(card);
            assert_eq!(scan(&state, card).unwrap().new_photos, 7);
        }
        drop(pulled);
        let go = |card: &Path| {
            let days: Vec<String> = scan_days(&state, card);
            start(app.handle().clone(), card.to_path_buf(), vec![Choice { days, name: "Egrets".into(), join: None }])
        };
        // The first import waits for the catalog while the others line up behind it.
        let held = state.library.lock().unwrap();
        for card in [&gone, &first, &same, &out] {
            go(card).unwrap();
        }
        assert!(go(&same).is_err(), "a card is in the queue once");
        assert!(state.cards.importing());
        cancel(app.handle(), &out);
        drop(held);
        let until = Instant::now() + std::time::Duration::from_secs(120);
        while state.cards.importing() && Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!state.cards.importing(), "the queue ended");
        let heard = heard.lock().unwrap();
        let of = |event: &str| heard.iter().filter(|(e, _)| *e == event).map(|(_, v)| v.clone()).collect::<Vec<_>>();
        let name = |p: &Path| serde_json::json!(p.display().to_string());
        let done = of("import-done");
        assert_eq!(done.iter().map(|d| d["card"].clone()).collect::<Vec<_>>(), [name(&gone), name(&first), name(&same)]);
        assert_eq!(done[0]["imported"], 0);
        assert!(done[0]["stopped"].is_string() || done[0]["failed"][0].is_string(), "{}", done[0]);
        assert_eq!((&done[1]["imported"], &done[1]["stopped"]), (&serde_json::json!(7), &serde_json::Value::Null));
        assert_eq!((&done[2]["imported"], &done[2]["skipped"]), (&serde_json::json!(0), &serde_json::json!(7)));
        // The cards still to come were counted again once the first one's photos were in.
        let counted = of("card-scan");
        let last = |p: &Path| counted.iter().rev().find(|s| s["path"] == name(p)).unwrap()["newPhotos"].clone();
        assert_eq!((last(&same), last(&out)), (serde_json::json!(0), serde_json::json!(0)));
        let queue = of("import-queue");
        assert_eq!(queue.last().unwrap(), &serde_json::json!({ "running": null, "waiting": [] }));
    }

    /// Two cards that would each fit, on a disk with room for the first and half of the second:
    /// the second's turn finds what the first left, and its other photo stays on the card.
    #[test]
    fn a_waiting_card_takes_only_the_room_the_first_one_left() {
        use tauri::Listener;
        fn bytes_in(dir: &Path) -> u64 {
            let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
            let size = |e: std::fs::DirEntry| match e.metadata() {
                Ok(m) if m.is_dir() => bytes_in(&e.path()),
                Ok(m) => m.len(),
                Err(_) => 0,
            };
            entries.flatten().map(size).sum()
        }
        /// The library's disk: the files in it, against the size written beside it.
        fn free(state: &AppState) -> Option<u64> {
            let config = state.config.lock().unwrap().clone();
            let size: u64 = std::fs::read_to_string(config.data.join("disk-size")).unwrap().parse().unwrap();
            Some(pickadee_ingest::room::KEEP_FREE + size.saturating_sub(bytes_in(&config.library)))
        }
        let folders: Vec<_> = (0..4).map(|_| tempfile::tempdir().unwrap()).collect();
        let [first, second, library, data] = [0, 1, 2, 3].map(|i| folders[i].path().to_path_buf());
        pickadee_ingest::testkit::sony_card(&first);
        pickadee_ingest::testkit::friends_card(&second, "ILCE-7M4");
        let app = tauri::test::mock_app();
        // Cleared or not is the setting's; a card that keeps photos for want of room never is.
        let config = crate::config::Config { library, data: data.clone(), ..Default::default() };
        app.manage(AppState::open(config, true).unwrap());
        let state = app.state::<AppState>();
        let done: Arc<Mutex<Vec<serde_json::Value>>> = Arc::default();
        let heard = Arc::clone(&done);
        app.listen_any("import-done", move |e| heard.lock().unwrap().push(serde_json::from_str(e.payload()).unwrap()));
        for card in [&first, &second] {
            scan(&state, card).unwrap();
        }
        let need = |card: &Path| hold(&state.cards.scans)[card].contents.photos.iter().map(photo_bytes).collect::<Vec<u64>>();
        let (on_first, on_second) = (need(&first).iter().sum::<u64>(), need(&second));
        assert_eq!(on_second.len(), 2);
        // Room for the first card and a photo and a half of the second: either would fit alone.
        let size = on_first + on_second[0] + on_second[1] / 2;
        assert!(on_second.iter().sum::<u64>() < size);
        std::fs::write(data.join("disk-size"), size.to_string()).unwrap();
        let held = state.library.lock().unwrap();
        for card in [&first, &second] {
            let choice = Choice { days: scan_days(&state, card), name: "Egrets".into(), join: None };
            start_with(app.handle().clone(), card.clone(), vec![choice], free).unwrap();
        }
        drop(held);
        let until = Instant::now() + std::time::Duration::from_secs(120);
        while state.cards.importing() && Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!state.cards.importing(), "the queue ended");
        let done = done.lock().unwrap();
        let told = |d: &serde_json::Value| (d["imported"].as_u64(), d["photosLeft"].as_u64(), d["stopped"].is_null());
        assert_eq!(done.iter().map(told).collect::<Vec<_>>(), [(Some(7), Some(0), true), (Some(1), Some(1), true)]);
        let left = read_card(&second, false).unwrap();
        assert_eq!(left.photos.len(), 2, "the card keeps every file");
        // What stayed is new again when the card is read.
        assert_eq!(scan(&state, &second).unwrap().new_photos, 1);
    }

    /// The days of a read card, as the page sends them back.
    fn scan_days(state: &AppState, card: &Path) -> Vec<String> {
        let scans = hold(&state.cards.scans);
        let days = scans[card].contents.photos.iter().map(|p| shoot_day(p.local).to_string());
        days.collect::<std::collections::BTreeSet<_>>().into_iter().collect()
    }

    /// Two cards read before either is imported, as with two readers; each then in its turn.
    #[test]
    fn a_second_card_skips_what_the_first_brought_and_its_day_goes_to_the_same_event() {
        let (e, f, library) =
            (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        // F holds E's photos (a camera writing to both slots) and one more of the same day.
        pickadee_ingest::testkit::sony_card(e.path());
        pickadee_ingest::testkit::sony_card(f.path());
        let catalog = Mutex::new(Library::open_in_memory().unwrap());
        let on_e = read_card(e.path(), false).unwrap();
        let mut on_f = read_card(f.path(), false).unwrap();
        let day = |p: &pickadee_ingest::scan::ScannedPhoto| shoot_day(p.local).to_string();
        let extra = on_f.photos.iter_mut().find(|p| day(p) == "2026-05-23" && p.companion.is_none()).unwrap();
        let path = extra.path.with_file_name("DSC09999.ARW");
        std::fs::copy(&extra.path, &path).unwrap();
        (extra.path, extra.original_name) = (path, "DSC09999.ARW".into());
        let run = |card: &CardContents, name: &str| {
            let days = card.photos.iter().map(|p| shoot_day(p.local)).collect::<std::collections::BTreeSet<_>>();
            let pick = EventChoice { days: days.into_iter().collect(), name: name.into(), join: None };
            let (mut p, mut t) = (|_: pickadee_ingest::import::Progress| {}, |_: pickadee_library::VideoId, _: &_| {});
            run_card_import(&catalog, library.path(), card, &[pick], &FsIo, &mut p, &mut t, &AtomicBool::new(false))
                .unwrap()
        };
        let first = run(&on_e, "Egrets");
        assert_eq!((first.imported, first.skipped, first.events.len()), (7, 0, 1));
        // Counted again once E is in: one photo is new, and its day has E's event.
        let s = summarize(&catalog.lock().unwrap(), f.path(), &on_f).unwrap();
        assert_eq!((s.photos, s.new_photos), (7, 1));
        assert_eq!(s.days[0].event, Some(first.events[0].0));
        // F was set up as a new event before that: it goes to E's all the same.
        let second = run(&on_f, "Egrets again");
        assert_eq!((second.imported, second.skipped), (1, 6));
        assert_eq!(second.events, first.events);
        assert_eq!(catalog.lock().unwrap().events().unwrap().len(), 1);
    }

    #[test]
    fn removed_files_are_logged() {
        let data = tempfile::tempdir().unwrap();
        let c = pickadee_ingest::clear::Cleared {
            card_file: PathBuf::from(r"E:\DCIM\100MSDCF\DSC03933.ARW"),
            library_file: PathBuf::from(r"\\nas\events\2026-05-23\DSC03933.ARW"),
            bytes: 36_000_000,
            hash: 0xABCD,
            no_copy: false,
        };
        let thumb = pickadee_ingest::clear::Cleared {
            card_file: PathBuf::from(r"E:\PRIVATE\M4ROOT\THMBNL\C0397T01.JPG"),
            library_file: PathBuf::from(r"\\nas\events\2026-05-23\camera\Video\C0397.MP4"),
            bytes: 10,
            hash: 0x12,
            no_copy: true,
        };
        let mut log = open_clear_log(&data.path().join("new")).unwrap();
        log_cleared(&mut log, &c).unwrap();
        log_cleared(&mut log, &c).unwrap();
        log_cleared(&mut log, &thumb).unwrap();
        drop(log);
        let text = std::fs::read_to_string(data.path().join("new").join("card-clear.log")).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].ends_with(
            "\tE:\\DCIM\\100MSDCF\\DSC03933.ARW\t\\\\nas\\events\\2026-05-23\\DSC03933.ARW\t36000000\t000000000000abcd"
        ));
        assert!(lines[2].ends_with(
            "\tE:\\PRIVATE\\M4ROOT\\THMBNL\\C0397T01.JPG\t\\\\nas\\events\\2026-05-23\\camera\\Video\\C0397.MP4\t10\t0000000000000012\tthumbnail of clip"
        ));
    }

    #[test]
    fn summarizes_a_fixture_card_against_the_catalog() {
        let card = tempfile::tempdir().unwrap();
        pickadee_ingest::testkit::sony_card(card.path());
        let lib = Library::open_in_memory().unwrap();
        let scanned = read_card(card.path(), false).unwrap();
        let s = summarize(&lib, card.path(), &scanned).unwrap();
        assert_eq!((s.photos, s.new_photos), (7, 7));
        assert_eq!(s.camera.as_deref(), Some("ILCE-6700"));
        assert_eq!(
            s.days.iter().map(|d| (d.day.as_str(), d.photos)).collect::<Vec<_>>(),
            vec![("2026-05-23", 5), ("2026-05-24", 2)]
        );
        assert!(s.days.iter().all(|d| d.event.is_none()));
    }

    #[test]
    fn each_day_says_when_it_was_shot_and_shows_its_moments() {
        use pickadee_ingest::testkit::{sony_card, synth_raw, write};
        let card = tempfile::tempdir().unwrap();
        sony_card(card.path());
        for i in 0..30 {
            let raw = synth_raw(&format!("2026:05:25 10:{i:02}:00"), "000", 600, 100 + i);
            write(card.path(), &format!("DCIM/100MSDCF/DSC{:05}.ARW", 4000 + i), &raw);
        }
        let lib = Library::open_in_memory().unwrap();
        let contents = read_card(card.path(), false).unwrap();
        let shown = |s: &CardScan, day: usize| {
            let d = &s.days[day];
            let names: Vec<String> =
                d.samples.iter().map(|x| contents.photos[x.index].original_name[3..8].to_string()).collect();
            (d.first.clone().unwrap_or_default(), d.last.clone().unwrap_or_default(), names)
        };
        let s = summarize(&lib, card.path(), &contents).unwrap();
        // A burst of three shows its middle frame; a photo of 02:10 the next night is of that day.
        let day = |first: &str, last: &str, names: &[&str]| {
            (first.to_string(), last.to_string(), names.iter().map(|n| n.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(shown(&s, 0), day("2026-05-23T09:43:05", "2026-05-24T02:10:00", &["03934", "03950", "03951"]));
        assert_eq!(s.days[0].samples[0].captured, "2026-05-23T09:43:05");
        let eight = ["04000", "04004", "04008", "04012", "04016", "04020", "04024", "04029"];
        assert_eq!(shown(&s, 2), day("2026-05-25T10:00:00", "2026-05-25T10:29:00", &eight));

        // A photo the library has is no part of it.
        let date = NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let folder = Path::new(r"D:\lib\2026-05-23");
        let event = lib.create_event("", folder, date, date).unwrap();
        for p in &contents.photos[..4] {
            lib.add_photo(&pickadee_ingest::import::new_photo(event, &folder.join(&p.original_name), p, 1)).unwrap();
        }
        let s = summarize(&lib, card.path(), &contents).unwrap();
        assert_eq!(shown(&s, 0), day("2026-05-24T02:10:00", "2026-05-24T02:10:00", &["03951"]));
    }

    #[test]
    fn a_card_photos_thumbnail_is_asked_of_its_scan() {
        let card = tempfile::tempdir().unwrap();
        let mut jpeg = Vec::new();
        let picture = image::RgbImage::from_pixel(1200, 800, image::Rgb([90, 120, 60]));
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&picture).unwrap();
        pickadee_ingest::testkit::write(card.path(), "DCIM/100MSDCF/DSC00001.JPG", &jpeg);
        let dir = tempfile::tempdir().unwrap();
        let state = crate::state::tests::open_in(&dir.path().join("data"));
        let id = scan(&state, card.path()).unwrap().id;
        let thumb = image::load_from_memory(&state.cards.thumb(id, 0).unwrap()).unwrap();
        assert_eq!(thumb.width(), crate::thumbs::THUMB);
        assert!(state.cards.thumb(id, 1).is_err() && state.cards.thumb(id + 1, 0).is_err());
        let again = scan(&state, card.path()).unwrap().id;
        assert!(again != id && state.cards.thumb(id, 0).is_err(), "read again: the old scan is gone");
    }

    #[test]
    fn the_scan_counts_new_videos_per_day_with_their_bytes() {
        let card = tempfile::tempdir().unwrap();
        pickadee_ingest::testkit::sony_card_with_clips(card.path());
        let lib = Library::open_in_memory().unwrap();
        let contents = read_card(card.path(), true).unwrap();
        let s = summarize(&lib, card.path(), &contents).unwrap();
        assert_eq!((s.photos, s.new_photos, s.videos, s.new_videos), (7, 7, 4, 4));
        let d23 = s.days.iter().find(|d| d.day == "2026-05-23").unwrap();
        assert_eq!(d23.new_videos, 1, "C0397");
        // The bytes count the new clips with their proxy and sidecar.
        let on_23 = |p: &pickadee_ingest::scan::ScannedPhoto| shoot_day(p.local).to_string() == "2026-05-23";
        let c0397 = contents.clips.iter().find(|c| c.original_name == "C0397.MP4").unwrap();
        assert!(c0397.bytes() > c0397.size, "its proxy and sidecar count");
        let photos_23: u64 = contents.photos.iter().filter(|p| on_23(p)).map(|p| p.size).sum();
        assert_eq!(d23.bytes, photos_23 + c0397.bytes());
        let photos: u64 = contents.photos.iter().map(|p| p.size).sum();
        let clips: u64 = contents.clips.iter().map(|c| c.bytes()).sum();
        assert_eq!(s.new_bytes, photos + clips);
        let companions: u64 = contents
            .photos
            .iter()
            .filter_map(|p| p.companion.as_ref())
            .map(|c| std::fs::metadata(c).unwrap().len())
            .sum();
        assert_eq!(s.needed_bytes, photos + companions + clips, "what it takes in the library");
        let off = summarize(&lib, card.path(), &read_card(card.path(), false).unwrap()).unwrap();
        assert_eq!((off.videos, off.new_videos), (0, 0), "Import videos off: none read");

        // Once imported, the clips are on the card still but not new.
        let library = tempfile::tempdir().unwrap();
        let catalog = Mutex::new(lib);
        let r = run_card_import(
            &catalog,
            library.path(),
            &contents,
            &[],
            &FsIo,
            &mut |_| {},
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((r.videos_imported, r.stopped.as_deref()), (4, None), "{r:?}");
        let again = summarize(&catalog.lock().unwrap(), card.path(), &contents).unwrap();
        assert_eq!((again.videos, again.new_videos, again.new_photos), (4, 0, 0));
        assert_eq!((again.new_bytes, again.needed_bytes), (0, 0));
    }

    fn report(cleared: usize, stopped: Option<&str>) -> ClearReport {
        ClearReport { cleared, kept: vec![], stopped: stopped.map(String::from) }
    }

    #[test]
    fn the_clips_are_cleared_after_the_photos_unless_they_stopped_or_there_are_none() {
        let ran = std::cell::Cell::new(false);
        let clips = || {
            ran.set(true);
            Ok(report(2, None))
        };
        let (photos, none) = clear_both(|| Ok(report(3, Some("card pulled"))), Some(clips)).unwrap();
        assert_eq!((photos.cleared, none, ran.get()), (3, None, false), "the photos stopped: no clips");

        let no_clips: Option<fn() -> Result<ClearReport>> = None;
        let (photos, none) = clear_both(|| Ok(report(3, None)), no_clips).unwrap();
        assert_eq!((photos.cleared, none), (3, None));

        let (photos, clips) = clear_both(|| Ok(report(3, None)), Some(|| Ok(report(2, None)))).unwrap();
        assert_eq!((photos.cleared, clips.map(|c| c.cleared)), (3, Some(2)));

        let failed = clear_both(|| Err(anyhow::anyhow!("card gone")), Some(|| Ok(report(2, None))));
        assert_eq!(failed.unwrap_err().to_string(), "card gone", "the photos' error is the clear's");
    }

    #[test]
    fn a_clips_clear_that_fails_keeps_the_photos_result() {
        let (photos, clips) =
            clear_both(|| Ok(report(3, None)), Some(|| Err(anyhow::anyhow!("the catalog is locked")))).unwrap();
        assert_eq!(photos.cleared, 3);
        assert_eq!(clips, Some(report(0, Some("the catalog is locked"))));

        let (photos, clips) =
            clear_both(|| Ok(report(3, None)), Some(|| -> Result<ClearReport> { panic!("clip gone") })).unwrap();
        assert_eq!(photos.cleared, 3);
        assert_eq!(clips, Some(report(0, Some("the clear failed unexpectedly: clip gone"))));

        // What the page is told: the photos removed, and why the clips' clear stopped.
        let got = after_import(&whole(), true, false, Ok(()), || {
            clear_both(|| Ok(report(3, None)), Some(|| -> Result<ClearReport> { panic!("clip gone") }))
        });
        assert_eq!((got.cleared, got.videos_cleared), (Some(3), Some(0)));
        assert_eq!(got.stopped.as_deref(), Some("the clear failed unexpectedly: clip gone"));
    }

    #[test]
    fn a_day_shot_with_another_camera_is_offered_as_a_new_event() {
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let mine = lib.create_event("Mangrove egrets", Path::new(r"D:\lib\a"), d, d).unwrap();
        let mut p = pickadee_library::NewPhoto::new(mine, PathBuf::from(r"D:\lib\a\1.ARW"), "DSC03933.ARW", 1, 0);
        p.camera = Some("ILCE-6700".into());
        lib.add_photo(&p).unwrap();

        // The user's own camera: back to the event, as before.
        let own = tempfile::tempdir().unwrap();
        pickadee_ingest::testkit::sony_card(own.path());
        let s = summarize(&lib, own.path(), &read_card(own.path(), false).unwrap()).unwrap();
        assert_eq!((s.days[0].event, s.days[0].other_camera.as_ref()), (Some(mine.0), None));

        // A friend's A7R V of the same day: no event, the user's named as another camera's.
        let card = tempfile::tempdir().unwrap();
        pickadee_ingest::testkit::friends_card(card.path(), "ILCE-7RM5");
        let s = summarize(&lib, card.path(), &read_card(card.path(), false).unwrap()).unwrap();
        let day = &s.days[0];
        assert_eq!(day.event, None);
        assert_eq!(
            day.other_camera,
            Some(OtherCamera {
                id: mine.0,
                name: "Mangrove egrets".into(),
                cameras: vec!["ILCE-6700".into()],
                card_cameras: vec!["ILCE-7RM5".into()],
            })
        );
        let json = serde_json::to_value(day).unwrap();
        assert_eq!(json["otherCamera"]["cardCameras"][0], "ILCE-7RM5");
    }

    #[test]
    fn cameras_go_to_the_page_by_name_with_the_developer_s_one_last() {
        let found = vec![pickadee_ingest::cameras::UsbCamera {
            name: "ILCE-1M2".into(),
            id: r"USB\VID_054C&PID_0EEB\A1B2C3D4E5F6".into(),
            mass_storage: true,
        }];
        let a1 = UsbCamera { name: "ILCE-1M2".into(), id: r"USB\VID_054C&PID_0EEB\A1B2C3D4E5F6".into(), mass_storage: true };
        assert_eq!(usb_cameras(found.clone(), None), vec![a1.clone()]);
        let dev = UsbCamera { name: "ILCE-7RM6".into(), id: "dev:ILCE-7RM6".into(), mass_storage: true };
        assert_eq!(usb_cameras(found, Some(" ILCE-7RM6 ".into())), vec![a1, dev.clone()]);
        let canon = UsbCamera { name: "Canon EOS R5".into(), id: "dev:Canon EOS R5".into(), mass_storage: false };
        assert_eq!(usb_cameras(vec![], Some("reader: Canon EOS R5".into())), vec![canon.clone()]);
        assert_eq!(usb_cameras(vec![], Some(String::new())), vec![], "a blank name is none");
        assert_eq!(usb_cameras(vec![], Some("reader:".into())), vec![], "nor a blank reader");
        let json = serde_json::to_value(&dev).unwrap();
        assert_eq!((json["name"].as_str(), json["id"].as_str()), (Some("ILCE-7RM6"), Some("dev:ILCE-7RM6")));
        assert_eq!(serde_json::to_value(&canon).unwrap()["massStorage"], false);
    }

    #[test]
    fn choices_parse_days() {
        let c = choices(&[Choice { days: vec!["2026-05-23".into()], name: " Egrets ".into(), join: Some(4) }]).unwrap();
        assert_eq!(c[0].name, "Egrets");
        assert_eq!(c[0].join, Some(EventId(4)));
        assert!(choices(&[Choice { days: vec!["23 May".into()], name: String::new(), join: None }]).is_err());
    }
}
