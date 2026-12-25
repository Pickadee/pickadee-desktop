//! Scene search (docs/superpowers/scene-search.md): a sentence, in any language SigLIP 2 reads,
//! against the few frames per burst the engine embedded (`pickadee_engine::scene`). Each burst scores
//! its best embedded frame (whole frame or subject square), moved a little by its species tag when the
//! query names an animal (`animals.rs`); bursts come back best first, and only those that look like
//! the query (`shows`): a query for something that isn't there returns nothing, not its nearest
//! pictures (user, 2026-11-18).
//!
//! It answers as you type, so nothing it needs is made while it is asked:
//! - the text tower loads at start on a background thread (`start`), on the CPU, and stays;
//! - the vectors are read once and kept, and the engine hands over each burst it embeds (`embedded`);
//! - the species seen are a snapshot, made again in the background once the catalog changed;
//! - it reads the catalog through a connection of its own, never behind a screen's reads.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use anyhow::{Context, Result};
use pickadee_engine::lifelist::Page;
use pickadee_engine::scene::{self, SceneText};
use pickadee_library::names::NamedPhoto;
use pickadee_library::{EventId, Library, PhotoId};
use serde::Serialize;
use tauri::Manager;

use crate::animals::{Animals, Tag};
use crate::state::AppState;

/// Results shown at most.
const LIMIT: usize = 100;
/// A burst shows only from this cosine up, and within `MARGIN` of the query's best burst. Set on the
/// cormorant event (2,020 raws) and the samples (engine/scene-search-spike.md, "Saying nothing"):
/// things not there (a lion, a tiger, an elephant among cormorants) top out near 0.10, right
/// bursts sit at 0.13–0.21; 0.125 keeps 97% of the right bursts there and every query that has
/// one, and returns nothing for 20 of 24 absent things (the rest are look-alikes: a kingfisher
/// diving, an eagle catching a fish, a penguin show cormorants doing it).
const FLOOR: f32 = 0.125;
/// Far below the best burst is something else, even above the floor.
const MARGIN: f32 = 0.04;
/// What a species tag moves a cosine by, up for the animal the query names and down for another. A
/// photo with no tag stays where it is: it may well be that animal. Set on a real catalog of 19,166
/// embedded photos (scene-search.md, "Species tags").
const NUDGE: f32 = 0.02;
/// Queries whose vectors are kept: going back a letter, or from the dropdown to the page.
const QUERIES: usize = 64;

/// The photos that look like the query, with the score that ranks them: at least `FLOOR` by looks,
/// tag included, and within `MARGIN` of the best look. When the query is an animal and nothing else
/// (`only`), every photo tagged as one is an answer, however small it is in the frame.
fn shows(scores: Vec<(PhotoId, f32)>, only: bool, tag: impl Fn(PhotoId) -> Tag) -> Vec<(PhotoId, f32)> {
    let top = scores.iter().map(|s| s.1).fold(f32::MIN, f32::max);
    scores
        .into_iter()
        .filter_map(|(p, look)| {
            let tag = tag(p);
            let score = match tag {
                Tag::Named => look + NUDGE,
                Tag::Unsaid => look,
                Tag::Other => look - NUDGE,
            };
            let looks = look >= FLOOR && score >= FLOOR && score >= top - MARGIN;
            (looks || (only && tag == Tag::Named)).then_some((p, score))
        })
        .collect()
}

#[derive(Default)]
pub struct SearchState {
    /// The text tower, once loaded (a failed load is tried again at the next search).
    text: Mutex<Option<SceneText>>,
    /// The last queries' vectors, oldest first.
    queries: Mutex<VecDeque<(String, Arc<Vec<f32>>)>>,
    index: RwLock<Option<Index>>,
    /// The search's own read-only connection, and the catalog it is open on.
    catalog: Mutex<Option<(PathBuf, Library)>>,
    animals: Mutex<Option<Snapshot>>,
    /// A new snapshot is being made.
    refreshing: AtomicBool,
}

impl SearchState {
    /// The species seen are read again at the next search: their names and places have changed.
    pub fn forget_animals(&self) {
        *self.animals.lock().unwrap() = None;
    }
}

/// The species seen as they were at `version` of the search's connection to the catalog at `path`.
struct Snapshot {
    path: PathBuf,
    version: i64,
    animals: Arc<Animals>,
}

/// Every embedded photo's vectors, a cosine of 1 being `ONE` squared: whole frames, and subject
/// squares (zeros for a photo without a subject).
#[derive(Default)]
struct Index {
    /// The catalog it was read from.
    path: PathBuf,
    photos: Vec<PhotoId>,
    events: Vec<EventId>,
    /// Each photo's place in the lists.
    at: HashMap<PhotoId, usize>,
    dim: usize,
    frame: Vec<i16>,
    subject: Vec<i16>,
}

/// A vector's 1.0 as an i16. The vectors have length 1, so no sum of products passes `ONE` squared,
/// which an i32 holds.
const ONE: f32 = 32_767.0;

fn fixed(v: f32) -> i16 {
    (v * ONE).round().clamp(-ONE, ONE) as i16
}

/// The dot product; the compiler turns this shape into eight products an instruction.
fn dot(a: &[i16], b: &[i16]) -> i32 {
    a.iter().zip(b).map(|(&x, &y)| i32::from(x) * i32::from(y)).sum()
}

impl Index {
    fn read(lib: &Library, path: &Path) -> Result<Index> {
        let mut ix = Index { path: path.to_path_buf(), ..Index::default() };
        lib.each_scene_vector(scene::MODEL, |photo, event, frame, subject| ix.put(photo, event, frame, subject))?;
        Ok(ix)
    }

    /// Adds a photo's vectors (little-endian float16), or replaces those it had. Vectors of another
    /// length than the first are left out.
    fn put(&mut self, photo: PhotoId, event: EventId, frame: &[u8], subject: Option<&[u8]>) {
        if self.photos.is_empty() {
            self.dim = frame.len() / 2;
        }
        let dim = self.dim;
        if dim == 0 || frame.len() != dim * 2 {
            return;
        }
        let i = *self.at.entry(photo).or_insert(self.photos.len());
        if i == self.photos.len() {
            self.photos.push(photo);
            self.events.push(event);
            self.frame.resize((i + 1) * dim, 0);
            self.subject.resize((i + 1) * dim, 0);
        }
        self.events[i] = event;
        let span = i * dim..(i + 1) * dim;
        write_fixed(&mut self.frame[span.clone()], frame);
        match subject.filter(|s| s.len() == dim * 2) {
            Some(s) => write_fixed(&mut self.subject[span], s),
            None => self.subject[span].fill(0),
        }
    }

    /// Each photo's score for `query` (of `event`, or all but the `hidden` events'): the best of
    /// its two views.
    fn scores(&self, query: &[f32], event: Option<EventId>, hidden: &[EventId]) -> Vec<(PhotoId, f32)> {
        let q: Vec<i16> = query.iter().map(|&v| fixed(v)).collect();
        (0..self.photos.len())
            .filter(|&i| event.is_none_or(|e| self.events[i] == e) && !hidden.contains(&self.events[i]))
            .map(|i| {
                let span = i * self.dim..(i + 1) * self.dim;
                let best = dot(&self.frame[span.clone()], &q).max(dot(&self.subject[span], &q));
                (self.photos[i], best as f32 / (ONE * ONE))
            })
            .collect()
    }
}

fn write_fixed(out: &mut [i16], half: &[u8]) {
    let table = fixed_table();
    for (o, c) in out.iter_mut().zip(half.chunks_exact(2)) {
        *o = table[u16::from_le_bytes([c[0], c[1]]) as usize];
    }
}

/// Every float16 as the index keeps it, once.
fn fixed_table() -> &'static [i16] {
    static TABLE: std::sync::OnceLock<Vec<i16>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| (0..=u16::MAX).map(|h| fixed(pickadee_engine::species::f16_to_f32(h))).collect())
}

/// Bursts best first from photo scores: each burst (`burst_of`, None for a photo gone or not
/// found) once, at its best photo. Stops at `limit`.
fn rank<K: Eq + std::hash::Hash + Clone>(
    mut scores: Vec<(PhotoId, f32)>,
    mut burst_of: impl FnMut(PhotoId) -> Option<K>,
    limit: usize,
) -> Vec<(K, PhotoId, f32)> {
    scores.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut seen = HashSet::new();
    let mut out = vec![];
    for (photo, score) in scores {
        if out.len() >= limit {
            break;
        }
        let Some(key) = burst_of(photo) else { continue };
        if seen.insert(key.clone()) {
            out.push((key, photo, score));
        }
    }
    out
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneHit {
    pub event: i64,
    pub event_name: String,
    /// The burst's best frame for the query.
    pub photo: i64,
    /// Its EXIF orientation, 1 to 8, to show it upright.
    pub orientation: u16,
    /// Frames in its burst.
    pub frames: usize,
    pub score: f32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneResults {
    pub hits: Vec<SceneHit>,
    /// Photos searched (a few per burst).
    pub searched: usize,
    /// Measured bursts the engine hasn't embedded yet: they can't be found until it has.
    pub waiting: usize,
    pub ms: f64,
}

/// Where the scene models are: `models\scene`.
fn text_dir() -> Result<PathBuf> {
    Ok(pickadee_engine::models::dir().context("no models folder")?.join("scene"))
}

/// The text tower, loaded from `dir` if it isn't yet. The caller holds the lock, so a search that
/// comes during the load waits for it instead of loading a second copy.
fn ensure_text<'a>(slot: &'a mut Option<SceneText>, dir: &Path) -> Result<&'a mut SceneText> {
    if slot.is_none() {
        *slot = Some(SceneText::load(dir).context("loading the scene search model")?);
    }
    Ok(slot.as_mut().expect("loaded"))
}

/// The query's vector, kept from an earlier search or made now.
fn vector(state: &AppState, query: &str) -> Result<Arc<Vec<f32>>> {
    let kept = || {
        let queries = state.search.queries.lock().unwrap();
        queries.iter().find(|(q, _)| q == query).map(|(_, v)| Arc::clone(v))
    };
    if let Some(v) = kept() {
        return Ok(v);
    }
    let mut text = state.search.text.lock().unwrap();
    // The same query may have been the one waited for.
    if let Some(v) = kept() {
        return Ok(v);
    }
    let v = Arc::new(ensure_text(&mut text, &text_dir()?)?.embed(query)?);
    let mut queries = state.search.queries.lock().unwrap();
    if queries.len() >= QUERIES {
        queries.pop_front();
    }
    queries.push_back((query.to_string(), Arc::clone(&v)));
    Ok(v)
}

fn catalog_path(state: &AppState) -> PathBuf {
    state.config.lock().unwrap().catalog()
}

/// `f` with the search's own connection to the open catalog, opened again after the first run moved it.
fn with_catalog<T>(state: &AppState, path: &Path, f: impl FnOnce(&Library) -> Result<T>) -> Result<T> {
    let mut slot = state.search.catalog.lock().unwrap();
    if slot.as_ref().is_none_or(|(p, _)| p != path) {
        *slot = Some((path.to_path_buf(), Library::open_reader(path).context("opening the catalog to search")?));
    }
    f(&slot.as_ref().expect("opened").1)
}

/// `f` with the vectors of the open catalog, read now if they aren't yet.
fn with_index<T>(state: &AppState, path: &Path, f: impl FnOnce(&Index) -> T) -> Result<T> {
    {
        let index = state.search.index.read().unwrap();
        if let Some(ix) = index.as_ref().filter(|ix| ix.path == path) {
            return Ok(f(ix));
        }
    }
    let mut index = state.search.index.write().unwrap();
    if index.as_ref().is_none_or(|ix| ix.path != path) {
        // A connection for this alone: it takes a second, and the search's own stays free.
        *index = Some(Index::read(&Library::open_reader(path)?, path)?);
    }
    Ok(f(index.as_ref().expect("read")))
}

/// The photos the search has vectors of.
#[cfg(test)]
pub fn searchable(state: &AppState) -> usize {
    with_index(state, &catalog_path(state), |ix| ix.photos.len()).unwrap()
}

/// The engine embedded `photo`'s burst: its vectors join the index, so the next search has them without
/// reading the others again. Before the index is first read there is nothing to do: they will be in it.
pub fn embedded(state: &AppState, photo: PhotoId) {
    let path = catalog_path(state);
    if state.search.index.read().unwrap().as_ref().is_none_or(|ix| ix.path != path) {
        return;
    }
    match with_catalog(state, &path, |lib| lib.burst_scene_vectors(photo, scene::MODEL)) {
        Ok(rows) => {
            let mut index = state.search.index.write().unwrap();
            let Some(ix) = index.as_mut().filter(|ix| ix.path == path) else { return };
            for r in rows {
                ix.put(r.photo, r.event, &r.frame, r.subject.as_deref());
            }
        }
        Err(e) => eprintln!("a burst just embedded can't be searched before the next start: {e:#}"),
    }
}

/// Reads the species seen from the catalog at `path`, as they are at `version`.
fn read_animals(state: &AppState, path: &Path, version: i64) -> Result<Arc<Animals>> {
    let animals = Arc::new(Animals::read(&Library::open_reader(path)?, &state.geo())?);
    *state.search.animals.lock().unwrap() =
        Some(Snapshot { path: path.to_path_buf(), version, animals: Arc::clone(&animals) });
    Ok(animals)
}

/// The species seen, and whether the catalog has changed since they were read (then `refresh`). Read
/// now only the first time.
fn animals(state: &AppState) -> Result<(Arc<Animals>, bool)> {
    let path = catalog_path(state);
    let version = with_catalog(state, &path, |lib| lib.data_version())?;
    let kept = {
        let slot = state.search.animals.lock().unwrap();
        slot.as_ref().filter(|s| s.path == path).map(|s| (Arc::clone(&s.animals), s.version != version))
    };
    match kept {
        Some(kept) => Ok(kept),
        None => Ok((read_animals(state, &path, version)?, false)),
    }
}

/// Reads the species seen again on a background thread, one at a time.
fn refresh<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let app = app.clone();
    if app.state::<AppState>().search.refreshing.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let path = catalog_path(&state);
        // The version first: a change made during the read makes it old again, never missed.
        let read = with_catalog(&state, &path, |lib| lib.data_version()).and_then(|v| read_animals(&state, &path, v));
        if let Err(e) = read {
            eprintln!("the species seen weren't read again for the search: {e:#}");
        }
        state.search.refreshing.store(false, Ordering::SeqCst);
    });
}

/// Loads the text tower from `dir`, and reads the vectors and the species seen, as the first search
/// would.
fn warm(state: &AppState, dir: &Path) -> Result<()> {
    std::thread::scope(|s| {
        s.spawn(|| {
            if let Err(e) = animals(state) {
                eprintln!("search goes without the species tags: {e:#}");
            }
        });
        let index = s.spawn(|| with_index(state, &catalog_path(state), |_| ()));
        ensure_text(&mut state.search.text.lock().unwrap(), dir)?;
        index.join().expect("reading the vectors")
    })
}

/// At every start: `warm` on a background thread, so even the first search doesn't wait 2.8 s for
/// the model. `sceneLoading` is on in the engine status meanwhile. Without `models\scene` nothing
/// loads; a failed load is logged and the next search tries again (and says why).
pub fn start<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    let Ok(dir) = text_dir() else { return };
    if !dir.is_dir() {
        return;
    }
    std::thread::spawn(move || {
        crate::engine::set_status(&app, |s| s.scene_loading = true);
        if let Err(e) = warm(&app.state::<AppState>(), &dir) {
            eprintln!("scene search model not loaded at start: {e:#}");
        }
        crate::engine::set_status(&app, |s| s.scene_loading = false);
    });
}

/// Bursts showing `query`, best first, in `event` or in every event.
fn search(state: &AppState, query: &str, event: Option<EventId>) -> Result<SceneResults> {
    let start = Instant::now();
    let q = vector(state, query)?;
    let path = catalog_path(state);
    // Events removed from Pickadee show no photos.
    let hidden: Vec<EventId> =
        with_catalog(state, &path, |lib| Ok(lib.hidden_events()?.iter().map(|e| e.id).collect()))?;
    let scores = with_index(state, &path, |ix| ix.scores(&q, event, &hidden))?;
    let searched = scores.len();
    // Without the country lists there is no life list: the looks alone rank.
    let seen = animals(state).ok().map(|(seen, _)| seen);
    let named = seen.as_ref().and_then(|seen| seen.named(query));
    let shown = shows(scores, named.as_ref().is_some_and(|n| n.only), |p| {
        named.as_ref().map_or(Tag::Unsaid, |n| n.tag(p.0))
    });
    let hits = with_catalog(state, &path, |lib| {
        let found = RefCell::new(HashMap::new());
        // A burst by its id; a photo in none stands alone.
        let ranked = rank(
            shown,
            |p| {
                let f = lib.scene_found(p).ok()??;
                let key = f.burst.map_or((-1, p.0), |b| (b, 0));
                found.borrow_mut().insert(p, f);
                Some(key)
            },
            LIMIT,
        );
        let mut found = found.into_inner();
        let mut hits = vec![];
        for (_, photo, score) in ranked {
            let f = found.remove(&photo).expect("found while ranking");
            hits.push(SceneHit {
                event: f.event.0,
                event_name: f.event_name,
                photo: photo.0,
                orientation: f.orientation,
                frames: f.burst.map_or(Ok(1), |b| lib.burst_photos(b).map(|p| p.len()))?,
                score,
            });
        }
        Ok(hits)
    })?;
    let waiting = state.engine.status.lock().unwrap().scene_waiting;
    Ok(SceneResults { hits, searched, waiting, ms: start.elapsed().as_secs_f64() * 1000.0 })
}

/// Search box: bursts showing `query` in `event` (or every event), best first.
#[tauri::command]
pub async fn scene_search(app: tauri::AppHandle, query: String, event: Option<i64>) -> Result<SceneResults, String> {
    crate::commands::off_main(app, move |state| {
        let start = Instant::now();
        let found = search(state, query.trim(), event.map(EventId))?;
        let data = state.config.lock().unwrap().data.clone();
        crate::perf::host(&data, "search", start, "memory");
        Ok(found)
    })
    .await
}

/// A photo found by its file name, camera or lens.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileHit {
    pub event: i64,
    pub event_name: String,
    pub photo: i64,
    pub orientation: u16,
    pub name: String,
    pub camera: Option<String>,
    pub lens: Option<String>,
}

/// Search box: `limit` photos at most with every word of `text` in their file name, camera or lens.
#[tauri::command]
pub async fn search_files(
    app: tauri::AppHandle,
    text: String,
    event: Option<i64>,
    limit: usize,
) -> Result<Vec<FileHit>, String> {
    crate::commands::off_main(app, move |state| {
        let found = with_catalog(state, &catalog_path(state), |lib| lib.photos_named(&text, event.map(EventId), limit))?;
        let hit = |p: NamedPhoto| FileHit {
            event: p.event.0,
            event_name: p.event_name,
            photo: p.photo.0,
            orientation: p.orientation,
            name: p.name,
            camera: p.camera,
            lens: p.lens,
        };
        Ok(found.into_iter().map(hit).collect())
    })
    .await
}

/// Search box: the first `limit` species seen with a name holding `text`, latest seen first.
#[tauri::command]
pub async fn search_animals(app: tauri::AppHandle, text: String, limit: usize) -> Result<Page, String> {
    let again = app.clone();
    crate::commands::off_main(app, move |state| {
        let (seen, old) = animals(state)?;
        if old {
            refresh(&again);
        }
        Ok(seen.page(&text, limit))
    })
    .await
}

/// The search bar took the focus: the species seen are read again if the catalog changed, so they are
/// ready by the time something is typed.
#[tauri::command]
pub async fn search_ready(app: tauri::AppHandle) -> Result<(), String> {
    let again = app.clone();
    crate::commands::off_main(app, move |state| {
        if animals(state)?.1 {
            refresh(&again);
        }
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole search on real raws and the real models (`models\scene`, the detector): a
    /// temporary catalog of the samples' egret frames DSC04010–04028, each embedded as the engine
    /// does, then `search` as the command runs it. Slow and needs the models:
    /// `cargo test -p pickadee-app --release -- --ignored real_search --nocapture`.
    #[test]
    #[ignore]
    fn real_search_finds_the_egret_with_a_fish() {
        use pickadee_engine::pipeline::Models;
        use pickadee_engine::runtime::Runtime;
        use pickadee_library::NewPhoto;
        let samples = &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("samples");
        let dir = tempfile::tempdir().unwrap();
        let state = crate::state::tests::open_in(&dir.path().join("data"));
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let mut rt = Runtime::new(false).unwrap();
        let mut models = Models::load(&mut rt, pickadee_engine::DETECTOR);
        assert!(models.scene.is_some(), "{:?}", models.scene_error);
        let raws: Vec<_> = std::fs::read_dir(samples)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                let n = p.file_name().unwrap().to_string_lossy().to_string();
                (4010..=4028).any(|k| n.ends_with(&format!("DSC0{k}.ARW")))
            })
            .collect();
        assert!(raws.len() >= 15, "{}", raws.len());
        let event = state.library.lock().unwrap().create_event("Egrets", samples, day, day).unwrap();
        let mut ids = vec![];
        for (i, raw) in raws.iter().enumerate() {
            let name = raw.file_name().unwrap().to_string_lossy().to_string();
            let id = state
                .library
                .lock()
                .unwrap()
                .add_photo(&NewPhoto::new(event, raw.clone(), &name, 1, i as u64))
                .unwrap();
            let img = pickadee_raw::decode(&std::fs::read(raw).unwrap()).unwrap().cropped();
            let aspect = img.width as f64 / img.height as f64;
            let pic = pickadee_engine::preview::detection_image(raw, img.width, img.height).unwrap();
            let look = models.look(&pic, None, aspect, img.orientation, false);
            let bbox =
                look.found.as_ref().and_then(|(_, d)| pickadee_engine::subject::locate(d, None, aspect)).map(|s| s.bbox);
            let e = models.embed(raw, bbox, aspect).unwrap();
            let subject = e.subject.as_deref().map(scene::to_f16_bytes);
            state
                .library
                .lock()
                .unwrap()
                .save_scene_vector(id, &e.model, &scene::to_f16_bytes(&e.frame), subject.as_deref())
                .unwrap();
            ids.push((id, name));
        }
        let name_of = |p: i64| ids.iter().find(|(id, _)| id.0 == p).unwrap().1.clone();
        for q in [
            "an egret with a fish in its beak",
            "un héron avec un poisson dans le bec",
            "叼着鱼的白鹭",
            "an egret flying",
        ] {
            let r = search(&state, q, None).unwrap();
            assert_eq!(r.searched, raws.len());
            let top: Vec<String> =
                r.hits.iter().take(5).map(|h| format!("{} {:.3}", name_of(h.photo), h.score)).collect();
            println!("{q} ({:.0} ms, {} shown): {}", r.ms, r.hits.len(), top.join(", "));
        }
        // Things that aren't there return nothing, not their nearest pictures.
        for q in ["a lion", "a red car", "一只老虎"] {
            let r = search(&state, q, None).unwrap();
            println!("{q}: {} shown", r.hits.len());
            assert!(r.hits.is_empty(), "{q}");
        }
        // DSC04020 is an egret eating a fish (the user's own example): in the fish query's top 5.
        let r = search(&state, "an egret with a fish in its beak", Some(event)).unwrap();
        assert!(r.hits.iter().take(5).any(|h| name_of(h.photo).ends_with("DSC04020.ARW")));
    }

    #[test]
    fn only_what_looks_like_the_query_shows() {
        let p = |i: i64, s: f32| (PhotoId(i), s);
        // A lion among cormorants: everything under the floor, nothing shows.
        let none = |_| Tag::Unsaid;
        assert!(shows(vec![p(1, 0.09), p(2, 0.05), p(3, 0.11)], false, none).is_empty());
        // A real match: the floor and the margin from the best (0.20 - 0.04) both apply.
        let got = shows(vec![p(1, 0.20), p(2, 0.17), p(3, 0.15), p(4, 0.13), p(5, 0.10)], false, none);
        assert_eq!(got.iter().map(|s| s.0.0).collect::<Vec<_>>(), vec![1, 2]);
        // A best match just over the floor keeps the ones near it, over the floor.
        let got = shows(vec![p(1, 0.13), p(2, 0.126), p(3, 0.12)], false, none);
        assert_eq!(got.len(), 2);
    }

    /// A tag moves a photo, and an untagged one that looks right stays.
    #[test]
    fn a_species_tag_moves_a_photo_and_hides_no_untagged_one() {
        let p = |i: i64, s: f32| (PhotoId(i), s);
        let tag = |p: PhotoId| match p.0 {
            1 | 2 | 6 => Tag::Named,
            3 => Tag::Unsaid,
            _ => Tag::Other,
        };
        let scores = vec![p(1, 0.17), p(2, 0.15), p(3, 0.18), p(4, 0.175), p(5, 0.14), p(6, 0.10)];
        let order = |only: bool| {
            let mut got = shows(scores.clone(), only, tag);
            got.sort_by(|a, b| b.1.total_cmp(&a.1));
            got.iter().map(|s| s.0.0).collect::<Vec<_>>()
        };
        assert_eq!(order(false), [1, 3, 2, 4], "5 looks a little like it and is tagged as something else");
        assert_eq!(order(true), [1, 3, 2, 4, 6], "only the animal asked for: 6 is one, far away");
    }

    #[test]
    fn each_burst_comes_once_at_its_best_frame() {
        let burst = |p: PhotoId| match p.0 {
            1..=3 => Some(10),
            4 | 5 => Some(20),
            6 => None,
            _ => Some(30),
        };
        let scores =
            vec![(PhotoId(1), 0.1), (PhotoId(2), 0.3), (PhotoId(4), 0.2), (PhotoId(6), 0.9), (PhotoId(7), 0.05)];
        let got = rank(scores.clone(), burst, 10);
        assert_eq!(got, vec![(10, PhotoId(2), 0.3), (20, PhotoId(4), 0.2), (30, PhotoId(7), 0.05)]);
        assert_eq!(rank(scores, burst, 2).len(), 2, "cut at the limit");
    }

    #[test]
    fn a_photo_scores_its_better_view_and_a_missing_subject_counts_nothing() {
        let half = |v: &[f32]| scene::to_f16_bytes(v);
        let mut ix = Index::default();
        ix.put(PhotoId(1), EventId(1), &half(&[1.0, 0.0]), Some(&half(&[0.0, 1.0])));
        ix.put(PhotoId(2), EventId(2), &half(&[0.6, 0.8]), None);
        ix.put(PhotoId(3), EventId(2), &half(&[1.0]), None);
        let s = ix.scores(&[0.0, 1.0], None, &[]);
        assert_eq!(s.iter().map(|s| s.0.0).collect::<Vec<_>>(), [1, 2], "3's vector is another model's length");
        assert!((s[0].1 - 1.0).abs() < 1e-3 && (s[1].1 - 0.8).abs() < 1e-3, "{s:?}");
        assert_eq!(ix.scores(&[0.0, 1.0], Some(EventId(2)), &[]).len(), 1);
        // An event removed from Pickadee shows no photos.
        let shown = ix.scores(&[0.0, 1.0], None, &[EventId(1)]);
        assert_eq!(shown.iter().map(|s| s.0).collect::<Vec<_>>(), vec![PhotoId(2)]);
        // Embedded again: replaced, not twice.
        ix.put(PhotoId(1), EventId(1), &half(&[1.0, 0.0]), None);
        let s = ix.scores(&[0.0, 1.0], None, &[]);
        assert!(s.len() == 2 && s[0].1.abs() < 1e-3, "{s:?}");
    }

    #[test]
    fn fixed_point_scores_as_floats_do() {
        // Two unit vectors of the model's length, the worst case for the sum among them (v with itself).
        let unit = |k: f32| {
            let v: Vec<f32> = (0..768).map(|i| (i as f32 * k).sin()).collect();
            let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            v.iter().map(|x| x / n).collect::<Vec<f32>>()
        };
        let (a, b) = (unit(0.7), unit(0.71));
        let mut ix = Index::default();
        ix.put(PhotoId(1), EventId(1), &scene::to_f16_bytes(&a), None);
        ix.put(PhotoId(2), EventId(1), &scene::to_f16_bytes(&b), None);
        let exact = a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>();
        let s = ix.scores(&a, None, &[]);
        assert!((s[0].1 - 1.0).abs() < 1e-3 && (s[1].1 - exact.max(0.0)).abs() < 1e-3, "{s:?} {exact}");
    }

    /// A burst embedded after the first search is found by the next, and the bar's species
    /// follow the catalog, with no pass over the rest.
    #[test]
    fn a_burst_just_embedded_joins_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let state = crate::state::tests::open_in(&dir.path().join("data"));
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let add = |i: u64| {
            let lib = state.library.lock().unwrap();
            let name = format!("{i}.ARW");
            let event = lib.create_event("Egrets", &dir.path().join(i.to_string()), day, day).unwrap();
            let id = lib.add_photo(&pickadee_library::NewPhoto::new(event, dir.path().join(&name), &name, 1, i)).unwrap();
            lib.save_scene_vector(id, scene::MODEL, &scene::to_f16_bytes(&[0.0, 1.0]), None).unwrap();
            id
        };
        let path = catalog_path(&state);
        let photos = || with_index(&state, &path, |ix| ix.photos.clone()).unwrap();
        let first = add(1);
        embedded(&state, first);
        assert!(state.search.index.read().unwrap().is_none(), "nothing read before a search");
        assert_eq!(photos(), [first]);
        let second = add(2);
        assert_eq!(photos(), [first], "not read again by a search");
        embedded(&state, second);
        embedded(&state, second);
        assert_eq!(photos(), [first, second]);
        // The catalog's version, as the search's connection sees it, moves with a write.
        let version = || with_catalog(&state, &path, |lib| lib.data_version()).unwrap();
        let before = version();
        assert_eq!(version(), before);
        add(3);
        assert_ne!(version(), before);
    }

    /// No `models\scene`: `warm` fails and nothing stays loaded; the next search tries again.
    #[test]
    fn warm_without_the_model_leaves_nothing_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let state = crate::state::tests::open_in(&dir.path().join("data"));
        assert!(warm(&state, &dir.path().join("no-scene")).is_err());
        assert!(state.search.text.lock().unwrap().is_none());
    }

    /// The real text tower, loaded at start: the first search after it doesn't load it again.
    /// `cargo test -p pickadee-app --release -- --ignored real_warm --nocapture`.
    #[test]
    #[ignore]
    fn real_warm_loads_the_text_tower_once() {
        let dir = tempfile::tempdir().unwrap();
        let state = crate::state::tests::open_in(&dir.path().join("data"));
        warm(&state, &text_dir().unwrap()).unwrap();
        assert!(state.search.text.lock().unwrap().is_some());
        let r = search(&state, "a heron in the reeds", None).unwrap();
        println!("first search after warm: {:.0} ms", r.ms);
        assert!(r.ms < 1000.0, "{:.0} ms: the model loaded again", r.ms);
    }

    /// Where a search's time goes, on a copy of a real catalog (never the live one):
    /// `PICKADEE_SEARCH_BENCH=<data folder with catalog.sqlite>`, then
    /// `cargo test -p pickadee-app --release -- --ignored search_speed --nocapture`.
    #[test]
    #[ignore]
    fn search_speed() {
        let Some(data) = std::env::var_os("PICKADEE_SEARCH_BENCH") else { return };
        let state = crate::state::tests::open_in(Path::new(&data));
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
        let t = Instant::now();
        warm(&state, &text_dir().unwrap()).unwrap();
        println!("warm {:.0} ms", ms(t));
        let path = catalog_path(&state);
        for _ in 0..2 {
            let t = Instant::now();
            let ix = Index::read(&Library::open_reader(&path).unwrap(), &path).unwrap();
            println!("read index {:.0} ms, {} photos", ms(t), ix.photos.len());
            let t = Instant::now();
            let animals = Animals::read(&Library::open_reader(&path).unwrap(), &state.geo()).unwrap();
            println!("read species {:.0} ms, {}", ms(t), animals.page("", usize::MAX).total);
        }
        {
            let q = vector(&state, "a kingfisher in flight").unwrap();
            let t = Instant::now();
            let scores = with_index(&state, &path, |ix| ix.scores(&q, None, &[])).unwrap();
            println!("score {:.1} ms", ms(t));
            let t = Instant::now();
            let seen = animals(&state).unwrap().0;
            let named = seen.named("a kingfisher in flight").unwrap();
            let shown = shows(scores, false, |p| named.tag(p.0));
            println!("tags {:.1} ms, {} photos", ms(t), shown.len());
        }
        let ask = |label: &str| {
            for q in ["kingfisher", "kingfisher in flight", "a kingfisher in flight", "kingfisher in flight"] {
                state.search.queries.lock().unwrap().retain(|(k, _)| k != q || label == "again");
                let t = Instant::now();
                let animals = animals(&state).unwrap().0.page(q, 4).total;
                let looked_up = ms(t);
                let r = search(&state, q, None).unwrap();
                println!("{label}: {q:?} animals {looked_up:.1} ms ({animals}), photos {:.0} ms, {}", r.ms, r.hits.len());
            }
        };
        ask("quiet");
        ask("again");
        {
            // A screen reading, and the engine at work: neither holds a search now.
            let _screen = state.reader.lock().unwrap();
            let _writer = state.library.lock().unwrap();
            ask("others at work");
        }
        let t = Instant::now();
        let some = with_index(&state, &path, |ix| ix.photos[0]).unwrap();
        embedded(&state, some);
        println!("a burst joins the index in {:.1} ms", ms(t));
        // What each query of queries.txt finds, for rank.py's sheets and counts.
        let queries = std::fs::read_to_string(Path::new(&data).join("queries.txt")).unwrap_or_default();
        let found: Vec<(String, Vec<(i64, f32)>)> = queries
            .lines()
            .filter(|q| !q.trim().is_empty())
            .map(|q| {
                let r = search(&state, q.trim(), None).unwrap();
                (q.trim().to_string(), r.hits.iter().map(|h| (h.photo, h.score)).collect())
            })
            .collect();
        std::fs::write(Path::new(&data).join("found.json"), serde_json::to_string(&found).unwrap()).unwrap();
    }
}

#[cfg(test)]
mod vectors {
    use super::*;

    /// The queries' vectors, for ranking trials outside the app: reads `queries.txt` (one a line) in
    /// `PICKADEE_SEARCH_BENCH` and writes `queries.json` beside it.
    #[test]
    #[ignore]
    fn query_vectors() {
        let Some(data) = std::env::var_os("PICKADEE_SEARCH_BENCH") else { return };
        let dir = Path::new(&data);
        let mut text = SceneText::load(&text_dir().unwrap()).unwrap();
        let out: Vec<(String, Vec<f32>)> = std::fs::read_to_string(dir.join("queries.txt"))
            .unwrap()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| (l.trim().to_string(), text.embed(l.trim()).unwrap()))
            .collect();
        std::fs::write(dir.join("queries.json"), serde_json::to_string(&out).unwrap()).unwrap();
    }
}