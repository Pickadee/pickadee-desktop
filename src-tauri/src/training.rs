//! Pickadee Training, from Desktop's side (training spec 5.3, 6, 7).
//!
//! Desktop asks it to retrain, in the background and without a window (`--train`):
//! - when rejects are confirmed in an event (`commands::confirm_rejects`);
//! - when the user leaves an event in which they decided photos by hand since the last training
//!   (`left_event`, told by the page);
//! - at start, when no model fits or it is older than the last hand decision (`start`).
//!
//! It finds Training by the note Training leaves in the data folder (`training\installed.json`)
//! and asks only one of this build's engine version and file formats that is still installed. No
//! note, another version, a program gone or one that won't start: nothing is asked and nothing
//! shows. Desktop never writes anything of Training's and never waits for it.
//!
//! Training asks Desktop to open a photo with `--open-photo <id>`: at start, or handed to the
//! running Desktop (main.rs). The page opens the photo's event in Cull, at that photo.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{DateTime, FixedOffset};
use pickadee_library::{EventId, Library, PhotoId};
use pickadee_link::installed::Installed;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::state::AppState;

/// Asks this close together start Training once: Training queues a second `--train` itself, so
/// Desktop only spares it a burst of starts. An ask inside the window waits for its end.
const COALESCE: Duration = Duration::from_secs(5);

/// The Training to ask: the one the note names, when it speaks this build's engine version, model
/// format and catalog schema, and its program is still there (`exists`).
pub fn to_ask(note: Option<&Installed>, exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let n = note?;
    let speaks = n.engine == pickadee_engine::ENGINE
        && n.ranker_format == pickadee_rank::model::VERSION
        && n.schema == pickadee_library::schema::schema_version();
    (speaks && exists(&n.exe)).then(|| n.exe.clone())
}

fn time(at: &str) -> Option<DateTime<FixedOffset>> {
    DateTime::parse_from_rfc3339(at).ok()
}

/// When Training last trained: the newest of its history's times and the model's training time
/// (RFC 3339, any offset; one that doesn't parse is left out). None when it never did.
pub fn last_training(history: &[String], trained_at: Option<&str>) -> Option<DateTime<FixedOffset>> {
    history.iter().map(String::as_str).chain(trained_at).filter_map(time).max()
}

/// The user decided a photo by hand (`last_decided`, RFC 3339) since the last training, or there
/// was none yet.
pub fn decided_since(last_decided: Option<&str>, last_training: Option<DateTime<FixedOffset>>) -> bool {
    last_decided.and_then(time).is_some_and(|d| last_training.is_none_or(|t| d > t))
}

/// At start: ask when the user has decided photos by hand and no model fits this build, or they
/// decided some since the last training. With nothing decided by hand there is nothing to learn
/// from, and Training isn't started.
pub fn ask_at_start(model_fits: bool, last_decided: Option<&str>, last_training: Option<DateTime<FixedOffset>>) -> bool {
    last_decided.and_then(time).is_some() && (!model_fits || decided_since(last_decided, last_training))
}

/// How long an ask waits before Training is started: nothing when the last start was `COALESCE`
/// ago or more, or there was none.
pub fn wait(last: Option<Instant>, now: Instant) -> Duration {
    last.map_or(Duration::ZERO, |l| COALESCE.saturating_sub(now.saturating_duration_since(l)))
}

/// The last start, and whether an ask is waiting for its turn.
struct Asks {
    last: Option<Instant>,
    waiting: bool,
}

static ASKS: Mutex<Asks> = Mutex::new(Asks { last: None, waiting: false });

/// Asks Training to retrain, never waiting for it: started now, or once `COALESCE` has passed
/// since the last start (an ask already waiting covers this one too). Call it off the main thread.
pub fn ask(data: &Path) {
    let mut asks = ASKS.lock().unwrap();
    if asks.waiting {
        return;
    }
    let w = wait(asks.last, Instant::now());
    if w.is_zero() {
        asks.last = Some(Instant::now());
        drop(asks);
        start_training(data);
        return;
    }
    asks.waiting = true;
    drop(asks);
    let data = data.to_path_buf();
    std::thread::spawn(move || {
        std::thread::sleep(w);
        {
            let mut asks = ASKS.lock().unwrap();
            asks.waiting = false;
            asks.last = Some(Instant::now());
        }
        start_training(&data);
    });
}

/// Starts `<Training> --train`, detached and without a window, when a Training that fits is
/// installed.
fn start_training(data: &Path) {
    let Some(exe) = to_ask(pickadee_link::installed::read(data).as_ref(), Path::is_file) else { return };
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg("--train")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    // The child is let go: Desktop never waits for Training.
    if let Err(e) = cmd.spawn() {
        eprintln!("Training ({}) didn't start: {e}", exe.display());
    }
}

/// Leaves `desktop.json` in the data folder at each start: where this program is, so Training's
/// "Open in Pickadee" can start it (training spec 4.8). Desktop's own file, beside its
/// catalog; a failure is said on stderr, never shown.
pub fn note_where_desktop_is(data: &Path, exe: &Path, version: &str) {
    if let Err(e) = pickadee_link::desktop::write(data, exe, version) {
        eprintln!("the note of where Pickadee is wasn't written: {e:#}");
    }
}

/// The same from the running app: this exe and its release.
pub fn note_where<R: Runtime>(app: &AppHandle<R>) {
    let Ok(exe) = std::env::current_exe() else { return };
    let state = app.state::<AppState>();
    note_where_desktop_is(&data(&state), &exe, &app.package_info().version.to_string());
}

/// The data folder.
fn data(state: &AppState) -> PathBuf {
    state.config.lock().unwrap().data.clone()
}

/// When Training last trained, from its history and the model in use.
fn last_training_of(state: &AppState) -> Option<DateTime<FixedOffset>> {
    let model = state.ranker.model();
    last_training(&pickadee_link::history::times(&data(state)), model.as_ref().map(|m| m.trained_at.as_str()))
}

/// Asks Training when the user decided by hand since its last training: in `event`, or anywhere
/// in the catalog (None). On a thread of its own; the catalog is read on the read-only connection.
fn ask_if_decided_since<R: Runtime>(app: &AppHandle<R>, event: Option<EventId>, or_without_model: bool) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let decided = {
            let lib = state.reader.lock().unwrap();
            last_decided(&lib, event)
        };
        let decided = match decided {
            Ok(d) => d,
            Err(e) => {
                eprintln!("the last hand decision couldn't be read: {e:#}");
                return;
            }
        };
        let has_model = state.ranker.model().is_some();
        let go = if or_without_model {
            ask_at_start(has_model, decided.as_deref(), last_training_of(&state))
        } else {
            decided_since(decided.as_deref(), last_training_of(&state))
        };
        if go {
            ask(&data(&state));
        }
    });
}

fn last_decided(lib: &Library, event: Option<EventId>) -> anyhow::Result<Option<String>> {
    match event {
        Some(e) => lib.last_decided_at_in(e),
        None => lib.last_decided_at(),
    }
}

/// At start, once the files that fit are in use (follow.rs): asks Training when no model fits or
/// the user decided by hand since its last training.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    ask_if_decided_since(app, None, true);
}

/// After rejects were confirmed: asks Training, in the background.
pub fn rejects_confirmed(state: &AppState) {
    let data = data(state);
    std::thread::spawn(move || ask(&data));
}

/// The page left an event's screens (router.svelte.ts): asks Training when the user decided photos
/// of it by hand since its last training. Answers at once.
#[tauri::command]
pub fn left_event(app: AppHandle, event: i64) {
    ask_if_decided_since(&app, Some(EventId(event)), false);
}

/// The photo `--open-photo <id>` asks for, from a start's arguments (the program first).
pub fn open_photo_arg<S: AsRef<str>>(args: &[S]) -> Option<i64> {
    let at = args.iter().position(|a| a.as_ref() == "--open-photo")?;
    args.get(at + 1)?.as_ref().trim().parse().ok()
}

/// A photo to open, with its event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct OpenPhoto {
    pub event: i64,
    pub photo: i64,
}

/// The photo and its event; None when the catalog doesn't have it.
fn find(lib: &Library, photo: i64) -> Option<OpenPhoto> {
    lib.photo(PhotoId(photo)).ok().map(|p| OpenPhoto { event: p.event.0, photo })
}

/// Training asked the running Desktop to open a photo: the page is told (`open-photo`) once its
/// event is found. An unknown photo: nothing.
pub fn open_photo_now<R: Runtime>(app: &AppHandle<R>, photo: i64) {
    let app = app.clone();
    std::thread::spawn(move || {
        let found = find(&app.state::<AppState>().reader.lock().unwrap(), photo);
        if let Some(p) = found {
            let _ = app.emit("open-photo", p);
        }
    });
}

/// The photo Training asked for when it started Desktop, once: the page asks when it is ready.
#[tauri::command]
pub async fn take_open_photo(app: AppHandle) -> Result<Option<OpenPhoto>, String> {
    crate::commands::off_main(app, |state| {
        let Some(photo) = state.open_photo.lock().unwrap().take() else { return Ok(None) };
        Ok(find(&state.reader.lock().unwrap(), photo))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note() -> Installed {
        Installed {
            exe: PathBuf::from(r"C:\Program Files\Pickadee Training\pickadee-training.exe"),
            version: "0.27.0".into(),
            engine: pickadee_engine::ENGINE.into(),
            ranker_format: pickadee_rank::model::VERSION,
            schema: pickadee_library::schema::schema_version(),
        }
    }

    #[test]
    fn desktop_leaves_a_note_of_where_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let exe = std::env::current_exe().unwrap();
        note_where_desktop_is(dir.path(), &exe, "0.29.0");
        let d = pickadee_link::desktop::read(dir.path()).expect("a note");
        assert_eq!((d.exe, d.version.as_str()), (exe, "0.29.0"));
        assert_eq!(d.schema, pickadee_library::schema::schema_version());
        // A folder it can't write in: nothing shown, nothing fails.
        note_where_desktop_is(&dir.path().join("desktop.json").join("x"), Path::new("y"), "0");
    }

    #[test]
    fn only_a_training_of_this_builds_versions_that_is_installed_is_asked() {
        let there = |_: &Path| true;
        assert_eq!(to_ask(Some(&note()), there), Some(note().exe));
        assert_eq!(to_ask(None, there), None, "no note: not installed");
        assert_eq!(to_ask(Some(&note()), |_: &Path| false), None, "the program is gone");
        let other = |change: fn(&mut Installed)| {
            let mut n = note();
            change(&mut n);
            to_ask(Some(&n), there)
        };
        assert_eq!(other(|n| n.engine = "facts-0".into()), None);
        assert_eq!(other(|n| n.ranker_format += 1), None);
        assert_eq!(other(|n| n.schema += 1), None);
        assert_eq!(other(|n| n.version = "0.30.0".into()), Some(note().exe), "the release alone doesn't matter");
    }

    #[test]
    fn the_last_training_is_the_newest_of_the_history_and_the_model() {
        let t = |at: &str| Some(DateTime::parse_from_rfc3339(at).unwrap());
        assert_eq!(last_training(&[], None), None);
        let history = ["2026-12-01T10:00:00+08:00", "2026-12-02T10:00:00+08:00", "not a time"].map(String::from);
        assert_eq!(last_training(&history, None), t("2026-12-02T10:00:00+08:00"));
        // Another offset: compared as times, not as text.
        assert_eq!(last_training(&history, Some("2026-12-02T03:00:00+00:00")), t("2026-12-02T03:00:00+00:00"));
        assert_eq!(last_training(&history, Some("2026-12-02T01:00:00+00:00")), t("2026-12-02T10:00:00+08:00"));
        assert_eq!(last_training(&[], Some("2026-11-11T10:00:00+08:00")), t("2026-11-11T10:00:00+08:00"));
    }

    #[test]
    fn training_is_asked_for_decisions_newer_than_it() {
        let trained = DateTime::parse_from_rfc3339("2026-12-02T10:00:00+08:00").ok();
        assert!(decided_since(Some("2026-12-02T10:00:01+08:00"), trained));
        assert!(decided_since(Some("2026-12-02T02:30:00+00:00"), trained), "later, in another offset");
        assert!(!decided_since(Some("2026-12-02T09:59:59+08:00"), trained));
        assert!(!decided_since(Some("2026-12-02T10:00:00+08:00"), trained), "the same moment");
        assert!(!decided_since(None, trained), "nothing decided by hand");
        assert!(!decided_since(Some("yesterday"), trained));
        assert!(decided_since(Some("2026-01-01T00:00:00+08:00"), None), "never trained");
        assert!(!decided_since(None, None));
        // At start, also when no model fits.
        assert!(ask_at_start(false, Some("2026-11-01T08:00:00+08:00"), trained), "no model, older decisions");
        assert!(!ask_at_start(false, None, trained), "no model, nothing decided by hand");
        assert!(!ask_at_start(false, None, None), "a fresh install");
        assert!(ask_at_start(true, Some("2026-12-03T08:00:00+08:00"), trained));
        assert!(!ask_at_start(true, Some("2026-12-01T08:00:00+08:00"), trained));
        assert!(!ask_at_start(true, None, None));
    }

    #[test]
    fn asks_close_together_start_training_once() {
        let now = Instant::now();
        assert_eq!(wait(None, now), Duration::ZERO);
        assert_eq!(wait(Some(now), now), COALESCE);
        assert_eq!(wait(Some(now), now + Duration::from_secs(2)), Duration::from_secs(3));
        assert_eq!(wait(Some(now), now + COALESCE), Duration::ZERO);
        assert_eq!(wait(Some(now), now + Duration::from_secs(60)), Duration::ZERO);
    }

    #[test]
    fn the_photo_to_open_comes_from_the_start_arguments() {
        assert_eq!(open_photo_arg(&["pickadee.exe", "--open-photo", "1234"]), Some(1234));
        assert_eq!(open_photo_arg(&["x", "--minimised", "--open-photo", " 7 "]), Some(7));
        assert_eq!(open_photo_arg(&["pickadee.exe"]), None);
        assert_eq!(open_photo_arg(&["x", "--open-photo"]), None, "no id");
        assert_eq!(open_photo_arg(&["x", "--open-photo", "egret"]), None);
        assert_eq!(open_photo_arg::<&str>(&[]), None);
    }

    #[test]
    fn a_photo_opens_at_its_event_and_an_unknown_one_not_at_all() {
        let lib = Library::open_in_memory().unwrap();
        let (events, bursts) = crate::ranker::tests::culled(&lib, 1, 1);
        let photo = bursts[0][1].0;
        assert_eq!(find(&lib, photo), Some(OpenPhoto { event: events[0].0, photo }));
        assert_eq!(find(&lib, 999_999), None);
    }
}
