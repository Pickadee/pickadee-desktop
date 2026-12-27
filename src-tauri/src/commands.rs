//! Tauri commands: the viewer's, Home's, checkpoints, Settings, card import, Cull (decisions,
//! undo and redo, the engine's suggestions and Accept, the species keyword, the event's region) and
//! Rejects.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

use anyhow::{Context, bail};
use pickadee_engine::facts::Facts;
use pickadee_engine::names::NameTable;
use pickadee_engine::region::Prior;
use pickadee_engine::suggest::{self, Assessment, Thresholds};
use pickadee_library::{
    ActionId, CardFacts, Change, Checkpoint, CullStats, DxoChoice, EngineResult, EventId, Library, Photo, PhotoId,
    Reason, Source, Step, Verdict, Zoom,
};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, State};

use crate::config::Config;
use crate::flow::{StepState, flow_of};
use crate::geo::Geo;
use crate::relink::{FollowedEvent, Offer, mark_away};
use crate::state::{AppState, History};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventSummary {
    pub id: i64,
    pub name: String,
    pub folder: String,
    pub first_day: String,
    pub last_day: String,
    pub photos: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSummary {
    pub id: i64,
    pub name: String,
    pub original: String,
    /// The camera's local time, "2026-05-23T09:43:05" (what the screens show).
    pub captured: Option<String>,
    pub captured_ms: Option<i64>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<u32>,
    pub exposure: Option<String>,
    pub f_number: Option<f64>,
    pub focal_mm: Option<f64>,
    pub orientation: u16,
    /// AF point as fractions of the stored image.
    pub af: Option<[f64; 2]>,
    pub burst: Option<i64>,
    /// The file's bytes.
    pub size: u64,
    pub location: String,
    pub verdict: String,
    pub stars: u8,
    /// Reject reasons, in the decision vocabulary ("soft-eye").
    pub reasons: Vec<String>,
    /// The DxO switch: "auto", "on" or "off".
    pub dxo: String,
    pub eye: Option<[f64; 2]>,
    /// The species keyword written to the sidecar.
    pub species: Option<String>,
}

/// A photo as the screens show it, from its row and its decision.
pub fn summary_of(p: &Photo, d: &pickadee_library::Decision) -> PhotoSummary {
    PhotoSummary {
        id: p.id.0,
        name: p.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        original: p.original_name.clone(),
        captured: p.captured.map(|c| c.format("%Y-%m-%dT%H:%M:%S").to_string()),
        captured_ms: p.captured_ms,
        camera: p.camera.clone(),
        lens: p.lens.clone(),
        iso: p.iso,
        exposure: p.exposure.clone(),
        f_number: p.f_number,
        focal_mm: p.focal_mm,
        orientation: p.orientation,
        af: p.af.map(|(x, y)| [x, y]),
        burst: p.burst,
        size: p.size,
        location: p.location.as_str().to_string(),
        verdict: d.verdict.as_str().to_string(),
        stars: d.stars,
        reasons: d.reasons.iter().map(|r| r.as_str().to_string()).collect(),
        dxo: d.dxo.as_str().to_string(),
        eye: d.eye.map(|(x, y)| [x, y]),
        species: d.species.clone(),
    }
}

/// One photo's summary, its decision read now (after a decision; lists use `photo_summaries`).
pub fn summarize(lib: &Library, p: &Photo) -> anyhow::Result<PhotoSummary> {
    Ok(summary_of(p, &lib.decision(p.id)?))
}

/// The event's photos as Cull shows them, in capture order: one statement.
pub fn photo_summaries(lib: &Library, event: EventId) -> anyhow::Result<Vec<PhotoSummary>> {
    Ok(lib.photos_with_decisions(event)?.iter().map(|(p, d)| summary_of(p, d)).collect())
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// Runs `f` with the read-only catalog on a blocking thread (fast-events stage A §5.1): a screen's
/// read never runs on the main thread, and never waits on a write to the main connection. For a
/// read with work to do after it, `off_main`: the reader is held only while reading.
pub(crate) async fn read_catalog<T: Send + 'static>(
    app: tauri::AppHandle,
    f: impl FnOnce(&AppState, &Library) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    off_main(app, |state| f(state, &state.reader.lock().unwrap())).await
}

/// Runs `f` on a blocking thread, with no catalog lock: it takes the read-only catalog
/// (`AppState.reader`) for its reads alone, and loads (`state.geo()`, the ranker's model) and
/// computes without it, so other screens' reads don't queue behind that work.
pub(crate) async fn off_main<T: Send + 'static>(
    app: tauri::AppHandle,
    f: impl FnOnce(&AppState) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || f(&app.state::<AppState>()).map_err(err))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn events(app: tauri::AppHandle) -> Result<Vec<EventSummary>, String> {
    read_catalog(app, |_, lib| {
        let facts = lib.all_card_facts(pickadee_engine::ENGINE)?;
        Ok(lib
            .shown_events()?
            .into_iter()
            .map(|e| EventSummary {
                id: e.id.0,
                photos: facts.get(&e.id).map_or(0, |f| f.counts.photos),
                name: e.name,
                folder: e.folder.to_string_lossy().into_owned(),
                first_day: e.first_day.to_string(),
                last_day: e.last_day.to_string(),
            })
            .collect())
    })
    .await
}

#[tauri::command]
pub async fn photos(app: tauri::AppHandle, event: i64) -> Result<Vec<PhotoSummary>, String> {
    read_catalog(app, move |_, lib| photo_summaries(lib, EventId(event))).await
}

/// Read ahead: `raws` most urgent first (ui/src/lib/readahead.ts), as many kept decoded as memory
/// holds; embedded JPEGs for more. `current` is the photo on screen: the engine analyses it next if
/// it is still waiting, and it ranks above every raw read ahead. A raw read for any photo neither on
/// screen nor in `raws` stops at its next piece (fast-events stage A §5.3).
#[tauri::command]
pub fn prefetch(state: State<'_, AppState>, raws: Vec<i64>, previews: Vec<i64>, current: Option<i64>) {
    if let Some(id) = current {
        *state.engine.focus.lock().unwrap() = Some(PhotoId(id));
        // The user is moving: the engine starts nothing for 2 s.
        state.engine.moved(std::time::Instant::now());
    }
    state.raws.want(current.into_iter().chain(raws.iter().copied()));
    if current.is_some() {
        *state.raws_focus.lock().unwrap() = current;
    }
    // While the NAS doesn't answer, raws are read ahead only from their copies on this computer (a read
    // of another fails at once), and no preview: each read would wait on the share.
    state.raws.prefetch(raws);
    if state.storage.offline() {
        return;
    }
    state.previews.prefetch(previews);
}

/// What the newest events' copies on this computer take now (Settings > Library, Local copies).
#[tauri::command]
pub fn local_copies(state: State<'_, AppState>) -> crate::packs::InUse {
    state.packs.in_use()
}

#[tauri::command]
pub fn engine_status(state: State<'_, AppState>) -> crate::engine::EngineStatus {
    state.engine.status.lock().unwrap().clone()
}

/// Whether the library folder answers, as the title bar's chip shows it (storage.rs).
#[tauri::command]
pub fn storage_status(state: State<'_, AppState>) -> crate::storage::StorageStatus {
    state.storage.status.lock().unwrap().clone()
}

/// Marks the eye at (x, y), fractions of the stored image, and measures it there.
/// Undoable like any decision.
#[tauri::command]
pub fn mark_eye(state: State<'_, AppState>, photo: i64, x: f64, y: f64) -> Result<(), String> {
    let lib = state.library.lock().unwrap();
    let action = lib.decide(PhotoId(photo), Change::Eye(Some((x, y))), Source::User).map_err(err)?;
    remember(&state.history, lib.photo(PhotoId(photo)).map_err(err)?.event, action);
    // The mark cleared its engine result: measure it again now.
    *state.engine.focus.lock().unwrap() = Some(PhotoId(photo));
    drop(lib);
    state.packs.eye_moved(photo, (x, y));
    Ok(())
}

/// Takes the eye mark off: the engine's own eye is measured again. Undoable like any decision.
#[tauri::command]
pub fn clear_eye(state: State<'_, AppState>, photo: i64) -> Result<(), String> {
    let lib = state.library.lock().unwrap();
    let action = lib.decide(PhotoId(photo), Change::Eye(None), Source::User).map_err(err)?;
    remember(&state.history, lib.photo(PhotoId(photo)).map_err(err)?.event, action);
    *state.engine.focus.lock().unwrap() = Some(PhotoId(photo));
    Ok(())
}

/// The engine couldn't analyse the photo: it tries again, next. Nothing else changes.
#[tauri::command]
pub fn analyse_again(state: State<'_, AppState>, photo: i64) -> Result<(), String> {
    state.library.lock().unwrap().engine_retry(PhotoId(photo), pickadee_engine::ENGINE).map_err(err)?;
    *state.engine.focus.lock().unwrap() = Some(PhotoId(photo));
    Ok(())
}

/// Puts a new action on its event's undo stack this session; a new action clears that event's
/// redo stack.
fn remember(history: &Mutex<History>, event: EventId, action: Option<ActionId>) {
    if let Some(action) = action {
        history.lock().unwrap().remember(event, action);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventCard {
    pub id: i64,
    pub name: String,
    pub folder: String,
    pub first_day: String,
    pub last_day: String,
    pub days: i64,
    pub photos: usize,
    pub keepers: usize,
    /// Its clips (video import design, §8).
    pub videos: usize,
    pub cover: Option<i64>,
    /// The cover's EXIF orientation: `/preview/<id>` is the camera's JPEG as stored, not upright.
    pub cover_orientation: u16,
    pub flow: Vec<StepState>,
    /// The countries the species are named in (plan 2g).
    pub region: crate::geo::EventRegion,
    /// "imported", or "found" on the NAS (plan nas-events).
    pub origin: String,
    /// Pickadee may write into its folder (sidecars, `_Rejects`); off for a found event until switched on.
    pub writes: bool,
    /// The engine analyses it; a found event once opened.
    pub analyse: bool,
    /// Its folder is gone from the NAS, or `away`.
    pub missing: bool,
    /// Its drive or share didn't answer at the last look (`relink::mark_away`).
    pub away: bool,
    /// Where its folder may be now, for the user to say.
    pub offer: Option<Offer>,
    /// When a found event's photos were last read (RFC 3339).
    pub read_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointDto {
    pub event: i64,
    pub step: String,
    pub photo: Option<i64>,
    pub filter: String,
    pub zoom: String,
    pub compare_pin: Option<i64>,
}

impl From<Checkpoint> for CheckpointDto {
    fn from(c: Checkpoint) -> Self {
        Self {
            event: c.event.0,
            step: c.step.as_str().into(),
            photo: c.photo.map(|p| p.0),
            filter: c.filter,
            zoom: c.zoom.as_str().into(),
            compare_pin: c.compare_pin.map(|p| p.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeData {
    pub events: Vec<EventCard>,
    pub resume: Option<CheckpointDto>,
    /// The events that followed their folder by themselves, newest first, until the user closes the line.
    pub followed: Vec<FollowedEvent>,
}

pub fn event_card(lib: &Library, id: EventId, geo: &Geo) -> anyhow::Result<EventCard> {
    let region = geo.event_region(lib, id)?;
    let offer = crate::relink::offers(lib)?.remove(&id);
    Ok(card_of(&lib.event(id)?, region, lib.card_facts(id, pickadee_engine::ENGINE)?, lib.video_count(id)?, offer))
}

/// The event's card from its region, what it counts and its clips: Home reads every event's at once
/// (`Library::all_card_facts`, `Library::video_counts`), the others their own (`Library::card_facts`).
fn card_of(
    e: &pickadee_library::Event,
    region: crate::geo::EventRegion,
    f: CardFacts,
    videos: usize,
    offer: Option<Offer>,
) -> EventCard {
    let found = e.origin == pickadee_library::Origin::Found;
    let origin = crate::flow::Origin { found, read: !found || e.read_at.is_some(), analyse: e.analyse };
    EventCard {
        id: e.id.0,
        name: e.name.clone(),
        folder: e.folder.to_string_lossy().into_owned(),
        first_day: e.first_day.to_string(),
        last_day: e.last_day.to_string(),
        days: (e.last_day - e.first_day).num_days() + 1,
        photos: f.counts.photos,
        keepers: f.counts.keepers,
        videos,
        cover: f.cover.map(|(p, _)| p.0),
        cover_orientation: f.cover.map_or(1, |(_, o)| o),
        flow: flow_of(&f.counts, f.analysed, &f.steps, origin),
        region,
        origin: e.origin.as_str().to_string(),
        writes: e.writes,
        analyse: e.analyse,
        missing: e.missing_at.is_some(),
        away: false,
        offer,
        read_at: e.read_at.clone(),
    }
}

/// Every event's card, newest first; not the ones removed from Pickadee. Six grouped statements and
/// the regions, whatever the number of events.
pub fn home_cards(lib: &Library, geo: &Geo) -> anyhow::Result<Vec<EventCard>> {
    let mut regions = geo.event_regions(lib)?;
    let mut facts = lib.all_card_facts(pickadee_engine::ENGINE)?;
    let videos = lib.video_counts()?;
    let mut offers = crate::relink::offers(lib)?;
    lib.shown_events()?
        .iter()
        .map(|e| {
            let region = regions.remove(&e.id).with_context(|| format!("event {} has no region", e.id.0))?;
            let clips = videos.get(&e.id).copied().unwrap_or(0);
            Ok(card_of(e, region, facts.remove(&e.id).unwrap_or_default(), clips, offers.remove(&e.id)))
        })
        .collect()
}

#[tauri::command]
pub async fn home(app: tauri::AppHandle) -> Result<HomeData, String> {
    off_main(app, |state| {
        let geo = state.geo();
        let lib = state.reader.lock().unwrap();
        let mut events = home_cards(&lib, &geo)?;
        mark_away(&state.nas, &mut events);
        let resume = lib.last_checkpoint()?.map(CheckpointDto::from);
        Ok(HomeData { events, resume, followed: crate::relink::followed(&lib)? })
    })
    .await
}

/// How many events there are, for the sidebar's count (plan shell-a): counted in the catalog, off
/// the main thread, without building Home's cards.
#[tauri::command]
pub async fn event_count(app: tauri::AppHandle) -> Result<usize, String> {
    read_catalog(app, |_, lib| lib.event_count()).await
}

/// When the NAS's events were last read (the newest `read_at`), for Settings' Library and NAS;
/// None before any read.
#[tauri::command]
pub async fn nas_last_read(app: tauri::AppHandle) -> Result<Option<String>, String> {
    read_catalog(app, |_, lib| lib.last_read()).await
}

/// The event header's "Write to this folder" (plan nas-events): Pickadee may write sidecars and move
/// rejects into the folder of a found event, or no longer. Sidecars that waited are written by the
/// usual job once it is on. Returns the event's card.
pub fn set_writes_with(lib: &Library, event: EventId, on: bool, geo: &Geo) -> anyhow::Result<EventCard> {
    lib.set_event_writes(event, on)?;
    event_card(lib, event, geo)
}

#[tauri::command]
pub fn set_event_writes(state: State<'_, AppState>, event: i64, on: bool) -> Result<EventCard, String> {
    let geo = state.geo();
    let mut card = set_writes_with(&state.library.lock().unwrap(), EventId(event), on, &geo).map_err(err)?;
    mark_away(&state.nas, std::slice::from_mut(&mut card));
    Ok(card)
}

#[tauri::command]
pub async fn event_card_of(app: tauri::AppHandle, event: i64) -> Result<EventCard, String> {
    off_main(app, move |state| {
        let geo = state.geo();
        let mut card = event_card(&state.reader.lock().unwrap(), EventId(event), &geo)?;
        mark_away(&state.nas, std::slice::from_mut(&mut card));
        Ok(card)
    })
    .await
}

#[tauri::command]
pub async fn checkpoint(app: tauri::AppHandle, event: i64) -> Result<Option<CheckpointDto>, String> {
    read_catalog(app, move |_, lib| Ok(lib.checkpoint(EventId(event))?.map(CheckpointDto::from))).await
}

#[tauri::command]
pub fn save_checkpoint(state: State<'_, AppState>, cp: CheckpointDto) -> Result<(), String> {
    let checkpoint = Checkpoint {
        event: EventId(cp.event),
        step: Step::parse(&cp.step).ok_or("unknown step")?,
        photo: cp.photo.map(PhotoId),
        filter: cp.filter,
        zoom: Zoom::parse(&cp.zoom).ok_or("unknown zoom")?,
        compare_pin: cp.compare_pin.map(PhotoId),
    };
    state.library.lock().unwrap().save_checkpoint(&checkpoint).map_err(err)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenTabsDto {
    /// The open events' cards, left to right.
    pub events: Vec<EventCard>,
    /// The event on screen; None for the home screen.
    pub active: Option<i64>,
}

fn open_tabs_of(lib: &Library, geo: &Geo) -> anyhow::Result<OpenTabsDto> {
    let tabs = lib.open_tabs()?;
    let events = tabs.events.iter().map(|e| event_card(lib, *e, geo)).collect::<anyhow::Result<Vec<_>>>()?;
    Ok(OpenTabsDto { events, active: tabs.active.map(|e| e.0) })
}

/// The tabs open when Pickadee last ran.
#[tauri::command]
pub async fn open_tabs(app: tauri::AppHandle) -> Result<OpenTabsDto, String> {
    off_main(app, |state| {
        let geo = state.geo();
        let mut tabs = open_tabs_of(&state.reader.lock().unwrap(), &geo)?;
        mark_away(&state.nas, &mut tabs.events);
        Ok(tabs)
    })
    .await
}

#[tauri::command]
pub fn save_open_tabs(state: State<'_, AppState>, events: Vec<i64>, active: Option<i64>) -> Result<(), String> {
    let tabs =
        pickadee_library::OpenTabs { events: events.into_iter().map(EventId).collect(), active: active.map(EventId) };
    state.library.lock().unwrap().save_open_tabs(&tabs).map_err(err)
}

/// The settings as saved (a new data folder too, though Pickadee uses it from the next start).
#[tauri::command]
pub fn settings(state: State<'_, AppState>) -> Config {
    state.settings()
}

/// Saves settings. The data folder takes effect at the next start; the rest at once.
#[tauri::command]
pub fn save_settings(app: tauri::AppHandle, state: State<'_, AppState>, settings: Config) -> Result<(), String> {
    if state.settings_locked {
        return Err(
            "Settings aren't saved in a developer run (PICKADEE_CONFIG, PICKADEE_DATA, PICKADEE_LIBRARY or PICKADEE_SAMPLES set)."
                .into(),
        );
    }
    // The models folder is chosen apart from this form (models.rs), maybe since it was read.
    let models = state.config.lock().unwrap().models.clone();
    let settings = Config { models, ..settings };
    let before = state.lines().choice;
    state.save_settings(&crate::config::config_file(|v| std::env::var(v).ok()), settings)?;
    if state.lines().choice != before {
        // Cull sorts its piles again from the stored measurements, as when Training wrote new lines.
        let _ = app.emit("suggestions", ());
    }
    Ok(())
}

/// Whether Pickadee opens on its first-run setup (plan shell-a): no config file, no event yet.
#[tauri::command]
pub fn first_run(state: State<'_, AppState>) -> bool {
    state.first_run.load(Ordering::SeqCst)
}

/// The end of the first run (its Culling step's Continue): see `AppState::finish_first_run`. Its
/// messages are whole sentences, shown as they are.
#[tauri::command]
pub fn finish_first_run(state: State<'_, AppState>, settings: Config) -> Result<(), String> {
    let var = |v: &str| std::env::var(v).ok();
    state.finish_first_run(&crate::config::config_file(var), settings, var)
}

#[tauri::command]
pub fn cards(state: State<'_, AppState>) -> Vec<String> {
    state.cards.present.lock().unwrap().iter().map(|p| p.display().to_string()).collect()
}

/// Cameras plugged in by USB in a mode Pickadee can't read (MTP, PTP); `usb-cameras` tells changes.
#[tauri::command]
pub fn usb_cameras(state: State<'_, AppState>) -> Vec<crate::cards::UsbCamera> {
    state.cards.cameras.lock().unwrap().clone()
}

#[tauri::command]
pub async fn scan_card(app: tauri::AppHandle, card: String) -> Result<crate::cards::CardScan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        crate::cards::scan(&state, &PathBuf::from(card))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(err)
}

#[tauri::command]
pub fn start_import(app: tauri::AppHandle, card: String, choices: Vec<crate::cards::Choice>) -> Result<(), String> {
    // The photos are copied into the library: not while it doesn't answer. The card is untouched.
    {
        let state = app.state::<AppState>();
        let root = state.config.lock().unwrap().library.clone();
        if crate::storage::away(&state, &root) {
            return Err(crate::storage::away_message(&state.storage.status.lock().unwrap()));
        }
    }
    crate::cards::start(app, PathBuf::from(card), choices).map_err(err)
}

/// Stops the import of `card`, or takes it out of the queue while it waits its turn.
#[tauri::command]
pub fn cancel_import(app: tauri::AppHandle, card: String) {
    crate::cards::cancel(&app, &PathBuf::from(card));
}

/// Shows the event's folder in Explorer or Finder (Home's "Open folder"). Only folders of catalog
/// events.
#[tauri::command]
pub fn open_event_folder(state: State<'_, AppState>, event: i64) -> Result<(), String> {
    let folder = state.library.lock().unwrap().event(EventId(event)).map_err(err)?.folder;
    crate::platform::open(folder.as_os_str()).map_err(err)
}

/// Shows the event's videos in Explorer or Finder: their `Video` folder, or the event's folder when more
/// than one device has videos (video import design, §8).
#[tauri::command]
pub fn open_videos_folder(state: State<'_, AppState>, event: i64) -> Result<(), String> {
    let folder = {
        let lib = state.library.lock().unwrap();
        match lib.video_folders(EventId(event)).map_err(err)?.as_slice() {
            [one] => one.clone(),
            _ => lib.event(EventId(event)).map_err(err)?.folder,
        }
    };
    crate::platform::open(folder.as_os_str()).map_err(err)
}

/// Shows a photo's file selected in Explorer or Finder (a file Pickadee can't read, say, to open it
/// elsewhere).
#[tauri::command]
pub fn show_photo_in_folder(state: State<'_, AppState>, photo: i64) -> Result<(), String> {
    let path = state.library.lock().unwrap().photo(PhotoId(photo)).map_err(err)?.path;
    // Explorer waits on a share that is gone, and every decision would wait behind it.
    if crate::storage::away(&state, &path) {
        crate::storage::ensure_online(&state)?;
    }
    let folder = path.parent().unwrap_or(&path);
    crate::platform::select_files(folder, std::slice::from_ref(&path)).map_err(err)
}

/// A decision change from the page: `{ "kind": "stars", "stars": 4 }`, `{ "kind": "verdict",
/// "verdict": "reject" }`, `{ "kind": "reasons", "reasons": ["soft"] }`, `{ "kind": "dxo",
/// "dxo": "on" }`, `{ "kind": "clear" }`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChangeDto {
    Verdict { verdict: String },
    Stars { stars: u8 },
    Reasons { reasons: Vec<String> },
    Dxo { dxo: String },
    Clear,
}

impl ChangeDto {
    pub fn change(self) -> Result<Change, String> {
        Ok(match self {
            ChangeDto::Verdict { verdict } => Change::Verdict(Verdict::parse(&verdict).ok_or("unknown verdict")?),
            ChangeDto::Stars { stars } => Change::Stars(stars),
            ChangeDto::Reasons { reasons } => Change::Reasons(
                reasons
                    .iter()
                    .map(|r| Reason::parse(r).ok_or(format!("unknown reason {r}")))
                    .collect::<Result<_, _>>()?,
            ),
            ChangeDto::Dxo { dxo } => Change::Dxo(DxoChoice::parse(&dxo).ok_or("unknown DxO choice")?),
            ChangeDto::Clear => Change::Clear,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BurstSummary {
    pub id: i64,
    pub position: usize,
    pub photos: Vec<i64>,
    pub decided: usize,
    pub kept: usize,
    pub first_ms: Option<i64>,
}

/// The event's bursts, each with how many of its photos are decided and kept and when it began:
/// two statements, not one per photo.
pub fn burst_summaries(lib: &Library, event: EventId) -> anyhow::Result<Vec<BurstSummary>> {
    let photos: HashMap<PhotoId, (Option<i64>, Verdict)> =
        lib.photos_with_decisions(event)?.into_iter().map(|(p, d)| (p.id, (p.captured_ms, d.verdict))).collect();
    let verdict = |p: &PhotoId| photos.get(p).map(|x| x.1);
    Ok(lib
        .bursts(event)?
        .into_iter()
        .map(|b| BurstSummary {
            id: b.id,
            position: b.position,
            photos: b.photos.iter().map(|p| p.0).collect(),
            decided: b.photos.iter().filter(|p| verdict(p).is_some_and(|v| v != Verdict::Undecided)).count(),
            kept: b.photos.iter().filter(|p| verdict(p) == Some(Verdict::Keep)).count(),
            first_ms: b.photos.first().and_then(|p| photos.get(p)).and_then(|x| x.0),
        })
        .collect())
}

#[tauri::command]
pub async fn bursts(app: tauri::AppHandle, event: i64) -> Result<Vec<BurstSummary>, String> {
    read_catalog(app, move |_, lib| burst_summaries(lib, EventId(event))).await
}

#[tauri::command]
pub fn decide(state: State<'_, AppState>, photo: i64, change: ChangeDto) -> Result<PhotoSummary, String> {
    let change = change.change()?;
    let lib = state.library.lock().unwrap();
    let action = lib.decide(PhotoId(photo), change, Source::User).map_err(err)?;
    let p = lib.photo(PhotoId(photo)).map_err(err)?;
    remember(&state.history, p.event, action);
    summarize(&lib, &p).map_err(err)
}

/// One photo's change from the page, for `decide_photos`: `{ "photo": 12, "change": { "kind":
/// "verdict", "verdict": "keep" } }`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct PhotoChangeDto {
    pub photo: i64,
    pub change: ChangeDto,
}

/// K and X on a selection, and the inspector's Keep all and Reject all: each photo takes its change,
/// all as one undoable action (`decide_photos_with`). Returns the summaries of the photos given, in
/// the order given (each once).
#[tauri::command]
pub fn decide_photos(state: State<'_, AppState>, changes: Vec<PhotoChangeDto>) -> Result<Vec<PhotoSummary>, String> {
    let changes: Vec<(PhotoId, Change)> =
        changes.into_iter().map(|c| Ok((PhotoId(c.photo), c.change.change()?))).collect::<Result<_, String>>()?;
    let lib = state.library.lock().unwrap();
    let done = decide_photos_with(&lib, &changes).map_err(err)?;
    remember_on(&state.history, done);
    summaries(&lib, changes.iter().map(|(p, _)| *p)).map_err(err)
}

/// "Restore group as undecided" on Rejects: one undoable action (`restore_group_with`). Returns the
/// summaries of `photos`, in the order given.
#[tauri::command]
pub fn restore_group(
    state: State<'_, AppState>,
    photos: Vec<i64>,
    verdict: String,
) -> Result<Vec<PhotoSummary>, String> {
    let verdict = Verdict::parse(&verdict).ok_or("unknown verdict")?;
    let ids: Vec<PhotoId> = photos.into_iter().map(PhotoId).collect();
    let lib = state.library.lock().unwrap();
    let done = restore_group_with(&lib, &ids, verdict).map_err(err)?;
    remember_on(&state.history, done);
    summaries(&lib, ids.iter().copied()).map_err(err)
}

/// A group action on its event's undo stack, when something changed.
pub(crate) fn remember_on(history: &Mutex<History>, done: Option<(EventId, ActionId)>) {
    if let Some((event, action)) = done {
        remember(history, event, Some(action));
    }
}

/// The photos' summaries in the order given, each once.
pub(crate) fn summaries(lib: &Library, photos: impl IntoIterator<Item = PhotoId>) -> anyhow::Result<Vec<PhotoSummary>> {
    let mut seen = std::collections::HashSet::new();
    photos.into_iter().filter(|p| seen.insert(*p)).map(|p| summarize(lib, &lib.photo(p)?)).collect()
}

/// Why a group action is refused when its photos aren't all of one event: each event undoes only
/// its own actions.
const ONE_EVENT: &str = "These photos are not all of one event.";

/// The event every photo is in; None for no photo. Refused when they are of more than one event.
pub(crate) fn one_event(lib: &Library, photos: impl IntoIterator<Item = PhotoId>) -> anyhow::Result<Option<EventId>> {
    let mut event = None;
    for p in photos {
        let e = lib.photo(p)?.event;
        if event.is_some_and(|x| x != e) {
            bail!(ONE_EVENT);
        }
        event = Some(e);
    }
    Ok(event)
}

/// Several photos take their changes as one action from the user's hand (`Source::User`, as a
/// single `decide`), so one Ctrl+Z undoes them all and Ctrl+Shift+Z redoes them. All or nothing:
/// refused, with nothing written, when the photos aren't all of one event (the action goes on that
/// event's undo stack) or one of them can't be read. Returns the event and the action; None when
/// nothing changed.
pub fn decide_photos_with(lib: &Library, changes: &[(PhotoId, Change)]) -> anyhow::Result<Option<(EventId, ActionId)>> {
    let Some(event) = one_event(lib, changes.iter().map(|(p, _)| *p))? else { return Ok(None) };
    Ok(lib.decide_many(changes, Source::User)?.map(|action| (event, action)))
}

/// "Restore group as undecided" on Rejects (or as keepers): the photos, rejects still waiting in
/// their event's folder, take `verdict`, as one action (`decide_photos_with`). All or nothing:
/// refused, with nothing written, when one of them is no longer a reject waiting to be confirmed (in
/// a rejects folder already, whose files a restore moves back one photo at a time with `restore`, or
/// decided since), or when `verdict` is Reject.
pub fn restore_group_with(
    lib: &Library,
    photos: &[PhotoId],
    verdict: Verdict,
) -> anyhow::Result<Option<(EventId, ActionId)>> {
    if verdict == Verdict::Reject {
        bail!("A photo is restored as a keeper or undecided.");
    }
    for p in photos {
        if lib.photo(*p)?.location == pickadee_library::Location::Rejects {
            bail!("photo {} is in a rejects folder: restore it on its own", p.0);
        }
        if lib.decision(*p)?.verdict != Verdict::Reject {
            bail!("photo {} is no longer a reject; look again", p.0);
        }
    }
    let changes: Vec<(PhotoId, Change)> = photos.iter().map(|p| (*p, Change::Verdict(verdict))).collect();
    decide_photos_with(lib, &changes)
}

/// Undoes the event's last action this session; returns every photo it changed (a burst's Enter
/// is one action), the first one it changed first. Empty when there is nothing to undo.
#[tauri::command]
pub fn undo(state: State<'_, AppState>, event: i64) -> Result<Vec<PhotoSummary>, String> {
    let changed = undo_in(&state.history, &state.library, EventId(event)).map_err(err)?;
    focus_first(&state, &changed);
    Ok(changed)
}

/// Redoes the event's action undone last; returns every photo it changed.
#[tauri::command]
pub fn redo(state: State<'_, AppState>, event: i64) -> Result<Vec<PhotoSummary>, String> {
    let changed = redo_in(&state.history, &state.library, EventId(event)).map_err(err)?;
    focus_first(&state, &changed);
    Ok(changed)
}

/// An undo or a redo may have moved an eye mark, which clears the photo's engine result: the
/// engine measures the first photo it changed next, as after `mark_eye`.
fn focus_first(state: &AppState, changed: &[PhotoSummary]) {
    if let Some(first) = changed.first() {
        *state.engine.focus.lock().unwrap() = Some(PhotoId(first.id));
    }
}

fn action_summaries(lib: &Library, action: ActionId) -> anyhow::Result<Vec<PhotoSummary>> {
    lib.action_photos(action)?.into_iter().map(|p| summarize(lib, &lib.photo(p)?)).collect()
}

fn undo_in(history: &Mutex<History>, library: &Mutex<Library>, event: EventId) -> anyhow::Result<Vec<PhotoSummary>> {
    let Some(action) = history.lock().unwrap().undo.get_mut(&event).and_then(Vec::pop) else { return Ok(vec![]) };
    let lib = library.lock().unwrap();
    lib.undo(action)?;
    history.lock().unwrap().redo.entry(event).or_default().push(action);
    action_summaries(&lib, action)
}

fn redo_in(history: &Mutex<History>, library: &Mutex<Library>, event: EventId) -> anyhow::Result<Vec<PhotoSummary>> {
    let Some(action) = history.lock().unwrap().redo.get_mut(&event).and_then(Vec::pop) else { return Ok(vec![]) };
    let lib = library.lock().unwrap();
    lib.redo(action)?;
    history.lock().unwrap().undo.entry(event).or_default().push(action);
    action_summaries(&lib, action)
}

/// What the facts pane shows, from the engine's facts (camelCase for the UI).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FactsView {
    pub detector: Option<String>,
    /// The subject's class ("bird"); None when no animal was found.
    pub subject: Option<String>,
    /// "af", "mismatch" or "largest".
    pub rule: Option<String>,
    pub subject_area: Option<f64>,
    /// The subject's box, x0, y0, x1, y1 as fractions of the stored image; None when no animal was found.
    pub subject_box: Option<[f64; 4]>,
    pub edges: Vec<String>,
    pub eye_model: Option<String>,
    pub eyes_seen: usize,
    /// The measured eye: the user's mark when there is one, else the detected eye; fractions of the stored image.
    pub eye: Option<[f64; 2]>,
    /// The eye window's side in sensor pixels (2 per green cell).
    pub eye_window_px: Option<f64>,
    pub clipped_subject: Option<f64>,
    /// Judged on the camera's own picture, not on sensor data; `small_jpeg`: too small to judge its sharpness.
    pub on_jpeg: bool,
    pub small_jpeg: bool,
}

impl FactsView {
    pub fn of(f: &Facts) -> FactsView {
        let rule = f.subject.as_ref().and_then(|s| serde_json::to_value(s.rule).ok()?.as_str().map(String::from));
        FactsView {
            detector: f.detector.clone(),
            subject: f.subject.as_ref().map(|s| s.class.clone()),
            rule,
            subject_area: f.subject_area,
            subject_box: f.subject.as_ref().map(|s| s.bbox),
            edges: f.edges.clone(),
            eye_model: f.eye_model.clone(),
            eyes_seen: f.eyes_seen,
            eye: f.eye.map(|(x, y)| [x, y]),
            eye_window_px: f.eye_window.map(|w| w as f64 * 2.0),
            clipped_subject: f.clipped_subject,
            on_jpeg: f.on_jpeg,
            small_jpeg: f.small_jpeg,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoAssessment {
    pub photo: i64,
    /// "waiting", "failed" or "done".
    pub status: String,
    pub assessment: Option<Assessment>,
    pub facts: Option<FactsView>,
    /// Why the engine couldn't analyse the photo (status "failed"), as it said it.
    pub error: Option<String>,
}

/// One burst's photos, in order, assessed together from their results in `results` (a photo with
/// none is waiting) with `t`, the species named in `prior`'s region, each with its French and
/// Chinese names from `names` (plan 2h). Facts that don't parse count as failed instead of failing
/// the burst. With `ranker`, the personal ranker orders the burst once its gate is passed (stage 4;
/// `pickadee_rank::ranking`), which sets its pick.
fn assess_from(
    photos: &[PhotoId],
    results: &HashMap<PhotoId, EngineResult>,
    t: &Thresholds,
    prior: Option<&Prior>,
    names: Option<&NameTable>,
    ranker: Option<&pickadee_rank::Model>,
) -> Vec<PhotoAssessment> {
    let mut status = Vec::with_capacity(photos.len());
    let mut facts: Vec<Option<Facts>> = Vec::with_capacity(photos.len());
    let mut errors: Vec<Option<String>> = Vec::with_capacity(photos.len());
    for p in photos {
        let (s, f, e) = match results.get(p) {
            Some(EngineResult::Done(json)) => match serde_json::from_str::<Facts>(json) {
                Ok(f) => ("done", Some(f), None),
                Err(e) => ("failed", None, Some(format!("its saved analysis doesn't read: {e}"))),
            },
            Some(EngineResult::Failed(e)) => ("failed", None, Some(e.clone())),
            None => ("waiting", None, None),
        };
        status.push(s);
        facts.push(f);
        errors.push(e);
    }
    let refs: Vec<Option<&Facts>> = facts.iter().map(Option::as_ref).collect();
    let ranking = ranker.and_then(|m| pickadee_rank::ranking(m, &refs));
    let mut assessed = suggest::assess_burst_ranked(&refs, t, prior, ranking.as_ref());
    for a in assessed.iter_mut().flatten() {
        for g in &mut a.species {
            g.names = names.and_then(|n| n.get(&g.name)).cloned();
        }
    }
    photos
        .iter()
        .zip(status.into_iter().zip(errors))
        .zip(facts.iter().zip(assessed))
        .map(|((p, (s, error)), (f, a))| PhotoAssessment {
            photo: p.0,
            status: s.to_string(),
            assessment: a,
            facts: f.as_ref().map(FactsView::of),
            error,
        })
        .collect()
}

/// One burst assessed (`assess_from`), its results read now: Space, Enter and the species keyword
/// act on one burst as the catalog has it.
fn assess_photos(
    lib: &Library,
    photos: &[PhotoId],
    t: &Thresholds,
    prior: Option<&Prior>,
    names: Option<&NameTable>,
    ranker: Option<&pickadee_rank::Model>,
) -> anyhow::Result<Vec<PhotoAssessment>> {
    let mut results = HashMap::new();
    for p in photos {
        if let Some(r) = lib.shown_result(*p, pickadee_engine::ENGINE)? {
            results.insert(*p, r);
        }
    }
    Ok(assess_from(photos, &results, t, prior, names, ranker))
}

/// Every photo of the event, burst by burst, assessed with `t`, the species named in the
/// event's region, each burst ordered by `ranker` if it is given and its gate is passed. The
/// event's results come in one statement.
pub fn assess_event_with(
    lib: &Library,
    event: EventId,
    t: &Thresholds,
    geo: &Geo,
    ranker: Option<&pickadee_rank::Model>,
) -> anyhow::Result<Vec<PhotoAssessment>> {
    Ok(assess_rows(&event_rows(lib, event, geo)?, t, geo, ranker))
}

/// What an event's assessment reads of the catalog: its region's species, its results and bursts.
pub struct EventRows<'g> {
    prior: Option<Prior<'g>>,
    results: HashMap<PhotoId, EngineResult>,
    bursts: Vec<pickadee_library::Burst>,
}

/// The event's rows for `assess_rows`, read now: the results in one statement.
pub fn event_rows<'g>(lib: &Library, event: EventId, geo: &'g Geo) -> anyhow::Result<EventRows<'g>> {
    Ok(EventRows {
        prior: geo.prior(lib, event)?,
        results: lib.engine_results(event, pickadee_engine::ENGINE)?,
        bursts: lib.bursts(event)?,
    })
}

/// The event assessed from its rows, burst by burst, with no catalog: the facts parsed and ranked.
pub fn assess_rows(
    rows: &EventRows<'_>,
    t: &Thresholds,
    geo: &Geo,
    ranker: Option<&pickadee_rank::Model>,
) -> Vec<PhotoAssessment> {
    let mut out = Vec::new();
    for b in &rows.bursts {
        out.extend(assess_from(&b.photos, &rows.results, t, rows.prior.as_ref(), geo.names.as_ref(), ranker));
    }
    out
}

/// Why Space or Enter is refused while frames of the burst wait for the engine: the pick would be
/// chosen among part of it.
const MEASURING: &str = "Some frames of this burst are still being measured. Try again in a moment.";

/// Keeping a frame the engine suggested: with the suggestion's stars, or, when it has none, with
/// whatever stars the photo already has.
fn keep_with(stars: u8) -> Change {
    if stars == 0 { Change::Verdict(Verdict::Keep) } else { Change::Stars(stars) }
}

/// Applies the photo's suggestion (Keep with its stars if any, or Reject with its reasons) as one
/// decision from `accepted-suggestion`. Its burst is assessed again first, with `ranker` as the
/// screen showed it. Refused while any photo of the burst is still waiting for the engine.
pub fn accept_with(
    lib: &Library,
    photo: PhotoId,
    t: &Thresholds,
    geo: &Geo,
    ranker: Option<&pickadee_rank::Model>,
) -> anyhow::Result<Option<ActionId>> {
    let event = lib.photo(photo)?.event;
    let burst = lib.bursts(event)?.into_iter().find(|b| b.photos.contains(&photo)).context("the photo has no burst")?;
    let prior = geo.prior(lib, event)?;
    let assessed = assess_photos(lib, &burst.photos, t, prior.as_ref(), geo.names.as_ref(), ranker)?;
    if assessed.iter().any(|pa| pa.status == "waiting") {
        bail!(MEASURING);
    }
    let a = assessed
        .into_iter()
        .find(|a| a.photo == photo.0)
        .and_then(|a| a.assessment)
        .context("no suggestion for this photo")?;
    let s = a.suggestion;
    let change = match s.verdict {
        suggest::Verdict::Keep => keep_with(s.stars),
        suggest::Verdict::Reject => Change::Reasons(
            s.reasons
                .iter()
                .map(|r| Reason::parse(r).with_context(|| format!("unknown reason {r}")))
                .collect::<anyhow::Result<_>>()?,
        ),
        // A doubted frame in the Keep pile: Space keeps it like the others.
        suggest::Verdict::Unsure if a.pile == suggest::Pile::Keep => keep_with(s.stars),
        suggest::Verdict::Unsure => bail!("no suggestion for this photo"),
    };
    lib.decide(photo, change, Source::AcceptedSuggestion)
}

/// Enter on Cull: every undecided photo of one catalog burst takes its pile, as one action
/// (`accepted-burst`). `photos` must be exactly the burst of its first photo, in any order (the
/// screen shows the sharpest eye first), and `piles` the pile the screen showed for each (a frame
/// decided by hand shows in its decided pile, so only the undecided frames are checked): if either
/// differs now, nothing is decided. Refused
/// while any photo of the burst is still waiting for the engine (the pick would be chosen among
/// part of it).
pub fn accept_burst_with(
    lib: &Library,
    photos: &[PhotoId],
    piles: &[suggest::Pile],
    t: &Thresholds,
    geo: &Geo,
    ranker: Option<&pickadee_rank::Model>,
) -> anyhow::Result<Option<ActionId>> {
    const CHANGED: &str = "This burst changed; look again before pressing Enter.";
    let first = *photos.first().context("an empty burst")?;
    let event = lib.photo(first)?.event;
    let burst =
        lib.bursts(event)?.into_iter().find(|b| b.photos.contains(&first)).map_or_else(|| vec![first], |b| b.photos);
    let shown: HashMap<PhotoId, suggest::Pile> = photos.iter().copied().zip(piles.iter().copied()).collect();
    if photos.len() != burst.len() || piles.len() != photos.len() || !burst.iter().all(|p| shown.contains_key(p)) {
        bail!(CHANGED);
    }
    let prior = geo.prior(lib, event)?;
    // In catalog order, as the screen's own assessment: the order settles ties.
    let assessed = assess_photos(lib, &burst, t, prior.as_ref(), geo.names.as_ref(), ranker)?;
    if assessed.iter().any(|pa| pa.status == "waiting") {
        bail!(MEASURING);
    }
    // A tile shows a frame decided by hand in its decided pile, so only the undecided frames, the
    // ones Enter writes, are held to the pile the screen showed.
    for pa in &assessed {
        let photo = PhotoId(pa.photo);
        let stale = pa.assessment.as_ref().is_some_and(|a| a.pile != shown[&photo]);
        if stale && lib.decision(photo)?.verdict == Verdict::Undecided {
            bail!(CHANGED);
        }
    }
    let mut changes = Vec::new();
    for pa in assessed {
        let photo = PhotoId(pa.photo);
        let (Some(a), Verdict::Undecided) = (pa.assessment, lib.decision(photo)?.verdict) else { continue };
        changes.push((
            photo,
            match a.pile {
                suggest::Pile::Keep => keep_with(a.suggestion.stars),
                suggest::Pile::Reject => Change::Reasons(
                    a.suggestion
                        .reasons
                        .iter()
                        .map(|r| Reason::parse(r).with_context(|| format!("unknown reason {r}")))
                        .collect::<anyhow::Result<_>>()?,
                ),
            },
        ));
    }
    lib.decide_many(&changes, Source::AcceptedBurst)
}

/// How the engine's piles compare with what the user decided (Cull two piles §6): `rescued` is
/// kept by the user's own key from the Reject pile, `demoted` rejected by it from the Keep pile.
/// Only a verdict whose last move (`last_verdict_row_source`, not its stars or reasons) is
/// `Source::User` counts: not a sidecar already there, a folder move, an accepted suggestion or
/// burst, an undo or a redo. Photos with no assessment (waiting, failed) count in neither.
pub fn cull_stats_for(
    lib: &Library,
    event: EventId,
    looked: u32,
    t: &Thresholds,
    geo: &Geo,
    ranker: Option<&pickadee_rank::Model>,
) -> anyhow::Result<CullStats> {
    let mut stats = CullStats { frames: lib.photos(event)?.len() as u32, looked, rescued: 0, demoted: 0 };
    for pa in assess_event_with(lib, event, t, geo, ranker)? {
        let Some(a) = pa.assessment else { continue };
        let photo = PhotoId(pa.photo);
        if lib.last_verdict_row_source(photo)? != Some(Source::User) {
            continue;
        }
        match (lib.decision(photo)?.verdict, a.pile) {
            (Verdict::Keep, suggest::Pile::Reject) => stats.rescued += 1,
            (Verdict::Reject, suggest::Pile::Keep) => stats.demoted += 1,
            _ => {}
        }
    }
    Ok(stats)
}

/// Once every photo of `photo`'s burst has an engine result, makes the engine's keywords follow
/// the line `t.species_min`. The engine only touches photos whose species the user never set:
/// - a burst species at or above the line becomes the keyword of each such photo (replacing an
///   older name the engine wrote);
/// - under the line, a keyword the engine wrote earlier is taken back (the line was raised, or
///   the burst's frames changed).
///
/// The species are named in the event's region (plan 2g). These changes come from `engine` and
/// go on no undo stack. Returns how many photos changed.
pub fn write_burst_species(lib: &Library, photo: PhotoId, t: &Thresholds, geo: &Geo) -> anyhow::Result<usize> {
    let p = lib.photo(photo)?;
    let prior = geo.prior(lib, p.event)?;
    write_burst_species_in(lib, &p, t, prior.as_ref(), geo)
}

/// `write_burst_species` for a photo already read, with its event's `prior` already worked out:
/// a pass over many bursts (`refresh_events`, `refresh_species`) works it out once per event.
/// `Geo::prior` reads every event and builds the prior anew, which for each burst
/// of the catalog made the pass at start take 25 s.
fn write_burst_species_in(
    lib: &Library,
    p: &pickadee_library::Photo,
    t: &Thresholds,
    prior: Option<&pickadee_engine::region::Prior<'_>>,
    geo: &Geo,
) -> anyhow::Result<usize> {
    let photos = match p.burst {
        Some(burst) => lib.burst_photos(burst)?,
        None => vec![p.id],
    };
    for p in &photos {
        if lib.engine_result(*p, pickadee_engine::ENGINE)?.is_none() {
            return Ok(0);
        }
    }
    // The species doesn't depend on the stars: no ranker.
    let name = assess_photos(lib, &photos, t, prior, geo.names.as_ref(), None)?
        .into_iter()
        .filter_map(|a| a.assessment)
        .find(|a| a.species_confident)
        .and_then(|a| a.species.into_iter().next())
        .map(|g| g.name);
    let mut changed = 0;
    for p in photos {
        if lib.species_set_by_hand(p)? || lib.decision(p)?.species == name {
            continue;
        }
        lib.decide(p, Change::Species(name.clone()), Source::Engine)?;
        changed += 1;
    }
    Ok(changed)
}

/// The catalog's notes of the events whose keywords are in line (`refresh_species`): the key is
/// this and the event's id, the value what they were brought in line with.
const SPECIES_DONE: &str = "species.";

/// Brings every analysed burst's keywords in line with `t` (after the line moved, say). Returns
/// how many photos changed. The engine runs it at every start; over the whole catalog it takes
/// 25 s (66,832 photos), so:
/// - an event is passed over while everything its keywords come from is as it was when they
///   were last brought in line: this build and its line, the species files
///   (`Geo::stamp`), the event's countries, and its photos, bursts and results
///   (`Library::engine_stamps`). That is noted in the catalog once the event is done, from what
///   was read before the pass, so a change during it is seen at the next start;
/// - the catalog's lock is taken for one burst at a time and a waiting command goes first
///   (`stall::give_way`): held event after event, with no break a waiting thread could get in
///   by, it kept the first save after start waiting the whole 25 s.
pub fn refresh_species(library: &std::sync::Mutex<Library>, t: &Thresholds, geo: &Geo) -> anyhow::Result<usize> {
    let build = format!("{} {} {:?} {}", env!("CARGO_PKG_VERSION"), pickadee_engine::ENGINE, t.species_min, geo.stamp);
    let (events, stamps, done, regions) = {
        let lib = library.lock().unwrap();
        let events: Vec<EventId> = lib.events()?.into_iter().map(|e| e.id).collect();
        let stamps = lib.engine_stamps(pickadee_engine::ENGINE, pickadee_engine::scene::MODEL)?;
        (events, stamps, lib.notes(SPECIES_DONE)?, geo.event_regions(&lib)?)
    };
    let mut changed = 0;
    // (the catalog's writes when it was worked out, the event, its prior)
    let mut prior: Option<(u64, EventId, Option<pickadee_engine::region::Prior<'_>>)> = None;
    for event in events {
        // As `refresh_events`: an event without a single engine result has no keyword (nor has
        // one with no photo whose file is there). The stamp says so: asking the catalog event by
        // event (`Library::analysed`) took 2 s of each start by itself.
        let Some(stamp) = stamps.get(&event).filter(|s| s.analysed > 0) else { continue };
        let codes = regions.get(&event).map(|r| r.codes.join(",")).unwrap_or_default();
        let (key, mark) = (format!("{SPECIES_DONE}{}", event.0), format!("{build}|{codes}|{}", stamp.line));
        if done.get(&key) == Some(&mark) {
            continue;
        }
        let firsts: Vec<PhotoId> =
            library.lock().unwrap().bursts(event)?.iter().filter_map(|b| b.photos.first().copied()).collect();
        for first in firsts {
            crate::stall::give_way();
            let lib = library.lock().unwrap();
            let p = lib.photo(first)?;
            // The prior of the photo's event, kept while nothing is written to the catalog: a
            // write may be a region or a name, which change it (and a keyword written
            // here counts too, which costs one more working out and no more).
            let wrote = lib.changes();
            if prior.as_ref().is_none_or(|(at, of, _)| *at != wrote || *of != p.event) {
                prior = Some((wrote, p.event, geo.prior(&lib, p.event)?));
            }
            let (_, _, prior) = prior.as_ref().expect("worked out above");
            changed += write_burst_species_in(&lib, &p, t, prior.as_ref(), geo)?;
        }
        library.lock().unwrap().set_note(&key, &mark)?;
    }
    Ok(changed)
}

/// Refreshes the engine's keywords on these events (their region changed). Returns how many
/// photos changed.
pub fn refresh_events(lib: &Library, events: &[EventId], t: &Thresholds, geo: &Geo) -> anyhow::Result<usize> {
    let mut changed = 0;
    for event in events {
        // An event without a single engine result has no keyword to write or take back (the NAS's
        // found events before they are opened): its bursts aren't read.
        if lib.analysed(*event, pickadee_engine::ENGINE)? == 0 {
            continue;
        }
        // Once for the event: the keywords written below change no region.
        let prior = geo.prior(lib, *event)?;
        for b in lib.bursts(*event)? {
            if let Some(first) = b.photos.first() {
                changed += write_burst_species_in(lib, &lib.photo(*first)?, t, prior.as_ref(), geo)?;
            }
        }
    }
    Ok(changed)
}

/// Sets the event's countries (None: back to the guess from its name), then refreshes the
/// keywords of every event whose region changed: a choice here can teach the guesses of others.
pub fn set_region_with(
    lib: &Library,
    event: EventId,
    codes: Option<&[String]>,
    t: &Thresholds,
    geo: &Geo,
) -> anyhow::Result<usize> {
    if let Some(codes) = codes.filter(|c| !c.is_empty()) {
        let regions = geo.regions.as_ref().context("no country lists: run tools/export_species_regions_gbif.py")?;
        if let Some(bad) = codes.iter().find(|c| regions.country(c).is_none()) {
            bail!("no species list for country {bad}");
        }
    }
    with_regions(lib, t, geo, || lib.set_event_region(event, codes)).map(|(_, changed)| changed)
}

/// Makes a change that may move events' regions, then refreshes the keywords of those it moved. What the
/// change gave, and the photos whose keyword changed.
pub fn with_regions<T>(
    lib: &Library,
    t: &Thresholds,
    geo: &Geo,
    change: impl FnOnce() -> anyhow::Result<T>,
) -> anyhow::Result<(T, usize)> {
    let before = geo.event_regions(lib)?;
    let done = change()?;
    let after = geo.event_regions(lib)?;
    let moved: Vec<EventId> =
        after.iter().filter(|(id, r)| before.get(id).map(|b| &b.codes) != Some(&r.codes)).map(|(id, _)| *id).collect();
    Ok((done, refresh_events(lib, &moved, t, geo)?))
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionSet {
    pub card: EventCard,
    /// Photos whose engine keyword changed.
    pub changed: usize,
}

/// The event header's picker: `codes` None goes back to the guess from the name, an empty list
/// means no region.
#[tauri::command]
pub fn set_event_region(
    state: State<'_, AppState>,
    event: i64,
    codes: Option<Vec<String>>,
) -> Result<RegionSet, String> {
    let geo = state.geo();
    let lib = state.library.lock().unwrap();
    let changed = set_region_with(&lib, EventId(event), codes.as_deref(), &state.lines(), &geo).map_err(err)?;
    let mut card = event_card(&lib, EventId(event), &geo).map_err(err)?;
    mark_away(&state.nas, std::slice::from_mut(&mut card));
    Ok(RegionSet { card, changed })
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountryDto {
    pub code: String,
    pub name: String,
    /// Taxa seen there.
    pub taxa: usize,
    /// The last day of the latest event in this country ("2026-02-24"); None if none is.
    pub used: Option<String>,
}

/// The picker's countries, by name. Fails when the country lists are missing.
#[tauri::command]
pub async fn countries(app: tauri::AppHandle) -> Result<Vec<CountryDto>, String> {
    off_main(app, |state| {
        let geo = state.geo();
        let regions = geo.regions.as_ref().ok_or_else(|| {
            anyhow::anyhow!("No country lists ({}). Run tools/export_species_regions_gbif.py.", geo.errors.join("; "))
        })?;
        let (by_event, events) = {
            let lib = state.reader.lock().unwrap();
            (geo.event_regions(&lib)?, lib.shown_events()?)
        };
        Ok(regions
            .countries()
            .iter()
            .map(|c| CountryDto {
                code: c.code.clone(),
                name: c.name.clone(),
                taxa: c.taxa.len(),
                used: events
                    .iter()
                    .filter(|e| by_event.get(&e.id).is_some_and(|r| r.codes.contains(&c.code)))
                    .map(|e| e.last_day.to_string())
                    .max(),
            })
            .collect())
    })
    .await
}

/// The species keyword on Cull: a name from the picker, or None to clear it. Undoable like any
/// decision.
#[tauri::command]
pub fn set_species(state: State<'_, AppState>, photo: i64, species: Option<String>) -> Result<PhotoSummary, String> {
    let species = species.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let lib = state.library.lock().unwrap();
    let action = lib.decide(PhotoId(photo), Change::Species(species), Source::User).map_err(err)?;
    let p = lib.photo(PhotoId(photo)).map_err(err)?;
    remember(&state.history, p.event, action);
    summarize(&lib, &p).map_err(err)
}

/// The event's scenes (Cull's grid, Group by Scenes): its bursts grouped by how alike they look,
/// with the user's moves. Empty until the engine has embedded some of its photos.
#[tauri::command]
pub async fn event_scenes(app: tauri::AppHandle, event: i64) -> Result<Vec<crate::scenes::Scene>, String> {
    read_catalog(app, move |_, lib| crate::scenes::event_scenes(lib, EventId(event))).await
}

/// Moves the bursts of `photos` to the scene of `target` (a scene's `anchor`), or out into a scene
/// of their own (None), and returns the event's scenes after it.
#[tauri::command]
pub fn move_to_scene(
    state: State<'_, AppState>,
    photos: Vec<i64>,
    target: Option<i64>,
) -> Result<Vec<crate::scenes::Scene>, String> {
    let lib = state.library.lock().unwrap();
    let ids: Vec<PhotoId> = photos.into_iter().map(PhotoId).collect();
    let Some(first) = ids.first() else { return Ok(Vec::new()) };
    let event = lib.photo(*first).map_err(err)?.event;
    lib.move_to_scene(&ids, target.map(PhotoId)).map_err(err)?;
    crate::scenes::event_scenes(&lib, event).map_err(err)
}

/// The engine's suggestions for the event, with the check lines in use (follow.rs) and the personal ranker:
/// the rows read on the read-only catalog, the facts parsed and ranked once it is let go.
#[tauri::command]
pub async fn assessments(app: tauri::AppHandle, event: i64) -> Result<Vec<PhotoAssessment>, String> {
    off_main(app, move |state| {
        let geo = state.geo();
        let ranker = state.ranker.model();
        let rows = event_rows(&state.reader.lock().unwrap(), EventId(event), &geo)?;
        Ok(assess_rows(&rows, &state.lines(), &geo, ranker.as_deref()))
    })
    .await
}

/// Space on Cull: the photo takes the engine's suggestion. Undoable like any decision.
#[tauri::command]
pub fn accept(state: State<'_, AppState>, photo: i64) -> Result<PhotoSummary, String> {
    let geo = state.geo();
    let ranker = state.ranker.model();
    let lib = state.library.lock().unwrap();
    let action = accept_with(&lib, PhotoId(photo), &state.lines(), &geo, ranker.as_deref()).map_err(err)?;
    let p = lib.photo(PhotoId(photo)).map_err(err)?;
    remember(&state.history, p.event, action);
    summarize(&lib, &p).map_err(err)
}

/// Enter on Cull: the undecided photos of the burst take their piles as one undoable action.
/// `photos` is one whole burst and `piles` ("keep" or "reject") what each tile showed; only the
/// undecided frames are checked against the engine's piles. Refused if the burst changed since.
/// Returns the summaries of `photos`, in the order given.
#[tauri::command]
pub fn accept_burst(
    state: State<'_, AppState>,
    photos: Vec<i64>,
    piles: Vec<suggest::Pile>,
) -> Result<Vec<PhotoSummary>, String> {
    let geo = state.geo();
    let ranker = state.ranker.model();
    let lib = state.library.lock().unwrap();
    let ids: Vec<PhotoId> = photos.iter().copied().map(PhotoId).collect();
    let action = accept_burst_with(&lib, &ids, &piles, &state.lines(), &geo, ranker.as_deref()).map_err(err)?;
    if let Some(first) = ids.first() {
        remember(&state.history, lib.photo(*first).map_err(err)?.event, action);
    }
    ids.iter().map(|p| summarize(&lib, &lib.photo(*p).map_err(err)?).map_err(err)).collect()
}

/// Cull is marked done after its counts are saved (`cull_stats_for`). `looked`: the photos shown
/// this session.
#[tauri::command]
pub fn cull_done(state: State<'_, AppState>, event: i64, looked: u32) -> Result<(), String> {
    {
        let geo = state.geo();
        let ranker = state.ranker.model();
        let lib = state.library.lock().unwrap();
        // The counts are a record, not a gate: a failure is logged and Cull is done all the same.
        let saved = cull_stats_for(&lib, EventId(event), looked, &state.lines(), &geo, ranker.as_deref())
            .and_then(|stats| lib.save_cull_stats(EventId(event), stats));
        if let Err(e) = saved {
            eprintln!("cull counts for event {event} not saved: {e:#}");
        }
    }
    state.library.lock().unwrap().mark_step_done(EventId(event), Step::Cull).map_err(err)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveResult {
    pub moved: usize,
    pub failed: Vec<String>,
}

/// Step 4: moves the event's rejects into `_Rejects` (nothing is deleted). Refused while the NAS
/// doesn't answer; if it stops answering part way (a move failed and a look says so), the rejects
/// left stay where they are, listed as not moved.
#[tauri::command]
pub async fn confirm_rejects(app: tauri::AppHandle, event: i64) -> Result<MoveResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        crate::storage::ensure_online(&state)?;
        let lib = state.library.lock().unwrap();
        let go_on =
            |last_failed: bool| !state.storage.offline() && (!last_failed || crate::storage::answers_now(&state));
        let report = lib.confirm_rejects_while(EventId(event), go_on).map_err(err)?;
        drop(lib);
        if report.failed.iter().any(|(_, why)| why == pickadee_library::OTHER_FILE) {
            state.nas.read_first(EventId(event));
        }
        // Rejects confirmed: Pickadee Training is asked to retrain (training.rs).
        if !report.moved.is_empty() {
            crate::training::rejects_confirmed(&state);
        }
        Ok(MoveResult {
            moved: report.moved.len(),
            failed: report.failed.iter().map(|(p, why)| format!("photo {}: {why}", p.0)).collect(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Brings a photo back: out of `_Rejects` if it was moved, with `verdict` (keep or undecided).
/// Undoable like any decision: the undo takes back the verdict, and files moved back stay where
/// they are. When the photo is back but its sidecar or JPG stayed behind, the verdict is given and
/// kept for the undo all the same, and the error says what stayed (the page reads the photos again).
#[tauri::command]
pub fn restore(state: State<'_, AppState>, photo: i64, verdict: String) -> Result<PhotoSummary, String> {
    let verdict = Verdict::parse(&verdict).ok_or("unknown verdict")?;
    let lib = state.library.lock().unwrap();
    let p = lib.photo(PhotoId(photo)).map_err(err)?;
    // Its file moves back: not while the NAS doesn't answer (the move would hold the window).
    if p.location == pickadee_library::Location::Rejects && crate::storage::away(&state, &p.path) {
        return Err(crate::storage::away_message(&state.storage.status.lock().unwrap()));
    }
    let restored = restore_in(&state.history, &lib, &p, verdict);
    if restored.as_ref().is_err_and(|why| why == pickadee_library::OTHER_FILE) {
        state.nas.read_first(p.event);
    }
    restored
}

/// `restore` once the NAS answers.
fn restore_in(history: &Mutex<History>, lib: &Library, p: &Photo, verdict: Verdict) -> Result<PhotoSummary, String> {
    let (action, left_behind) = if p.location == pickadee_library::Location::Rejects {
        let r = lib.restore(p.id, verdict).map_err(err)?;
        (r.action, r.left_behind)
    } else {
        (lib.decide(p.id, Change::Verdict(verdict), Source::User).map_err(err)?, Vec::new())
    };
    remember(history, p.event, action);
    if !left_behind.is_empty() {
        return Err(format!("the photo is back, but these stayed behind: {}", left_behind.join(", ")));
    }
    summarize(lib, &lib.photo(p.id).map_err(err)?).map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pickadee_library::NewPhoto;

    #[test]
    fn changes_parse_from_json() {
        let c: ChangeDto = serde_json::from_str(r#"{"kind":"stars","stars":4}"#).unwrap();
        assert_eq!(c.change().unwrap(), Change::Stars(4));
        let c: ChangeDto = serde_json::from_str(r#"{"kind":"reasons","reasons":["soft-eye","cut-off"]}"#).unwrap();
        assert_eq!(c.change().unwrap(), Change::Reasons(vec![Reason::SoftEye, Reason::CutOff]));
        let c: ChangeDto = serde_json::from_str(r#"{"kind":"clear"}"#).unwrap();
        assert_eq!(c.change().unwrap(), Change::Clear);
        let bad: ChangeDto = serde_json::from_str(r#"{"kind":"verdict","verdict":"maybe"}"#).unwrap();
        assert!(bad.change().is_err());
    }

    use std::path::{Path, PathBuf};

    #[test]
    fn undo_and_redo_stay_within_their_event() {
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let a = lib.create_event("Egrets", Path::new(r"D:\a"), day, day).unwrap();
        let b = lib.create_event("Kites", Path::new(r"D:\b"), day, day).unwrap();
        let pa = lib.add_photo(&NewPhoto::new(a, PathBuf::from(r"D:\a\A.ARW"), "A.ARW", 1, 2)).unwrap();
        let pb = lib.add_photo(&NewPhoto::new(b, PathBuf::from(r"D:\b\B.ARW"), "B.ARW", 1, 2)).unwrap();
        let history = Mutex::new(History::default());
        remember(&history, a, lib.decide(pa, Change::Stars(3), Source::User).unwrap());
        remember(&history, b, lib.decide(pb, Change::Stars(4), Source::User).unwrap());
        let library = Mutex::new(lib);
        let stars = |p: PhotoId| library.lock().unwrap().decision(p).unwrap().stars;

        let undone = undo_in(&history, &library, b).unwrap();
        assert_eq!((undone[0].id, stars(pb), stars(pa)), (pb.0, 0, 3), "only B's action, A untouched");
        assert!(undo_in(&history, &library, b).unwrap().is_empty(), "B has nothing left to undo");
        assert_eq!(stars(pa), 3, "and A still has its 3 stars");
        assert_eq!(undo_in(&history, &library, a).unwrap()[0].id, pa.0);
        assert_eq!(stars(pa), 0);

        // Redo is per event too, and a new action in A clears only A's redo stack.
        let action = library.lock().unwrap().decide(pa, Change::Stars(5), Source::User).unwrap();
        remember(&history, a, action);
        assert!(redo_in(&history, &library, a).unwrap().is_empty(), "A's redo was cleared");
        assert_eq!(redo_in(&history, &library, b).unwrap()[0].id, pb.0);
        assert_eq!((stars(pa), stars(pb)), (5, 4));
    }

    #[test]
    fn open_tabs_come_back_as_cards() {
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let a = lib.create_event("Egrets", Path::new(r"D:\a"), day, day).unwrap();
        let b = lib.create_event("Kites", Path::new(r"D:\b"), day, day).unwrap();
        assert_eq!(open_tabs_of(&lib, &Geo::none()).unwrap(), OpenTabsDto { events: vec![], active: None });
        lib.save_open_tabs(&pickadee_library::OpenTabs { events: vec![b, a], active: Some(b) }).unwrap();
        let tabs = open_tabs_of(&lib, &Geo::none()).unwrap();
        assert_eq!(tabs.events.iter().map(|c| c.id).collect::<Vec<_>>(), vec![b.0, a.0], "left to right");
        assert_eq!(tabs.active, Some(b.0));
        let json = serde_json::to_value(&tabs).unwrap();
        assert_eq!((json["active"].as_i64(), json["events"][0]["name"].as_str()), (Some(b.0), Some("Kites")));
    }

    #[test]
    fn a_found_events_card_says_where_its_photos_are_and_its_writing_switches() {
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2025, 4, 1).unwrap();
        let folder = Path::new(r"\\nas\events\2025-04_RajaAmpat");
        let e = lib.create_found_event(folder, "RajaAmpat", day, day).unwrap();
        let unread = event_card(&lib, e, &Geo::none()).unwrap();
        assert_eq!(
            (unread.origin.as_str(), unread.writes, unread.analyse, unread.missing),
            ("found", false, false, false)
        );
        assert_eq!(
            (unread.flow[0].status, unread.flow[0].count.as_str()),
            (crate::flow::StepStatus::Done, "In the library · not read yet")
        );
        lib.add_found_photo(
            &NewPhoto::new(e, folder.join("a.ARW"), "a.ARW", 1, 0),
            pickadee_library::Location::Event,
            None,
        )
        .unwrap();
        lib.mark_event_read(e).unwrap();
        let card = event_card(&lib, e, &Geo::none()).unwrap();
        assert_eq!(
            (card.photos, card.flow[0].count.as_str(), card.flow[1].count.as_str()),
            (1, "In the library · 1 photo", "When you open it")
        );
        assert!(card.read_at.is_some());
        let json = serde_json::to_value(&card).unwrap();
        assert_eq!(
            (json["origin"].as_str(), json["writes"].as_bool(), json["readAt"].is_string()),
            (Some("found"), Some(false), true)
        );

        let on = set_writes_with(&lib, e, true, &Geo::none()).unwrap();
        assert!(on.writes && lib.event(e).unwrap().writes);
        assert!(!set_writes_with(&lib, e, false, &Geo::none()).unwrap().writes);
        lib.set_event_missing(e, true).unwrap();
        assert!(event_card(&lib, e, &Geo::none()).unwrap().missing);
        // Home reads every card at once, with the same answers.
        let pickadees = lib.create_event("Egrets", Path::new(r"D:\e"), day, day).unwrap();
        let cards = home_cards(&lib, &Geo::none()).unwrap();
        assert_eq!(cards.iter().map(|c| c.id).collect::<Vec<_>>(), vec![pickadees.0, e.0]);
        assert_eq!(cards[1], event_card(&lib, e, &Geo::none()).unwrap());
        assert_eq!((cards[0].origin.as_str(), cards[0].writes), ("imported", true));
    }

    #[test]
    fn an_events_card_counts_its_videos() {
        let lib = Library::open_in_memory().unwrap();
        let d = chrono::NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
        let ev = lib.create_event("Bay", Path::new(r"D:\e"), d, d).unwrap();
        let none = lib.create_event("Cove", Path::new(r"D:\f"), d, d).unwrap();
        for (i, name) in ["C1.MP4", "C2.MP4"].iter().enumerate() {
            lib.add_video(&pickadee_library::NewVideo {
                event: ev,
                path: format!(r"D:\e\camera\Video\{i}.MP4").into(),
                original_name: (*name).into(),
                captured: None,
                captured_ms: Some(i as i64),
                camera: None,
                lens: None,
                duration_ms: None,
                size: 1,
                xxh64: 1,
                proxy: None,
                sidecar: None,
            })
            .unwrap();
        }
        let cards = home_cards(&lib, &Geo::none()).unwrap();
        assert_eq!(cards.iter().find(|c| c.id == ev.0).unwrap().videos, 2);
        assert_eq!(cards.iter().find(|c| c.id == none.0).unwrap().videos, 0);
        assert_eq!(event_card(&lib, ev, &Geo::none()).unwrap().videos, 2, "one event's card counts them too");
        assert!(serde_json::to_value(&cards[0]).unwrap()["videos"].is_u64(), "the page reads `videos`");
    }

    #[test]
    fn summaries_carry_what_the_viewer_needs() {
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("Egrets", Path::new(r"D:\e"), day, day).unwrap();
        let mut p = NewPhoto::new(event, PathBuf::from(r"D:\e\2026-05-23_094305_DSC03933.ARW"), "DSC03933.ARW", 1, 2);
        p.orientation = 6;
        p.af = Some((0.4, 0.3));
        p.iso = Some(5000);
        p.captured = chrono::NaiveDateTime::parse_from_str("2026-05-23 09:43:05.120", "%Y-%m-%d %H:%M:%S%.3f").ok();
        let id = lib.add_photo(&p).unwrap();
        lib.decide(id, Change::Stars(5), Source::User).unwrap();
        let s = summarize(&lib, &lib.photo(id).unwrap()).unwrap();
        assert_eq!(s.name, "2026-05-23_094305_DSC03933.ARW");
        assert_eq!((s.orientation, s.af, s.iso), (6, Some([0.4, 0.3]), Some(5000)));
        assert_eq!((s.verdict.as_str(), s.stars, s.dxo.as_str()), ("keep", 5, "auto"));
        assert_eq!(s.captured.as_deref(), Some("2026-05-23T09:43:05"));
        lib.decide(id, Change::Reasons(vec![Reason::SoftEye]), Source::User).unwrap();
        assert_eq!(summarize(&lib, &lib.photo(id).unwrap()).unwrap().reasons, vec!["soft-eye".to_string()]);
        let json = serde_json::to_value(&s).unwrap();
        assert!(json.get("capturedMs").is_some() && json.get("fNumber").is_some(), "{json}");
    }

    #[test]
    fn accepting_a_suggestion_is_one_undoable_decision() {
        use pickadee_engine::subject::{Rule, Subject};
        use pickadee_engine::suggest::Threshold;
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("Egrets", Path::new(r"D:\e"), day, day).unwrap();
        let add = |name: &str| {
            lib.add_photo(&NewPhoto::new(event, PathBuf::from(format!(r"D:\e\{name}")), name, 1, 2)).unwrap()
        };
        let (empty, bird, waiting) = (add("A.ARW"), add("B.ARW"), add("C.ARW"));
        lib.regroup_bursts(event).unwrap();
        let save = |photo: PhotoId, f: &Facts| {
            let json = serde_json::to_string(f).unwrap();
            lib.save_engine_result(photo, pickadee_engine::ENGINE, &EngineResult::Done(json), None).unwrap();
        };
        // No animal: the subject check rejects it. A bird in the AF point passes.
        save(empty, &Facts { detector: Some("det".into()), ..Facts::default() });
        let subject = Subject { bbox: [0.2, 0.2, 0.6, 0.6], score: 0.9, class: "bird".into(), rule: Rule::Af };
        save(
            bird,
            &Facts {
                detector: Some("det".into()),
                subject: Some(subject),
                eye: Some((0.3, 0.3)),
                eye_window: Some(40),
                ..Facts::default()
            },
        );
        let t = Thresholds {
            source: "test".into(),
            checks: vec![Threshold { check: "subject_found".into(), reject_below: 0.9, unsure_below: 1.0, keepers: 1 }],
            species_min: None,
            choice: Default::default(),
        };

        let all = assess_event_with(&lib, event, &t, &Geo::none(), None).unwrap();
        let of = |p: PhotoId| all.iter().find(|a| a.photo == p.0).unwrap();
        assert_eq!((of(empty).status.as_str(), of(waiting).status.as_str()), ("done", "waiting"));
        let s = &of(empty).assessment.as_ref().unwrap().suggestion;
        assert_eq!((s.verdict, s.reasons.clone()), (suggest::Verdict::Reject, vec!["no-subject".to_string()]));
        let view = of(bird).facts.clone().unwrap();
        assert_eq!((view.subject.as_deref(), view.rule.as_deref()), (Some("bird"), Some("af")));
        assert_eq!((view.eye, view.eye_window_px), (Some([0.3, 0.3]), Some(80.0)));
        assert_eq!(view.subject_box, Some([0.2, 0.2, 0.6, 0.6]), "the tiles put the eye inset away from it");
        assert_eq!(of(empty).facts.as_ref().unwrap().subject_box, None);
        assert!(of(waiting).assessment.is_none());

        let action = accept_with(&lib, empty, &t, &Geo::none(), None).unwrap().unwrap();
        assert_eq!(lib.action_source(action).unwrap(), Some(Source::AcceptedSuggestion));
        let d = lib.decision(empty).unwrap();
        assert_eq!((d.verdict, d.reasons), (Verdict::Reject, vec![Reason::NoSubject]));
        lib.undo(action).unwrap();
        assert_eq!(lib.decision(empty).unwrap().verdict, Verdict::Undecided);

        let keep = accept_with(&lib, bird, &t, &Geo::none(), None).unwrap().unwrap();
        let d = lib.decision(bird).unwrap();
        assert_eq!(
            (d.verdict, d.stars, lib.action_source(keep).unwrap()),
            (Verdict::Keep, 0, Some(Source::AcceptedSuggestion))
        );
        assert!(accept_with(&lib, waiting, &t, &Geo::none(), None).is_err(), "no suggestion while waiting");
    }

    /// The Keep cut-off and the stars' scores, saved in Settings: the piles sort again from
    /// the measurements in the catalog, nothing waits for the engine, and what the user decided stays.
    #[test]
    fn the_user_lines_sort_the_piles_again_and_change_no_decision() {
        use pickadee_engine::subject::{Rule, Subject};
        use pickadee_engine::suggest::{Choice, Pile};
        let dir = tempfile::tempdir().unwrap();
        let state = crate::state::tests::open_in(&dir.path().join("data"));
        let file = dir.path().join("config.toml");
        let (event, photos) = {
            let lib = state.library.lock().unwrap();
            let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
            let folder = dir.path().join("library").join("Egrets");
            let event = lib.create_event("Egrets", &folder, day, day).unwrap();
            let photos: Vec<PhotoId> = [5.0, 4.0, 2.0]
                .iter()
                .enumerate()
                .map(|(i, eye)| {
                    let name = format!("DSC0000{i}.ARW");
                    let mut p = NewPhoto::new(event, folder.join(&name), &name, 1, 2);
                    (p.captured_ms, p.focal_mm) = (Some(i as i64 * 100), Some(600.0));
                    let id = lib.add_photo(&p).unwrap();
                    let subject =
                        Subject { bbox: [0.2, 0.2, 0.6, 0.6], score: 0.9, class: "bird".into(), rule: Rule::Af };
                    let f = Facts {
                        detector: Some("det".into()),
                        subject: Some(subject),
                        lap_subject: Some(10.0),
                        eye: Some((0.3, 0.3)),
                        lap_eye: Some(*eye),
                        ..Facts::default()
                    };
                    let json = serde_json::to_string(&f).unwrap();
                    lib.save_engine_result(id, pickadee_engine::ENGINE, &EngineResult::Done(json), None).unwrap();
                    id
                })
                .collect();
            lib.regroup_bursts(event).unwrap();
            // The user kept the softest one, with 5 stars.
            lib.decide(photos[2], Change::Stars(5), Source::User).unwrap();
            (event, photos)
        };
        let shown = || {
            let lib = state.library.lock().unwrap();
            let all = assess_event_with(&lib, event, &state.lines(), &Geo::none(), None).unwrap();
            all.iter()
                .map(|a| a.assessment.as_ref().map(|a| (a.pile, a.suggestion.stars)).unwrap())
                .collect::<Vec<_>>()
        };
        let kept = || {
            let lib = state.library.lock().unwrap();
            let decided: Vec<_> = photos.iter().map(|p| lib.decision(*p).unwrap()).map(|d| (d.verdict, d.stars)).collect();
            let stamp = lib.engine_stamps(pickadee_engine::ENGINE, "none").unwrap()[&event].line.clone();
            (decided, stamp, lib.waiting_count(pickadee_engine::ENGINE).unwrap())
        };
        let save = |suggest: Choice| state.save_settings(&file, Config { suggest, ..state.settings() }).unwrap();
        // A new install's cut-off (config.rs) sets the 40% frame aside; off, the checks alone decide.
        assert_eq!(shown()[2], (Pile::Reject, 0));
        save(Choice::default());
        let before = kept();
        assert_eq!(before.2, 0);
        let today = [(Pile::Keep, 0), (Pile::Keep, 0), (Pile::Keep, 0)];
        assert_eq!(shown(), today);

        save(Choice { keep_from: 50, stars_from: None });
        assert_eq!(shown(), [(Pile::Keep, 0), (Pile::Keep, 0), (Pile::Reject, 0)]);
        save(Choice { keep_from: 0, stars_from: Some([30, 60, 80, 100]) });
        assert_eq!(shown(), [(Pile::Keep, 5), (Pile::Keep, 4), (Pile::Keep, 2)]);
        // New lines from Training keep the user's.
        state.set_lines(Thresholds::builtin());
        assert_eq!(shown()[0], (Pile::Keep, 5));
        save(Choice::default());
        assert_eq!(shown(), today, "back to today's");
        assert_eq!(kept(), before, "no decision and no measurement changed, and nothing waits");
    }

    #[test]
    fn the_engine_writes_a_confident_burst_species_by_itself() {
        use pickadee_engine::species::Guess;
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("Kites", Path::new(r"D:\k"), day, day).unwrap();
        let add = |name: &str, ms: i64| {
            let mut p = NewPhoto::new(event, PathBuf::from(format!(r"D:\k\{name}")), name, 1, 2);
            (p.captured_ms, p.focal_mm) = (Some(ms), Some(600.0));
            lib.add_photo(&p).unwrap()
        };
        let (a, b) = (add("DSC00001.ARW", 0), add("DSC00002.ARW", 100));
        let (c, d) = (add("DSC00050.ARW", 60_000), add("DSC00051.ARW", 60_100));
        lib.regroup_bursts(event).unwrap();
        assert_eq!(lib.bursts(event).unwrap().len(), 2);
        let save = |photo: PhotoId, name: &str, p: f64| {
            let guess = Guess {
                name: name.into(),
                scientific: "Milvus migrans".into(),
                family: "Accipitridae".into(),
                order: "Accipitriformes".into(),
                class: "Aves".into(),
                p,
                names: None,
            };
            let f = Facts { species_model: Some("clip".into()), species: vec![guess], ..Facts::default() };
            let json = serde_json::to_string(&f).unwrap();
            lib.save_engine_result(photo, pickadee_engine::ENGINE, &EngineResult::Done(json), None).unwrap();
        };
        let t = Thresholds { source: "test".into(), checks: vec![], species_min: Some(0.8), choice: Default::default() };
        let species = |p: PhotoId| lib.decision(p).unwrap().species;

        save(a, "Black kite", 0.9);
        assert_eq!(
            write_burst_species(&lib, a, &t, &Geo::none()).unwrap(),
            0,
            "the burst's second frame is still waiting"
        );
        save(b, "Black kite", 0.7);
        assert_eq!(write_burst_species(&lib, b, &t, &Geo::none()).unwrap(), 2, "0.8 over the burst reaches the line");
        assert_eq!((species(a).as_deref(), species(b).as_deref()), (Some("Black kite"), Some("Black kite")));
        assert!(!lib.species_set_by_hand(a).unwrap() && !lib.species_set_by_hand(b).unwrap(), "source engine");

        // The user's choices stay: a cleared keyword, and another name.
        lib.decide(a, Change::Species(None), Source::User).unwrap();
        lib.decide(b, Change::Species(Some("Yellow-billed kite".into())), Source::User).unwrap();
        assert_eq!(write_burst_species(&lib, a, &t, &Geo::none()).unwrap(), 0);
        assert_eq!((species(a), species(b).as_deref()), (None, Some("Yellow-billed kite")));

        // An unconfident burst gets nothing.
        save(c, "Black kite", 0.6);
        save(d, "Red kite", 0.9);
        assert_eq!(write_burst_species(&lib, d, &t, &Geo::none()).unwrap(), 0, "0.45 at most over the burst");
        assert_eq!((species(c), species(d)), (None, None));

        // With the line lowered to 0.4, Red kite (0.45 over the burst) is named.
        let low = Thresholds { species_min: Some(0.4), ..t.clone() };
        assert_eq!(write_burst_species(&lib, c, &low, &Geo::none()).unwrap(), 2);
        assert_eq!((species(c).as_deref(), species(d).as_deref()), (Some("Red kite"), Some("Red kite")));
        // A new top name replaces the engine's old one.
        save(c, "Black kite", 0.95);
        save(d, "Black kite", 0.9);
        assert_eq!(write_burst_species(&lib, c, &low, &Geo::none()).unwrap(), 2);
        assert_eq!((species(c).as_deref(), species(d).as_deref()), (Some("Black kite"), Some("Black kite")));
        // Under the line again, the engine takes its keywords back.
        save(c, "Black kite", 0.6);
        save(d, "Red kite", 0.9);
        assert_eq!(write_burst_species(&lib, c, &t, &Geo::none()).unwrap(), 2);
        assert_eq!((species(c), species(d)), (None, None));
        // The user's photos in the first burst are never touched, even with no line at all.
        let none = Thresholds { species_min: None, ..t.clone() };
        assert_eq!(write_burst_species(&lib, a, &none, &Geo::none()).unwrap(), 0);
        assert_eq!((species(a), species(b).as_deref()), (None, Some("Yellow-billed kite")));
        // The sweep over the whole catalog applies the line burst by burst.
        write_burst_species(&lib, c, &low, &Geo::none()).unwrap();
        // An event with no engine result at all (a found event not opened yet) is passed over.
        let found = lib.create_found_event(Path::new(r"\\nas\events\2019_Gambia"), "Gambia", day, day).unwrap();
        for i in 0..3 {
            let mut p = NewPhoto::new(
                found,
                PathBuf::from(format!(r"\\nas\events\2019_Gambia\G{i}.ARW")),
                &format!("G{i}.ARW"),
                1,
                0,
            );
            p.captured_ms = Some(i * 100);
            lib.add_found_photo(&p, pickadee_library::Location::Event, None).unwrap();
        }
        lib.regroup_bursts(found).unwrap();
        assert_eq!(refresh_events(&lib, &[found], &none, &Geo::none()).unwrap(), 0);
        let library = std::sync::Mutex::new(lib);
        assert_eq!(refresh_species(&library, &none, &Geo::none()).unwrap(), 2, "no line: the second burst's names go");
        assert_eq!(refresh_species(&library, &none, &Geo::none()).unwrap(), 0, "and only once");
    }

    /// Chinese egret (0), Great egret (1), Little egret (2), Pacific reef heron (3, listed
    /// nowhere): France lists 1 and 2, China 0, 1 and 2. Bois Clair is a place in France.
    fn egret_geo() -> Geo {
        use pickadee_engine::places::Places;
        use pickadee_engine::region::{Country, Regions};
        let row = |genus: &str, species: &str, common: &str| {
            ["Animalia", "Chordata", "Aves", "Pelecaniformes", "Ardeidae", genus, species, common].map(String::from)
        };
        let taxa = vec![
            row("Egretta", "eulophotes", "Chinese egret"),
            row("Ardea", "alba", "Great egret"),
            row("Egretta", "garzetta", "Little egret"),
            row("Egretta", "sacra", "Pacific reef heron"),
        ];
        let c = |code: &str, name: &str, taxa: &[u32]| Country {
            code: code.into(),
            name: name.into(),
            taxa: taxa.to_vec(),
            counts: vec![],
        };
        let regions = Regions::new(taxa, vec![c("FR", "France", &[1, 2]), c("CN", "China", &[0, 1, 2])]).unwrap();
        let places = Places::new(
            std::collections::HashMap::new(),
            [("boisclair".to_string(), ("FR".to_string(), 4230))].into_iter().collect(),
            vec![],
        );
        Geo { regions: Some(regions), places: Some(places), ..Geo::none() }
    }

    /// A photo's facts naming Chinese egret (0.70), Great egret (0.25) and Little egret (0.04),
    /// the taxa of `egret_geo`.
    fn egret_facts() -> Facts {
        use pickadee_engine::species::{Candidate, Guess};
        let guess = |name: &str, scientific: &str, p: f64| Guess {
            name: name.into(),
            scientific: scientific.into(),
            family: "Ardeidae".into(),
            order: "Pelecaniformes".into(),
            class: "Aves".into(),
            p,
            names: None,
        };
        Facts {
            species_model: Some("bioclip-2".into()),
            species: vec![
                guess("Chinese egret", "Egretta eulophotes", 0.70),
                guess("Great egret", "Ardea alba", 0.25),
                guess("Little egret", "Egretta garzetta", 0.04),
            ],
            species_taxa: vec![Candidate(0, 0.70), Candidate(1, 0.25), Candidate(2, 0.04)],
            ..Facts::default()
        }
    }

    #[test]
    fn an_events_region_names_its_species() {
        let lib = Library::open_in_memory().unwrap();
        let geo = egret_geo();
        let t = Thresholds { source: "test".into(), checks: vec![], species_min: Some(0.5), choice: Default::default() };
        let day = chrono::NaiveDate::from_ymd_opt(2026, 9, 25).unwrap();
        let json = serde_json::to_string(&egret_facts()).unwrap();
        // One burst per event, each photo with the same facts.
        let burst = |name: &str, folder: &str, n: usize| {
            let event = lib.create_event(name, Path::new(folder), day, day).unwrap();
            let photos: Vec<PhotoId> = (0..n)
                .map(|i| {
                    let file = format!("DSC0000{i}.ARW");
                    let mut p = NewPhoto::new(event, PathBuf::from(format!(r"{folder}\{file}")), &file, 1, 2);
                    (p.captured_ms, p.focal_mm) = (Some(i as i64 * 100), Some(600.0));
                    let id = lib.add_photo(&p).unwrap();
                    lib.save_engine_result(id, pickadee_engine::ENGINE, &EngineResult::Done(json.clone()), None).unwrap();
                    id
                })
                .collect();
            lib.regroup_bursts(event).unwrap();
            assert_eq!(lib.bursts(event).unwrap().len(), 1);
            (event, photos)
        };
        let species = |p: PhotoId| lib.decision(p).unwrap().species;

        // 1. Nothing names the region: the plain names.
        let (somewhere, s) = burst("Somewhere", r"D:\s", 2);
        assert_eq!(write_burst_species(&lib, s[0], &t, &geo).unwrap(), 2);
        assert_eq!(species(s[0]).as_deref(), Some("Chinese egret"));
        assert_eq!(geo.event_region(&lib, somewhere).unwrap().source, "none");

        // 2. Bois Clair is in France, where the Chinese egret isn't seen. The user named the third
        // photo by hand.
        let (garden, b) = burst("BoisClairGarden", r"D:\b", 3);
        lib.decide(b[2], Change::Species(Some("Little egret".into())), Source::User).unwrap();
        assert_eq!(write_burst_species(&lib, b[0], &t, &geo).unwrap(), 2);
        assert_eq!((species(b[0]).as_deref(), species(b[1]).as_deref()), (Some("Great egret"), Some("Great egret")));
        let region = geo.event_region(&lib, garden).unwrap();
        assert_eq!(
            region,
            crate::geo::EventRegion {
                codes: vec!["FR".into()],
                source: "name".into(),
                why: Some("\"Bois Clair\" in the name".into()),
                rule: Some("place".into())
            }
        );
        assert_eq!(event_card(&lib, garden, &geo).unwrap().region, region);
        let a = assess_event_with(&lib, garden, &t, &geo, None).unwrap();
        assert_eq!(a[0].assessment.as_ref().unwrap().species[0].name, "Great egret", "the suggestions too");

        // 3. No region, by choice: the plain names again.
        assert_eq!(set_region_with(&lib, garden, Some(&[]), &t, &geo).unwrap(), 2);
        assert_eq!(species(b[0]).as_deref(), Some("Chinese egret"));
        assert_eq!(geo.event_region(&lib, garden).unwrap().source, "you");

        // 4. Back to the guess from the name.
        assert_eq!(set_region_with(&lib, garden, None, &t, &geo).unwrap(), 2);
        assert_eq!(species(b[1]).as_deref(), Some("Great egret"));

        // 5. A country without a species list is refused.
        assert!(set_region_with(&lib, garden, Some(&["XX".into()]), &t, &geo).is_err());
        assert_eq!(geo.event_region(&lib, garden).unwrap().source, "name", "nothing was saved");

        // 6. The user's own name stays through all of this, and the other event never moved.
        assert_eq!(species(b[2]).as_deref(), Some("Little egret"));
        assert_eq!(species(s[1]).as_deref(), Some("Chinese egret"));
    }

    /// The sweep at engine start works an event's region out once, not for each burst:
    /// every burst is still named by its own event's region, also right after the sweep itself
    /// wrote a keyword, and a region changed since is followed by the next sweep.
    #[test]
    fn the_sweep_names_each_events_bursts_by_that_events_region() {
        let lib = Library::open_in_memory().unwrap();
        let geo = egret_geo();
        let t = Thresholds { source: "test".into(), checks: vec![], species_min: Some(0.5), choice: Default::default() };
        let day = chrono::NaiveDate::from_ymd_opt(2026, 9, 25).unwrap();
        let json = serde_json::to_string(&egret_facts()).unwrap();
        // Two bursts of two frames per event, ten minutes apart.
        let event_of = |name: &str, folder: &str| {
            let event = lib.create_event(name, Path::new(folder), day, day).unwrap();
            let photos: Vec<PhotoId> = (0..4i64)
                .map(|i| {
                    let file = format!("DSC0000{i}.ARW");
                    let mut p = NewPhoto::new(event, PathBuf::from(format!(r"{folder}\{file}")), &file, 1, 2);
                    (p.captured_ms, p.focal_mm) = (Some(i * 100 + (i / 2) * 600_000), Some(600.0));
                    let id = lib.add_photo(&p).unwrap();
                    lib.save_engine_result(id, pickadee_engine::ENGINE, &EngineResult::Done(json.clone()), None).unwrap();
                    id
                })
                .collect();
            lib.regroup_bursts(event).unwrap();
            assert_eq!(lib.bursts(event).unwrap().len(), 2);
            (event, photos)
        };
        // Bois Clair is in France, between two events no rule places.
        let (_, s) = event_of("Somewhere", r"D:\s");
        let (garden, b) = event_of("BoisClairGarden", r"D:\b");
        let (_, z) = event_of("Elsewhere", r"D:\z");
        let library = std::sync::Mutex::new(lib);
        let names = |photos: &[PhotoId]| -> Vec<Option<String>> {
            let lib = library.lock().unwrap();
            photos.iter().map(|p| lib.decision(*p).unwrap().species).collect()
        };
        let all = |name: &str| vec![Some(name.to_string()); 4];

        assert_eq!(refresh_species(&library, &t, &geo).unwrap(), 12);
        assert_eq!(names(&s), all("Chinese egret"));
        assert_eq!(names(&b), all("Great egret"), "France has no Chinese egret");
        assert_eq!(names(&z), all("Chinese egret"), "France's list isn't carried to the next event");
        assert_eq!(refresh_species(&library, &t, &geo).unwrap(), 0, "and only once");

        library.lock().unwrap().set_event_region(garden, Some(&["CN".to_string()])).unwrap();
        assert_eq!(refresh_species(&library, &t, &geo).unwrap(), 4);
        assert_eq!(names(&b), all("Chinese egret"), "China has it");

        // An event is passed over while nothing its keywords come from changed. To see
        // it, a keyword is taken off as the engine would (so not "by hand"), which the sweep
        // would put back if it looked.
        let off = |p: PhotoId| {
            library.lock().unwrap().decide(p, Change::Species(None), Source::Engine).unwrap();
        };
        off(s[0]);
        assert_eq!(refresh_species(&library, &t, &geo).unwrap(), 0, "passed over");
        assert_eq!(names(&s)[0], None);
        // One of its results is written again: the event is looked at, and only that one.
        off(z[0]);
        let again = EngineResult::Done(json.clone());
        library.lock().unwrap().save_engine_result(s[3], pickadee_engine::ENGINE, &again, None).unwrap();
        assert_eq!(refresh_species(&library, &t, &geo).unwrap(), 1);
        assert_eq!((names(&s), names(&z)[0].clone()), (all("Chinese egret"), None));
        // Another line: every event is looked at again.
        let low = Thresholds { species_min: Some(0.4), ..t.clone() };
        assert_eq!(refresh_species(&library, &low, &geo).unwrap(), 1);
        assert_eq!(names(&z), all("Chinese egret"));
        // Other species files (their sizes and times): the same.
        off(b[0]);
        let other = Geo { stamp: "regions.json:1:2".into(), ..egret_geo() };
        assert_eq!(refresh_species(&library, &low, &other).unwrap(), 1);
    }

    #[test]
    fn the_catalog_counts_what_is_written_through_it() {
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 9, 25).unwrap();
        let before = lib.changes();
        lib.events().unwrap();
        assert_eq!(lib.changes(), before, "a read is no change");
        let event = lib.create_event("Egrets", Path::new(r"D:\e"), day, day).unwrap();
        let made = lib.changes();
        assert!(made > before);
        lib.set_event_region(event, Some(&["FR".to_string()])).unwrap();
        assert!(lib.changes() > made, "a region is one");
    }

    #[test]
    fn an_assessment_names_species_in_french_and_chinese() {
        use pickadee_engine::names::Names;
        let chinese = Names {
            fr: Some("Aigrette de Chine".into()),
            zh: Some("黄嘴白鹭".into()),
            pinyin: Some("huáng zuǐ bái lù".into()),
        };
        let table = NameTable::new([("Chinese egret".to_string(), chinese.clone())].into_iter().collect());
        let geo = Geo { names: Some(table), ..egret_geo() };
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 9, 25).unwrap();
        let event = lib.create_event("Somewhere", Path::new(r"D:\s"), day, day).unwrap();
        let json = serde_json::to_string(&egret_facts()).unwrap();
        for i in 0..2 {
            let file = format!("DSC0000{i}.ARW");
            let mut p = NewPhoto::new(event, PathBuf::from(format!(r"D:\s\{file}")), &file, 1, 2);
            (p.captured_ms, p.focal_mm) = (Some(i * 100), Some(600.0));
            let id = lib.add_photo(&p).unwrap();
            lib.save_engine_result(id, pickadee_engine::ENGINE, &EngineResult::Done(json.clone()), None).unwrap();
        }
        lib.regroup_bursts(event).unwrap();
        let t = Thresholds { source: "test".into(), checks: vec![], species_min: Some(0.5), choice: Default::default() };

        let all = assess_event_with(&lib, event, &t, &geo, None).unwrap();
        assert_eq!(all.len(), 2);
        for a in &all {
            let species = &a.assessment.as_ref().unwrap().species;
            assert_eq!(species[0].name, "Chinese egret");
            assert_eq!(species[0].names.as_ref(), Some(&chinese), "the table's names, found ignoring case");
            assert_eq!(species[1].name, "Great egret");
            assert_eq!(species[1].names, None, "not in the table");
        }
        let plain = assess_event_with(&lib, event, &t, &Geo::none(), None).unwrap();
        assert_eq!(plain[0].assessment.as_ref().unwrap().species[0].names, None, "no table, no names");
        // The names are for display: the facts stored never hold them.
        let stored = lib.engine_result(PhotoId(all[0].photo), pickadee_engine::ENGINE).unwrap();
        assert!(matches!(stored, Some(EngineResult::Done(j)) if !j.contains("names")));
    }

    /// One event with a burst of three frames (a, b, c); b has the sharpest eye. The facts of the
    /// first `measured` frames are saved.
    fn burst_of_three(measured: usize) -> (Library, EventId, [PhotoId; 3]) {
        use pickadee_engine::subject::{Rule, Subject};
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("Egrets", Path::new(r"D:\e"), day, day).unwrap();
        let mut ids = vec![];
        // The second is the sharpest (the pick); the third is soft against it, which the `soft`
        // check rejects, so the burst has a frame in each pile besides the pick.
        for (i, (subject, eye)) in [(8.0, 4.0), (10.0, 5.0), (1.0, 0.5)].into_iter().enumerate() {
            let name = format!("DSC0000{i}.ARW");
            let mut p = NewPhoto::new(event, PathBuf::from(format!(r"D:\e\{name}")), &name, 1, 2);
            (p.captured_ms, p.focal_mm) = (Some(i as i64 * 100), Some(600.0));
            let id = lib.add_photo(&p).unwrap();
            if i < measured {
                let f = Facts {
                    detector: Some("det".into()),
                    subject: Some(Subject {
                        bbox: [0.2, 0.2, 0.6, 0.6],
                        score: 0.9,
                        class: "bird".into(),
                        rule: Rule::Af,
                    }),
                    af_used: true,
                    lap_subject: Some(subject),
                    lap_background: Some(subject / 4.0),
                    eye_model: Some("eyes".into()),
                    eye: Some((0.3, 0.3)),
                    lap_eye: Some(eye),
                    clipped_subject: Some(0.0),
                    level_subject: Some(0.2),
                    ..Facts::default()
                };
                let json = serde_json::to_string(&f).unwrap();
                lib.save_engine_result(id, pickadee_engine::ENGINE, &EngineResult::Done(json), None).unwrap();
            }
            ids.push(id);
        }
        lib.regroup_bursts(event).unwrap();
        assert_eq!(lib.bursts(event).unwrap().len(), 1, "one burst");
        (lib, event, [ids[0], ids[1], ids[2]])
    }

    /// An event as the screens read it: `burst_of_three` (two frames measured, the third failed)
    /// and three more photos, one with an eye mark, one crashed once with a keyword, one missing;
    /// stars, reasons, a step done. Another event removed from Pickadee, and one with no photo.
    fn screens_fixture() -> (Library, EventId) {
        let (lib, event, [a, _, c]) = burst_of_three(2);
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let mut more = vec![];
        for (i, ms) in [(3, 60_000), (4, 60_100), (5, 900_000)] {
            let name = format!("DSC0000{i}.ARW");
            let mut p = NewPhoto::new(event, PathBuf::from(format!(r"D:\e\{name}")), &name, 1, 2);
            (p.captured_ms, p.focal_mm) = (Some(ms), Some(600.0));
            more.push(lib.add_photo(&p).unwrap());
        }
        lib.regroup_bursts(event).unwrap();
        lib.decide(a, Change::Stars(5), Source::User).unwrap();
        lib.decide(c, Change::Reasons(vec![Reason::SoftEye]), Source::User).unwrap();
        lib.save_engine_result(c, pickadee_engine::ENGINE, &EngineResult::Failed("not a raw".into()), None).unwrap();
        lib.decide(more[0], Change::Eye(Some((0.4, 0.3))), Source::User).unwrap();
        lib.decide(more[1], Change::Species(Some("Little egret".into())), Source::User).unwrap();
        lib.engine_crashed(more[1], pickadee_engine::ENGINE).unwrap();
        lib.set_photo_missing(more[2], true).unwrap();
        lib.mark_step_done(event, Step::Import).unwrap();
        let other = lib.create_event("Kites", Path::new(r"D:\k"), day, day).unwrap();
        lib.add_photo(&NewPhoto::new(other, PathBuf::from(r"D:\k\K.ARW"), "K.ARW", 1, 2)).unwrap();
        lib.hide_event(other).unwrap();
        lib.create_event("Egrets", Path::new(r"D:\p"), day, day).unwrap();
        (lib, event)
    }

    #[test]
    fn the_screens_one_statement_reads_give_what_the_per_photo_reads_gave() {
        let (lib, event) = screens_fixture();
        // Cull's photos: a decision read per photo, as before.
        let one_by_one: Vec<PhotoSummary> =
            lib.photos(event).unwrap().iter().map(|p| summarize(&lib, p).unwrap()).collect();
        assert_eq!(photo_summaries(&lib, event).unwrap(), one_by_one);
        assert_eq!(one_by_one.len(), 5, "the missing photo is left out");
        // Its bursts: each photo's decision and capture time read alone, as before.
        let mut old = Vec::new();
        for b in lib.bursts(event).unwrap() {
            let verdicts: Vec<Verdict> = b.photos.iter().map(|p| lib.decision(*p).unwrap().verdict).collect();
            old.push(BurstSummary {
                id: b.id,
                position: b.position,
                photos: b.photos.iter().map(|p| p.0).collect(),
                decided: verdicts.iter().filter(|v| **v != Verdict::Undecided).count(),
                kept: verdicts.iter().filter(|v| **v == Verdict::Keep).count(),
                first_ms: b.photos.first().and_then(|p| lib.photo(*p).unwrap().captured_ms),
            });
        }
        assert_eq!(burst_summaries(&lib, event).unwrap(), old);
        // Its assessments: each burst from per-photo results, as before.
        let t = Thresholds::builtin();
        let old: Vec<PhotoAssessment> = lib
            .bursts(event)
            .unwrap()
            .iter()
            .flat_map(|b| assess_photos(&lib, &b.photos, &t, None, None, None).unwrap())
            .collect();
        assert_eq!(assess_event_with(&lib, event, &t, &Geo::none(), None).unwrap(), old);
        for status in ["done", "failed", "waiting"] {
            assert!(old.iter().any(|a| a.status == status), "the fixture has a {status} photo");
        }
        // Home: every card from the grouped reads, as each card alone gives it.
        let cards = home_cards(&lib, &Geo::none()).unwrap();
        let alone: Vec<EventCard> =
            lib.shown_events().unwrap().iter().map(|e| event_card(&lib, e.id, &Geo::none()).unwrap()).collect();
        assert_eq!(cards, alone);
        assert_eq!(cards.len(), 2, "the removed event has no card");
    }

    /// The screens' reads on a copy of the real catalog (the stage A target: 50 ms of queries for a
    /// 2,600-photo event, and for Home). Run with
    /// `$env:PICKADEE_PERF_CATALOG='D:\Pickadee\data\dev\perf\catalog.sqlite'`, then
    /// `cargo test -p pickadee-app --release -- --ignored time_the_screens_reads --nocapture`.
    /// Only a copy in a folder named `perf` is opened: opening it as Pickadee does may migrate it.
    #[test]
    #[ignore]
    fn time_the_screens_reads_on_a_copy() {
        use std::time::Instant;
        let Some(path) = std::env::var_os("PICKADEE_PERF_CATALOG").map(PathBuf::from) else {
            return eprintln!("PICKADEE_PERF_CATALOG is not set");
        };
        assert!(
            path.parent().is_some_and(|p| p.ends_with("perf")),
            "{} is not a copy in a perf folder",
            path.display()
        );
        // The writer first, as Pickadee opens them: it makes the copy's WAL files.
        let _writer = Library::open(&path).unwrap();
        let lib = Library::open_reader(&path).unwrap();
        let geo = Geo::load();
        let ms = |start: Instant| start.elapsed().as_secs_f64() * 1000.0;
        let start = Instant::now();
        let cards = home_cards(&lib, &geo).unwrap();
        let home = ms(start);
        let start = Instant::now();
        geo.event_regions(&lib).unwrap();
        let regions = ms(start);
        let start = Instant::now();
        lib.all_card_facts(pickadee_engine::ENGINE).unwrap();
        let facts = ms(start);
        eprintln!("home: {} cards in {home:.1} ms (regions {regions:.1} ms, card facts {facts:.1} ms)", cards.len());
        // The three newest events (the ones the stage opens at once), then the two biggest.
        let mut timed: Vec<&EventCard> = cards.iter().take(3).collect();
        let mut biggest: Vec<&EventCard> = cards.iter().skip(3).collect();
        biggest.sort_by_key(|c| std::cmp::Reverse(c.photos));
        timed.extend(biggest.into_iter().take(2));
        for c in timed {
            let e = EventId(c.id);
            let start = Instant::now();
            let n = photo_summaries(&lib, e).unwrap().len();
            let photos = ms(start);
            let start = Instant::now();
            burst_summaries(&lib, e).unwrap();
            let bursts = ms(start);
            let start = Instant::now();
            assess_event_with(&lib, e, &Thresholds::builtin(), &geo, None).unwrap();
            let assessed = ms(start);
            let start = Instant::now();
            crate::scenes::event_scenes(&lib, e).unwrap();
            let scenes = ms(start);
            eprintln!(
                "{} ({n} photos): photos {photos:.1} ms, bursts {bursts:.1} ms, assessments {assessed:.1} ms, scenes {scenes:.1} ms",
                c.name
            );
        }
    }

    #[test]
    fn a_burst_gives_every_frame_a_pile() {
        let (lib, event, [a, b, c]) = burst_of_three(3);
        let all = assess_event_with(&lib, event, &Thresholds::builtin(), &Geo::none(), None).unwrap();
        let of = |p: PhotoId| all.iter().find(|x| x.photo == p.0).unwrap().assessment.clone().unwrap();
        assert!(of(b).pick && of(b).pile == suggest::Pile::Keep);
        let x = of(a);
        assert_eq!((x.pick, x.pile, x.suggestion.stars), (false, suggest::Pile::Keep, 0), "not the pick, still kept");
        let x = of(c);
        assert_eq!((x.pile, x.suggestion.reasons), (suggest::Pile::Reject, vec!["soft".to_string()]));
    }

    /// The piles the screen would show for these photos.
    fn shown(lib: &Library, event: EventId, photos: &[PhotoId]) -> Vec<suggest::Pile> {
        let all = assess_event_with(lib, event, &Thresholds::builtin(), &Geo::none(), None).unwrap();
        photos
            .iter()
            .map(|p| {
                all.iter()
                    .find(|a| a.photo == p.0)
                    .and_then(|a| a.assessment.as_ref())
                    .map_or(suggest::Pile::Reject, |a| a.pile)
            })
            .collect()
    }

    fn enter(lib: &Library, event: EventId, photos: &[PhotoId]) -> anyhow::Result<Option<ActionId>> {
        accept_burst_with(lib, photos, &shown(lib, event, photos), &Thresholds::builtin(), &Geo::none(), None)
    }

    #[test]
    fn enter_decides_the_whole_burst_as_one_action() {
        let (lib, event, [a, b, c]) = burst_of_three(3);
        let action = enter(&lib, event, &[a, b, c]).unwrap().unwrap();
        assert_eq!(lib.action_photos(action).unwrap().len(), 3);
        assert_eq!(lib.action_source(action).unwrap(), Some(Source::AcceptedBurst));
        let d = lib.decision(b).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Keep, 0), "kept without stars");
        let d = lib.decision(a).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Keep, 0));
        let d = lib.decision(c).unwrap();
        assert_eq!((d.verdict, d.reasons), (Verdict::Reject, vec![Reason::Soft]));
        lib.undo(action).unwrap();
        assert!([a, b, c].iter().all(|p| lib.decision(*p).unwrap().verdict == Verdict::Undecided));

        // A frame decided by hand is left as it is.
        lib.decide(b, Change::Stars(2), Source::User).unwrap();
        let action = enter(&lib, event, &[a, b, c]).unwrap().unwrap();
        assert_eq!(lib.action_photos(action).unwrap(), vec![a, c]);
        assert_eq!(lib.decision(b).unwrap().stars, 2);
    }

    /// Space and Enter with Stars by sharpness on, then off, down to what the sidecar gets.
    #[test]
    fn accepting_gives_stars_only_with_stars_by_sharpness() {
        let (lib, event, [a, b, c]) = burst_of_three(3);
        let choice = suggest::Choice { keep_from: 0, stars_from: Some([50, 70, 90, 100]) };
        let on = Thresholds { choice, ..Thresholds::builtin() };
        let off = Thresholds::builtin();
        let piles = shown(&lib, event, &[a, b, c]);
        let burst = |t: &Thresholds| accept_burst_with(&lib, &[a, b, c], &piles, t, &Geo::none(), None).unwrap().unwrap();
        let space = |p: PhotoId, t: &Thresholds| accept_with(&lib, p, t, &Geo::none(), None).unwrap();
        let of = |p: PhotoId| lib.decision(p).map(|d| (d.verdict, d.stars)).unwrap();
        let rating = |p: PhotoId| pickadee_library::Fields::of(&lib.decision(p).unwrap()).rating;

        let action = burst(&on);
        assert_eq!([of(a), of(b), of(c)], [(Verdict::Keep, 3), (Verdict::Keep, 5), (Verdict::Reject, 0)]);
        lib.undo(action).unwrap();
        let action = burst(&off);
        assert_eq!([of(a), of(b), of(c)], [(Verdict::Keep, 0), (Verdict::Keep, 0), (Verdict::Reject, 0)]);
        assert_eq!([rating(a), rating(b), rating(c)], [0, 0, -1]);
        lib.undo(action).unwrap();

        space(b, &on).unwrap();
        assert_eq!(of(b), (Verdict::Keep, 5));
        assert!(space(b, &off).is_none(), "already kept: its stars stay");
        assert_eq!(of(b), (Verdict::Keep, 5));
        space(a, &off).unwrap();
        assert_eq!((of(a), rating(a)), ((Verdict::Keep, 0), 0));
    }

    #[test]
    fn enter_acts_on_one_burst_as_the_screen_showed_it() {
        let (lib, event, [a, b, c]) = burst_of_three(3);
        let right = shown(&lib, event, &[a, b, c]);
        let refused = |photos: &[PhotoId], piles: &[suggest::Pile]| {
            let e = accept_burst_with(&lib, photos, piles, &Thresholds::builtin(), &Geo::none(), None).unwrap_err();
            assert_eq!(e.to_string(), "This burst changed; look again before pressing Enter.");
        };
        refused(&[a, b], &right[..2]); // part of the burst
        refused(&[a, c, b], &right); // the piles are not those photos'
        refused(&[a, b, b], &right); // one photo twice, another left out
        refused(&[a, b, c], &right[..2]); // a pile missing
        let mut stale = right.clone();
        stale[1] = suggest::Pile::Reject; // the screen showed the pick in the Reject pile
        refused(&[a, b, c], &stale);
        assert!([a, b, c].iter().all(|p| lib.decision(*p).unwrap().verdict == Verdict::Undecided), "nothing decided");
        assert!(accept_burst_with(&lib, &[a, b, c], &right, &Thresholds::builtin(), &Geo::none(), None).unwrap().is_some());
    }

    #[test]
    fn enter_accepts_a_burst_in_the_order_its_frames_are_shown() {
        let (lib, event, [a, b, c]) = burst_of_three(3);
        // Sharpest eye first, as Cull shows them; the catalog has a, b, c.
        let action = enter(&lib, event, &[b, c, a]).unwrap().unwrap();
        assert_eq!(lib.action_photos(action).unwrap().len(), 3);
        let of = |p| lib.decision(p).unwrap();
        assert_eq!((of(a).verdict, of(a).stars), (Verdict::Keep, 0));
        assert_eq!((of(b).verdict, of(b).stars), (Verdict::Keep, 0));
        assert_eq!((of(c).verdict, of(c).reasons), (Verdict::Reject, vec![Reason::Soft]));
    }

    #[test]
    fn enter_checks_the_piles_of_undecided_frames_only() {
        let (lib, event, [a, b, c]) = burst_of_three(3);
        let mut tiles = shown(&lib, event, &[a, b, c]);
        // K on a Reject-pile frame: its tile now shows it in Keep.
        lib.decide(c, Change::Verdict(Verdict::Keep), Source::User).unwrap();
        tiles[2] = suggest::Pile::Keep;
        let action = accept_burst_with(&lib, &[a, b, c], &tiles, &Thresholds::builtin(), &Geo::none(), None).unwrap().unwrap();
        assert_eq!(lib.action_photos(action).unwrap(), vec![a, b], "only the undecided frames change");
        assert_eq!(lib.decision(c).unwrap().verdict, Verdict::Keep);
        // A stale pile on an undecided frame is still refused.
        lib.undo(action).unwrap();
        tiles[0] = suggest::Pile::Reject;
        let e = accept_burst_with(&lib, &[a, b, c], &tiles, &Thresholds::builtin(), &Geo::none(), None).unwrap_err();
        assert!(e.to_string().contains("This burst changed"), "{e}");
    }

    #[test]
    fn enter_skips_a_frame_whose_facts_failed() {
        let (lib, event, [a, b, c]) = burst_of_three(3);
        lib.save_engine_result(c, pickadee_engine::ENGINE, &EngineResult::Failed("boom".into()), None).unwrap();
        let action = enter(&lib, event, &[a, b, c]).unwrap().unwrap();
        assert_eq!(lib.action_photos(action).unwrap(), vec![a, b]);
        assert_eq!(lib.decision(c).unwrap().verdict, Verdict::Undecided);
    }

    #[test]
    fn enter_waits_for_the_engine() {
        let (lib, event, [a, b, c]) = burst_of_three(2);
        let e = enter(&lib, event, &[a, b, c]).unwrap_err();
        assert!(e.to_string().contains("still being measured"), "{e}");
        assert!([a, b, c].iter().all(|p| lib.decision(*p).unwrap().verdict == Verdict::Undecided));
    }

    #[test]
    fn an_older_versions_result_shows_until_the_new_one_comes() {
        let (lib, event, [a, b, c]) = burst_of_three(2);
        let old = lib.engine_result(a, pickadee_engine::ENGINE).unwrap().unwrap();
        lib.save_engine_result(c, "facts-0", &old, None).unwrap();
        let all = assess_event_with(&lib, event, &Thresholds::builtin(), &Geo::none(), None).unwrap();
        assert!(all.iter().all(|p| p.status == "done" && p.assessment.is_some()));
        assert!(crate::lifelist::facts(&lib, c).unwrap().is_some());
        // The keyword is only rewritten from results that are all the current version's.
        lib.decide(a, Change::Species(Some("Little egret".into())), Source::Engine).unwrap();
        assert_eq!(write_burst_species(&lib, a, &Thresholds::builtin(), &Geo::none()).unwrap(), 0);
        assert_eq!(lib.decision(a).unwrap().species.as_deref(), Some("Little egret"));
        let action = enter(&lib, event, &[a, b, c]).unwrap().unwrap();
        assert_eq!(lib.action_photos(action).unwrap(), vec![a, b, c], "Enter takes what the screen shows");
    }

    #[test]
    fn space_waits_for_the_engine() {
        let (lib, _, [a, b, c]) = burst_of_three(2);
        for p in [a, b] {
            let e = accept_with(&lib, p, &Thresholds::builtin(), &Geo::none(), None).unwrap_err();
            assert_eq!(e.to_string(), MEASURING);
        }
        assert!([a, b, c].iter().all(|p| lib.decision(*p).unwrap().verdict == Verdict::Undecided));
    }

    #[test]
    fn the_page_names_the_piles_keep_and_reject() {
        let piles: Vec<suggest::Pile> = serde_json::from_str(r#"["keep","reject"]"#).unwrap();
        assert_eq!(piles, vec![suggest::Pile::Keep, suggest::Pile::Reject]);
        assert!(serde_json::from_str::<suggest::Pile>(r#""maybe""#).is_err());
    }

    #[test]
    fn undo_and_redo_bring_back_every_photo_of_an_action() {
        let (lib, event, [a, b, c]) = burst_of_three(3);
        let history = Mutex::new(History::default());
        remember(&history, event, enter(&lib, event, &[a, b, c]).unwrap());
        let library = Mutex::new(lib);
        let undone = undo_in(&history, &library, event).unwrap();
        assert_eq!(undone.iter().map(|s| s.id).collect::<Vec<_>>(), vec![a.0, b.0, c.0], "the first changed first");
        assert!(undone.iter().all(|s| s.verdict == "undecided"));
        let redone = undo_summary(redo_in(&history, &library, event).unwrap());
        assert_eq!(
            redone,
            vec![(a.0, "keep".into(), 0), (b.0, "keep".into(), 0), (c.0, "reject".into(), 0)],
            "every photo of the action is back"
        );
    }

    fn undo_summary(list: Vec<PhotoSummary>) -> Vec<(i64, String, u8)> {
        list.into_iter().map(|s| (s.id, s.verdict, s.stars)).collect()
    }

    /// An event with `n` undecided photos (no burst, no facts).
    fn event_of(n: usize) -> (Library, EventId, Vec<PhotoId>) {
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("Egrets", Path::new(r"D:\e"), day, day).unwrap();
        let ids = (0..n)
            .map(|i| {
                let name = format!("DSC1000{i}.ARW");
                lib.add_photo(&NewPhoto::new(event, PathBuf::from(format!(r"D:\e\{name}")), &name, 1, 2)).unwrap()
            })
            .collect();
        (lib, event, ids)
    }

    fn verdicts(library: &Mutex<Library>, photos: &[PhotoId]) -> Vec<String> {
        let lib = library.lock().unwrap();
        photos.iter().map(|p| lib.decision(*p).unwrap().verdict.as_str().to_string()).collect()
    }

    #[test]
    fn x_on_a_selection_is_one_action_that_one_undo_takes_back() {
        let (lib, event, ids) = event_of(5);
        let x: Vec<(PhotoId, Change)> = ids.iter().map(|p| (*p, Change::Reasons(vec![Reason::NotPicked]))).collect();
        let done = decide_photos_with(&lib, &x).unwrap();
        let (on, action) = done.unwrap();
        assert_eq!(on, event);
        assert_eq!(lib.action_photos(action).unwrap(), ids, "one action for the five");
        assert_eq!(lib.action_source(action).unwrap(), Some(Source::User), "a hand decision, as a single K or X");
        assert!(lib.verdict_set_by_hand(ids[0]).unwrap());
        let history = Mutex::new(History::default());
        remember_on(&history, done);
        let library = Mutex::new(lib);
        assert_eq!(verdicts(&library, &ids), vec!["reject"; 5]);

        let undone = undo_in(&history, &library, event).unwrap();
        assert_eq!(undone.iter().map(|s| s.id).collect::<Vec<_>>(), ids.iter().map(|p| p.0).collect::<Vec<_>>());
        assert_eq!(verdicts(&library, &ids), vec!["undecided"; 5], "one Ctrl+Z brings back all five");
        assert!(undo_in(&history, &library, event).unwrap().is_empty(), "nothing else to undo");
        let redone = redo_in(&history, &library, event).unwrap();
        assert_eq!(redone.len(), 5);
        assert!(
            redone.iter().all(|s| s.verdict == "reject" && s.reasons == ["not-picked"]),
            "one Ctrl+Shift+Z: all five"
        );
    }

    #[test]
    fn group_and_single_decisions_undo_last_first() {
        let (lib, event, ids) = event_of(4);
        let history = Mutex::new(History::default());
        remember(&history, event, lib.decide(ids[0], Change::Stars(3), Source::User).unwrap());
        let keep: Vec<(PhotoId, Change)> = ids[1..].iter().map(|p| (*p, Change::Verdict(Verdict::Keep))).collect();
        remember_on(&history, decide_photos_with(&lib, &keep).unwrap());
        remember(&history, event, lib.decide(ids[3], Change::Reasons(vec![Reason::Soft]), Source::User).unwrap());
        let library = Mutex::new(lib);
        assert_eq!(verdicts(&library, &ids), vec!["keep", "keep", "keep", "reject"]);

        assert_eq!(undo_in(&history, &library, event).unwrap().len(), 1, "the single X after the group");
        assert_eq!(verdicts(&library, &ids), vec!["keep", "keep", "keep", "keep"]);
        assert_eq!(undo_in(&history, &library, event).unwrap().len(), 3, "the group, whole");
        assert_eq!(verdicts(&library, &ids), vec!["keep", "undecided", "undecided", "undecided"]);
        assert_eq!(undo_in(&history, &library, event).unwrap().len(), 1, "the single before it");
        assert_eq!(verdicts(&library, &ids), vec!["undecided"; 4]);
        assert_eq!(redo_in(&history, &library, event).unwrap().len(), 1);
        assert_eq!(redo_in(&history, &library, event).unwrap().len(), 3);
        assert_eq!(verdicts(&library, &ids), vec!["keep"; 4], "the group kept the last one too");
        assert_eq!(redo_in(&history, &library, event).unwrap().len(), 1, "then the single X");
        assert_eq!(verdicts(&library, &ids), vec!["keep", "keep", "keep", "reject"]);
    }

    #[test]
    fn a_refused_group_writes_nothing() {
        let (lib, _, ids) = event_of(2);
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 24).unwrap();
        let other = lib.create_event("Kites", Path::new(r"D:\k"), day, day).unwrap();
        let kite = lib.add_photo(&NewPhoto::new(other, PathBuf::from(r"D:\k\K.ARW"), "K.ARW", 1, 2)).unwrap();
        let keep = |p: PhotoId| (p, Change::Verdict(Verdict::Keep));
        let e = decide_photos_with(&lib, &[keep(ids[0]), keep(kite), keep(ids[1])]).unwrap_err();
        assert_eq!(e.to_string(), ONE_EVENT);
        assert!(decide_photos_with(&lib, &[keep(ids[0]), keep(PhotoId(9999))]).is_err(), "an unknown photo");
        for p in [ids[0], ids[1], kite] {
            assert_eq!(lib.decision(p).unwrap().verdict, Verdict::Undecided, "nothing decided");
            assert_eq!(lib.last_verdict_change(p).unwrap(), None, "nothing logged");
        }
        assert_eq!(decide_photos_with(&lib, &[]).unwrap(), None, "no photo: no action");
        assert_eq!(decide_photos_with(&lib, &[(kite, Change::Clear)]).unwrap(), None, "nothing changed: no action");
    }

    #[test]
    fn restoring_a_group_is_one_action_and_all_or_nothing() {
        let (lib, event, ids) = event_of(4);
        for p in &ids {
            lib.decide(*p, Change::Reasons(vec![Reason::NotPicked]), Source::User).unwrap();
        }
        let history = Mutex::new(History::default());
        // One already moved to a rejects folder: its files come back with `restore`, on its own.
        lib.relocate_photo(ids[3], Path::new(r"D:\e\_Rejects\DSC10003.ARW"), pickadee_library::Location::Rejects).unwrap();
        let e = restore_group_with(&lib, &ids, Verdict::Undecided).unwrap_err();
        assert!(e.to_string().contains("is in a rejects folder"), "{e}");
        lib.decide(ids[2], Change::Stars(4), Source::User).unwrap();
        let e = restore_group_with(&lib, &ids[..3], Verdict::Undecided).unwrap_err();
        assert!(e.to_string().contains("no longer a reject"), "{e}");
        assert!(restore_group_with(&lib, &ids[..2], Verdict::Reject).is_err());
        assert!(ids[..2].iter().all(|p| lib.decision(*p).unwrap().verdict == Verdict::Reject), "nothing restored");

        let done = restore_group_with(&lib, &ids[..2], Verdict::Undecided).unwrap();
        let (_, action) = done.unwrap();
        assert_eq!(lib.action_photos(action).unwrap(), ids[..2].to_vec(), "one action for the group");
        remember_on(&history, done);
        let library = Mutex::new(lib);
        assert_eq!(verdicts(&library, &ids[..2]), vec!["undecided"; 2]);
        assert_eq!(undo_in(&history, &library, event).unwrap().len(), 2, "one Ctrl+Z");
        let lib = library.lock().unwrap();
        for p in &ids[..2] {
            let d = lib.decision(*p).unwrap();
            assert_eq!(
                (d.verdict, d.reasons),
                (Verdict::Reject, vec![Reason::NotPicked]),
                "rejects again, with their reason"
            );
        }
    }

    #[test]
    fn space_on_a_doubted_pick_keeps_it_without_stars() {
        use pickadee_engine::suggest::Threshold;
        let (lib, event, [_, b, _]) = burst_of_three(3);
        // Every frame is found (1.0); the line doubts anything under 1.5.
        let t = Thresholds {
            source: "test".into(),
            checks: vec![Threshold { check: "subject_found".into(), reject_below: 0.0, unsure_below: 1.5, keepers: 1 }],
            species_min: None,
            choice: Default::default(),
        };
        let all = assess_event_with(&lib, event, &t, &Geo::none(), None).unwrap();
        let pick = all.iter().find(|x| x.photo == b.0).unwrap().assessment.as_ref().unwrap();
        assert_eq!((pick.pick, pick.suggestion.verdict), (true, suggest::Verdict::Unsure));
        accept_with(&lib, b, &t, &Geo::none(), None).unwrap().unwrap();
        let d = lib.decision(b).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Keep, 0));
    }

    #[test]
    fn space_keeps_a_doubted_frame_in_the_keep_pile() {
        use pickadee_engine::subject::{Rule, Subject};
        use pickadee_engine::suggest::Threshold;
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("Egrets", Path::new(r"D:\e"), day, day).unwrap();
        let p = lib.add_photo(&NewPhoto::new(event, PathBuf::from(r"D:\e\A.ARW"), "A.ARW", 1, 2)).unwrap();
        lib.regroup_bursts(event).unwrap();
        let f = Facts {
            detector: Some("det".into()),
            subject: Some(Subject { bbox: [0.2, 0.2, 0.6, 0.6], score: 0.9, class: "bird".into(), rule: Rule::Af }),
            ..Facts::default()
        };
        let json = serde_json::to_string(&f).unwrap();
        lib.save_engine_result(p, pickadee_engine::ENGINE, &EngineResult::Done(json), None).unwrap();
        // The animal is found (1.0), and the line doubts anything under 1.5.
        let t = Thresholds {
            source: "test".into(),
            checks: vec![Threshold { check: "subject_found".into(), reject_below: 0.0, unsure_below: 1.5, keepers: 1 }],
            species_min: None,
            choice: Default::default(),
        };
        let all = assess_event_with(&lib, event, &t, &Geo::none(), None).unwrap();
        let a = all[0].assessment.as_ref().unwrap();
        assert_eq!((a.suggestion.verdict, a.pile), (suggest::Verdict::Unsure, suggest::Pile::Keep));
        accept_with(&lib, p, &t, &Geo::none(), None).unwrap().unwrap();
        let d = lib.decision(p).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Keep, 0));
    }

    #[test]
    fn clearing_the_eye_is_one_more_action() {
        let (lib, _, [a, ..]) = burst_of_three(3);
        let marked = lib.decide(a, Change::Eye(Some((0.4, 0.4))), Source::User).unwrap().unwrap();
        assert!(lib.decision(a).unwrap().eye.is_some());
        let cleared = lib.decide(a, Change::Eye(None), Source::User).unwrap().unwrap();
        assert_ne!(marked, cleared);
        assert_eq!(lib.decision(a).unwrap().eye, None);
        assert!(lib.engine_result(a, pickadee_engine::ENGINE).unwrap().is_none(), "measured again");
        lib.undo(cleared).unwrap();
        assert_eq!(lib.decision(a).unwrap().eye, Some((0.4, 0.4)));
    }

    #[test]
    fn the_counts_say_where_the_piles_were_overruled() {
        let (lib, event, [_, b, c]) = burst_of_three(3);
        let count = || cull_stats_for(&lib, event, 5, &Thresholds::builtin(), &Geo::none(), None).unwrap();
        assert_eq!(count(), CullStats { frames: 3, looked: 5, rescued: 0, demoted: 0 });
        lib.decide(c, Change::Verdict(Verdict::Keep), Source::User).unwrap();
        assert_eq!(count(), CullStats { frames: 3, looked: 5, rescued: 1, demoted: 0 }, "kept from the Reject pile");
        lib.decide(b, Change::Verdict(Verdict::Reject), Source::User).unwrap();
        assert_eq!(count(), CullStats { frames: 3, looked: 5, rescued: 1, demoted: 1 }, "rejected from the Keep pile");
        lib.save_cull_stats(event, count()).unwrap();
    }

    #[test]
    fn only_the_users_own_key_counts_against_the_piles() {
        let (lib, event, [a, b, c]) = burst_of_three(3);
        let count = || cull_stats_for(&lib, event, 0, &Thresholds::builtin(), &Geo::none(), None).unwrap();
        // A keep from a sidecar already there, a reject by a folder move and a keep that was
        // accepted are not the user's call against the piles.
        lib.decide(a, Change::Verdict(Verdict::Keep), Source::Found).unwrap();
        lib.decide(b, Change::Verdict(Verdict::Reject), Source::Folder).unwrap();
        lib.decide(c, Change::Verdict(Verdict::Keep), Source::AcceptedSuggestion).unwrap();
        assert_eq!((count().rescued, count().demoted), (0, 0));
        lib.undo(lib.last_verdict_change(c).unwrap().unwrap().0).unwrap();
        lib.decide(c, Change::Verdict(Verdict::Keep), Source::AcceptedBurst).unwrap();
        assert_eq!((count().rescued, count().demoted), (0, 0));
        // The user's own hand on a frame does.
        // Re-rating a keeper is not a move between piles.
        lib.decide(a, Change::Stars(3), Source::User).unwrap();
        assert_eq!((count().rescued, count().demoted), (0, 0), "stars only");
        lib.decide(c, Change::Verdict(Verdict::Undecided), Source::User).unwrap();
        lib.decide(c, Change::Verdict(Verdict::Keep), Source::User).unwrap();
        assert_eq!((count().rescued, count().demoted), (1, 0), "a hand K on a Reject-pile frame");
    }

    #[test]
    fn the_ranker_picks_the_frame_once_its_gate_is_passed() {
        // Four events of six bursts: the user kept the largest subject, never the sharpest.
        let lib = Library::open_in_memory().unwrap();
        let (events, bursts) = crate::ranker::tests::culled(&lib, 4, 6);
        let model = crate::ranker::tests::trained();
        let t = Thresholds { source: "test".into(), checks: vec![], species_min: None, choice: Default::default() };
        let suggested = |ranker: Option<&pickadee_rank::Model>| -> Vec<(bool, String)> {
            let all = assess_event_with(&lib, events[0], &t, &Geo::none(), ranker).unwrap();
            bursts[0]
                .iter()
                .map(|p| {
                    let a = all.iter().find(|a| a.photo == p.0).unwrap().assessment.as_ref().unwrap();
                    (a.pick, a.suggestion.why[0].clone())
                })
                .collect()
        };
        let pick = |ranker| {
            let at = suggested(ranker).into_iter().enumerate().filter(|(_, s)| s.0).map(|(i, s)| (i, s.1));
            at.collect::<Vec<_>>()
        };
        let by_rule = vec![(2, "Sharpest subject in the burst".to_string())];
        // No eye in these frames: the fixed rule picks the sharpest subject.
        assert_eq!(pick(None), by_rule);
        let top_frame = vec![(1, pickadee_rank::model::TOP_FRAME.to_string())];
        assert_eq!(pick(Some(&model)), top_frame, "the ranker: the frame like those the user kept");
        let mut closed = model.clone();
        closed.eval.gate.passed = false;
        assert_eq!(pick(Some(&closed)), by_rule, "its gate closed: the fixed rule stays");

        // Accepting keeps it without stars, past the proven lead too.
        let top = bursts[0][1];
        lib.decide(top, Change::Clear, Source::User).unwrap();
        let action = accept_with(&lib, top, &t, &Geo::none(), Some(&model)).unwrap().unwrap();
        assert_eq!(lib.action_source(action).unwrap(), Some(Source::AcceptedSuggestion));
        assert_eq!((lib.decision(top).unwrap().verdict, lib.decision(top).unwrap().stars), (Verdict::Keep, 0));
        let mut ahead = model.clone();
        ahead.eval.five_star = Some(pickadee_rank::FiveStar { margin: 0.6, picks: 10, right: 9 });
        assert_eq!(pick(Some(&ahead)), vec![(1, pickadee_rank::model::TOP_FRAME_AHEAD.to_string())]);
        assert!(accept_with(&lib, top, &t, &Geo::none(), Some(&ahead)).unwrap().is_none(), "nothing more to give it");
        // The sharpest frame isn't the ranker's pick: accepting it still keeps it.
        accept_with(&lib, bursts[0][2], &t, &Geo::none(), Some(&model)).unwrap().unwrap();
        let d = lib.decision(bursts[0][2]).unwrap();
        assert_eq!((d.verdict, d.stars, d.reasons), (Verdict::Keep, 0, vec![]));
    }

    #[cfg(windows)]
    #[test]
    fn a_restore_whose_sidecar_stays_behind_is_refused_but_kept_and_undoable() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("Egrets", dir.path(), day, day).unwrap();
        let path = dir.path().join("DSC1.ARW");
        std::fs::write(&path, b"raw").unwrap();
        std::fs::write(dir.path().join("DSC1.xmp"), "<x/>").unwrap();
        let photo = lib.add_photo(&NewPhoto::new(event, path.clone(), "DSC1.ARW", 3, 1)).unwrap();
        lib.decide(photo, Change::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.confirm_rejects(event).unwrap();
        let sidecar = dir.path().join(pickadee_library::REJECTS_DIR).join("DSC1.xmp");
        let handle = std::fs::OpenOptions::new().read(true).share_mode(0).open(&sidecar).unwrap();

        let history = Mutex::new(History::default());
        let p = lib.photo(photo).unwrap();
        let e = restore_in(&history, &lib, &p, Verdict::Keep).unwrap_err();
        assert!(e.starts_with("the photo is back, but these stayed behind") && e.contains("DSC1.xmp"), "{e}");
        assert_eq!(lib.decision(photo).unwrap().verdict, Verdict::Keep, "the verdict is given");
        assert_eq!(lib.photo(photo).unwrap().path, path, "the photo is back");
        drop(handle);

        let library = Mutex::new(lib);
        assert_eq!(undo_in(&history, &library, event).unwrap().len(), 1, "the restore is on the undo stack");
        assert_eq!(library.lock().unwrap().decision(photo).unwrap().verdict, Verdict::Reject);
    }
}

/// The event's files found unreadable, each with why: the rail and the piles mark them,
/// and can hide them, without asking for each file again.
#[tauri::command]
pub async fn unreadable_photos(app: tauri::AppHandle, event: i64) -> Result<Vec<(i64, String)>, String> {
    off_main(app, move |state| {
        let lib = state.reader.lock().unwrap();
        let found = lib.unreadable(pickadee_library::EventId(event), env!("CARGO_PKG_VERSION"))?;
        Ok(found.into_iter().map(|(p, why)| (p.0, why)).collect())
    })
    .await
}

/// The photo's small JPEG (share.rs) and its original. Made from its copy on this computer when there is
/// a good one: over Wi-Fi, reading the original again took over half the wait.
fn shared_of(state: &AppState, photo: i64) -> anyhow::Result<(Vec<u8>, std::path::PathBuf)> {
    let p = state.reader.lock().unwrap().photo(pickadee_library::PhotoId(photo))?;
    let copy = state.packs.local_raw(photo, &p.path, !state.storage.offline());
    let jpeg = match copy.and_then(|c| crate::share::jpeg(&c, p.orientation).ok()) {
        Some(jpeg) => jpeg,
        None => crate::share::jpeg(&p.path, p.orientation)?,
    };
    Ok((jpeg, p.path))
}

/// The photo as a 2048 px JPEG, base64, for the page to put on the clipboard.
#[tauri::command]
pub async fn share_jpeg(app: tauri::AppHandle, photo: i64) -> Result<String, String> {
    use base64::Engine as _;
    off_main(app, move |state| Ok(base64::engine::general_purpose::STANDARD.encode(shared_of(state, photo)?.0))).await
}

/// The same JPEG saved to a folder the user picks, under a free name. The file's name, or
/// None when the dialog is cancelled.
#[tauri::command]
pub async fn save_share_jpeg(app: tauri::AppHandle, photo: i64) -> Result<Option<String>, String> {
    #[cfg(windows)]
    let owner = app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map(|h| h.0 as isize);
    #[cfg(not(windows))]
    let owner: Option<isize> = None;
    off_main(app, move |state| {
        let Some(folder) = crate::export::pick_folder(owner)? else { return Ok(None) };
        let (bytes, path) = shared_of(state, photo)?;
        let to = crate::share::save(&folder, &path, &bytes)?;
        Ok(to.file_name().map(|n| n.to_string_lossy().into_owned()))
    })
    .await
}
