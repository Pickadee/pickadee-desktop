//! The engine host (spec §11.2, §16.1). It starts the worker (this exe with `--engine-worker`), at
//! below-normal priority once it has loaded, and feeds it photos that are still waiting
//! for the current engine version. The photo on screen goes first, then the rest of its event, then
//! other events. It saves each result and restarts the worker if it dies or hangs; a photo it was on counts a
//! crash, and the second crash marks it failed. When the graphics card fails, the next worker runs
//! on the CPU and the photo counts nothing. Photos are measured without their species: when
//! a burst's last photo has its result, the species model looks at the frames with the largest
//! subject (`name_burst`, `species::to_name`), then a confident burst species is written as the
//! keyword of its photos (`write_burst_species`). At start the engine's older keywords are
//! brought in line with the current line (`refresh_species`), and bursts whose naming was cut
//! short wait to be named (`bursts_to_finish`). Keywords follow the event's region (plan 2g): its
//! species are named in the event's countries. After naming, a burst's few frames are embedded for
//! scene search (`embed_burst`, `scene::to_embed`); bursts measured before scene search, or cut
//! short, are embedded after every waiting photo.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use pickadee_engine::ENGINE;
use pickadee_engine::facts::Facts;
use pickadee_engine::pack::PackJob;
use pickadee_engine::pipeline::Named;
use pickadee_engine::runtime::{Device, Provider};
use pickadee_engine::scene::{self, Embedded, to_embed};
use pickadee_engine::species::to_name;
use pickadee_engine::worker::{EmbedJob, Job, Message, NameJob};
use pickadee_link::files::{EYE_FILE, training_dir};
use pickadee_library::{EngineJob, EngineResult, EventId, Library, PhotoId};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::problems::Problem;
use crate::state::AppState;

/// Longest one photo may take before the worker counts as hung, as `Worker::next_line` counts it.
const PHOTO_TIMEOUT: Duration = Duration::from_secs(120);
/// Longest the worker may take to say it is ready (it runs the GPU check first), counted the same way.
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// How many times its limit a worker gets while other programs keep the processor full.
const FULL_TIMES: u32 = 10;
const IDLE: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_secs(10);

/// How long after the user's last move the engine starts its next job (fast-events stage A §5.3).
pub const QUIET: Duration = Duration::from_secs(2);
/// How often a waiting engine looks again whether it may start.
const QUIET_POLL: Duration = Duration::from_millis(100);
/// A raw for the screen holds the engine at most this long, so a read that never ends can't stall it.
const MAX_SCREEN_HOLD: Duration = Duration::from_secs(60);

/// Whether the engine may give the worker its next job at `now`: not before `quiet_until` (2 s
/// after the user's last move), and not while a raw for the screen is being read. Every job reads
/// the library, and every read shares one link with the screen's (spec §2.1).
pub fn may_start(now: Instant, quiet_until: Option<Instant>, screen_reading: bool) -> bool {
    !screen_reading && quiet_until.is_none_or(|q| now >= q)
}

/// How often the engine counts the photos waiting, while some do. The count is one pass over the
/// photos, as finding the next job is; an engine with nothing waiting never asks it.
const COUNT_EVERY: Duration = Duration::from_secs(1);

/// The engine's work since its queue was last empty, as the title bar and the import drawer count
/// it: the photos analysed in this stretch, of all it had to do in it.
#[derive(Debug, Default, PartialEq)]
struct Stretch {
    /// Photos that left the queue with a result (done, or failed) in this stretch.
    done: usize,
    total: usize,
}

impl Stretch {
    /// (analysed, total) with `waiting` photos in the queue and `to_come` photos a running import
    /// has still to copy. Nothing waiting and nothing to come ends the stretch: (0, 0), and the
    /// next one counts from nothing. While an import runs the total never falls: a photo copied
    /// and not yet checked into the catalog is, for a moment, in neither number.
    fn count(&mut self, waiting: usize, to_come: usize, importing: bool) -> (usize, usize) {
        if waiting == 0 && to_come == 0 {
            *self = Self::default();
            return (0, 0);
        }
        let now = self.done + waiting + to_come;
        self.total = if importing { self.total.max(now) } else { now };
        (self.done, self.total)
    }
}

/// Whether a screen read seen since `since` has held the engine long enough (`MAX_SCREEN_HOLD`).
/// A clock that went back counts as no time.
fn screen_hold_over(since: Instant, now: Instant) -> bool {
    now.saturating_duration_since(since) >= MAX_SCREEN_HOLD
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    /// "starting", "running", "idle", "restarting" or "stopped".
    pub state: String,
    pub device: Option<Device>,
    /// The detector the worker loaded, from its `ready` line.
    pub detector: Option<String>,
    /// Why the worker has no detector.
    pub detector_error: Option<String>,
    /// The eye models the worker loaded, from its `ready` line.
    pub eye_models: Vec<String>,
    /// Why an eye model didn't load, one entry each.
    pub eye_errors: Vec<String>,
    /// The species model the worker loaded, from its `ready` line.
    pub species_model: Option<String>,
    /// Why the worker has no species model.
    pub species_error: Option<String>,
    /// The scene search model the worker loaded, from its `ready` line.
    pub scene_model: Option<String>,
    /// Why the worker has no scene model.
    pub scene_error: Option<String>,
    /// Measured bursts not embedded for scene search yet.
    pub scene_waiting: usize,
    /// The app is loading the scene search text model (search.rs, `start`), at start.
    pub scene_loading: bool,
    /// Photos analysed since the queue was last empty, of `total`: those, the photos waiting, and
    /// the photos a running import has still to copy. Both 0 while nothing waits.
    pub analysed: usize,
    pub total: usize,
    pub restarts: u32,
    /// The engine version results are stored with, for Settings' About (plan shell-a).
    pub engine_version: EngineVersion,
}

/// Always `pickadee_engine::ENGINE`: the version this build analyses photos for.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct EngineVersion(&'static str);

impl Default for EngineVersion {
    fn default() -> Self {
        Self(ENGINE)
    }
}

/// What the worker's `ready` line says about where it runs.
struct Ready {
    device: Device,
    detector: Option<String>,
    detector_error: Option<String>,
    eye_models: Vec<String>,
    eye_errors: Vec<String>,
    species_model: Option<String>,
    species_error: Option<String>,
    scene_model: Option<String>,
    scene_error: Option<String>,
}

#[derive(Default)]
pub struct EngineState {
    pub status: Mutex<EngineStatus>,
    /// The photo on screen: analysed next if it is still waiting.
    pub focus: Mutex<Option<PhotoId>>,
    /// The engine starts no job before this: 2 s after the user's last move (`moved`).
    pub quiet_until: Mutex<Option<Instant>>,
    /// The worker process, so Quit can stop it with the app (plan nas-events).
    child: Mutex<Option<Child>>,
    /// Pickadee is quitting: a worker stopped now hasn't crashed on its photo.
    quitting: AtomicBool,
}

impl EngineState {
    /// The user moved to another photo at `now` (`prefetch`): the engine starts nothing for `QUIET`.
    pub fn moved(&self, now: Instant) {
        *self.quiet_until.lock().unwrap() = Some(now + QUIET);
    }

    /// Stops our own worker process, if one runs (never any other process).
    /// Its exit code when it had already ended by itself, or does within `grace`.
    fn stop_worker(&self, grace: Duration) -> Option<i32> {
        let mut child = self.child.lock().unwrap().take()?;
        let since = Instant::now();
        let mut ended = child.try_wait().ok().flatten();
        while ended.is_none() && since.elapsed() < grace {
            std::thread::sleep(Duration::from_millis(10));
            ended = child.try_wait().ok().flatten();
        }
        let _ = child.kill();
        let _ = child.wait();
        ended.and_then(|status| status.code())
    }

    /// The worker died, hung or lost the graphics card (`gpu`) on `work`: stopped, and noted in the
    /// problems log unless Pickadee is quitting. The work is named by its kind, never by
    /// its photo.
    fn gave_up(&self, data: &Path, work: &str, gpu: bool) {
        // A process that dies closes its pipe a moment before Windows has its exit code.
        let code = self.stop_worker(Duration::from_millis(500));
        if !self.quitting.load(Ordering::SeqCst) {
            let what = if gpu {
                "graphics card failed"
            } else if code.is_some() {
                "ended"
            } else {
                "no answer"
            };
            let what = Some(what.to_string());
            let code = code.map(|c| i64::from(c as u32));
            crate::problems::note(data, Problem { what, code, ..Problem::new("engine", work) });
        }
    }
}

/// Quit: the worker stops with the app, and the photo it was on doesn't count a crash.
pub fn stop<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    state.engine.quitting.store(true, Ordering::SeqCst);
    state.engine.stop_worker(Duration::ZERO);
}

#[derive(Clone, Serialize)]
struct Analysed {
    event: i64,
    photo: i64,
}

/// What the worker looks at next: a photo of the catalog, the species of a measured burst whose
/// naming was cut short (by its photo), or a measured burst to embed.
enum Work {
    Photo(EngineJob),
    Name(PhotoId),
    /// A measured burst to embed for scene search (by its photo).
    Embed(PhotoId),
}

struct Worker {
    stdin: Box<dyn Write + Send>,
    lines: Receiver<String>,
    on_gpu: bool,
    /// Why it gave no answer, once it gave none.
    lost: Option<Lost>,
}

/// How a worker was lost.
#[derive(Clone, Debug, PartialEq)]
enum Lost {
    /// It said a model failed on the graphics card, in ONNX Runtime's words.
    Gpu(String),
    Ended,
    NoAnswer,
}

/// The reason shown for running on the CPU, from ONNX Runtime's words: the codes are Windows' own
/// (E_OUTOFMEMORY, and DXGI's removed, hung, reset and driver error).
fn gpu_reason(error: &str) -> String {
    let has = |codes: &[&str]| codes.iter().any(|c| error.to_ascii_uppercase().contains(c));
    if has(&["8007000E"]) {
        "The graphics card ran out of memory".into()
    } else if has(&["887A0005", "887A0006", "887A0007", "887A0020"]) {
        "The graphics card stopped working".into()
    } else {
        format!("The graphics card failed: {error}")
    }
}

/// The eye model Pickadee Training writes; it need not be there.
fn eye_file(data: &Path) -> PathBuf {
    training_dir(data).join(EYE_FILE)
}

impl Worker {
    /// Starts the worker, on the CPU when `cpu`; its process goes in `engine` so Quit can stop it.
    /// Its crashes are logged under `data`, as the app's are.
    fn start(engine: &EngineState, data: &Path, cpu: bool) -> Result<(Worker, Ready)> {
        #[cfg(windows)]
        use std::os::windows::process::CommandExt;
        #[cfg(windows)]
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new(std::env::current_exe()?);
        command.arg("--engine-worker").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        command.env(crate::problems::DATA_VAR, data);
        command.env("PICKADEE_EYE_MODEL", eye_file(data));
        if let Some(models) = pickadee_engine::models::dir() {
            command.env("PICKADEE_MODELS", models);
        }
        if cpu {
            command.env("PICKADEE_ENGINE_CPU", "1");
        }
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        let mut child = command.spawn().context("starting the engine worker")?;
        let stdin = child.stdin.take().context("no stdin")?;
        let stdout = child.stdout.take().context("no stdout")?;
        engine.stop_worker(Duration::ZERO);
        *engine.child.lock().unwrap() = Some(child);
        let started = Worker::connect(engine, data, stdin, stdout)?;
        // Not before: a PC busy with ordinary programs gives a below-normal one next to nothing, and
        // loading takes 9 s of processor time (0.1 s in 41 s, measured).
        if let Some(child) = engine.child.lock().unwrap().as_ref() {
            crate::platform::below_normal_process(child);
        }
        Ok(started)
    }

    /// Waits for the worker behind these pipes to say it is ready.
    fn connect(
        engine: &EngineState,
        data: &Path,
        stdin: impl Write + Send + 'static,
        stdout: impl Read + Send + 'static,
    ) -> Result<(Worker, Ready)> {
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(std::result::Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut worker = Worker { stdin: Box::new(stdin), lines, on_gpu: false, lost: None };
        let first = worker.next_line(START_TIMEOUT, crate::platform::processor_full());
        match first.ok().and_then(|l| serde_json::from_str::<Message>(&l).ok()) {
            Some(Message::Ready {
                device,
                detector,
                detector_error,
                eye_models,
                eye_errors,
                species_model,
                species_error,
                scene_model,
                scene_error,
                ..
            }) => {
                worker.on_gpu = device.provider == Provider::DirectMl;
                let ready = Ready {
                    device,
                    detector,
                    detector_error,
                    eye_models,
                    eye_errors,
                    species_model,
                    species_error,
                    scene_model,
                    scene_error,
                };
                Ok((worker, ready))
            }
            _ => {
                engine.gave_up(data, "start", false);
                bail!("the engine worker did not start")
            }
        }
    }

    /// The worker's next line. It counts as hung (`Timeout`) after `limit`, not counting the time when
    /// `full` says the processor was full: other programs then leave the worker next to nothing, and
    /// stopping it would only lose what it has done. On a PC that stays full, a hung worker
    /// is stopped after `FULL_TIMES` its limit.
    fn next_line(
        &self,
        limit: Duration,
        mut full: impl FnMut() -> bool,
    ) -> std::result::Result<String, RecvTimeoutError> {
        let since = Instant::now();
        let (mut looked, mut waited) = (since, Duration::ZERO);
        loop {
            match self.lines.recv_timeout(limit / 60) {
                Err(RecvTimeoutError::Timeout) => {}
                line => return line,
            }
            let now = Instant::now();
            if !full() {
                waited += now - looked;
            }
            looked = now;
            if waited >= limit || now - since >= limit * FULL_TIMES {
                return Err(RecvTimeoutError::Timeout);
            }
        }
    }

    /// Sends one job and waits for the answer; None if the worker died, hung, never answered or
    /// lost the graphics card (`lost` says which).
    fn ask(&mut self, job: &Job) -> Option<Message> {
        let line = serde_json::to_string(job).ok()?;
        self.lost = Some(Lost::Ended);
        writeln!(self.stdin, "{line}").and_then(|_| self.stdin.flush()).ok()?;
        let reply = match self.next_line(PHOTO_TIMEOUT, crate::platform::processor_full()) {
            Ok(reply) => reply,
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => {
                self.lost = Some(Lost::NoAnswer);
                return None;
            }
        };
        match serde_json::from_str::<Message>(&reply).ok()? {
            Message::GpuFailed { error, .. } => {
                self.lost = Some(Lost::Gpu(error));
                None
            }
            answer => {
                self.lost = None;
                Some(answer)
            }
        }
    }

    /// Measures one photo, without its species (`name_burst` names them per burst), and keeps its
    /// small pictures as `pack` says. None if the worker died, hung or answered nonsense.
    fn run(&mut self, job: &EngineJob, pack: Option<PackJob>) -> Option<EngineResult> {
        let id = job.photo.0;
        match self.ask(&Job { pack, ..Job::photo(id, job.path.clone(), job.af, job.eye, false) })? {
            Message::Result { id: answered, facts: Some(f), .. } if answered == id => {
                Some(EngineResult::Done(serde_json::to_string(&f).ok()?))
            }
            Message::Result { id: answered, error, .. } if answered == id => {
                Some(EngineResult::Failed(error.unwrap_or_default()))
            }
            _ => None,
        }
    }

    /// Names the subject of photo `id`; None if the worker died, hung or answered nonsense.
    fn name(&mut self, id: i64, path: &Path, n: NameJob) -> Option<Result<Named, String>> {
        match self.ask(&Job::name(id, path.to_path_buf(), n))? {
            Message::Named { id: answered, named: Some(named), .. } if answered == id => Some(Ok(named)),
            Message::Named { id: answered, error, .. } if answered == id => Some(Err(error.unwrap_or_default())),
            _ => None,
        }
    }

    /// Embeds photo `id` for scene search; None if the worker died, hung or answered nonsense.
    fn embed(&mut self, id: i64, path: &Path, e: EmbedJob) -> Option<Result<Embedded, String>> {
        match self.ask(&Job::embed(id, path.to_path_buf(), e))? {
            Message::Embedded { id: answered, embedded: Some(v), .. } if answered == id => Some(Ok(v)),
            Message::Embedded { id: answered, error, .. } if answered == id => Some(Err(error.unwrap_or_default())),
            _ => None,
        }
    }
}

/// Embeds `photo`'s burst for scene search once each of its frames has a result: the frames
/// `scene::to_embed` picks that have no vectors yet go to `embed` one at a time, and each answer
/// is stored. A frame the model fails on is left without (it isn't asked again this run). `embed`
/// answers None to stop (the worker died, or the NAS is away): false is returned, not done.
pub fn embed_burst(
    library: &Mutex<Library>,
    photo: PhotoId,
    mut embed: impl FnMut(PhotoId, &Path, EmbedJob) -> Option<Result<Embedded, String>>,
) -> Result<bool> {
    let Some((photos, paths, facts)) = burst_facts(&library.lock().unwrap(), photo)? else { return Ok(true) };
    let refs: Vec<Option<&Facts>> = facts.iter().map(|f| f.as_ref().map(|(f, _)| f)).collect();
    let done = library.lock().unwrap().scene_embedded(&photos, scene::MODEL)?;
    let done: Vec<bool> = photos.iter().map(|p| done.contains(p)).collect();
    for k in to_embed(&refs, &done) {
        let Some(aspect) = refs[k].and_then(|f| f.aspect) else { continue };
        let bbox = refs[k].and_then(|f| f.subject.as_ref()).map(|s| s.bbox);
        match embed(photos[k], &paths[k], EmbedJob { bbox, aspect }) {
            None => return Ok(false),
            Some(Err(_)) => {}
            Some(Ok(v)) => {
                let subject = v.subject.as_deref().map(scene::to_f16_bytes);
                library.lock().unwrap().save_scene_vector(
                    photos[k],
                    &v.model,
                    &scene::to_f16_bytes(&v.frame),
                    subject.as_deref(),
                )?;
            }
        }
    }
    Ok(true)
}

/// Names the species of `photo`'s burst once each of its frames has a result: the frames
/// `species::to_name` picks go to `name` one at a time, the catalog's lock held only to read and
/// to save, and only the species of the stored facts change. A frame the model fails on is passed
/// over, and so is one measured again meanwhile (it waits for the engine anew). `name` answers
/// None to stop (the worker died, or the NAS is away): false is returned, the naming not done.
pub fn name_burst(
    library: &Mutex<Library>,
    photo: PhotoId,
    mut name: impl FnMut(PhotoId, &Path, NameJob) -> Option<Result<Named, String>>,
) -> Result<bool> {
    let mut tried = vec![];
    loop {
        let Some((photos, paths, facts)) = burst_facts(&library.lock().unwrap(), photo)? else { return Ok(true) };
        let refs: Vec<Option<&Facts>> = facts.iter().map(|f| f.as_ref().map(|(f, _)| f)).collect();
        let next = to_name(&refs, &tried);
        if next.is_empty() {
            return Ok(true);
        }
        for k in next {
            let (f, json) = facts[k].as_ref().context("to_name picks frames with facts")?;
            let (Some(s), Some(aspect)) = (&f.subject, f.aspect) else {
                tried.push(k);
                continue;
            };
            match name(photos[k], &paths[k], NameJob { bbox: s.bbox, aspect }) {
                None => return Ok(false),
                Some(Err(_)) => tried.push(k),
                Some(Ok(n)) => {
                    let mut v: serde_json::Value = serde_json::from_str(json)?;
                    v["species_model"] = serde_json::json!(n.model);
                    v["species"] = serde_json::json!(n.species);
                    v["species_taxa"] = serde_json::json!(n.taxa);
                    if !library.lock().unwrap().set_engine_facts(photos[k], ENGINE, &v.to_string())? {
                        tried.push(k);
                    }
                }
            }
        }
    }
}

/// Frames of a burst, each with its stored facts (parsed, and as stored).
type BurstFacts = (Vec<PhotoId>, Vec<PathBuf>, Vec<Option<(Facts, String)>>);

/// `photo`'s burst: its photos, their files, and their facts (None for a failed result or facts
/// that don't read); None while any frame waits for the engine.
fn burst_facts(lib: &Library, photo: PhotoId) -> Result<Option<BurstFacts>> {
    let photos = match lib.photo(photo)?.burst {
        Some(b) => lib.burst_photos(b)?,
        None => vec![photo],
    };
    let (mut paths, mut facts) = (vec![], vec![]);
    for p in &photos {
        facts.push(match lib.engine_result(*p, ENGINE)? {
            None => return Ok(None),
            Some(EngineResult::Done(json)) => serde_json::from_str::<Facts>(&json).ok().map(|f| (f, json)),
            Some(EngineResult::Failed(_)) => None,
        });
        paths.push(lib.photo(*p)?.path);
    }
    Ok(Some((photos, paths, facts)))
}

/// The catalog's notes of the events with no burst left to finish (`bursts_to_finish`): the key
/// is this and the event's id, the value what the event was when it was looked at.
const FINISHED: &str = "bursts.";

/// What an event with nothing left to finish is noted with: this build, the engine and the scene
/// model (a new one of any looks at every event again), and the event's line of `engine_stamps`.
fn finished_mark(stamp: &str) -> String {
    format!("{} {ENGINE} {}|{stamp}", env!("CARGO_PKG_VERSION"), scene::MODEL)
}

/// The measured bursts (by their first photo) still to name, and still to embed for scene search
/// (never embedded: measured before scene search, or cut short). One burst at a time, a waiting
/// command first (`stall::give_way`): the whole catalog takes seconds, and the lock taken again
/// at once never lets a waiting thread in. An event where nothing was left to finish is noted in
/// the catalog and passed over while its photos, bursts, results and vectors stay as they were
/// then (`Library::engine_stamps`); one with bursts to finish is looked at again.
pub fn bursts_to_finish(library: &Mutex<Library>) -> Result<(Vec<PhotoId>, Vec<PhotoId>)> {
    let (events, stamps, noted) = {
        let lib = library.lock().unwrap();
        let events: Vec<EventId> = lib.events()?.into_iter().map(|e| e.id).collect();
        (events, lib.engine_stamps(ENGINE, scene::MODEL)?, lib.notes(FINISHED)?)
    };
    let (mut name, mut embed) = (vec![], vec![]);
    for event in events {
        // No result yet (or no photo whose file is there): no measured burst to finish. The stamp
        // says so, without asking the catalog event by event (`Library::analysed`).
        let Some(stamp) = stamps.get(&event).filter(|s| s.analysed > 0) else { continue };
        let (key, mark) = (format!("{FINISHED}{}", event.0), finished_mark(&stamp.line));
        if noted.get(&key) == Some(&mark) {
            continue;
        }
        let found = (name.len(), embed.len());
        let firsts: Vec<PhotoId> =
            library.lock().unwrap().bursts(event)?.iter().filter_map(|b| b.photos.first().copied()).collect();
        for first in firsts {
            crate::stall::give_way();
            let lib = library.lock().unwrap();
            if let Some((photos, _, facts)) = burst_facts(&lib, first)? {
                let refs: Vec<Option<&Facts>> = facts.iter().map(|f| f.as_ref().map(|(f, _)| f)).collect();
                if !to_name(&refs, &[]).is_empty() {
                    name.push(first);
                }
                let done = lib.scene_embedded(&photos, scene::MODEL)?;
                let done: Vec<bool> = photos.iter().map(|p| done.contains(p)).collect();
                if !to_embed(&refs, &done).is_empty() {
                    embed.push(first);
                }
            }
        }
        if (name.len(), embed.len()) == found {
            library.lock().unwrap().set_note(&key, &mark)?;
        }
    }
    Ok((name, embed))
}

pub(crate) fn set_status<R: Runtime>(app: &AppHandle<R>, change: impl FnOnce(&mut EngineStatus)) {
    let state = app.state::<AppState>();
    let mut s = state.engine.status.lock().unwrap();
    let before = s.clone();
    change(&mut s);
    if *s != before {
        let _ = app.emit("engine-status", s.clone());
    }
}

/// The next photo: the focus photo if it is waiting, else the next one of the preferred event,
/// else the newest waiting photo anywhere.
fn next_job(state: &AppState, prefer: &mut Option<EventId>) -> Option<EngineJob> {
    let focus = state.engine.focus.lock().unwrap().take();
    let lib = state.library.lock().unwrap();
    if let Some(photo) = focus {
        if let Ok(p) = lib.photo(photo) {
            *prefer = Some(p.event);
        }
        if let Ok(Some(job)) = lib.engine_job(photo, ENGINE) {
            return Some(job);
        }
    }
    lib.waiting_for_engine(ENGINE, *prefer, 1).ok()?.into_iter().next()
}

/// The job with the photo's copy on this computer in place of its original (spec §7.2, packs/raws.rs).
/// A photo of the event on screen without one is copied first, when there is room: it crosses the
/// library's link once, for the engine and then the viewer. The copy stops for the screen's reads.
fn from_this_pc(state: &AppState, job: &EngineJob) -> EngineJob {
    let online = !state.storage.offline();
    let id = job.photo.0;
    let local = state.packs.local_raw(id, &job.path, online).or_else(|| {
        let focus = (*state.raws_focus.lock().unwrap())?;
        let open = state.paths.lock().unwrap().photo(PhotoId(focus)).ok()?.event == job.event;
        let keep_going = || !state.raws.reading_for_screen();
        let copied = open && online && state.packs.copy_raw(id, job.event.0, &job.path, &keep_going).unwrap_or(false);
        if copied { state.packs.local_raw(id, &job.path, false) } else { None }
    });
    match local {
        Some(path) => EngineJob { path, ..job.clone() },
        None => job.clone(),
    }
}

/// The pictures the worker keeps of the photo it is about to read (packs.rs), when there is room.
fn pack_for(state: &AppState, job: &EngineJob) -> Option<PackJob> {
    let orientation = state.paths.lock().unwrap().photo(job.photo).ok()?.orientation;
    state.packs.for_job(job.photo.0, job.event.0, orientation)
}

pub fn run<R: Runtime>(app: AppHandle<R>) {
    run_with(app, Worker::start);
}

/// `run` with the workers `start` gives (on the CPU when its last argument says so).
fn run_with<R: Runtime>(
    app: AppHandle<R>,
    start: impl Fn(&EngineState, &Path, bool) -> Result<(Worker, Ready)> + Send + 'static,
) {
    std::thread::spawn(move || {
        // Nothing below runs without the models: photos analysed now would count as done, with no animal.
        while app.try_state::<crate::models::Models>().is_some_and(|m| m.engine_waits()) {
            if app.state::<AppState>().engine.quitting.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(IDLE);
        }
        let mut worker: Option<Worker> = None;
        // Why the next worker runs on the CPU: the graphics card failed under an earlier one. It
        // stays so until Pickadee starts again: a card short of memory would fail again and again.
        let mut cpu: Option<String> = None;
        let mut prefer: Option<EventId> = None;
        let geo = app.state::<AppState>().geo();
        // Keywords the engine wrote under an older line or region follow this build's.
        let started = Instant::now();
        let _ = crate::commands::refresh_species(&app.state::<AppState>().library, &app.state::<AppState>().lines(), &geo);
        let keywords = started.elapsed();
        // Photos the worker stopped on, or whose file was away, get another go this run.
        let _ = app.state::<AppState>().library.lock().unwrap().retry_passing_failures(ENGINE);
        // Bursts measured but not named yet (the app stopped while naming them), and not embedded
        // for scene search yet (measured before it, or cut short).
        let (to_name, to_embed) = bursts_to_finish(&app.state::<AppState>().library).unwrap_or_default();
        // What a start costs before the engine analyses anything (a developer run's terminal, and
        // tools\perf\stall_run.ps1): 30 s on 66,832 photos before unchanged events were skipped.
        eprintln!(
            "pickadee: the engine's start passes took {:.1} s (keywords {:.1} s)",
            started.elapsed().as_secs_f64(),
            keywords.as_secs_f64()
        );
        let (mut to_name, mut to_embed): (VecDeque<PhotoId>, VecDeque<PhotoId>) = (to_name.into(), to_embed.into());
        // The worker's species and scene models loaded: without them nothing is named or embedded.
        let (mut can_name, mut can_embed) = (false, false);
        // Times the worker died while embedding a burst (by the photo it was queued with).
        let mut embed_tries: std::collections::HashMap<PhotoId, u32> = std::collections::HashMap::new();
        // The eye model's file as the worker found it.
        let mut eye_seen = None;
        // Since when a raw for the screen has been seen read without a break.
        let mut screen_since: Option<Instant> = None;
        // The count the title bar shows: this stretch of work, the photos waiting as last
        // counted, and when that was.
        let mut stretch = Stretch::default();
        let mut waiting = 0usize;
        let mut counted: Option<Instant> = None;
        // Says where the analysis stands, with what the import has still to bring.
        let tell = |stretch: &mut Stretch, waiting: usize| {
            let cards = &app.state::<AppState>().cards;
            let (analysed, total) = stretch.count(waiting, cards.photos_to_come(), cards.importing());
            set_status(&app, |s| (s.analysed, s.total) = (analysed, total));
        };
        loop {
            let state = app.state::<AppState>();
            if state.engine.quitting.load(Ordering::SeqCst) {
                state.engine.stop_worker(Duration::ZERO);
                return;
            }
            // Every pass, held or not: an import brings photos while the engine waits.
            tell(&mut stretch, waiting);
            // The user is moving, or the screen's raw is being read: the next job waits. A job the
            // worker already has goes on. A screen read that outlasts MAX_SCREEN_HOLD no longer holds.
            let now = Instant::now();
            let quiet = *state.engine.quiet_until.lock().unwrap();
            let reading = state.raws.reading_for_screen();
            let since = *screen_since.get_or_insert(now);
            if !reading {
                screen_since = None;
            }
            let held_too_long = reading && screen_hold_over(since, now);
            if !may_start(now, quiet, reading && !held_too_long) {
                std::thread::sleep(QUIET_POLL);
                continue;
            }
            set_status(&app, |s| s.scene_waiting = to_embed.len());
            // A photo first; with none waiting, a burst to name, then a burst to embed. Bursts wait
            // to be embedded until the worker says it has the scene model.
            let job = next_job(&state, &mut prefer);
            // No photo waits: nothing to count. One does: count them, at most every COUNT_EVERY.
            if job.is_none() {
                waiting = 0;
            } else if counted.is_none_or(|at| now.saturating_duration_since(at) >= COUNT_EVERY) {
                if let Ok(n) = state.library.lock().unwrap().waiting_count(ENGINE) {
                    waiting = n;
                }
                counted = Some(now);
            }
            tell(&mut stretch, waiting);
            let work = job
                .map(Work::Photo)
                .or_else(|| to_name.pop_front().map(Work::Name))
                .or_else(|| (can_embed || worker.is_none()).then(|| to_embed.pop_front().map(Work::Embed)).flatten());
            let Some(work) = work else {
                set_status(&app, |s| s.state = if worker.is_some() { "idle".into() } else { "stopped".into() });
                std::thread::sleep(IDLE);
                continue;
            };
            // A photo on the NAS while it doesn't answer waits for it: reading it now would only
            // fail, and the failure isn't the photo's.
            if let Work::Photo(job) = &work {
                if crate::storage::away(&state, &job.path) {
                    set_status(&app, |s| s.state = if worker.is_some() { "idle".into() } else { "stopped".into() });
                    std::thread::sleep(crate::storage::AWAY_WAIT);
                    continue;
                }
            }
            // Training has learned the eye again: the next worker looks with the new model. What is measured
            // stays as it is until the engine's version changes.
            let data = state.config.lock().unwrap().data.clone();
            let eye = crate::follow::stamp(&eye_file(&data));
            if worker.is_some() && eye != eye_seen {
                state.engine.stop_worker(Duration::ZERO);
                worker = None;
            }
            if worker.is_none() {
                eye_seen = eye;
                set_status(&app, |s| s.state = if s.restarts == 0 { "starting".into() } else { "restarting".into() });
                match start(&state.engine, &data, cpu.is_some()) {
                    Ok((w, mut ready)) => {
                        worker = Some(w);
                        if cpu.is_some() {
                            ready.device.reason = cpu.clone();
                        }
                        can_name = ready.species_model.is_some();
                        can_embed = ready.scene_model.is_some();
                        if !can_embed {
                            // No scene model (Settings says why): nothing to wait for.
                            to_embed.clear();
                        }
                        set_status(&app, |s| {
                            s.scene_model = ready.scene_model;
                            s.scene_error = ready.scene_error;
                            s.scene_waiting = to_embed.len();
                            s.device = Some(ready.device);
                            s.detector = ready.detector;
                            s.detector_error = ready.detector_error;
                            s.eye_models = ready.eye_models;
                            s.eye_errors = ready.eye_errors;
                            s.species_model = ready.species_model;
                            s.species_error = ready.species_error;
                        });
                    }
                    Err(_) => {
                        // The driver may have taken the worker down with it: the other device next.
                        cpu = cpu.is_none().then(|| "The engine didn't start on the graphics card".into());
                        set_status(&app, |s| s.restarts += 1);
                        std::thread::sleep(RETRY);
                        continue;
                    }
                }
            }
            set_status(&app, |s| s.state = "running".into());
            // Names the species of `photo`'s burst through the worker: Some(true) when done or
            // nothing to do, Some(false) when the NAS went away first, None when the worker died.
            let name = |w: &mut Worker, photo: PhotoId| -> Option<bool> {
                if !can_name {
                    return Some(true);
                }
                let mut lost = false;
                let done = name_burst(&state.library, photo, |p, path, n| {
                    if crate::storage::away(&state, path) {
                        return None;
                    }
                    let answer = w.name(p.0, path, n);
                    lost = answer.is_none();
                    answer
                });
                // A catalog error leaves the burst as it is.
                if lost { None } else { Some(done.unwrap_or(true)) }
            };
            // Embeds `photo`'s burst for scene search, answering as `name` does.
            let embed = |w: &mut Worker, photo: PhotoId| -> Option<bool> {
                if !can_embed {
                    return Some(true);
                }
                let mut lost = false;
                let done = embed_burst(&state.library, photo, |p, path, e| {
                    if crate::storage::away(&state, path) {
                        return None;
                    }
                    let answer = w.embed(p.0, path, e);
                    lost = answer.is_none();
                    answer
                });
                if lost { None } else { Some(done.unwrap_or(true)) }
            };
            // Names, then embeds, a measured burst: how it went, as `name` answers.
            let finish = |w: &mut Worker, photo: PhotoId| -> Option<bool> {
                match name(w, photo)? {
                    true => embed(w, photo),
                    false => Some(false),
                }
            };
            // The photo's result (None: the worker died or hung on it), and how
            // the naming and embedding went.
            let (result, named) = match (&work, worker.as_mut()) {
                (_, None) => (None, None),
                (Work::Photo(job), Some(w)) => match w.run(&from_this_pc(&state, job), pack_for(&state, job)) {
                    // Its file couldn't be read: if the NAS went away meanwhile, the photo waits for
                    // it rather than failing.
                    Some(EngineResult::Failed(e))
                        if e.starts_with("reading ")
                            && !crate::storage::recheck(&app)
                            && crate::storage::away(&state, &job.path) =>
                    {
                        continue;
                    }
                    // Its event was renamed meanwhile: it waits, and is read where it is now.
                    Some(EngineResult::Failed(e))
                        if e.starts_with("reading ")
                            && state.library.lock().unwrap().photo(job.photo).is_ok_and(|p| p.path != job.path) =>
                    {
                        continue;
                    }
                    Some(r) => {
                        let saved = state.library.lock().unwrap().save_engine_result(job.photo, ENGINE, &r, job.eye);
                        if let Err(e) = saved {
                            // A full disk, say: the photo stays in the queue. Not again at once, on the GPU.
                            eprintln!("saving an engine result: {e:#}");
                            std::thread::sleep(Duration::from_secs(10));
                        }
                        if let EngineResult::Failed(e) = &r
                            && !e.starts_with("reading ")
                        {
                            crate::unreadable::check(&state.library, job.photo.0, &job.path);
                        }
                        if let EngineResult::Done(facts) = &r {
                            let measured = || serde_json::from_str::<Facts>(facts).ok()?.eye;
                            state.packs.from_worker(job.photo.0, job.event.0, job.eye.or_else(measured));
                        }
                        // The burst's last result names its species and embeds it.
                        (Some(r), finish(w, job.photo))
                    }
                    None => (None, Some(true)),
                },
                (Work::Name(photo), Some(w)) => (None, name(w, *photo)),
                (Work::Embed(photo), Some(w)) => (None, embed(w, *photo)),
            };
            let died = match &work {
                Work::Photo(_) => result.is_none() || named.is_none(),
                Work::Name(_) | Work::Embed(_) => named.is_none(),
            };
            if state.engine.quitting.load(Ordering::SeqCst) {
                // Stopped by Quit: the photo stays waiting, with no crash counted; a burst being
                // named is named at the next start.
                return;
            }
            // The graphics card failed under the worker: it said so, or it ended or hung there. A
            // worker that hung may have been waiting for the library, which is not the card's fault.
            let lost = worker.as_mut().filter(|w| died && w.on_gpu).and_then(|w| w.lost.take());
            let on_gpu = match lost {
                Some(Lost::Gpu(error)) => Some(gpu_reason(&error)),
                Some(Lost::Ended) => Some("The engine stopped on the graphics card".into()),
                Some(Lost::NoAnswer) if crate::storage::recheck(&app) => {
                    Some("The engine stopped answering on the graphics card".into())
                }
                _ => None,
            };
            let gpu_failed = on_gpu.is_some();
            if let Some(reason) = on_gpu {
                set_status(&app, |s| s.device = Some(Device::cpu(reason.clone())));
                cpu = Some(reason);
            }
            // Its burst may have been embedded, whichever work it was: found from now on.
            let (Work::Photo(EngineJob { photo, .. }) | Work::Name(photo) | Work::Embed(photo)) = &work;
            crate::search::embedded(&state, *photo);
            if let Work::Embed(photo) = &work {
                // Vectors change no card: nothing to tell the UI but the count (status). A burst
                // cut short (the NAS away, the worker died) goes back in line.
                // The worker dying on one twice gives it up for this run (a frame that crashes the
                // GPU must not loop).
                let tries = embed_tries.entry(*photo).or_insert(0);
                *tries += u32::from(died && !gpu_failed);
                if named != Some(true) && *tries < 2 {
                    to_embed.push_back(*photo);
                    if named == Some(false) {
                        std::thread::sleep(crate::storage::AWAY_WAIT);
                    }
                }
                if died {
                    worker = None;
                    let data = state.config.lock().unwrap().data.clone();
                    state.engine.gave_up(&data, "embed", gpu_failed);
                    set_status(&app, |s| s.restarts += 1);
                }
                continue;
            }
            let photo = match &work {
                Work::Photo(job) => Some(job.photo),
                Work::Name(photo) => Some(*photo),
                Work::Embed(_) => None,
            };
            if let Some(photo) = photo {
                if named == Some(false) {
                    // The NAS went away: the burst is named and embedded once it is back.
                    to_name.push_back(photo);
                    to_embed.push_back(photo);
                    std::thread::sleep(crate::storage::AWAY_WAIT);
                }
                let measuring = matches!(work, Work::Photo(_)) && result.is_none();
                if gpu_failed && !measuring {
                    // Measured, and cut short while it was named or embedded: the CPU does the rest.
                    to_name.push_back(photo);
                    to_embed.push_back(photo);
                }
                let lib = state.library.lock().unwrap();
                // The card's failure is not the photo's: it waits as it did. One that stops the
                // CPU's worker too, twice, has failed, and the card was not to blame.
                if measuring && !gpu_failed && lib.engine_crashed(photo, ENGINE).unwrap_or(false) {
                    cpu = None;
                }
                // The photo left the queue, analysed or failed: one more done. One that waits
                // again (a first crash, an eye mark moved meanwhile) is not.
                if matches!(work, Work::Photo(_)) && matches!(lib.engine_job(photo, ENGINE), Ok(None)) {
                    stretch.done += 1;
                    waiting = waiting.saturating_sub(1);
                }
                // The burst's last result (done, or failed after a second crash) writes its species,
                // with the check lines in use now (Training may have written new ones).
                let _ = crate::commands::write_burst_species(&lib, photo, &state.lines(), &geo);
            }
            if died {
                worker = None;
                let data = state.config.lock().unwrap().data.clone();
                let kind = if matches!(work, Work::Photo(_)) { "analyse" } else { "name" };
                state.engine.gave_up(&data, kind, gpu_failed);
                set_status(&app, |s| s.restarts += 1);
            }
            if let Some(photo) = photo {
                let event = match &work {
                    Work::Photo(job) => Some(job.event),
                    _ => state.library.lock().unwrap().photo(photo).ok().map(|p| p.event),
                };
                if let Some(event) = event {
                    let _ = app.emit("engine", Analysed { event: event.0, photo: photo.0 });
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_analysis_is_counted_per_stretch_of_work() {
        let mut s = Stretch::default();
        // Nothing waiting: nothing to show.
        assert_eq!(s.count(0, 0, false), (0, 0));
        // Photos waiting (an event opened, say): none done yet, of all of them.
        assert_eq!(s.count(40, 0, false), (0, 40));
        // One analysed, one failed: both left the queue, both count.
        s.done += 2;
        assert_eq!(s.count(38, 0, false), (2, 40));
        // More arrive (another event opened): the total grows with them.
        assert_eq!(s.count(58, 0, false), (2, 60));
        // Some leave without being analysed (their event was removed): it shrinks.
        assert_eq!(s.count(28, 0, false), (2, 30));
        // The last one done: the stretch is over, and the next one starts from nothing.
        s.done += 28;
        assert_eq!(s.count(0, 0, false), (0, 0));
        assert_eq!(s, Stretch::default());
        assert_eq!(s.count(3, 0, false), (0, 3));
    }

    #[test]
    fn an_import_counts_the_photos_it_has_still_to_copy() {
        let mut s = Stretch::default();
        // The first of 1,184 photos is copying: nothing in the catalog yet, all of them to come.
        assert_eq!(s.count(0, 1184, true), (0, 1184));
        // Two are copied and being checked, in neither number for a moment: the total holds.
        assert_eq!(s.count(0, 1182, true), (0, 1184));
        // Copied faster than analysed: 758 copied, 412 analysed, 346 waiting.
        s.done = 412;
        assert_eq!(s.count(346, 426, true), (412, 1184));
        // The engine caught up with the copy: still an import's worth to do.
        s.done = 758;
        assert_eq!(s.count(0, 426, true), (758, 1184));
        // The copy over, the card being cleared: the count goes on to the last photo.
        s.done = 902;
        assert_eq!(s.count(282, 0, true), (902, 1184));
        s.done = 1184;
        assert_eq!(s.count(0, 0, true), (0, 0));
        // An import stopped half way: once it is over, the total is what is there.
        let mut s = Stretch { done: 100, total: 1184 };
        assert_eq!(s.count(200, 0, true), (100, 1184), "while it still runs");
        assert_eq!(s.count(200, 0, false), (100, 300));
        // Photos that waited before the import began are in the same count.
        let mut s = Stretch::default();
        assert_eq!(s.count(50, 0, false), (0, 50));
        assert_eq!(s.count(50, 1184, true), (0, 1234));
    }

    #[test]
    fn the_engine_waits_while_the_user_moves_and_while_the_screen_reads() {
        let t0 = Instant::now();
        assert!(may_start(t0, None, false), "nothing has moved yet");
        let quiet = Some(t0 + QUIET);
        assert!(!may_start(t0 + Duration::from_millis(500), quiet, false), "moved half a second ago");
        assert!(!may_start(t0 + Duration::from_millis(1999), quiet, false));
        assert!(may_start(t0 + QUIET, quiet, false), "2 s after the last move");
        assert!(!may_start(t0 + QUIET * 2, quiet, true), "a raw for the screen is being read");
    }

    #[test]
    fn each_move_pushes_the_quiet_two_seconds_ahead() {
        let e = EngineState::default();
        let t0 = Instant::now();
        e.moved(t0);
        e.moved(t0 + Duration::from_millis(300));
        assert_eq!(*e.quiet_until.lock().unwrap(), Some(t0 + Duration::from_millis(300) + QUIET));
    }

    #[test]
    fn a_screen_read_that_never_ends_holds_the_engine_only_so_long() {
        let t0 = Instant::now();
        assert!(!screen_hold_over(t0, t0 + Duration::from_secs(1)));
        assert!(screen_hold_over(t0, t0 + MAX_SCREEN_HOLD));
        // A clock that went back is no hold at all.
        assert!(!screen_hold_over(t0 + Duration::from_secs(5), t0));
    }

    /// A burst is named once measured: its two largest subjects first, the rest only when they
    /// disagree; a frame the model fails on is passed over; the NAS going away stops the naming,
    /// and `bursts_to_finish` finds the burst again.
    #[test]
    fn a_measured_burst_is_named_on_its_largest_subjects() {
        use pickadee_engine::species::Guess;
        use pickadee_engine::subject::{Rule, Subject};
        use pickadee_library::NewPhoto;
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("Kites", Path::new(r"D:\k"), day, day).unwrap();
        let photos: Vec<PhotoId> = (0..4)
            .map(|i| {
                let name = format!("DSC0000{i}.ARW");
                let mut p = NewPhoto::new(event, PathBuf::from(format!(r"D:\k\{name}")), &name, 1, i);
                (p.captured_ms, p.focal_mm) = (Some(i as i64 * 100), Some(600.0));
                lib.add_photo(&p).unwrap()
            })
            .collect();
        lib.regroup_bursts(event).unwrap();
        let library = Mutex::new(lib);
        let save = |k: usize, area: f64| {
            let f = Facts {
                subject: Some(Subject { bbox: [0.1, 0.1, 0.5, 0.5], score: 0.9, class: "bird".into(), rule: Rule::Af }),
                subject_area: Some(area),
                aspect: Some(1.5),
                lap_af: 7.0,
                ..Facts::default()
            };
            let json = serde_json::to_string(&f).unwrap();
            library.lock().unwrap().save_engine_result(photos[k], ENGINE, &EngineResult::Done(json), None).unwrap();
        };
        let named = |name: &str| Named {
            model: "bioclip-2".into(),
            species: vec![Guess {
                name: name.into(),
                scientific: "Milvus migrans".into(),
                family: "Accipitridae".into(),
                order: "Accipitriformes".into(),
                class: "Aves".into(),
                p: 0.9,
                names: None,
            }],
            taxa: vec![],
            ms: 1.0,
        };
        let facts = |k: usize| match library.lock().unwrap().engine_result(photos[k], ENGINE).unwrap() {
            Some(EngineResult::Done(json)) => serde_json::from_str::<Facts>(&json).unwrap(),
            other => panic!("{other:?}"),
        };
        for (k, area) in [(0, 0.1), (1, 0.4), (2, 0.3)] {
            save(k, area);
        }
        let mut asked = vec![];
        assert!(name_burst(&library, photos[0], |p, _, _| {
            asked.push(p);
            Some(Ok(named("Black kite")))
        })
        .unwrap());
        assert!(asked.is_empty(), "a frame still waits: nothing is named");

        save(3, 0.2);
        assert_eq!(bursts_to_finish(&library).unwrap().0, vec![photos[0]], "measured, not named");
        // The NAS goes away at once.
        assert!(!name_burst(&library, photos[3], |_, _, _| None).unwrap());
        // The largest (1) fails; then 2 and 3, the next largest, are named and agree.
        let mut asked = vec![];
        assert!(name_burst(&library, photos[3], |p, path, n| {
            asked.push(p);
            assert_eq!((n.bbox, n.aspect), ([0.1, 0.1, 0.5, 0.5], 1.5));
            assert!(path.ends_with(format!("DSC0000{}.ARW", photos.iter().position(|&x| x == p).unwrap())));
            if p == photos[1] { Some(Err("no preview".into())) } else { Some(Ok(named("Black kite"))) }
        })
        .unwrap());
        assert_eq!(asked, vec![photos[1], photos[2], photos[3]]);
        assert_eq!(facts(2).species[0].name, "Black kite");
        assert_eq!((facts(2).species_model.as_deref(), facts(2).lap_af), (Some("bioclip-2"), 7.0), "the rest stays");
        assert!(facts(0).species_model.is_none() && facts(1).species_model.is_none());
        assert!(bursts_to_finish(&library).unwrap().0.is_empty());

        // Measured again (an eye mark), frame 2 has no names: the largest unnamed frame (1) is
        // named instead, disagrees with 3, so every other subject is named.
        save(2, 0.3);
        let mut asked = vec![];
        assert!(name_burst(&library, photos[2], |p, _, _| {
            asked.push(p);
            Some(Ok(named(if p == photos[1] { "Red kite" } else { "Black kite" })))
        })
        .unwrap());
        assert_eq!(asked, vec![photos[1], photos[2], photos[0]]);
        assert!(bursts_to_finish(&library).unwrap().0.is_empty());
    }

    /// An event with nothing left to finish is noted in the catalog and passed over at the next
    /// starts, until something of it changes; one with a burst to finish is not noted.
    #[test]
    fn an_event_is_looked_at_again_only_when_something_of_it_changed() {
        use pickadee_engine::subject::{Rule, Subject};
        use pickadee_library::NewPhoto;
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event_of = |name: &str| {
            let event = lib.create_event(name, &PathBuf::from(format!(r"D:\{name}")), day, day).unwrap();
            let photos: Vec<PhotoId> = (0..2)
                .map(|i| {
                    let file = format!("DSC0000{i}.ARW");
                    let mut p = NewPhoto::new(event, PathBuf::from(format!(r"D:\{name}\{file}")), &file, 1, i);
                    (p.captured_ms, p.focal_mm) = (Some(i as i64 * 100), Some(600.0));
                    lib.add_photo(&p).unwrap()
                })
                .collect();
            lib.regroup_bursts(event).unwrap();
            (event, photos)
        };
        let (failed, f) = event_of("Failed");
        let (kites, k) = event_of("Kites");
        for p in &f {
            lib.save_engine_result(*p, ENGINE, &EngineResult::Failed("not a raw".into()), None).unwrap();
        }
        let measured = serde_json::to_string(&Facts {
            subject: Some(Subject { bbox: [0.1, 0.1, 0.5, 0.5], score: 0.9, class: "bird".into(), rule: Rule::Af }),
            subject_area: Some(0.3),
            aspect: Some(1.5),
            lap_af: 7.0,
            ..Facts::default()
        })
        .unwrap();
        for p in &k {
            lib.save_engine_result(*p, ENGINE, &EngineResult::Done(measured.clone()), None).unwrap();
        }
        let library = Mutex::new(lib);
        let key = |e: EventId| format!("{FINISHED}{}", e.0);
        let noted = || library.lock().unwrap().notes(FINISHED).unwrap();
        let mark =
            |e: EventId| finished_mark(&library.lock().unwrap().engine_stamps(ENGINE, scene::MODEL).unwrap()[&e].line);

        assert_eq!(bursts_to_finish(&library).unwrap().0, vec![k[0]], "measured, not named");
        assert_eq!(noted().get(&key(failed)), Some(&mark(failed)), "every frame failed: nothing to finish, noted");
        assert!(!noted().contains_key(&key(kites)), "a burst to name: looked at again next time");
        assert_eq!(bursts_to_finish(&library).unwrap().0, vec![k[0]]);

        // Noted as it is now, the kites' event is passed over...
        let now = mark(kites);
        library.lock().unwrap().set_note(&key(kites), &now).unwrap();
        assert_eq!(bursts_to_finish(&library).unwrap(), (vec![], vec![]), "nothing of it changed since the note");
        // ...until one of its results is written again.
        library.lock().unwrap().save_engine_result(k[1], ENGINE, &EngineResult::Done(measured), None).unwrap();
        assert_eq!(bursts_to_finish(&library).unwrap().0, vec![k[0]]);
    }

    /// A measured burst is embedded on every fourth frame and its largest subject, once; a frame
    /// the model fails on is passed over, the NAS going away stops it, and `bursts_to_finish`
    /// finds what is left.
    #[test]
    fn a_measured_burst_is_embedded_on_a_few_frames() {
        use pickadee_engine::subject::{Rule, Subject};
        use pickadee_library::NewPhoto;
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 15).unwrap();
        let event = lib.create_event("Cormorants", Path::new(r"D:\c"), day, day).unwrap();
        let photos: Vec<PhotoId> = (0..6)
            .map(|i| {
                let name = format!("DSC0000{i}.ARW");
                let mut p = NewPhoto::new(event, PathBuf::from(format!(r"D:\c\{name}")), &name, 1, i);
                (p.captured_ms, p.focal_mm) = (Some(i as i64 * 100), Some(600.0));
                lib.add_photo(&p).unwrap()
            })
            .collect();
        lib.regroup_bursts(event).unwrap();
        let library = Mutex::new(lib);
        for (k, area) in [0.1, 0.2, 0.5, 0.3, 0.1, 0.0].into_iter().enumerate() {
            let f = Facts {
                subject: (area > 0.0)
                    .then(|| Subject { bbox: [0.1, 0.2, 0.5, 0.6], score: 0.9, class: "bird".into(), rule: Rule::Af }),
                subject_area: (area > 0.0).then_some(area),
                aspect: Some(1.5),
                ..Facts::default()
            };
            let json = serde_json::to_string(&f).unwrap();
            library.lock().unwrap().save_engine_result(photos[k], ENGINE, &EngineResult::Done(json), None).unwrap();
        }
        let vector = |p: PhotoId| Embedded {
            model: scene::MODEL.into(),
            frame: vec![p.0 as f32 / 8.0, 0.5],
            subject: (p != photos[4]).then(|| vec![0.25, 0.75]),
            ms: 1.0,
        };
        assert_eq!(bursts_to_finish(&library).unwrap().1, vec![photos[0]], "measured, not embedded");
        // The NAS goes away at once.
        assert!(!embed_burst(&library, photos[0], |_, _, _| None).unwrap());
        // Frames 0, 4 (every fourth) and 2 (the largest subject); 2 fails.
        let mut asked = vec![];
        assert!(embed_burst(&library, photos[5], |p, _, e| {
            asked.push((p, e.bbox.is_some()));
            assert_eq!(e.aspect, 1.5);
            if p == photos[2] { Some(Err("no preview".into())) } else { Some(Ok(vector(p))) }
        })
        .unwrap());
        assert_eq!(asked, vec![(photos[0], true), (photos[2], true), (photos[4], true)]);
        let rows = library.lock().unwrap().scene_vectors(scene::MODEL, Some(event)).unwrap();
        assert_eq!(rows.len(), 2);
        let first = rows.iter().find(|r| r.photo == photos[0]).unwrap();
        assert_eq!(scene::from_f16_bytes(&first.frame), vec![0.125, 0.5]);
        assert_eq!(first.subject.as_deref().map(scene::from_f16_bytes), Some(vec![0.25, 0.75]));
        assert!(rows.iter().find(|r| r.photo == photos[4]).unwrap().subject.is_none());
        // Only the failed frame is left: asked again, then nothing.
        assert_eq!(bursts_to_finish(&library).unwrap().1, vec![photos[0]]);
        let mut asked = vec![];
        assert!(embed_burst(&library, photos[0], |p, _, _| {
            asked.push(p);
            Some(Ok(vector(p)))
        })
        .unwrap());
        assert_eq!(asked, vec![photos[2]]);
        assert!(bursts_to_finish(&library).unwrap().1.is_empty());
    }

    #[test]
    fn the_reason_for_the_cpu_reads_plainly() {
        let run = |code: &str| format!("Non-zero status code returned while running Conv node: {code} not enough");
        assert_eq!(gpu_reason(&run("8007000E")), "The graphics card ran out of memory");
        for code in ["887A0005", "887a0006", "887A0007", "887A0020"] {
            assert_eq!(gpu_reason(&run(code)), "The graphics card stopped working");
        }
        assert_eq!(gpu_reason("Invalid input"), "The graphics card failed: Invalid input");
    }

    /// A worker is given its limit, and longer only while other programs keep the processor full.
    /// One that has ended, as Quit ends it, is not waited for.
    #[test]
    fn a_starved_worker_is_waited_for_and_a_hung_one_is_stopped() {
        const LIMIT: Duration = Duration::from_millis(120);
        let worker = |lines| Worker { stdin: Box::new(std::io::sink()), lines, on_gpu: false, lost: None };
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            std::thread::sleep(LIMIT * 4);
            tx.send("ready".to_string())
        });
        assert_eq!(worker(lines).next_line(LIMIT, || true).as_deref(), Ok("ready"), "starved: past its limit");

        for (full, times) in [(false, 1), (true, FULL_TIMES)] {
            let (_tx, lines) = channel();
            let since = Instant::now();
            assert_eq!(worker(lines).next_line(LIMIT, || full), Err(RecvTimeoutError::Timeout), "hung");
            assert!(since.elapsed() >= LIMIT * times, "full {full}: {:?}", since.elapsed());
        }

        let (tx, lines) = channel();
        drop(tx);
        assert_eq!(worker(lines).next_line(LIMIT * 1000, || true), Err(RecvTimeoutError::Disconnected), "ended");
    }

    /// What a worker of the tests does with a job: answer it, say the graphics card failed, or end.
    #[derive(Clone, Copy, PartialEq)]
    enum Act {
        Answer,
        GpuFails,
        Dies,
    }

    /// The engine's own loop on an event of six photos in one burst, with workers of the tests: on
    /// "the card" first, then as the loop asks. `act` gets the worker's device, the job's kind and
    /// the photo's place in the event. Returns each job answered (device, kind, place) in order, the
    /// photos' results and crash marks, and the last status.
    fn analyse_with(
        act: impl Fn(Provider, &str, usize) -> Act + Clone + Send + 'static,
    ) -> (Vec<(Provider, String, usize)>, Vec<EngineResult>, EngineStatus) {
        use std::sync::Arc;

        use pickadee_engine::species::Guess;
        use pickadee_engine::subject::{Rule, Subject};
        use pickadee_library::NewPhoto;

        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("library").join("Kites");
        std::fs::create_dir_all(&folder).unwrap();
        let app = tauri::test::mock_app();
        app.manage(crate::state::tests::open_in(&dir.path().join("data")));
        let state = app.state::<AppState>();
        let photos: Vec<PhotoId> = {
            let lib = state.library.lock().unwrap();
            let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
            let event = lib.create_event("Kites", &folder, day, day).unwrap();
            let add = |i: usize| {
                let name = format!("DSC0000{i}.ARW");
                let mut p = NewPhoto::new(event, folder.join(&name), &name, 1, i as u64);
                (p.captured_ms, p.focal_mm) = (Some(i as i64 * 100), Some(600.0));
                lib.add_photo(&p).unwrap()
            };
            let photos = (0..6).map(add).collect();
            lib.regroup_bursts(event).unwrap();
            photos
        };

        let done: Arc<Mutex<Vec<(Provider, String, usize)>>> = Arc::default();
        let (log, places) = (Arc::clone(&done), photos.clone());
        run_with(app.handle().clone(), move |engine, data, cpu| {
            let provider = if cpu { Provider::Cpu } else { Provider::DirectMl };
            let device = Device { provider, name: "test".into(), nvidia: !cpu, reason: None };
            let ready = Message::Ready {
                engine: ENGINE.into(),
                device,
                check_ms: None,
                detector: Some("d".into()),
                detector_error: None,
                eye_models: vec![],
                eye_errors: vec![],
                species_model: Some("s".into()),
                species_error: None,
                scene_model: Some("v".into()),
                scene_error: None,
            };
            let ((jobs, stdin), (stdout, answers)) = (std::io::pipe()?, std::io::pipe()?);
            let (act, log, places) = (act.clone(), Arc::clone(&log), places.clone());
            std::thread::spawn(move || {
                pickadee_engine::worker::serve(BufReader::new(jobs), answers, ready, |job| {
                    let kind = match (&job.name, &job.embed) {
                        (Some(_), _) => "name",
                        (_, Some(_)) => "embed",
                        _ => "measure",
                    };
                    let place = places.iter().position(|p| p.0 == job.id).unwrap();
                    match act(provider, kind, place) {
                        Act::GpuFails => return Message::GpuFailed { id: job.id, error: "887A0005".into() },
                        // The thread ends, and its pipes with it, as a process's do.
                        Act::Dies => std::panic::resume_unwind(Box::new("dies")),
                        Act::Answer => log.lock().unwrap().push((provider, kind.into(), place)),
                    }
                    match kind {
                        "name" => Message::named(
                            job.id,
                            Ok(Named {
                                model: "s".into(),
                                species: vec![Guess {
                                    name: "Black kite".into(),
                                    scientific: "Milvus migrans".into(),
                                    family: "Accipitridae".into(),
                                    order: "Accipitriformes".into(),
                                    class: "Aves".into(),
                                    p: 0.9,
                                    names: None,
                                }],
                                taxa: vec![],
                                ms: 1.0,
                            }),
                        ),
                        "embed" => Message::embedded(
                            job.id,
                            Ok(Embedded { model: scene::MODEL.into(), frame: vec![0.5], subject: None, ms: 1.0 }),
                        ),
                        _ => {
                            let bbox = [0.1, 0.1, 0.5, 0.5];
                            let subject = Subject { bbox, score: 0.9, class: "bird".into(), rule: Rule::Af };
                            Message::result(
                                job.id,
                                Ok(Facts {
                                    subject: Some(subject),
                                    subject_area: Some(0.2),
                                    aspect: Some(1.5),
                                    ..Facts::default()
                                }),
                            )
                        }
                    }
                })
            });
            Worker::connect(engine, data, stdin, stdout)
        });

        // As at every start: the search has read a catalog without these photos.
        assert_eq!(crate::search::searchable(&state), 0);
        // Finished once every photo has a result, and nothing is left to name or embed.
        let since = Instant::now();
        let result = |p: &PhotoId| state.library.lock().unwrap().engine_result(*p, ENGINE).unwrap();
        loop {
            assert!(since.elapsed() < Duration::from_secs(60), "{:?}", done.lock().unwrap());
            let idle = state.engine.status.lock().unwrap().state == "idle";
            if idle && photos.iter().all(|p| result(p).is_some()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(bursts_to_finish(&state.library).unwrap(), (vec![], vec![]), "named and embedded in this run");
        assert!(crate::search::searchable(&state) > 0, "found without a restart");
        let status = state.engine.status.lock().unwrap().clone();
        stop(app.handle());
        let results = photos.iter().map(|p| result(p).unwrap()).collect();
        let done = done.lock().unwrap().clone();
        (done, results, status)
    }

    /// The places measured, in order (the last photo first), and those of them measured on the CPU.
    fn measured(done: &[(Provider, String, usize)]) -> (Vec<usize>, Vec<usize>) {
        let of = |cpu: bool| {
            done.iter().filter(|d| d.1 == "measure" && (!cpu || d.0 == Provider::Cpu)).map(|d| d.2).collect()
        };
        (of(false), of(true))
    }

    /// The graphics card fails on the fourth photo it gets (it says so, or the worker ends with it): the
    /// event goes on on the CPU from that photo, each is measured once and none is failed.
    #[test]
    fn a_graphics_card_that_fails_hands_the_event_to_the_cpu() {
        for (act, why) in [
            (Act::GpuFails, "The graphics card stopped working"),
            (Act::Dies, "The engine stopped on the graphics card"),
        ] {
            let (done, results, status) = analyse_with(move |on, kind, place| {
                if on == Provider::DirectMl && kind == "measure" && place == 2 { act } else { Act::Answer }
            });
            assert_eq!(measured(&done), (vec![5, 4, 3, 2, 1, 0], vec![2, 1, 0]), "each once");
            assert!(results.iter().all(|r| matches!(r, EngineResult::Done(_))), "{results:?}");
            let device = status.device.unwrap();
            assert_eq!((device.provider, device.reason.as_deref()), (Provider::Cpu, Some(why)));
            assert_eq!(status.restarts, 1);
        }
    }

    /// It fails while the burst is named, then (another run) while it is embedded: no photo is
    /// measured again, and the CPU names and embeds the burst in the same run.
    #[test]
    fn a_burst_cut_short_by_the_graphics_card_is_finished_on_the_cpu() {
        for broken in ["name", "embed"] {
            let (done, results, status) = analyse_with(move |on, kind, _| {
                if on == Provider::DirectMl && kind == broken { Act::GpuFails } else { Act::Answer }
            });
            assert_eq!(measured(&done), (vec![5, 4, 3, 2, 1, 0], vec![]), "{broken}: measured on the card, once");
            assert!(results.iter().all(|r| matches!(r, EngineResult::Done(_))), "{results:?}");
            let mut asked: Vec<_> = done.iter().filter(|d| d.1 == broken).collect();
            assert!(!asked.is_empty() && asked.iter().all(|d| d.0 == Provider::Cpu), "{broken}: {done:?}");
            let count = asked.len();
            asked.sort_by_key(|d| d.2);
            asked.dedup();
            assert_eq!(asked.len(), count, "each frame once");
            assert_eq!(status.device.unwrap().provider, Provider::Cpu);
        }
    }

    /// A photo that ends every worker, on either device, is the photo's own failure: it alone is
    /// marked failed, and the graphics card is used again.
    #[test]
    fn a_photo_that_stops_the_cpu_too_gives_the_graphics_card_back() {
        let (done, results, status) =
            analyse_with(|_, kind, place| if kind == "measure" && place == 2 { Act::Dies } else { Act::Answer });
        assert_eq!(measured(&done), (vec![5, 4, 3, 1, 0], vec![]));
        for (i, r) in results.iter().enumerate() {
            assert_eq!(matches!(r, EngineResult::Failed(_)), i == 2, "{i}: {r:?}");
        }
        let device = status.device.unwrap();
        assert_eq!((device.provider, device.reason), (Provider::DirectMl, None));
    }

    /// The status the UI reads (`engine_status`, `engine-status`) carries this build's engine
    /// version as `engineVersion`, before any worker has started.
    #[test]
    fn the_status_carries_the_engine_version() {
        let json = serde_json::to_value(EngineStatus::default()).unwrap();
        assert_eq!(json["engineVersion"], serde_json::json!(ENGINE), "{json}");
        assert!(ENGINE.starts_with("facts-"), "{ENGINE}");
        assert_eq!(json["state"], "", "{json}");
        assert!(json.get("engine").is_none(), "{json}");
    }
}
