//! Hand-off as live lists (spec 2026-11-18): the keepers waiting for DxO and for Lightroom, worked
//! out from the catalog's decisions, the DNGs PureRAW left in the event folders and Lightroom's
//! synced library. Nothing is copied or moved.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use pickadee_library::handoff::{Keeper, Stage, dng_of, stage, stem};
use pickadee_library::lightroom::{Index, SchemaChanged};
use pickadee_library::{EventId, Photo, PhotoId};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::state::AppState;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tile {
    pub id: i64,
    pub name: String,
    pub iso: Option<u32>,
    pub dxo: String,
    pub stars: u8,
    /// The DNG's file name when PureRAW's output is back: Lightroom gets it instead of the ARW.
    pub dng: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub event: i64,
    pub title: String,
    pub day: String,
    pub photos: Vec<Tile>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub waiting_dxo: usize,
    pub back_from_dxo_today: usize,
    pub waiting_lightroom: usize,
    pub in_lightroom: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LightroomState {
    /// The lists know what's in Lightroom: its library was read now, or ("busy") earlier.
    pub found: bool,
    /// When the desktop app last wrote it (RFC 3339): "Lightroom last synced …".
    pub synced_at: Option<String>,
    /// Why it couldn't be read now (the reader's message).
    pub error: Option<String>,
    /// What's wrong, if anything: "missing" (no library file found, or the one set isn't there),
    /// "busy" (it wouldn't open now: the last good read stands in, when there is one), "changed"
    /// (Lightroom changed how it stores its library).
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lists {
    pub waiting_dxo: Vec<Group>,
    pub waiting_lightroom: Vec<Group>,
    pub counts: Counts,
    /// The keepers already in Lightroom, by photo id: Cull's grid tags them.
    pub in_lightroom_ids: Vec<i64>,
    /// The keepers Pickadee sent to a program with Export to, by photo id: the grid's Exported filter
    /// (those also in Lightroom or denoised show as that instead).
    pub exported_ids: Vec<i64>,
    pub lightroom: LightroomState,
    /// DNGs in event folders that match no keeper by name (spec §8).
    pub unplaced: Vec<String>,
    /// A folder couldn't be listed (the NAS is away): the DNGs are the last ones seen.
    pub nas_offline: bool,
}

/// Whether `found_at` (RFC 3339, stored in UTC) falls on `today`, a local date.
fn on_local_day(found_at: &str, today: chrono::NaiveDate) -> bool {
    chrono::DateTime::parse_from_rfc3339(found_at)
        .is_ok_and(|t| t.with_timezone(&chrono::Local).date_naive() == today)
}

/// Groups `keepers` by stage. `exported` is every photo sent with Export to (only keepers of it are
/// listed). `titles` gives each event's title and day; `today` is the local date.
pub fn lists(
    keepers: &[Keeper],
    dngs: &HashMap<PhotoId, (PathBuf, String)>,
    exported: &[PhotoId],
    lightroom: &Index,
    titles: &HashMap<EventId, (String, String)>,
    cutoff: u32,
    today: chrono::NaiveDate,
) -> Lists {
    let mut out = Lists::default();
    out.exported_ids = keepers.iter().filter(|k| exported.contains(&k.photo)).map(|k| k.photo.0).collect();
    let push = |groups: &mut Vec<Group>, k: &Keeper, t: Tile| {
        // Newest event first: the keepers come ordered by event id, which grows with each import.
        match groups.iter_mut().find(|g| g.event == k.event.0) {
            Some(g) => g.photos.push(t),
            None => {
                let (title, day) = titles.get(&k.event).cloned().unwrap_or_default();
                groups.insert(0, Group { event: k.event.0, title, day, photos: vec![t] });
            }
        }
    };
    for k in keepers {
        let dng = dngs.get(&k.photo);
        let dng_path = dng.map(|d| d.0.as_path());
        if dng.is_some_and(|d| on_local_day(&d.1, today)) {
            out.counts.back_from_dxo_today += 1;
        }
        let tile = Tile {
            id: k.photo.0,
            name: k.path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string(),
            iso: k.iso,
            dxo: k.dxo.as_str().to_string(),
            stars: k.stars,
            dng: dng_path.and_then(|p| p.file_name()).and_then(|n| n.to_str()).map(str::to_string),
        };
        match stage(k, dng_path, lightroom.has(k, dng_path), cutoff) {
            Stage::WaitingDxo => {
                out.counts.waiting_dxo += 1;
                push(&mut out.waiting_dxo, k, tile);
            }
            Stage::WaitingLightroom => {
                out.counts.waiting_lightroom += 1;
                push(&mut out.waiting_lightroom, k, tile);
            }
            Stage::InLightroom => {
                out.counts.in_lightroom += 1;
                out.in_lightroom_ids.push(k.photo.0);
            }
        }
    }
    out
}

/// The DNGs under `folder` (any depth, but not `_Rejects` nor the NAS's `@eaDir` and the like),
/// each with its file's modified time (RFC 3339, UTC): PureRAW writes into `denoised\` beside the
/// photos. Any error fails the whole walk, so a partial walk never replaces the event's DNGs.
pub fn walk_dngs(folder: &Path) -> std::io::Result<Vec<(PathBuf, String)>> {
    let mut out = Vec::new();
    let mut todo = vec![folder.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if entry.file_type()?.is_dir() {
                if !pickadee_library::is_rejects_dir(&name) && !name.starts_with(['.', '@', '#']) {
                    todo.push(path);
                }
            } else if pickadee_ingest::found::is_dxo_output(&name) && name.to_ascii_lowercase().ends_with(".dng") {
                let modified = entry.metadata()?.modified()?;
                out.push((path, chrono::DateTime::<chrono::Utc>::from(modified).to_rfc3339()));
            }
        }
    }
    Ok(out)
}

/// Each DNG (path, modified time) to its photo by name (`dng_of`), among `photos` (id, path) that
/// `same_shot` allows; when several photos' names fit (`X` and `X-2`), the one with the longest name,
/// then the one nearest the DNG (`camera` and `camera-2` can each hold a `DSC00001.ARW`, and PureRAW
/// writes beside the photo). The rest are unplaced.
pub fn place(
    dngs: &[(PathBuf, String)],
    photos: &[(PhotoId, &Path)],
    same_shot: &dyn Fn(PhotoId, &Path, &str) -> bool,
) -> (Vec<(PhotoId, PathBuf, String)>, Vec<PathBuf>) {
    let (mut placed, mut unplaced) = (Vec::new(), Vec::new());
    let stem_len = |p: &Path| p.file_name().and_then(|n| n.to_str()).map_or(0, |n| stem(n).len());
    let shared = |a: &Path, b: &Path| a.components().zip(b.components()).take_while(|(a, b)| a == b).count();
    for (d, modified) in dngs {
        let name = d.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let fits = |(id, p): &&(PhotoId, &Path)| dng_of(name, p) && same_shot(*id, d, modified);
        match photos.iter().filter(fits).max_by_key(|(_, p)| (stem_len(p), shared(p, d))) {
            Some((id, _)) => placed.push((*id, d.clone(), modified.clone())),
            None => unplaced.push(d.clone()),
        }
    }
    (placed, unplaced)
}

/// An event's DNGs placed on its photos: those `found` under its folder, and those in PureRAW's
/// output folder (`more`, from Settings) that are of its photos. That folder holds every event's
/// DNGs, so each must be the `same_shot` as its photo, and only the event folder's unplaced are
/// reported.
pub fn place_event(
    found: &[(PathBuf, String)],
    more: &[(PathBuf, String)],
    photos: &[(PhotoId, &Path)],
    same_shot: &dyn Fn(PhotoId, &Path, &str) -> bool,
) -> (Vec<(PhotoId, PathBuf, String)>, Vec<PathBuf>) {
    let (mut placed, unplaced) = place(found, photos, &|_, _, _| true);
    let more: Vec<_> = more.iter().filter(|(m, _)| !found.iter().any(|(f, _)| f == m)).cloned().collect();
    placed.extend(place(&more, photos, same_shot).0);
    (placed, unplaced)
}

/// Whether the DNG taken at `dng` (asked only when needed) can be of `photo`, whose name it has. A
/// name the camera gave comes back every 10,000 frames, so the capture time must agree to the second;
/// a photo an earlier Pickadee renamed holds its date and time in its name, which is enough.
fn is_same_shot(photo: &Photo, dng: impl FnOnce() -> Option<chrono::NaiveDateTime>) -> bool {
    let named = photo.path.file_name().and_then(|n| n.to_str()).map(stem);
    if named.is_some_and(|n| n != stem(&photo.original_name)) {
        return true;
    }
    let second = |t: chrono::NaiveDateTime| t.and_utc().timestamp();
    photo.captured.is_some_and(|c| dng().is_some_and(|d| second(d) == second(c)))
}

/// Capture times by DNG: its path and modified time.
type ShotTimes = HashMap<(PathBuf, String), Option<chrono::NaiveDateTime>>;

/// The capture time in a DNG's first 512 KB. Kept, as the lists are worked out every 2 minutes; a
/// file that can't be read now is asked again.
fn dng_shot_at(dng: &Path, modified: &str) -> Option<chrono::NaiveDateTime> {
    static KNOWN: Mutex<Option<ShotTimes>> = Mutex::new(None);
    let key = (dng.to_path_buf(), modified.to_string());
    if let Some(t) = KNOWN.lock().unwrap().get_or_insert_default().get(&key) {
        return *t;
    }
    let head = pickadee_raw::read_prefix(dng, pickadee_raw::HEAD_LEN).ok()?;
    let at = pickadee_raw::read_metadata_any(&head).ok().and_then(|m| m.capture).map(|c| c.local);
    KNOWN.lock().unwrap().get_or_insert_default().insert(key, at);
    at
}

/// Whether an event's folder is worth a walk (a walk on the NAS isn't free): some keeper needs DxO,
/// has no DNG yet, and isn't in Lightroom already.
pub fn needs_walk(
    keepers: &[&Keeper],
    dngs: &HashMap<PhotoId, (PathBuf, String)>,
    lightroom: &Index,
    cutoff: u32,
) -> bool {
    keepers.iter().any(|k| {
        pickadee_library::needs_dxo(k.iso, k.dxo, cutoff) && !dngs.contains_key(&k.photo) && !lightroom.has(k, None)
    })
}

/// When Lightroom last wrote its library: the later of the file's and its `-wal`'s modified times
/// (while Lightroom runs, its writes land in the `-wal`).
pub fn synced_at(file: &Path) -> Option<std::time::SystemTime> {
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let mut wal = file.as_os_str().to_owned();
    wal.push("-wal");
    modified(file).into_iter().chain(modified(Path::new(&wal))).max()
}

/// Lightroom's library as last read well, and when Lightroom had last synced it then.
pub type LastGood = Option<(Arc<Index>, Option<String>)>;

/// The last good read, for when Lightroom holds its file locked (it's syncing).
static LAST_GOOD: Mutex<LastGood> = Mutex::new(None);

/// What a read of Lightroom's library gives the lists. `read` is None when there's no file to
/// read, else the read with the file's sync time. A good read becomes `last`; a read that fails
/// for any reason but a changed schema falls back on `last` ("busy").
pub fn settle(read: Option<Result<(Index, Option<String>)>>, last: &mut LastGood) -> (Arc<Index>, LightroomState) {
    let problem = |p: &str| Some(p.to_string());
    match read {
        None => (Arc::default(), LightroomState { problem: problem("missing"), ..Default::default() }),
        Some(Ok((ix, synced_at))) => {
            let ix = Arc::new(ix);
            *last = Some((ix.clone(), synced_at.clone()));
            (ix, LightroomState { found: true, synced_at, error: None, problem: None })
        }
        Some(Err(e)) => {
            let error = Some(format!("{e:#}"));
            if e.downcast_ref::<SchemaChanged>().is_some() {
                return (Arc::default(), LightroomState { error, problem: problem("changed"), ..Default::default() });
            }
            match last {
                Some((ix, synced_at)) => {
                    (ix.clone(), LightroomState { found: true, synced_at: synced_at.clone(), error, problem: problem("busy") })
                }
                None => (Arc::default(), LightroomState { error, problem: problem("busy"), ..Default::default() }),
            }
        }
    }
}

fn read_lightroom(file: Option<PathBuf>) -> (Arc<Index>, LightroomState) {
    let read = file.filter(|f| f.is_file()).map(|f| {
        Index::read(&f).map(|ix| (ix, synced_at(&f).map(|t| chrono::DateTime::<chrono::Local>::from(t).to_rfc3339())))
    });
    settle(read, &mut LAST_GOOD.lock().unwrap())
}

/// Reads Lightroom's library, walks the folders that need it (`needs_walk`), caches their DNGs, and
/// builds the lists. A folder on the NAS while it is away isn't walked, and a folder that can't be
/// listed keeps its last DNGs (`nas_offline`).
pub fn refresh(state: &AppState) -> Result<Lists> {
    let config = state.settings();
    let (keepers, events, cached, exported) = {
        let lib = state.library.lock().unwrap();
        (lib.confirmed_keepers()?, lib.events()?, lib.dngs()?, lib.exported_photos()?)
    };
    let (index, lightroom) = read_lightroom(config.lightroom_file());
    let folders: HashMap<EventId, PathBuf> = events.iter().map(|e| (e.id, e.folder.clone())).collect();
    let mut unplaced = Vec::new();
    let mut nas_offline = false;
    let mut walked = false;
    let mut by_event: HashMap<EventId, Vec<&Keeper>> = HashMap::new();
    for k in &keepers {
        by_event.entry(k.event).or_default().push(k);
    }
    // PureRAW's output folder, when set (Settings): walked once, at the first event that needs it.
    // One that isn't there (moved, mistyped) adds nothing.
    let out_dir = Some(config.dxo_output.clone()).filter(|d| !d.as_os_str().is_empty());
    let mut out_walk: Option<std::io::Result<Vec<(PathBuf, String)>>> = None;
    for (event, ks) in &by_event {
        if !needs_walk(ks, &cached, &index, config.iso_cutoff) {
            continue;
        }
        let Some(folder) = folders.get(event) else { continue };
        if crate::storage::away(state, folder) || out_dir.as_ref().is_some_and(|d| crate::storage::away(state, d)) {
            nas_offline = true;
            continue;
        }
        let more = match &out_dir {
            None => &[][..],
            Some(d) => match out_walk.get_or_insert_with(|| if d.is_dir() { walk_dngs(d) } else { Ok(Vec::new()) }) {
                Ok(more) => more.as_slice(),
                // A walk that failed: the event keeps its last DNGs, as when its own folder fails.
                Err(_) => {
                    nas_offline = true;
                    continue;
                }
            },
        };
        match walk_dngs(folder) {
            Ok(found) => {
                // Matched against all the event's photos: a DNG of a photo that isn't a confirmed
                // keeper is placed (not stored), so only a DNG of no photo at all is unplaced.
                // The catalog isn't held meanwhile: telling shots apart can read the DNGs.
                let photos = state.library.lock().unwrap().photos(*event)?;
                let all: Vec<(PhotoId, &Path)> = photos.iter().map(|p| (p.id, p.path.as_path())).collect();
                let by_id: HashMap<PhotoId, &Photo> = photos.iter().map(|p| (p.id, p)).collect();
                let same_shot = |id: PhotoId, dng: &Path, modified: &str| {
                    by_id.get(&id).is_some_and(|p| is_same_shot(p, || dng_shot_at(dng, modified)))
                };
                let (placed, rest) = place_event(&found, more, &all, &same_shot);
                let placed: Vec<_> = placed.into_iter().filter(|(id, _, _)| ks.iter().any(|k| k.photo == *id)).collect();
                state.library.lock().unwrap().set_event_dngs(*event, &placed)?;
                walked = true;
                unplaced.extend(rest.iter().map(|p| p.display().to_string()));
            }
            Err(_) => nas_offline = true,
        }
    }
    let dngs = if walked { state.library.lock().unwrap().dngs()? } else { cached };
    let titles: HashMap<EventId, (String, String)> = events
        .iter()
        .map(|e| {
            let day = e.first_day.to_string();
            let title = if e.name.trim().is_empty() { day.clone() } else { e.name.clone() };
            (e.id, (title, day))
        })
        .collect();
    let today = chrono::Local::now().date_naive();
    let mut out = lists(&keepers, &dngs, &exported, &index, &titles, config.iso_cutoff, today);
    out.lightroom = lightroom;
    out.unplaced = unplaced;
    out.nas_offline = nas_offline;
    Ok(out)
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// The two lists, freshly worked out (the DxO and Lightroom sections ask on open), and sent as the
/// `handoff` event too, so the sidebar's counts follow any screen's read.
#[tauri::command]
pub async fn handoff_lists(app: AppHandle) -> Result<Lists, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let l = refresh(&app.state::<AppState>()).map_err(err)?;
        let _ = app.emit("handoff", &l);
        Ok(l)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Every 2 minutes, and once at start: works the lists out and sends them whole (the DxO and
/// Lightroom screens show them; the sidebar's badges take the counts). A refresh that fails is
/// skipped; the next one tries again.
pub fn run(app: AppHandle) {
    std::thread::spawn(move || {
        loop {
            if let Ok(l) = refresh(&app.state::<AppState>()) {
                let _ = app.emit("handoff", &l);
            }
            std::thread::sleep(Duration::from_secs(120));
        }
    });
}

/// Refuses while the NAS is away and any of `files` lives on it: the app would get paths it can't open.
pub(crate) fn ensure_reachable(state: &AppState, files: &[PathBuf]) -> Result<(), String> {
    match files.iter().find(|f| crate::storage::away(state, f)) {
        Some(f) => Err(format!(
            "The library is away: {} can't be reached, try again once it is back.",
            f.parent().unwrap_or(f).display()
        )),
        None => Ok(()),
    }
}

/// Windows' command line holds about 32,000 characters: the paths go in launches that fit.
pub fn chunks(paths: &[PathBuf], exe_len: usize) -> Vec<Vec<PathBuf>> {
    const LIMIT: usize = 30_000;
    let mut out: Vec<Vec<PathBuf>> = Vec::new();
    let mut len = exe_len;
    for p in paths {
        let n = p.as_os_str().len() + 3;
        if out.is_empty() || len + n > LIMIT {
            out.push(Vec::new());
            len = exe_len;
        }
        len += n;
        out.last_mut().unwrap().push(p.clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pickadee_library::DxoChoice;

    fn k(id: i64, event: i64, name: &str, iso: u32) -> Keeper {
        Keeper {
            photo: PhotoId(id),
            event: EventId(event),
            path: PathBuf::from(format!(r"\\nas\e{event}\{name}")),
            original_name: name.split('_').last().unwrap().to_string(),
            captured: None,
            iso: Some(iso),
            dxo: DxoChoice::Auto,
            stars: 0,
        }
    }

    /// A `same_shot` that goes by the name alone.
    fn any(_: PhotoId, _: &Path, _: &str) -> bool {
        true
    }

    #[test]
    fn keepers_land_on_their_list_grouped_newest_event_first() {
        let keepers = [
            k(1, 1, "2026-05-23_090000_DSC00001.ARW", 3200),
            k(2, 1, "2026-05-23_090001_DSC00002.ARW", 400),
            k(3, 2, "2026-05-24_090000_DSC00010.ARW", 6400),
            k(4, 2, "2026-05-24_090001_DSC00011.ARW", 6400),
            k(5, 2, "2026-05-24_090002_DSC00012.ARW", 200),
        ];
        let mut dngs = HashMap::new();
        // Written at 01:00 on the 18th local time: stored in UTC, that's the 17th.
        let written = chrono::NaiveDate::from_ymd_opt(2026, 11, 18)
            .unwrap()
            .and_hms_opt(1, 0, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .unwrap()
            .with_timezone(&chrono::Utc)
            .to_rfc3339();
        dngs.insert(
            PhotoId(4),
            (PathBuf::from(r"\\nas\e2\denoised\2026-05-24_090001_DSC00011-DxO_DeepPRIME XD3.dng"), written),
        );
        let lr = Index::from_rows([("2026-05-24_090002_DSC00012.ARW".to_string(), None)]);
        let titles = HashMap::from([
            (EventId(1), ("Mangrove egrets".to_string(), "2026-05-23".to_string())),
            (EventId(2), ("Kenting".to_string(), "2026-05-24".to_string())),
        ]);
        let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 18).unwrap();
        // Photo 1 was exported, so was 9, which is no keeper here.
        let sent = [PhotoId(1), PhotoId(9)];
        let l = lists(&keepers, &dngs, &sent, &lr, &titles, 1600, today);
        assert_eq!(
            lists(&keepers, &dngs, &sent, &lr, &titles, 1600, today.pred_opt().unwrap()).counts.back_from_dxo_today,
            0
        );
        assert_eq!(l.exported_ids, [1], "only keepers are listed");
        assert!(lists(&keepers, &dngs, &[], &lr, &titles, 1600, today).exported_ids.is_empty());
        assert_eq!(l.counts, Counts { waiting_dxo: 2, back_from_dxo_today: 1, waiting_lightroom: 2, in_lightroom: 1 });
        assert_eq!(l.in_lightroom_ids, [5]);
        assert_eq!(l.waiting_dxo.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["Kenting", "Mangrove egrets"]);
        assert_eq!(l.waiting_dxo[0].photos[0].id, 3);
        let back = &l.waiting_lightroom[0];
        assert_eq!((back.event, back.photos[0].id), (2, 4));
        assert_eq!(back.photos[0].dng.as_deref(), Some("2026-05-24_090001_DSC00011-DxO_DeepPRIME XD3.dng"));
        assert_eq!(l.waiting_lightroom[1].photos[0].id, 2);
    }

    #[test]
    fn dngs_are_found_in_subfolders_but_not_in_rejects() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for f in [
            r"denoised\2026-05-23_090000_DSC00001-DxO_DeepPRIME XD3.dng",
            r"_Rejects\2026-05-23_090001_DSC00002-DxO_DeepPRIME XD3.dng",
            r"@eaDir\2026-05-23_090000_DSC00001-DxO_DeepPRIME XD3.dng",
            r"2026-05-23_090000_DSC00001.ARW",
            r"elsewhere\IMG_1234-DxO_DeepPRIME XD3.dng",
        ] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        let mut found = walk_dngs(root).unwrap();
        found.sort();
        assert_eq!(found.len(), 2, "{found:?}");
        // Each comes with its file's modified time, in UTC.
        for (_, modified) in &found {
            let t = chrono::DateTime::parse_from_rfc3339(modified).unwrap();
            assert_eq!(t.offset().local_minus_utc(), 0, "{modified}");
            assert!((chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_minutes().abs() < 5);
        }
        let keeper = k(1, 1, "2026-05-23_090000_DSC00001.ARW", 3200);
        let (placed, unplaced) = place(&found, &[(keeper.photo, keeper.path.as_path())], &any);
        assert_eq!(placed.iter().map(|p| p.0).collect::<Vec<_>>(), [PhotoId(1)]);
        assert_eq!(placed[0].2, found[0].1, "the DNG's time goes with it");
        assert!(unplaced[0].ends_with(r"elsewhere\IMG_1234-DxO_DeepPRIME XD3.dng"));
    }

    #[test]
    fn a_dng_goes_to_the_keeper_with_the_longest_matching_name() {
        let t = "2026-11-18T02:00:00+00:00".to_string();
        let dngs = [
            (PathBuf::from(r"\\nas\e1\denoised\DSC00001-2-DxO_DeepPRIME XD3.dng"), t.clone()),
            (PathBuf::from(r"\\nas\e1\denoised\DSC00001-DxO_DeepPRIME XD3.dng"), t.clone()),
        ];
        let (short, long) = (k(1, 1, "DSC00001.ARW", 3200), k(2, 1, "DSC00001-2.ARW", 3200));
        for keepers in [[&short, &long], [&long, &short]] {
            let photos = keepers.map(|k| (k.photo, k.path.as_path()));
            let (placed, unplaced) = place(&dngs, &photos, &any);
            assert!(unplaced.is_empty());
            let by: HashMap<PhotoId, PathBuf> = placed.into_iter().map(|(p, d, _)| (p, d)).collect();
            assert!(by[&PhotoId(2)].ends_with("DSC00001-2-DxO_DeepPRIME XD3.dng"));
            assert!(by[&PhotoId(1)].ends_with("DSC00001-DxO_DeepPRIME XD3.dng"));
        }
    }

    #[test]
    fn a_dng_goes_to_the_photo_of_its_name_beside_it() {
        let t = "2026-12-14T02:00:00+00:00".to_string();
        let dngs = [(PathBuf::from(r"\\nas\e1\camera-2\denoised\DSC00001-DxO_DeepPRIME XD3.dng"), t)];
        let (a, b) = (k(1, 1, r"camera\DSC00001.ARW", 3200), k(2, 1, r"camera-2\DSC00001.ARW", 3200));
        for keepers in [[&a, &b], [&b, &a]] {
            let photos = keepers.map(|k| (k.photo, k.path.as_path()));
            assert_eq!(place(&dngs, &photos, &any).0[0].0, PhotoId(2));
        }
    }

    #[test]
    fn a_dng_in_the_shared_folder_is_of_the_photo_taken_when_it_was() {
        use pickadee_library::{Library, NewPhoto};
        let at = |h: u32| chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap().and_hms_opt(h, 0, 5).unwrap();
        let photo = |path: &str, captured| {
            let lib = Library::open_in_memory().unwrap();
            let d = at(0).date();
            let ev = lib.create_event("e", Path::new(r"\\nas\e"), d, d).unwrap();
            let mut n = NewPhoto::new(ev, PathBuf::from(path), "DSC00001.ARW", 1, 1);
            n.captured = captured;
            let id = lib.add_photo(&n).unwrap();
            lib.photo(id).unwrap()
        };
        let mine = photo(r"\\nas\e\camera\DSC00001.ARW", Some(at(9)));
        assert!(is_same_shot(&mine, || Some(at(9))));
        assert!(!is_same_shot(&mine, || Some(at(10))), "another event's photo of the same name");
        assert!(!is_same_shot(&mine, || None), "a DNG that can't be read is nobody's");
        let untimed = photo(r"\\nas\e\camera\DSC00001.ARW", None);
        assert!(!is_same_shot(&untimed, || Some(at(9))));
        let dated = photo(r"\\nas\e\camera\2026-12-14_090005_DSC00001.ARW", Some(at(9)));
        assert!(is_same_shot(&dated, || panic!("not read")), "its name holds its time");
    }

    #[test]
    fn a_dngs_time_is_read_from_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let raw = pickadee_ingest::testkit::synth_raw("2026:12:14 09:00:05", "120", 600, 3000);
        pickadee_ingest::testkit::write(dir.path(), "DSC00001-DxO_DeepPRIME XD3.dng", &raw);
        let dng = dir.path().join("DSC00001-DxO_DeepPRIME XD3.dng");
        let t = dng_shot_at(&dng, "t1").unwrap();
        assert_eq!(t.format("%Y-%m-%d %H:%M:%S").to_string(), "2026-12-14 09:00:05");
        assert_eq!(dng_shot_at(&dir.path().join("gone.dng"), "t1"), None);
    }

    #[test]
    fn only_a_dng_of_no_photo_at_all_is_unplaced() {
        let t = "2026-11-18T02:00:00+00:00".to_string();
        let dngs = [
            (PathBuf::from(r"\\nas\e1\denoised\2026-05-23_090000_DSC00001-DxO_DeepPRIME XD3.dng"), t.clone()),
            // Of a photo the user didn't keep (or not yet): placed on it, not unplaced.
            (PathBuf::from(r"\\nas\e1\denoised\2026-05-23_090001_DSC00002-DxO_DeepPRIME XD3.dng"), t.clone()),
            (PathBuf::from(r"\\nas\e1\denoised\IMG_1234-DxO_DeepPRIME XD3.dng"), t.clone()),
        ];
        let (kept, other) = (k(1, 1, "2026-05-23_090000_DSC00001.ARW", 3200), k(2, 1, "2026-05-23_090001_DSC00002.ARW", 3200));
        let photos = [(kept.photo, kept.path.as_path()), (other.photo, other.path.as_path())];
        let (placed, unplaced) = place(&dngs, &photos, &any);
        assert_eq!(placed.iter().map(|p| p.0).collect::<Vec<_>>(), [PhotoId(1), PhotoId(2)]);
        assert_eq!(unplaced.len(), 1);
        assert!(unplaced[0].ends_with("IMG_1234-DxO_DeepPRIME XD3.dng"));
    }

    #[test]
    fn the_dxo_output_folder_adds_its_dngs_of_the_events_photos() {
        let t = "2026-11-18T02:00:00+00:00".to_string();
        let a = k(1, 1, "2026-05-23_090000_DSC00001.ARW", 3200);
        let b = k(2, 1, "2026-05-23_090001_DSC00002.ARW", 3200);
        let photos = [(a.photo, a.path.as_path()), (b.photo, b.path.as_path())];
        let in_event = (PathBuf::from(r"\\nas\e1\process\2026-05-23_090000_DSC00001-DxO_DeepPRIME XD3.dng"), t.clone());
        let found = [in_event.clone(), (PathBuf::from(r"\\nas\e1\process\IMG_1234-DxO_DeepPRIME XD3.dng"), t.clone())];
        let more = [
            (PathBuf::from(r"E:\DxO\2026-05-23_090001_DSC00002-DxO_DeepPRIME XD3.dng"), t.clone()),
            // Another event's photo: not this event's, and not reported as unplaced.
            (PathBuf::from(r"E:\DxO\2026-06-01_070000_DSC09999-DxO_DeepPRIME XD3.dng"), t.clone()),
            // The output folder holding the event folder: found once.
            in_event.clone(),
        ];
        let (placed, unplaced) = place_event(&found, &more, &photos, &any);
        let got: Vec<_> = placed.iter().map(|(p, d, _)| (p.0, d.clone())).collect();
        assert_eq!(got, [(1, in_event.0.clone()), (2, more[0].0.clone())]);
        assert_eq!(unplaced, [found[1].0.clone()]);
        assert_eq!(place_event(&found, &[], &photos, &any).0.len(), 1, "no output folder: the event folder only");
    }

    #[test]
    fn a_folder_is_walked_only_for_a_keeper_waiting_for_its_dng() {
        let hot = k(1, 1, "2026-05-23_090000_DSC00001.ARW", 3200);
        let cool = k(2, 1, "2026-05-23_090001_DSC00002.ARW", 400);
        let none = HashMap::new();
        let lr = Index::default();
        assert!(needs_walk(&[&hot, &cool], &none, &lr, 1600));
        assert!(!needs_walk(&[&cool], &none, &lr, 1600), "no keeper needs DxO");
        let dngs = HashMap::from([(
            PhotoId(1),
            (PathBuf::from(r"\\nas\e1\denoised\2026-05-23_090000_DSC00001-DxO_DeepPRIME XD3.dng"), String::new()),
        )]);
        assert!(!needs_walk(&[&hot, &cool], &dngs, &lr, 1600), "its DNG is already known");
        let in_lr = Index::from_rows([("2026-05-23_090000_DSC00001.ARW".to_string(), None)]);
        assert!(!needs_walk(&[&hot, &cool], &none, &in_lr, 1600), "already in Lightroom");
    }

    #[test]
    fn synced_at_is_the_later_of_the_file_and_its_wal() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Managed Catalog.wfindex");
        std::fs::write(&file, b"x").unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
        assert_eq!(synced_at(&file), Some(old), "no -wal: the file's time");
        let wal = dir.path().join("Managed Catalog.wfindex-wal");
        std::fs::write(&wal, b"x").unwrap();
        let newer = std::fs::metadata(&wal).unwrap().modified().unwrap();
        assert!(newer > old);
        assert_eq!(synced_at(&file), Some(newer), "the -wal is newer");
        std::fs::File::options().write(true).open(&wal).unwrap().set_modified(old - Duration::from_secs(60)).unwrap();
        assert_eq!(synced_at(&file), Some(old), "the file is newer");
    }

    #[test]
    fn a_failed_lightroom_read_falls_back_on_the_last_good_one_unless_its_schema_changed() {
        let mut last: LastGood = None;
        let synced = Some("2026-11-18T09:00:00+08:00".to_string());
        let ix = || Index::from_rows([("DSC00001.ARW".to_string(), None)]);

        let (got, s) = settle(None, &mut last);
        assert_eq!((got.assets, s.found, s.problem.as_deref()), (0, false, Some("missing")));

        // Busy before any good read: nothing to fall back on.
        let (got, s) = settle(Some(Err(anyhow::anyhow!("database is locked"))), &mut last);
        assert_eq!((got.assets, s.found, s.problem.as_deref()), (0, false, Some("busy")));
        assert_eq!(s.error.as_deref(), Some("database is locked"));

        let (got, s) = settle(Some(Ok((ix(), synced.clone()))), &mut last);
        assert_eq!((got.assets, s.found, s.problem, s.error), (1, true, None, None));
        assert_eq!(s.synced_at, synced);

        // Busy: the last good read, with its sync time.
        let (got, s) = settle(Some(Err(anyhow::anyhow!("database is locked"))), &mut last);
        assert_eq!((got.assets, s.found, s.problem.as_deref()), (1, true, Some("busy")));
        assert_eq!(s.synced_at, synced);

        // Changed: no fallback, the last read can't be trusted to mean anything any more.
        let changed = anyhow::Error::from(SchemaChanged(vec!["docId".into()]));
        let (got, s) = settle(Some(Err(changed)), &mut last);
        assert_eq!((got.assets, s.found, s.problem.as_deref()), (0, false, Some("changed")));
        assert!(s.error.unwrap().contains("changed how it stores"));
    }

    #[test]
    fn long_path_lists_are_split_into_launches_that_fit() {
        let paths: Vec<PathBuf> = (0..400)
            .map(|i| PathBuf::from(format!(r"\\192.0.2.127\media\events\2026-05-23 Kenting\2026-05-23_090000_DSC{i:05}.ARW")))
            .collect();
        let parts = chunks(&paths, 60);
        assert!(parts.len() >= 2);
        assert_eq!(parts.iter().map(Vec::len).sum::<usize>(), 400, "none lost");
        assert!(parts.iter().all(|p| p.iter().map(|x| x.as_os_str().len() + 3).sum::<usize>() + 60 <= 30_000));
        assert!(chunks(&[], 60).is_empty());
    }
}
