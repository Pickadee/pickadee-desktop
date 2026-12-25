//! Everything the app shares between windows, commands and the `pickadee://` protocol.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use pickadee_library::{Library, PhotoId};
use pickadee_raw::{CfaImage, Histogram};

use crate::cache::{Cache, Stopped};
use crate::config::Config;

/// At most this many raws kept decoded; the memory budget (`raw_budget`) is what usually limits.
pub const RAW_CACHE: usize = 64;
/// Raws are read ahead and decoded by this many at once: one decodes while the other reads.
pub const RAW_READERS: usize = 2;
/// Small embedded JPEGs kept (~250 KB each): well ahead of the current photo.
pub const PREVIEW_CACHE: usize = 60;
/// A raw is read in pieces this big, so a read for a photo no longer wanted stops soon (fast-events
/// stage A §5.3): 4 MB is about 40 ms of the gigabit link, and pieces read as fast as one read (§2.1).
pub const PIECE: usize = 4 * 1024 * 1024;
/// The read-ahead of raws starts once the photo on screen has stayed this long (§5.3).
pub const SETTLE: Duration = Duration::from_millis(120);

/// Memory for decoded raws read ahead (plan 2026-12-15-raw-read-ahead): a quarter of the computer's, from
/// 1 to 6 GB; 2 GB when it isn't known. A 61 MP raw takes 122 MB, a 26 MP one 52 MB: 4 GB holds
/// about 30 and 75.
pub fn raw_budget(memory_gb: u64) -> u64 {
    const GB: u64 = 1 << 30;
    if memory_gb == 0 {
        return 2 * GB;
    }
    (memory_gb * GB / 4).clamp(GB, 6 * GB)
}

/// A raw ready for the page.
pub struct Decoded {
    /// Cropped to the image area.
    pub image: CfaImage,
    /// White-balanced camera RGB → linear sRGB, row-major.
    pub cam: [f32; 9],
    pub histogram: Histogram,
    /// Gain that brings the raw to the camera JPEG's brightness.
    pub exposure: f32,
    pub read_ms: f64,
    pub decode_ms: f64,
    /// Read from its copy on this computer, not from the library (packs/raws.rs).
    pub local: bool,
}

impl Decoded {
    /// The memory it holds: its sensor data, two bytes a pixel.
    pub fn weight(&self) -> u64 {
        (self.image.data.len() * 2) as u64
    }
}

/// This session's undo and redo stacks, one pair per event (spec §10.3: Ctrl+Z, Ctrl+Shift+Z).
/// With several events open in tabs, each tab undoes only its own decisions. The decision log
/// keeps everything; these only say which actions to replay.
#[derive(Default)]
pub struct History {
    pub undo: std::collections::HashMap<pickadee_library::EventId, Vec<pickadee_library::ActionId>>,
    pub redo: std::collections::HashMap<pickadee_library::EventId, Vec<pickadee_library::ActionId>>,
    /// The Videos view's own: a Ctrl+Z there undoes clips' decisions only.
    pub video_undo: std::collections::HashMap<pickadee_library::EventId, Vec<pickadee_library::VideoActionId>>,
    pub video_redo: std::collections::HashMap<pickadee_library::EventId, Vec<pickadee_library::VideoActionId>>,
}

impl History {
    /// A new action in `event`: it can be undone, and that event's redo stack is cleared.
    pub fn remember(&mut self, event: pickadee_library::EventId, action: pickadee_library::ActionId) {
        self.undo.entry(event).or_default().push(action);
        self.redo.entry(event).or_default().clear();
    }

    /// The same for a clip's decision, on the Videos view's own stacks.
    pub fn remember_video(&mut self, event: pickadee_library::EventId, action: pickadee_library::VideoActionId) {
        self.video_undo.entry(event).or_default().push(action);
        self.video_redo.entry(event).or_default().clear();
    }
}

pub struct AppState {
    /// Settings; Settings can change them while the app runs. Its data folder is always the open
    /// catalog's (thumbnails are kept beside it).
    pub config: Mutex<Config>,
    /// A data folder saved in Settings, used from the next start (see `save_settings`).
    pub data_next: Mutex<Option<PathBuf>>,
    pub library: Arc<Mutex<Library>>,
    /// A second, read-only connection to the same catalog (fast-events stage A §5.1): the screens'
    /// reads. WAL lets it read while `library` writes, so a long write never holds a screen. The
    /// engine, the NAS reader and decisions keep `library`.
    pub reader: Arc<Mutex<Library>>,
    /// A third, read-only one for the image routes and the caches' loaders: a photo's path and
    /// row never wait behind a screen's reads on `reader`.
    pub paths: Arc<Mutex<Library>>,
    pub raws: Cache<i64, Decoded>,
    /// The photo on screen, as the last read-ahead said: the raws' filler copies from it on.
    pub raws_focus: Mutex<Option<i64>>,
    pub previews: Cache<i64, Vec<u8>>,
    /// The newest events' pictures kept on this computer (packs.rs).
    pub packs: Arc<crate::packs::Packs>,
    /// Card import state (see `cards.rs`).
    pub cards: crate::cards::CardState,
    /// A developer run (PICKADEE_CONFIG, PICKADEE_DATA, PICKADEE_LIBRARY, PICKADEE_SAMPLES): Save is refused, so
    /// they never end up in the real config file.
    pub settings_locked: bool,
    /// The first-run setup shows (plan shell-a; see `config::first_run`): set once the catalog is
    /// open, cleared at its end.
    pub first_run: AtomicBool,
    /// Decisions made this session, for undo and redo. Never hold it while locking `library`.
    pub history: Mutex<History>,
    /// The engine host's status and the photo on screen (see engine.rs).
    pub engine: crate::engine::EngineState,
    /// The personal ranker's model in use (see ranker.rs).
    pub ranker: crate::ranker::RankerState,
    /// The check lines in use: Training's `thresholds.json` when it fits, else the built-in ones
    /// (see follow.rs). Read through `lines()`.
    lines: std::sync::RwLock<Arc<pickadee_engine::suggest::Thresholds>>,
    /// A photo Training asked to open when it started Desktop (`--open-photo`), until the page
    /// takes it (see training.rs).
    pub open_photo: Mutex<Option<i64>>,
    /// The NAS's found events: what Home shows of finding and reading them (see nas.rs).
    pub nas: crate::nas::NasState,
    /// Relinking by hand (relink.rs).
    pub relink: crate::relink::RelinkState,
    /// Whether the library folder answers (see storage.rs).
    pub storage: crate::storage::StorageState,
    /// Scene search's text model and vectors, loaded on the first search (see search.rs).
    pub search: crate::search::SearchState,
    /// The species region filter's files, loaded on first use (see geo.rs).
    geo: std::sync::RwLock<Option<Arc<crate::geo::Geo>>>,
    /// The species guide's requests (Wikipedia and Wikidata). Developer switch
    /// `PICKADEE_DEV_OFFLINE`: every request fails, as with no network.
    pub fetch: Arc<dyn crate::fetch::Fetch>,
}

impl AppState {
    pub fn open(config: Config, settings_locked: bool) -> Result<Self> {
        let library = open_catalog(&config).with_context(|| format!("opening {}", config.data.display()))?;
        follow_root(&library, &config.library);
        let library = Arc::new(Mutex::new(library));
        // After the main connection: it made the catalog and its WAL files.
        let reader = Library::open_reader(&config.catalog()).context("opening the catalog to read")?;
        let reader = Arc::new(Mutex::new(reader));
        let paths = Library::open_reader(&config.catalog()).context("opening the catalog to read")?;
        let paths = Arc::new(Mutex::new(paths));
        let packs = Arc::new(crate::packs::Packs::new(&config));
        let storage = crate::storage::StorageState::default();
        let (of, kept, away) = (Arc::clone(&paths), Arc::clone(&packs), storage.offline_flag());
        let raws = Cache::new(RAW_CACHE, RAW_READERS, move |id: &i64, keep_going: &dyn Fn() -> bool| {
            load_raw_kept(&of, &kept, !away.load(Ordering::SeqCst), *id, keep_going)
        })
        .settle(SETTLE)
        .budget(raw_budget(crate::report::this_pc().memory_gb), Decoded::weight);
        let (of, kept) = (Arc::clone(&paths), Arc::clone(&packs));
        let previews = Cache::new(PREVIEW_CACHE, 2, move |id: &i64, _: &dyn Fn() -> bool| {
            // The pack's first: read ahead from this computer, the library's link stays free.
            if let Some(jpeg) = kept.preview(*id) {
                return Ok(jpeg);
            }
            let photo = of.lock().unwrap().photo(PhotoId(*id))?;
            let jpeg = load_preview(&photo.path)?;
            kept.keep_preview(&photo, jpeg.clone());
            Ok(jpeg)
        });
        Ok(Self {
            config: Mutex::new(config),
            data_next: Mutex::new(None),
            library,
            reader,
            paths,
            raws,
            raws_focus: Mutex::new(None),
            previews,
            packs,
            cards: crate::cards::CardState::default(),
            settings_locked,
            first_run: AtomicBool::new(false),
            history: Mutex::new(History::default()),
            engine: crate::engine::EngineState::default(),
            ranker: crate::ranker::RankerState::default(),
            lines: std::sync::RwLock::new(Arc::new(pickadee_engine::suggest::Thresholds::builtin())),
            open_photo: Mutex::new(None),
            nas: crate::nas::NasState::default(),
            relink: crate::relink::RelinkState::default(),
            storage,
            search: crate::search::SearchState::default(),
            geo: std::sync::RwLock::new(None),
            fetch: if std::env::var_os("PICKADEE_DEV_OFFLINE").is_some() {
                Arc::new(crate::fetch::Offline)
            } else {
                Arc::new(crate::fetch::Http)
            },
        })
    }

    /// What Settings shows (the `settings` command): the running settings, with a data folder
    /// saved for the next start.
    pub fn settings(&self) -> Config {
        let next = self.data_next.lock().unwrap().clone();
        crate::config::shown(&self.config.lock().unwrap(), next.as_deref())
    }

    /// Settings' Save: `settings` go to `file` and apply at once, but for the data folder: the
    /// catalog stays open where it is, so a new one is used from the next start.
    pub fn save_settings(&self, file: &Path, settings: Config) -> Result<(), String> {
        let settings = settings.tidy();
        crate::config::check_folders(&settings)?;
        let running = self.config.lock().unwrap().clone();
        let (now, next) = crate::config::saved_while_running(&running, settings.clone());
        settings.save(file).map_err(|e| format!("{e:#}"))?;
        // The catalog's paths follow a new library folder before anything uses it: held, the
        // catalog's lock keeps an import or the NAS look from running between the two.
        let lib = self.library.lock().unwrap();
        let moved = now.library != running.library && follow_root(&lib, &now.library);
        self.packs.follow(&now);
        *self.config.lock().unwrap() = now;
        *self.data_next.lock().unwrap() = next;
        drop(lib);
        if moved {
            self.nas.look_again();
        }
        Ok(())
    }

    /// The end of the first run (plan shell-a): `settings` are saved to `file` and applied, and the
    /// library's events are looked for, as Look again does. Developer folders still win for the
    /// library; the data folder is the one chosen (in a developer run it started
    /// as `PICKADEE_DATA`). A data folder other than the open catalog's is made ready first, its folder
    /// and its catalog, and the catalog opened there takes the open one's place: at a first run the
    /// catalog has no event, so no tab, no history and nothing cached refers to it. A folder that
    /// isn't a full path, or one Pickadee can't use, saves nothing and makes nothing; a config file it
    /// can't write saves nothing, but leaves the new data folder and its empty catalog behind.
    /// Refused once Pickadee is set up. A developer run (`config::dev_overrides`) takes only a data
    /// folder without a catalog yet, so a typed path can't open a real catalog; the installed app
    /// reuses one already there.
    pub fn finish_first_run(
        &self,
        file: &Path,
        settings: Config,
        var: impl Fn(&str) -> Option<String>,
    ) -> Result<(), String> {
        if !self.first_run.load(Ordering::SeqCst) {
            return Err("Pickadee is set up already: Settings changes it.".into());
        }
        // The models folder is chosen apart from this form (models.rs), maybe since it was read.
        let models = self.config.lock().unwrap().models.clone();
        let settings = Config { models, ..settings.tidy() };
        // Before anything is made: a relative folder would land beside wherever Pickadee was started.
        crate::config::check_folders(&settings)?;
        let developer = crate::config::dev_overrides(&var);
        let running = Config { data: settings.data.clone(), ..settings.clone().with_overrides(&var) };
        let open = self.config.lock().unwrap().data.clone();
        let reopened = if running.data == open {
            None
        } else {
            // Whether the catalog is there can't be known: refused too (it fails closed).
            if developer && running.catalog().try_exists().unwrap_or(true) {
                return Err("A developer first run opens only a new data folder.".into());
            }
            let catalog = open_catalog(&running)
                .map_err(|e| format!("Pickadee can't use {}: {}", running.data.display(), e.root_cause()))?;
            let reader = || {
                Library::open_reader(&running.catalog())
                    .map_err(|e| format!("Pickadee can't use {}: {}", running.data.display(), e.root_cause()))
            };
            Some((catalog, reader()?, reader()?))
        };
        settings.save(file).map_err(|e| format!("Pickadee couldn't save its settings: {e:#}"))?;
        if let Some((catalog, reader, paths)) = reopened {
            *self.library.lock().unwrap() = catalog;
            *self.reader.lock().unwrap() = reader;
            *self.paths.lock().unwrap() = paths;
        }
        follow_root(&self.library.lock().unwrap(), &running.library);
        self.packs.follow(&running);
        *self.config.lock().unwrap() = running;
        *self.data_next.lock().unwrap() = None;
        self.first_run.store(false, Ordering::SeqCst);
        self.nas.look_again();
        Ok(())
    }

    /// The check lines the suggestions use now, with the user's own from Settings.
    pub fn lines(&self) -> Arc<pickadee_engine::suggest::Thresholds> {
        let lines = Arc::clone(&self.lines.read().unwrap());
        let choice = self.config.lock().unwrap().suggest;
        if lines.choice == choice {
            return lines;
        }
        Arc::new(pickadee_engine::suggest::Thresholds { choice, ..(*lines).clone() })
    }

    /// Puts check lines that fit in use (follow.rs).
    pub fn set_lines(&self, lines: pickadee_engine::suggest::Thresholds) {
        *self.lines.write().unwrap() = Arc::new(lines);
    }

    pub fn geo(&self) -> Arc<crate::geo::Geo> {
        if let Some(geo) = &*self.geo.read().unwrap() {
            return Arc::clone(geo);
        }
        Arc::clone(self.geo.write().unwrap().get_or_insert_with(|| Arc::new(crate::geo::Geo::load())))
    }

    /// The species lists were downloaded: what was read without them is read again.
    pub fn forget_geo(&self) {
        *self.geo.write().unwrap() = None;
        self.search.forget_animals();
    }
}

/// The catalog in `config`'s data folder: the folder made if new, the catalog too. Moves a crash
/// left half way are settled once the NAS answers (storage.rs), not here: Pickadee starts without
/// waiting on a share that may not answer.
fn open_catalog(config: &Config) -> Result<Library> {
    std::fs::create_dir_all(&config.data)?;
    let library = Library::open(&config.catalog())?;
    // The catalog never gives an id twice from here: pictures cached under an id before may be
    // another photo's. Not done: they are served as before, and it is tried again next start.
    let clips = library.imported_clips().map(|c| c.into_iter().map(|v| v.0).collect::<Vec<_>>());
    if let Err(e) = clips.and_then(|clips| crate::thumbs::forget_reused_ids(&config.thumbs(), &clips)) {
        eprintln!("the thumbnails cached before ids were unique are still used: {e:#}");
    }
    Ok(library)
}

/// Moves the catalog's event folders and file paths under the library folder `root` (the NAS at a
/// new address): otherwise imports go on writing to the old one and the NAS look finds every event
/// again. True when paths moved. A failure is logged and leaves the catalog as it was.
fn follow_root(lib: &Library, root: &Path) -> bool {
    match lib.follow_root(root) {
        Ok(Some(m)) => {
            eprintln!(
                "pickadee: library moved from {} to {}: {} events follow it, {} found again there dropped",
                m.from.display(),
                root.display(),
                m.events,
                m.dropped
            );
            true
        }
        Ok(None) => false,
        Err(e) => {
            eprintln!("pickadee: the catalog couldn't follow the library to {}: {e:#}", root.display());
            false
        }
    }
}

pub fn photo_path(library: &Mutex<Library>, id: i64) -> Result<PathBuf> {
    Ok(library.lock().unwrap().photo(PhotoId(id))?.path)
}

fn is_jpeg(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
}

/// The camera's smallest embedded JPEG at least 1600 px wide (or the JPG itself), for first paint.
pub fn load_preview(path: &Path) -> Result<Vec<u8>> {
    if is_jpeg(path) {
        return crate::unreadable::read_jpeg(path);
    }
    pickadee_raw::read_small_jpeg(path, 1600).map_err(|e| crate::unreadable::raw_file(path, e))
}

/// The full-size embedded JPEG (or the JPG itself), for 100% crops of the camera's rendering.
pub fn load_full_jpeg(path: &Path) -> Result<Vec<u8>> {
    if is_jpeg(path) {
        return crate::unreadable::read_jpeg(path);
    }
    pickadee_raw::read_embedded_jpeg(path).map_err(|e| crate::unreadable::raw_file(path, e))
}

/// All of `from` (`size` bytes, a hint), in `PIECE` pieces, asking `keep_going` before each: told
/// to stop, it reads no more and returns `Stopped`.
pub fn read_in_pieces(mut from: impl Read, size: u64, keep_going: &dyn Fn() -> bool) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(size as usize);
    loop {
        if !keep_going() {
            return Err(Stopped.into());
        }
        let n = (&mut from).take(PIECE as u64).read_to_end(&mut bytes)?;
        if n < PIECE {
            return Ok(bytes);
        }
    }
}

/// Photo `id`'s raw for the screen and the read-ahead (spec §7.2): from its copy on this computer when
/// there is a good one, else from the library (`online`), whose bytes are then kept as its copy,
/// after the decode and without holding anything up.
fn load_raw_kept(
    paths: &Mutex<Library>,
    packs: &Arc<crate::packs::Packs>,
    online: bool,
    id: i64,
    keep_going: &dyn Fn() -> bool,
) -> Result<Decoded> {
    let photo = paths.lock().unwrap().photo(PhotoId(id))?;
    // Not read, and never taken for a raw Pickadee can't decode: `/preview` and `/jpeg` show it whole.
    if is_jpeg(&photo.path) || pickadee_raw::named_heif(&photo.path) {
        anyhow::bail!("{} is a picture itself: it has no raw", photo.original_name);
    }
    if let Some(copy) = packs.local_raw(id, &photo.path, online) {
        // A copy that can't be read or decoded: the library's original is read instead.
        if let Ok((bytes, read_ms)) = read_raw(&copy, keep_going) {
            return decode_ahead(&photo.path, &bytes, read_ms).map(|d| Decoded { local: true, ..d });
        }
    }
    anyhow::ensure!(online, "the library is away and {} isn't kept on this computer", photo.path.display());
    let (bytes, read_ms) = read_raw(&photo.path, keep_going)?;
    let decoded = decode_ahead(&photo.path, &bytes, read_ms)?;
    let packs = Arc::clone(packs);
    std::thread::spawn(move || packs.keep_raw(id, photo.event.0, &photo.path, &bytes));
    Ok(decoded)
}

/// All of the file at `path`, read in pieces (stopped once `keep_going` says so), and how long it took.
fn read_raw(path: &Path, keep_going: &dyn Fn() -> bool) -> Result<(Vec<u8>, f64)> {
    let start = Instant::now();
    let file = std::fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    match read_in_pieces(file, size, keep_going) {
        Ok(bytes) => Ok((bytes, start.elapsed().as_secs_f64() * 1000.0)),
        // Left as it is, so `/shared` knows it for what it is.
        Err(e) if e.is::<Stopped>() => Err(e),
        Err(e) => Err(e.context(format!("reading {}", path.display()))),
    }
}

/// The read-ahead decodes one raw at a time (plan 2026-12-15-raw-read-ahead): a decode already
/// uses several cores, so two at once each take longer and the next photo comes later; its readers
/// still read the next file meanwhile. The screen's own load never waits for it.
static DECODING: Mutex<()> = Mutex::new(());

/// `decode_raw`, one at a time when read ahead (`DECODING`).
fn decode_ahead(path: &Path, bytes: &[u8], read_ms: f64) -> Result<Decoded> {
    let _one = crate::cache::reading_ahead().then(|| DECODING.lock().unwrap_or_else(|e| e.into_inner()));
    decode_raw(path, bytes, read_ms)
}

/// `bytes`, all of the raw at `path`, decoded. Its exposure target is the camera's small JPEG in the
/// same bytes: the file is read once.
fn decode_raw(path: &Path, bytes: &[u8], read_ms: f64) -> Result<Decoded> {
    let start = Instant::now();
    let image = pickadee_raw::decode(bytes)
        .map_err(|e| crate::unreadable::raw(path, bytes, e))
        .with_context(|| format!("decoding {}", path.display()))?
        .cropped();
    let cam = pickadee_raw::rgb_from_cam(&image.matrix).unwrap_or(pickadee_raw::IDENTITY);
    let histogram = pickadee_raw::histogram(&image);
    // The camera's smallest JPEG is enough to know how bright it made the photo.
    let target =
        pickadee_raw::small_jpeg_in(bytes, 1).ok().and_then(|jpeg| crate::tone::jpeg_green_mean(&jpeg)).unwrap_or(0.18);
    let exposure = crate::tone::exposure_gain(&image, target);
    let decode_ms = start.elapsed().as_secs_f64() * 1000.0;
    Ok(Decoded { image, cam, histogram, exposure, read_ms, decode_ms, local: false })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::atomic::Ordering::SeqCst;

    /// Plan 2026-12-15-raw-read-ahead, measured on the raws of `PICKADEE_PACK_RIG` (a library as a
    /// network path, each event's raws in `camera`): one raw from the library and from its copy on
    /// this computer, then how long the next ten take to be ready in memory after the user stops, as before
    /// (one reader, the library) and after (two readers, copies on this computer).
    #[test]
    #[ignore = "measures a rig named by PICKADEE_PACK_RIG"]
    fn measure_read_ahead_on_the_rig() {
        let rig = PathBuf::from(std::env::var("PICKADEE_PACK_RIG").expect("PICKADEE_PACK_RIG names a library"));
        let mut raws: Vec<PathBuf> = std::fs::read_dir(&rig)
            .unwrap()
            .flatten()
            .flat_map(|e| std::fs::read_dir(e.path().join("camera")).unwrap().flatten().map(|f| f.path()))
            .collect();
        raws.sort();
        raws.truncate(40);
        let dir = tempfile::tempdir().unwrap();
        let config = Config { data: dir.path().join("data"), local_copies_gb: 20, ..Config::default() };
        let packs = Arc::new(crate::packs::Packs::new(&config));
        let median = |mut v: Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        let once = |path: &Path| {
            let start = Instant::now();
            let (bytes, read_ms) = read_raw(path, &|| true).unwrap();
            decode_raw(path, &bytes, read_ms).unwrap();
            (read_ms, start.elapsed().as_secs_f64() * 1000.0)
        };
        // One raw, read and decoded: from the library, then copied, then from the copy.
        let (mut lib, mut local) = (Vec::new(), Vec::new());
        for (id, path) in raws.iter().take(10).enumerate() {
            lib.push(once(path));
            assert!(packs.copy_raw(id as i64, 1, path, &|| true).unwrap(), "copied");
            local.push(once(&packs.local_raw(id as i64, path, true).unwrap()));
        }
        let size = raws.iter().take(10).map(|p| p.metadata().unwrap().len()).sum::<u64>() / 10;
        println!("raws of {:.0} MB on average", size as f64 / 1e6);
        println!(
            "one raw, read / read and decoded: library {:.0} / {:.0} ms, this computer {:.0} / {:.0} ms",
            median(lib.iter().map(|t| t.0).collect()),
            median(lib.iter().map(|t| t.1).collect()),
            median(local.iter().map(|t| t.0).collect()),
            median(local.iter().map(|t| t.1).collect())
        );
        // The next ten ready in memory once the user stops.
        // The rig's share answers from memory: reads from the library take the user's link instead,
        // 107 MB/s shared by every read (spec §2.1).
        let link = Arc::new(Mutex::new(()));
        let ten = |readers: usize, from_copies: bool, first: usize, one_decode: bool| {
            let (paths, kept, link) = (raws.clone(), Arc::clone(&packs), Arc::clone(&link));
            let cache = Cache::new(64, readers, move |id: &i64, keep_going: &dyn Fn() -> bool| {
                let path = &paths[*id as usize];
                let read = if from_copies { kept.local_raw(*id, path, true).unwrap() } else { path.clone() };
                let (bytes, read_ms) = read_raw(&read, keep_going)?;
                if !from_copies {
                    let _link = link.lock().unwrap();
                    std::thread::sleep(Duration::from_secs_f64(bytes.len() as f64 / 107e6));
                }
                if one_decode { decode_ahead(path, &bytes, read_ms) } else { decode_raw(path, &bytes, read_ms) }
            });
            let ids: Vec<i64> = (first as i64..first as i64 + 10).collect();
            if from_copies {
                for &id in &ids {
                    packs.copy_raw(id, 1, &raws[id as usize], &|| true).unwrap();
                }
            }
            let start = Instant::now();
            cache.want(ids.iter().copied());
            cache.prefetch(ids.clone());
            let mut ready = Vec::new();
            while ready.len() < ids.len() {
                for id in &ids {
                    if !ready.iter().any(|(i, _)| i == id) && cache.contains(id) {
                        ready.push((*id, start.elapsed().as_secs_f64()));
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            ready.iter().map(|(_, t)| *t).collect::<Vec<_>>()
        };
        for (label, readers, copies, first, one) in [
            ("before: one reader, library over the link", 1, false, 0, false),
            ("after, not on this computer yet: two readers, one decode at a time, the link", 2, false, 10, true),
            ("two readers on this computer, decodes together", 2, true, 20, false),
            ("after, on this computer: two readers, one decode at a time", 2, true, 30, true),
        ] {
            let t = ten(readers, copies, first, one);
            println!(
                "{label}: next photo ready in {:.2} s, the next 3 in {:.2} s, all 10 in {:.2} s",
                t[0],
                t[2],
                t[9]
            );
        }
    }

    #[test]
    fn the_raw_budget_is_a_quarter_of_the_memory_within_bounds() {
        const GB: u64 = 1 << 30;
        assert_eq!(raw_budget(0), 2 * GB, "unknown");
        assert_eq!(raw_budget(2), GB, "at least 1 GB");
        assert_eq!(raw_budget(16), 4 * GB);
        assert_eq!(raw_budget(64), 6 * GB, "at most 6 GB");
    }

    /// Pickadee opened on the data folder `data`, its library folder beside it (never the NAS).
    pub fn open_in(data: &Path) -> AppState {
        let library = data.parent().unwrap_or(data).join("library");
        AppState::open(Config { data: data.to_path_buf(), library, ..Config::default() }, false).unwrap()
    }

    /// The same, at a first run.
    fn first_run_in(data: &Path) -> AppState {
        let state = open_in(data);
        state.first_run.store(true, SeqCst);
        state
    }

    fn day() -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap()
    }

    /// A JPG or a HEIF asked for as a raw isn't taken for a raw Pickadee can't decode (that is kept in the
    /// catalog, and hides the photo): it isn't even read.
    #[test]
    fn a_picture_asked_for_as_a_raw_is_not_an_unsupported_raw() {
        let dir = tempfile::tempdir().unwrap();
        let state = open_in(&dir.path().join("data"));
        let packs = Arc::new(crate::packs::Packs::new(&state.config.lock().unwrap()));
        for name in ["DSC1.JPG", "DSC2.HIF"] {
            let id = {
                let lib = state.library.lock().unwrap();
                let event = lib.create_event(name, &dir.path().join(name), day(), day()).unwrap();
                lib.add_photo(&pickadee_library::NewPhoto::new(event, dir.path().join(name), name, 1, 1)).unwrap().0
            };
            let e = load_raw_kept(&state.library, &packs, true, id, &|| true).err().unwrap();
            assert!(format!("{e:#}").contains("no raw") && crate::unreadable::in_chain(&e).is_none(), "{e:#}");
        }
    }

    #[test]
    fn a_raw_is_read_in_pieces_and_stops_when_told() {
        use std::sync::atomic::AtomicUsize;
        let data = vec![7u8; 10 * 1024 * 1024 + 5];
        assert_eq!(read_in_pieces(&data[..], data.len() as u64, &|| true).unwrap(), data, "all of it");
        let exact = vec![1u8; 2 * PIECE];
        assert_eq!(read_in_pieces(&exact[..], exact.len() as u64, &|| true).unwrap().len(), 2 * PIECE);
        // Told to stop after the first piece: no more is read.
        let asked = AtomicUsize::new(0);
        let mut rest = &data[..];
        let e = read_in_pieces(&mut rest, data.len() as u64, &|| asked.fetch_add(1, SeqCst) == 0).unwrap_err();
        assert!(e.is::<crate::cache::Stopped>(), "{e:#}");
        assert_eq!(data.len() - rest.len(), PIECE, "one piece read");
    }

    #[test]
    fn the_reader_reads_while_the_library_is_locked() {
        let dir = tempfile::tempdir().unwrap();
        let state = open_in(&dir.path().join("data"));
        let held = state.library.lock().unwrap();
        held.create_event("Egrets", &dir.path().join("library").join("2026_Egrets"), day(), day()).unwrap();
        // The main connection is held: the reader still answers, and sees its commit.
        assert_eq!(state.reader.lock().unwrap().event_count().unwrap(), 1);
        drop(held);
    }

    #[test]
    fn a_photos_path_never_waits_on_a_screens_read() {
        let dir = tempfile::tempdir().unwrap();
        let state = Arc::new(open_in(&dir.path().join("data")));
        let folder = dir.path().join("library").join("2026_Egrets");
        let photo = {
            let lib = state.library.lock().unwrap();
            let event = lib.create_event("Egrets", &folder, day(), day()).unwrap();
            let new = pickadee_library::NewPhoto::new(event, folder.join("DSC00001.ARW"), "DSC00001.ARW", 1, 2);
            lib.add_photo(&new).unwrap()
        };
        // A screen's read holds the reader: the path, and a loader's read of the photo, still come.
        let _screen = state.reader.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let s = Arc::clone(&state);
        std::thread::spawn(move || {
            let path = photo_path(&s.paths, photo.0).map_err(|e| format!("{e:#}"));
            let loaded = s.previews.get(&photo.0).is_err();
            let _ = tx.send((path, loaded));
        });
        let (path, failed) = rx.recv_timeout(Duration::from_secs(5)).expect("waited on the screen's read");
        assert_eq!(path.unwrap(), folder.join("DSC00001.ARW"));
        assert!(failed, "no such file, but an answer");
    }

    #[test]
    fn finishing_the_first_run_on_a_new_data_folder_opens_its_catalog_and_saves() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let state = first_run_in(&first);
        let file = dir.path().join("config").join("config.toml");
        let chosen = Config {
            data: dir.path().join("chosen"),
            library: dir.path().join("library"),
            iso_cutoff: 3200,
            ..Config::default()
        };
        // A developer run: its library still wins; the data folder is the one chosen.
        let var = |k: &str| match k {
            "PICKADEE_LIBRARY" => Some(dir.path().join("dev library").display().to_string()),
            "PICKADEE_DATA" => Some(first.display().to_string()),
            _ => None,
        };
        state.finish_first_run(&file, chosen.clone(), var).unwrap();
        assert!(!state.first_run.load(SeqCst), "the flag is cleared");
        assert_eq!(Config::load(&file).unwrap(), chosen, "saved to the config file as chosen");
        assert!(chosen.catalog().exists(), "the new folder has its catalog");
        let running = state.config.lock().unwrap().clone();
        assert_eq!((running.data, running.iso_cutoff), (chosen.data.clone(), 3200));
        assert_eq!(running.library, dir.path().join("dev library"), "developer folders still win");
        assert_eq!(state.settings().data, chosen.data, "Settings shows it, nothing waits");
        // The open catalog is the new folder's: an event made through Pickadee lands in that file.
        state
            .library
            .lock()
            .unwrap()
            .create_event("Egrets", &dir.path().join("library").join("2026_Egrets"), day(), day())
            .unwrap();
        assert!(state.reader.lock().unwrap().has_events().unwrap(), "the reader reads the new catalog too");
        assert!(state.paths.lock().unwrap().has_events().unwrap(), "and the image routes' one");
        assert!(Library::open(&chosen.catalog()).unwrap().has_events().unwrap());
        assert!(!Library::open(&first.join("catalog.sqlite")).unwrap().has_events().unwrap(), "not in the first one");
    }

    #[test]
    fn the_same_data_folder_keeps_its_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let state = first_run_in(&data);
        state
            .library
            .lock()
            .unwrap()
            .create_event("Kept", &dir.path().join("library").join("Kept"), day(), day())
            .unwrap();
        let file = dir.path().join("config.toml");
        let chosen = Config { data: data.clone(), library: dir.path().join("library"), ..Config::default() };
        state.finish_first_run(&file, chosen, |_| None).unwrap();
        assert!(state.library.lock().unwrap().has_events().unwrap(), "the open catalog stays");
        assert!(file.exists());
    }

    #[test]
    fn a_data_folder_pickadee_cant_use_saves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let state = first_run_in(&first);
        let blocker = dir.path().join("a file");
        std::fs::write(&blocker, b"x").unwrap();
        let file = dir.path().join("config.toml");
        let bad = Config { data: blocker.join("data"), library: dir.path().join("library"), ..Config::default() };
        let e = state.finish_first_run(&file, bad, |_| None).unwrap_err();
        assert!(e.starts_with(&format!("Pickadee can't use {}: ", blocker.join("data").display())), "{e}");
        assert!(!file.exists(), "nothing saved");
        assert!(state.first_run.load(SeqCst), "still the first run");
        assert_eq!(state.config.lock().unwrap().data, first, "still on the first folder");
    }

    #[test]
    fn a_developer_first_run_opens_only_a_new_data_folder() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let state = first_run_in(&first);
        // A data folder that already holds a catalog (the real one, say).
        let existing = dir.path().join("existing");
        std::fs::create_dir_all(&existing).unwrap();
        drop(Library::open(&existing.join("catalog.sqlite")).unwrap());
        let file = dir.path().join("config.toml");
        let var = |k: &str| match k {
            "PICKADEE_CONFIG" => Some(file.display().to_string()),
            "PICKADEE_DATA" => Some(first.display().to_string()),
            "PICKADEE_LIBRARY" => Some(dir.path().join("dev library").display().to_string()),
            _ => None,
        };
        let typed = Config { data: existing.clone(), library: dir.path().join("library"), ..Config::default() };
        let e = state.finish_first_run(&file, typed, var).unwrap_err();
        assert_eq!(e, "A developer first run opens only a new data folder.");
        assert!(!file.exists(), "nothing saved");
        assert!(state.first_run.load(SeqCst), "still the first run");
        assert_eq!(state.config.lock().unwrap().data, first, "still on its own folder");
        // Its own data folder (PICKADEE_DATA, opened at start) and a new one are fine.
        let own = Config { data: first.clone(), library: dir.path().join("library"), ..Config::default() };
        state.finish_first_run(&file, own, var).unwrap();
        assert!(file.exists());
    }

    #[test]
    fn a_developer_first_run_may_choose_a_data_folder_not_made_yet() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let state = first_run_in(&first);
        let file = dir.path().join("config.toml");
        let var = |k: &str| (k == "PICKADEE_DATA").then(|| first.display().to_string());
        let new = Config { data: dir.path().join("new"), library: dir.path().join("library"), ..Config::default() };
        state.finish_first_run(&file, new.clone(), var).unwrap();
        assert!(new.catalog().exists());
    }

    #[test]
    fn the_installed_app_reuses_an_existing_data_folder() {
        let dir = tempfile::tempdir().unwrap();
        let state = first_run_in(&dir.path().join("first"));
        let existing = dir.path().join("existing");
        std::fs::create_dir_all(&existing).unwrap();
        let lib = Library::open(&existing.join("catalog.sqlite")).unwrap();
        lib.create_event("Kept", &dir.path().join("library").join("Kept"), day(), day()).unwrap();
        drop(lib);
        let file = dir.path().join("config.toml");
        let chosen = Config { data: existing, library: dir.path().join("library"), ..Config::default() };
        state.finish_first_run(&file, chosen, |_| None).unwrap();
        assert!(state.library.lock().unwrap().has_events().unwrap(), "its catalog is the one open");
    }

    /// Reported: the NAS given a new address in Settings, the next import still wrote to the old
    /// one ("creating \\192.0.2.127\media\events\...\camera: The network path was not found").
    #[test]
    fn a_new_library_folder_in_settings_moves_the_events_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = open_in(&dir.path().join("data"));
        let old = state.settings().library;
        let event =
            state.library.lock().unwrap().create_event("HaiBin", &old.join("2026-11-29_HaiBin"), day(), day()).unwrap();
        let new = dir.path().join("nas at its new address");
        let file = dir.path().join("config.toml");
        state.save_settings(&file, Config { library: new.clone(), ..state.settings() }).unwrap();
        assert_eq!(state.library.lock().unwrap().event(event).unwrap().folder, new.join("2026-11-29_HaiBin"));
        // A catalog opened on a config already pointing elsewhere follows it at start.
        drop(state);
        let moved = dir.path().join("moved again");
        let state = AppState::open(
            Config { data: dir.path().join("data"), library: moved.clone(), ..Config::default() },
            false,
        )
        .unwrap();
        assert_eq!(state.library.lock().unwrap().event(event).unwrap().folder, moved.join("2026-11-29_HaiBin"));
    }

    #[test]
    fn a_relative_folder_is_refused_at_the_first_run_and_in_settings() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let state = first_run_in(&first);
        let file = dir.path().join("config.toml");
        let library = dir.path().join("library");
        // Refused before anything is made: no folder beside wherever Pickadee was started.
        let rel = "pickadee-first-run-relative-data";
        let data = Config { data: PathBuf::from(rel), library: library.clone(), ..Config::default() };
        assert_eq!(state.finish_first_run(&file, data, |_| None).unwrap_err(), crate::config::DATA_PATH);
        assert!(!Path::new(rel).exists(), "no folder made");
        let lib = Config { data: first.clone(), library: PathBuf::from(r"nas\events"), ..Config::default() };
        assert_eq!(state.finish_first_run(&file, lib, |_| None).unwrap_err(), crate::config::LIBRARY_PATH);
        assert!(!file.exists(), "nothing saved");
        assert!(state.first_run.load(SeqCst), "still the first run");
        // Settings, once Pickadee is set up.
        let state = open_in(&dir.path().join("second"));
        let e =
            state.save_settings(&file, Config { library: PathBuf::from("events"), ..state.settings() }).unwrap_err();
        assert_eq!(e, crate::config::LIBRARY_PATH);
        let e = state.save_settings(&file, Config { data: PathBuf::from("data"), ..state.settings() }).unwrap_err();
        assert_eq!(e, crate::config::DATA_PATH);
        assert!(!file.exists(), "nothing saved");
        assert_eq!(state.settings().library, library, "the running settings unchanged");
    }

    #[test]
    fn finishing_is_refused_once_pickadee_is_set_up() {
        let dir = tempfile::tempdir().unwrap();
        let state = open_in(&dir.path().join("data"));
        let file = dir.path().join("config.toml");
        let e = state.finish_first_run(&file, Config::default(), |_| None).unwrap_err();
        assert_eq!(e, "Pickadee is set up already: Settings changes it.");
        assert!(!file.exists());
    }

    #[test]
    fn a_data_folder_saved_in_settings_waits_for_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let state = open_in(&a);
        let file = dir.path().join("config.toml");
        let saved = Config { data: dir.path().join("b"), iso_cutoff: 6400, ..state.settings() };
        state.save_settings(&file, saved.clone()).unwrap();
        assert_eq!(Config::load(&file).unwrap(), saved, "the file has the new folder");
        let running = state.config.lock().unwrap().clone();
        assert_eq!((running.data.clone(), running.iso_cutoff), (a.clone(), 6400), "the rest applies at once");
        assert_eq!(running.thumbs(), a.join("cache").join("thumbs"), "thumbnails stay beside the open catalog");
        assert_eq!(state.settings(), saved, "Settings shows what was saved");
        // Another save from Settings keeps the folder waiting.
        state.save_settings(&file, Config { accent: "#7CC4FF".into(), ..state.settings() }).unwrap();
        assert_eq!(Config::load(&file).unwrap().data, dir.path().join("b"));
        assert_eq!(state.config.lock().unwrap().data, a);
    }
}
