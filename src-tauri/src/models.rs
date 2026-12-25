//! The models a new install downloads: the installer doesn't carry their 1.5 GB. `models.json`
//! (tools/models_list.py) names every file with its size and SHA-256, and they come from one release of
//! this repository. Each is written beside its place as `<name>.part`, so a pause, a lost connection or a
//! restart goes on where it stopped, and takes its name only once its hash is right: a file with its own
//! name is a whole one. The engine waits for the models it needs (`engine_waits`): photos analysed
//! without them would count as done, and never get a suggestion.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

use crate::config::Config;
use crate::state::AppState;

const RELEASE: &str = "https://github.com/Pickadee/pickadee-desktop/releases/download/models-1";
const LIST: &str = include_str!("../models.json");
/// The part the engine can start without: it is the search box's alone.
const SEARCH: &str = "search";
/// In the models folder: whether a download was under way, to go on with it at the next start.
const UNDER_WAY: &str = "download.json";
/// The folder made in one the user picks for a download.
const FOLDER: &str = "Pickadee models";
/// Room left on the disk beyond the models.
const SPARE: u64 = 200_000_000;
/// After a lost connection, the wait before asking again.
const AGAIN: Duration = Duration::from_secs(5);
/// The time left is reckoned from the speed over this long.
const PACE: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Deserialize)]
pub struct ModelFile {
    /// "animal", "species" or "search".
    part: String,
    /// Its place in the models folder; the release has it under its last name alone.
    file: String,
    bytes: u64,
    sha256: String,
}

impl ModelFile {
    fn at(&self, folder: &Path) -> PathBuf {
        folder.join(&self.file)
    }

    fn part_at(&self, folder: &Path) -> PathBuf {
        folder.join(format!("{}.part", self.file))
    }

    fn url(&self, base: &str) -> String {
        format!("{base}/{}", self.file.rsplit('/').next().unwrap_or(&self.file))
    }

    /// The bytes already here.
    fn here(&self, folder: &Path) -> u64 {
        if self.at(folder).is_file() {
            return self.bytes;
        }
        std::fs::metadata(self.part_at(folder)).map_or(0, |m| m.len().min(self.bytes))
    }
}

/// Where the download is, as the page sees it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum Phase {
    /// Not downloaded, and not asked for.
    #[default]
    None,
    Downloading,
    Paused,
    /// No connection: it asks again by itself.
    Offline,
    /// The disk is too small; both in bytes.
    Full { need: u64, free: u64 },
    /// A file came with another hash: that part comes again.
    Damaged { part: String },
    /// The server answered, but not with the file.
    Refused,
    /// A file can't be written in the models folder.
    Unwritable { error: String },
    Ready,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Part {
    pub part: String,
    pub done: u64,
    pub total: u64,
}

/// What the page reads (`models-status`, `models_status`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    #[serde(flatten)]
    pub phase: Phase,
    /// False in a developer run without `PICKADEE_MODELS_URL`: nothing is offered then.
    pub enabled: bool,
    pub parts: Vec<Part>,
    pub done: u64,
    pub total: u64,
    /// At the speed of the last seconds; None before there is one.
    pub seconds_left: Option<u64>,
    pub folder: PathBuf,
}

/// Why the download stopped before its end.
#[derive(Debug, PartialEq)]
enum Stop {
    Paused,
    Offline,
    Refused,
    Damaged,
    Full,
    Unwritable(String),
}

impl From<std::io::Error> for Stop {
    fn from(e: std::io::Error) -> Stop {
        if e.kind() == std::io::ErrorKind::StorageFull { Stop::Full } else { Stop::Unwritable(e.to_string()) }
    }
}

#[derive(Default)]
struct Control {
    running: bool,
    paused: bool,
}

pub struct Models {
    enabled: bool,
    offline: bool,
    base: String,
    files: Vec<ModelFile>,
    folder: Mutex<PathBuf>,
    phase: Mutex<Phase>,
    done: Mutex<Vec<u64>>,
    /// The bytes here at each of the last seconds.
    pace: Mutex<VecDeque<(Instant, u64)>>,
    control: Mutex<Control>,
    engine_waits: AtomicBool,
}

/// The models folder: `PICKADEE_MODELS`, else the configured one. A developer run uses what it finds
/// around its exe, else a folder in its own data: never the installed Pickadee's.
pub fn folder(config: &Config, var: impl Fn(&str) -> Option<String>, around: Option<PathBuf>) -> PathBuf {
    if let Some(named) = var("PICKADEE_MODELS") {
        return named.into();
    }
    match config.models_to_use(var) {
        Some(own) => own.to_path_buf(),
        None => around.unwrap_or_else(|| config.data.join("models")),
    }
}

impl Models {
    /// `url`: `PICKADEE_MODELS_URL`, another place than the release, to test a download from.
    pub fn new(folder: PathBuf, installed: bool, url: Option<String>, offline: bool) -> Models {
        let files = serde_json::from_str(LIST).expect("models.json is checked by a test");
        let enabled = installed || url.is_some();
        Models::of(files, folder, enabled, url.unwrap_or_else(|| RELEASE.into()), offline)
    }

    fn of(files: Vec<ModelFile>, folder: PathBuf, enabled: bool, base: String, offline: bool) -> Models {
        let models = Models {
            enabled,
            offline,
            base: base.trim_end_matches('/').into(),
            files,
            folder: Mutex::new(PathBuf::new()),
            phase: Mutex::default(),
            done: Mutex::default(),
            pace: Mutex::default(),
            control: Mutex::default(),
            engine_waits: AtomicBool::new(false),
        };
        models.look_in(folder);
        models
    }

    /// Takes `folder` as the models folder, with what is in it.
    fn look_in(&self, folder: PathBuf) {
        let done: Vec<u64> = self.files.iter().map(|f| f.here(&folder)).collect();
        let whole = |f: &ModelFile| f.at(&folder).is_file();
        *self.phase.lock().unwrap() = if self.files.iter().all(whole) {
            Phase::Ready
        } else if self.files.iter().any(|f| f.part_at(&folder).is_file() && !whole(f)) {
            Phase::Paused
        } else {
            Phase::None
        };
        *self.done.lock().unwrap() = done;
        self.pace.lock().unwrap().clear();
        let waits = self.enabled && self.files.iter().any(|f| f.part != SEARCH && !whole(f));
        self.engine_waits.store(waits, Ordering::SeqCst);
        *self.folder.lock().unwrap() = folder;
    }

    /// The models the engine needs aren't here yet.
    pub fn engine_waits(&self) -> bool {
        self.engine_waits.load(Ordering::SeqCst)
    }

    fn folder(&self) -> PathBuf {
        self.folder.lock().unwrap().clone()
    }

    pub fn report(&self) -> Report {
        let done = self.done.lock().unwrap().clone();
        let mut parts: Vec<Part> = Vec::new();
        for (f, &here) in self.files.iter().zip(&done) {
            match parts.last_mut().filter(|p| p.part == f.part) {
                Some(p) => (p.done, p.total) = (p.done + here, p.total + f.bytes),
                None => parts.push(Part { part: f.part.clone(), done: here, total: f.bytes }),
            }
        }
        let (all, total) = (done.iter().sum::<u64>(), self.files.iter().map(|f| f.bytes).sum::<u64>());
        let phase = self.phase.lock().unwrap().clone();
        let seconds_left = (phase == Phase::Downloading).then(|| self.seconds_left(total - all)).flatten();
        Report { phase, enabled: self.enabled, parts, done: all, total, seconds_left, folder: self.folder() }
    }

    fn seconds_left(&self, left: u64) -> Option<u64> {
        let pace = self.pace.lock().unwrap();
        let ((from, first), (to, last)) = (pace.front()?, pace.back()?);
        let took = to.duration_since(*from).as_secs_f64();
        let speed = last.saturating_sub(*first) as f64 / took;
        (took >= 1.0 && speed > 0.0).then(|| (left as f64 / speed).ceil() as u64)
    }

    fn paused(&self) -> bool {
        self.control.lock().unwrap().paused
    }

    fn set_done(&self, i: usize, bytes: u64) {
        let all = {
            let mut done = self.done.lock().unwrap();
            done[i] = bytes;
            done.iter().sum()
        };
        let mut pace = self.pace.lock().unwrap();
        let now = Instant::now();
        if pace.back().is_none_or(|(at, _)| now.duration_since(*at) >= Duration::from_millis(500)) {
            pace.push_back((now, all));
        }
        while pace.front().is_some_and(|(at, _)| now.duration_since(*at) > PACE) {
            pace.pop_front();
        }
    }

    /// Downloads what is missing, file by file; `landed` is told of each file that is in.
    fn fetch_all(&self, tell: &dyn Fn(), landed: &dyn Fn()) -> Result<(), (Stop, String)> {
        let folder = self.folder();
        let left: u64 = self.files.iter().map(|f| f.bytes - f.here(&folder)).sum();
        let free = pickadee_ingest::volumes::disk_space(&folder).map_or(u64::MAX, |d| d.free);
        if left > 0 && free < left + SPARE {
            return Err((Stop::Full, String::new()));
        }
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(30))
            .user_agent(crate::fetch::USER_AGENT)
            .build();
        for (i, file) in self.files.iter().enumerate().filter(|(_, f)| !f.at(&folder).is_file()) {
            self.fetch(&agent, i, file, &folder, tell).map_err(|stop| (stop, file.part.clone()))?;
            landed();
        }
        Ok(())
    }

    fn fetch(&self, agent: &ureq::Agent, i: usize, file: &ModelFile, folder: &Path, tell: &dyn Fn()) -> Result<(), Stop> {
        let part = file.part_at(folder);
        std::fs::create_dir_all(part.parent().unwrap_or(folder))?;
        let mut out = std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&part)?;
        let mut hash = Sha256::new();
        let mut buffer = vec![0u8; 1 << 18];
        // What is here already counts in the hash; the file's position ends after it.
        let mut have = 0u64;
        loop {
            if self.paused() {
                return Err(Stop::Paused);
            }
            let n = out.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hash.update(&buffer[..n]);
            have += n as u64;
        }
        if have < file.bytes {
            if self.offline {
                return Err(Stop::Offline);
            }
            let mut request = agent.get(&file.url(&self.base));
            if have > 0 {
                request = request.set("Range", &format!("bytes={have}-"));
            }
            let answer = match request.call() {
                Ok(a) => a,
                // A server overloaded or restarting is asked again, as with no connection.
                Err(ureq::Error::Status(429 | 500..=599, _)) | Err(ureq::Error::Transport(_)) => return Err(Stop::Offline),
                Err(ureq::Error::Status(..)) => return Err(Stop::Refused),
            };
            if have > 0 && answer.status() != 206 {
                // It sends the whole file again.
                start_over(&mut out)?;
                (hash, have) = (Sha256::new(), 0);
            }
            let mut body = answer.into_reader().take(file.bytes - have);
            let mut told = Instant::now();
            loop {
                if self.paused() {
                    return Err(Stop::Paused);
                }
                let n = match body.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(_) => return Err(Stop::Offline),
                };
                out.write_all(&buffer[..n])?;
                hash.update(&buffer[..n]);
                have += n as u64;
                self.set_done(i, have);
                if told.elapsed() >= Duration::from_millis(250) {
                    told = Instant::now();
                    tell();
                }
            }
            if have < file.bytes {
                return Err(Stop::Offline);
            }
        }
        if have != file.bytes || format!("{:x}", hash.finalize()) != file.sha256 {
            start_over(&mut out)?;
            self.set_done(i, 0);
            return Err(Stop::Damaged);
        }
        out.sync_all()?;
        drop(out);
        self.set_done(i, file.bytes);
        Ok(pickadee_library::fsops::move_no_replace(&part, &file.at(folder))?)
    }

    /// Runs the download to its end or to what stops it.
    fn run(&self, tell: &dyn Fn(), landed: &dyn Fn()) {
        loop {
            *self.phase.lock().unwrap() = Phase::Downloading;
            tell();
            let ended = self.fetch_all(tell, landed);
            self.pace.lock().unwrap().clear();
            let phase = match ended {
                Ok(()) => Phase::Ready,
                Err((Stop::Offline, _)) => {
                    *self.phase.lock().unwrap() = Phase::Offline;
                    tell();
                    let since = Instant::now();
                    while since.elapsed() < AGAIN && !self.paused() {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    if !self.paused() {
                        continue;
                    }
                    Phase::Paused
                }
                Err((Stop::Paused, _)) => Phase::Paused,
                Err((Stop::Refused, _)) => Phase::Refused,
                Err((Stop::Damaged, part)) => Phase::Damaged { part },
                Err((Stop::Unwritable(error), _)) => Phase::Unwritable { error },
                Err((Stop::Full, _)) => {
                    let folder = self.folder();
                    let need = SPARE + self.files.iter().map(|f| f.bytes - f.here(&folder)).sum::<u64>();
                    Phase::Full { need, free: pickadee_ingest::volumes::disk_space(&folder).map_or(0, |d| d.free) }
                }
            };
            // Resumed while this was stopping: it goes on, on this thread.
            let mut control = self.control.lock().unwrap();
            if phase == Phase::Paused && !control.paused {
                continue;
            }
            control.running = false;
            *self.phase.lock().unwrap() = phase;
            break;
        }
        tell();
    }

    /// Whether the download has to be started: it is asked for, and doesn't run.
    fn claim(&self) -> bool {
        let mut control = self.control.lock().unwrap();
        control.paused = false;
        let ready = *self.phase.lock().unwrap() == Phase::Ready;
        self.enabled && !ready && !std::mem::replace(&mut control.running, true)
    }

    fn note(&self, under_way: bool) {
        let path = self.folder().join(UNDER_WAY);
        if let Err(e) = pickadee_link::files::write_whole(&path, if under_way { b"true" } else { b"false" }) {
            eprintln!("the models' download can't be noted: {e:#}");
        }
    }

    fn was_under_way(&self) -> bool {
        std::fs::read_to_string(self.folder().join(UNDER_WAY)).is_ok_and(|t| t == "true")
    }

    /// The folder in `picked` that holds every model: itself, or its `models`.
    fn whole_in(&self, picked: &Path) -> Option<PathBuf> {
        [picked.to_path_buf(), picked.join("models"), picked.join(FOLDER)]
            .into_iter()
            .find(|d| self.files.iter().all(|f| f.at(d).is_file()))
    }
}

/// Empties a `.part` file, to write it from its start.
fn start_over(out: &mut std::fs::File) -> std::io::Result<()> {
    use std::io::Seek;
    out.set_len(0)?;
    out.rewind()
}

/// The models the engine needs, or all of them, are in: what read them before reads them again.
fn arrived<R: Runtime>(app: &AppHandle<R>) {
    let (models, state) = (app.state::<Models>(), app.state::<AppState>());
    let folder = models.folder();
    let whole = |f: &&ModelFile| f.at(&folder).is_file();
    if models.engine_waits() && models.files.iter().filter(|f| f.part != SEARCH).all(|f| whole(&f)) {
        state.forget_geo();
        // Last: the engine starts on this.
        models.engine_waits.store(false, Ordering::SeqCst);
    }
    if models.files.iter().all(|f| whole(&f)) {
        crate::search::start(app.clone());
    }
}

fn tell<R: Runtime>(app: &AppHandle<R>) {
    let _ = app.emit("models-status", app.state::<Models>().report());
}

fn start<R: Runtime>(app: &AppHandle<R>) {
    if !app.state::<Models>().claim() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let models = app.state::<Models>();
        models.note(true);
        models.run(&|| tell(&app), &|| arrived(&app));
        // One that stopped on its own (a full disk, say) is tried again at the next start.
        let phase = models.report().phase;
        if matches!(phase, Phase::Ready | Phase::Paused) {
            models.note(false);
        }
    });
}

/// At start: a download that Quit cut short goes on.
pub fn resume<R: Runtime>(app: &AppHandle<R>) {
    let models = app.state::<Models>();
    if models.enabled && models.was_under_way() {
        start(app);
    }
}

#[tauri::command]
pub fn models_status(models: State<'_, Models>) -> Report {
    models.report()
}

/// Download, Resume and Try again.
#[tauri::command]
pub fn download_models<R: Runtime>(app: AppHandle<R>) {
    start(&app);
}

#[tauri::command]
pub fn pause_models(models: State<'_, Models>) {
    models.control.lock().unwrap().paused = true;
}

/// Another models folder, picked by the user: one that holds the models already, or with `download`
/// one to download them to. None when the dialog is cancelled.
#[tauri::command]
pub async fn choose_models_folder(app: tauri::AppHandle, download: bool) -> Result<Option<Report>, String> {
    #[cfg(windows)]
    let owner = app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map(|h| h.0 as isize);
    #[cfg(not(windows))]
    let owner: Option<isize> = None;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(picked) = crate::export::pick_folder(owner).map_err(|e| format!("{e:#}"))? else { return Ok(None) };
        let report = use_folder(&app, &picked, download)?;
        if download {
            start(&app);
        }
        Ok(Some(report))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn use_folder<R: Runtime>(app: &AppHandle<R>, picked: &Path, download: bool) -> Result<Report, String> {
    let (models, state) = (app.state::<Models>(), app.state::<AppState>());
    let folder = match models.whole_in(picked) {
        Some(whole) => whole,
        None if download => picked.join(FOLDER),
        None => return Err("The models aren't in this folder.".into()),
    };
    // Held until the folder has changed: no download starts in the old one meanwhile.
    let control = models.control.lock().unwrap();
    if control.running {
        return Err("Pause the download first.".into());
    }
    state.set_models(&folder)?;
    pickadee_engine::models::use_dir(folder.clone());
    let waited = models.engine_waits();
    models.look_in(folder);
    // It stays until `arrived` has let go of what was read without the models.
    if waited {
        models.engine_waits.store(true, Ordering::SeqCst);
    }
    drop(control);
    arrived(app);
    tell(app);
    Ok(models.report())
}

/// For main: the models folder in use, for everything that reads one.
pub fn open(config: &Config, installed: bool, var: impl Fn(&str) -> Option<String>) -> Models {
    let folder = folder(config, &var, pickadee_engine::models::dir());
    pickadee_engine::models::use_dir(folder.clone());
    Models::new(folder, installed, var("PICKADEE_MODELS_URL"), var("PICKADEE_DEV_OFFLINE").is_some())
}

impl AppState {
    /// Another models folder, saved with the settings (the first run saves them at its end).
    fn set_models(&self, folder: &Path) -> Result<(), String> {
        if self.first_run.load(Ordering::SeqCst) || self.settings_locked {
            self.config.lock().unwrap().models = folder.to_path_buf();
            return Ok(());
        }
        let settings = Config { models: folder.to_path_buf(), ..self.settings() };
        self.save_settings(&crate::config::config_file(|v| std::env::var(v).ok()), settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::Arc;

    fn file(part: &str, name: &str, bytes: &[u8]) -> ModelFile {
        let sha256 = format!("{:x}", Sha256::digest(bytes));
        ModelFile { part: part.into(), file: name.into(), bytes: bytes.len() as u64, sha256 }
    }

    /// How a request is answered.
    #[derive(Clone, Copy, PartialEq)]
    enum Answer {
        Whole,
        /// The connection ends after this many bytes of the body.
        Cut(usize),
        /// The whole file, whatever was asked.
        NoRange,
        Status(u16),
    }

    /// A server of `files` on this computer: each request takes the next of `answers`, then `Whole`. It
    /// keeps the path and the range asked for.
    fn serve(files: Vec<(&'static str, Vec<u8>)>, answers: Vec<Answer>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&asked);
        std::thread::spawn(move || {
            let mut answers = VecDeque::from(answers);
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let first = lines.next().unwrap().unwrap();
                let name = first.split(' ').nth(1).unwrap().trim_start_matches('/').to_string();
                let mut from = 0usize;
                for line in lines.map_while(|l| l.ok()).take_while(|l| !l.is_empty()) {
                    if let Some(range) = line.to_lowercase().strip_prefix("range: bytes=") {
                        from = range.trim_end_matches('-').parse().unwrap();
                    }
                }
                log.lock().unwrap().push(format!("{name} {from}"));
                let body = &files.iter().find(|(n, _)| *n == name).unwrap().1;
                let answer = answers.pop_front().unwrap_or(Answer::Whole);
                let (status, body) = match answer {
                    Answer::Status(s) => (s, &[][..]),
                    Answer::NoRange => (200, &body[..]),
                    _ => (if from > 0 { 206 } else { 200 }, &body[from..]),
                };
                let head = format!("HTTP/1.1 {status} x\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                stream.write_all(head.as_bytes()).unwrap();
                let end = if let Answer::Cut(n) = answer { n } else { body.len() };
                let _ = stream.write_all(&body[..end]);
            }
        });
        (base, asked)
    }

    fn two() -> (Vec<ModelFile>, Vec<(&'static str, Vec<u8>)>) {
        let (a, b) = (vec![7u8; 700_000], b"every word".repeat(50_000));
        (vec![file("animal", "detect/a.onnx", &a), file("search", "scene/b.onnx", &b)], vec![("a.onnx", a), ("b.onnx", b)])
    }

    fn models(files: Vec<ModelFile>, folder: &Path, base: &str) -> Models {
        Models::of(files, folder.to_path_buf(), true, base.into(), false)
    }

    #[test]
    fn every_file_comes_whole_to_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let (list, files) = two();
        let (base, asked) = serve(files.clone(), vec![]);
        let m = models(list, dir.path(), &base);
        assert_eq!(m.report().phase, Phase::None);
        assert!(m.engine_waits());
        m.run(&|| {}, &|| {});
        let r = m.report();
        assert_eq!((r.phase, r.done, r.total), (Phase::Ready, 1_200_000, 1_200_000));
        assert_eq!(std::fs::read(dir.path().join("detect/a.onnx")).unwrap(), files[0].1);
        assert_eq!(std::fs::read(dir.path().join("scene/b.onnx")).unwrap(), files[1].1);
        assert!(!dir.path().join("detect/a.onnx.part").exists());
        assert_eq!(*asked.lock().unwrap(), ["a.onnx 0", "b.onnx 0"]);
        // Nothing is asked again once it is there.
        assert_eq!(models(two().0, dir.path(), &base).report().phase, Phase::Ready);
    }

    #[test]
    fn a_cut_connection_goes_on_where_it_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let (list, files) = two();
        let (base, asked) = serve(files.clone(), vec![Answer::Cut(300_000)]);
        let m = models(list, dir.path(), &base);
        assert_eq!(m.fetch_all(&|| {}, &|| {}).unwrap_err().0, Stop::Offline);
        let here = m.report().done;
        assert_eq!(here, 300_000);
        // Another start of Pickadee.
        let m = models(two().0, dir.path(), &base);
        assert_eq!((m.report().phase, m.report().done), (Phase::Paused, here));
        m.run(&|| {}, &|| {});
        assert_eq!(m.report().phase, Phase::Ready);
        assert_eq!(std::fs::read(dir.path().join("detect/a.onnx")).unwrap(), files[0].1);
        assert_eq!(asked.lock().unwrap()[1], "a.onnx 300000");
    }

    #[test]
    fn a_server_that_sends_the_whole_file_again_is_followed() {
        let dir = tempfile::tempdir().unwrap();
        let (list, files) = two();
        let (base, _) = serve(files.clone(), vec![Answer::Cut(300_000), Answer::NoRange]);
        let m = models(list, dir.path(), &base);
        assert!(m.fetch_all(&|| {}, &|| {}).is_err());
        m.run(&|| {}, &|| {});
        assert_eq!(m.report().phase, Phase::Ready);
        assert_eq!(std::fs::read(dir.path().join("detect/a.onnx")).unwrap(), files[0].1);
    }

    #[test]
    fn a_damaged_file_never_takes_its_place_and_comes_again() {
        let dir = tempfile::tempdir().unwrap();
        let (list, mut files) = two();
        files[0].1[5] = 0;
        let (bad, _) = serve(files, vec![]);
        let m = models(list, dir.path(), &bad);
        m.run(&|| {}, &|| {});
        assert_eq!(m.report().phase, Phase::Damaged { part: "animal".into() });
        assert_eq!(m.report().done, 0);
        assert!(!dir.path().join("detect/a.onnx").exists());
        let (good, asked) = serve(two().1, vec![]);
        let m = models(two().0, dir.path(), &good);
        m.run(&|| {}, &|| {});
        assert_eq!(m.report().phase, Phase::Ready);
        assert_eq!(asked.lock().unwrap()[0], "a.onnx 0", "from its start");
    }

    #[test]
    fn a_missing_release_is_said_and_an_overloaded_server_is_asked_again() {
        let dir = tempfile::tempdir().unwrap();
        let (list, files) = two();
        let (base, _) = serve(files, vec![Answer::Status(503), Answer::Status(404)]);
        let m = models(list, dir.path(), &base);
        assert_eq!(m.fetch_all(&|| {}, &|| {}).unwrap_err().0, Stop::Offline);
        m.run(&|| {}, &|| {});
        assert_eq!(m.report().phase, Phase::Refused);
    }

    #[test]
    fn a_pause_keeps_what_came_and_resume_ends_it() {
        let dir = tempfile::tempdir().unwrap();
        let (list, files) = two();
        let (base, _) = serve(files, vec![]);
        let m = models(list, dir.path(), &base);
        assert!(m.claim());
        assert!(!m.claim(), "it runs already");
        // Paused once the first file is in.
        m.run(&|| {}, &|| m.control.lock().unwrap().paused = true);
        assert_eq!((m.report().phase, m.report().done), (Phase::Paused, 700_000));
        assert!(m.claim());
        m.run(&|| {}, &|| {});
        assert_eq!(m.report().phase, Phase::Ready);
        assert!(!m.claim(), "nothing left to download");
    }

    #[test]
    fn a_disk_without_the_room_is_said_before_anything_comes() {
        let dir = tempfile::tempdir().unwrap();
        let huge = ModelFile { bytes: 1 << 60, ..file("animal", "detect/a.onnx", b"a") };
        let m = models(vec![huge], dir.path(), "http://127.0.0.1:9");
        m.run(&|| {}, &|| {});
        assert!(matches!(m.report().phase, Phase::Full { need, free } if need == (1 << 60) + SPARE && free > 0));
        assert!(!dir.path().join("detect").exists());
    }

    #[test]
    fn a_developer_run_never_uses_the_installed_folder() {
        let config = Config { data: "D:/dev/data".into(), models: "Z:/installed/models".into(), ..Config::default() };
        let dev = |k: &str| (k == "PICKADEE_DATA").then(|| "D:/dev/data".to_string());
        assert_eq!(folder(&config, dev, None), PathBuf::from("D:/dev/data").join("models"));
        assert_eq!(folder(&config, dev, Some("D:/repo/models".into())), PathBuf::from("D:/repo/models"));
        assert_eq!(folder(&config, |_| None, Some("D:/repo/models".into())), config.models, "installed: its own");
        let named = |k: &str| (k == "PICKADEE_MODELS").then(|| "E:/m".to_string());
        assert_eq!(folder(&config, named, None), PathBuf::from("E:/m"));
        // Nothing is offered, and the engine doesn't wait, without a place to download from.
        let m = Models::new("Z:/nowhere".into(), false, None, false);
        assert!(!m.report().enabled && !m.engine_waits() && !m.claim());
    }

    #[test]
    fn the_list_names_what_the_engine_loads() {
        let list: Vec<ModelFile> = serde_json::from_str(LIST).unwrap();
        let has = |f: &str| list.iter().any(|m| m.file == f);
        assert!(has(&format!("detect/{}.onnx", pickadee_engine::DETECTOR)));
        assert!(has(&format!("scene/{}.vision.onnx", pickadee_engine::scene::MODEL)));
        assert!(has(&format!("scene/{}.text.onnx", pickadee_engine::scene::MODEL)));
        assert!(has(&format!("species/{}.onnx", pickadee_engine::species::MODEL)));
        for f in [pickadee_engine::region::FILE, pickadee_engine::names::FILE, pickadee_engine::places::FILE] {
            assert!(has(&format!("species/{f}")), "{f}");
        }
        // The release has them without folders: no two may share a name.
        let names: std::collections::HashSet<_> = list.iter().map(|m| m.url("")).collect();
        assert_eq!(names.len(), list.len());
        assert!(list.iter().all(|m| m.sha256.len() == 64 && m.bytes > 0));
    }

    #[test]
    fn the_page_reads_the_state_by_its_tag() {
        let dir = tempfile::tempdir().unwrap();
        let m = models(two().0, dir.path(), "http://127.0.0.1:9");
        let json = serde_json::to_value(m.report()).unwrap();
        assert_eq!((&json["state"], &json["enabled"], &json["total"]), (&"none".into(), &true.into(), &1_200_000.into()));
        assert_eq!(json["parts"][0], serde_json::json!({"part": "animal", "done": 0, "total": 700_000}));
        assert_eq!(serde_json::to_value(Phase::Full { need: 2, free: 1 }).unwrap(), serde_json::json!({"state": "full", "need": 2, "free": 1}));
    }
}
