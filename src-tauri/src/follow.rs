//! Desktop follows the files Pickadee Training writes (training spec 5.3): `ranker.json` and
//! `thresholds.json` in the data folder are read at start and again within a few seconds of a
//! change, without a restart, and Cull then reads its suggestions again. A file that can't be read,
//! doesn't parse or doesn't fit this build, or one that is gone, leaves what is in memory in use:
//! the last model and check lines that fitted, else no model (the fixed rule) and the built-in
//! lines (spec 7).

use std::path::Path;
use std::time::{Duration, SystemTime};

use pickadee_engine::suggest::Thresholds;
use pickadee_link::files::LINES_FILE;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::ranker::{self, MODEL_FILE};
use crate::state::AppState;

/// How often the files are looked at.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// What a look at a file saw: its length and when it was last written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
}

/// The file's stamp; None when it isn't there.
pub fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some(Stamp { len: m.len(), modified: m.modified().ok() })
}

/// One look at a file: `seen` is the stamp of the last look, `now` this one's. The file is read
/// (`read`) only when it is there and changed; what it gives, if anything, replaces what is in
/// memory. Returns the stamp to remember and what to put in use. A file gone, unchanged, or that
/// gives nothing (unreadable, not parsed, not fitting) puts nothing in use.
pub fn look<T>(seen: Option<Stamp>, now: Option<Stamp>, read: impl FnOnce() -> Option<T>) -> (Option<Stamp>, Option<T>) {
    match now {
        None => (None, None),
        Some(s) if seen == Some(s) => (seen, None),
        Some(_) => (now, read()),
    }
}

/// The check lines in the data folder, when there are some that fit.
pub fn read_lines(data: &Path) -> Option<Thresholds> {
    Thresholds::from_file(&std::fs::read(data.join(LINES_FILE)).ok()?)
}

/// What the last look saw of each file.
#[derive(Default)]
struct Seen {
    model: Option<Stamp>,
    lines: Option<Stamp>,
}

/// Looks at both files once; true when something new was put in use.
fn look_once(state: &AppState, seen: &mut Seen) -> bool {
    let data = state.config.lock().unwrap().data.clone();
    let (s, model) = look(seen.model, stamp(&data.join(MODEL_FILE)), || ranker::load(&data));
    seen.model = s;
    let (s, lines) = look(seen.lines, stamp(&data.join(LINES_FILE)), || read_lines(&data));
    seen.lines = s;
    let changed = model.is_some() || lines.is_some();
    if let Some(m) = model {
        state.ranker.set_model(m);
    }
    if let Some(t) = lines {
        state.set_lines(t);
    }
    changed
}

/// At start: the files that fit are put in use before anything reads them (the engine's thread,
/// the first suggestions); then a thread looks at them every 2 s, and tells Cull (`suggestions`)
/// when it put a new one in use.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let mut seen = Seen::default();
    look_once(&app.state::<AppState>(), &mut seen);
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(LOOK_EVERY);
            let state = app.state::<AppState>();
            if look_once(&state, &mut seen) {
                let _ = app.emit("suggestions", ());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn at(len: u64, secs: u64) -> Option<Stamp> {
        Some(Stamp { len, modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)) })
    }

    #[test]
    fn a_file_is_read_again_only_when_it_changed() {
        let reads = Cell::new(0);
        let read = |give: Option<u8>| {
            reads.set(reads.get() + 1);
            give
        };
        // First seen: read, and what it gives is put in use.
        assert_eq!(look(None, at(10, 1), || read(Some(1))), (at(10, 1), Some(1)));
        // The same stamp: not read again.
        assert_eq!(look(at(10, 1), at(10, 1), || read(Some(2))), (at(10, 1), None));
        assert_eq!(reads.get(), 1);
        // Written again, the same length: read.
        assert_eq!(look(at(10, 1), at(10, 2), || read(Some(3))), (at(10, 2), Some(3)));
        // Another length: read.
        assert_eq!(look(at(10, 2), at(11, 2), || read(Some(4))), (at(11, 2), Some(4)));
        assert_eq!(reads.get(), 3);
    }

    #[test]
    fn a_file_that_gives_nothing_or_is_gone_keeps_what_is_in_memory() {
        // Unreadable, not parsed or not fitting: nothing to put in use, and not read again until
        // it changes.
        let (seen, use_) = look::<u8>(at(10, 1), at(12, 3), || None);
        assert_eq!((seen, use_), (at(12, 3), None));
        assert_eq!(look(seen, at(12, 3), || Some(9)), (at(12, 3), None));
        // Gone: nothing read, nothing put in use; back again, it is read.
        assert_eq!(look::<u8>(at(12, 3), None, || panic!("not read")), (None, None));
        assert_eq!(look(None, at(12, 3), || Some(5)), (at(12, 3), Some(5)));
    }

    #[test]
    fn the_files_are_read_from_the_data_folder() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_lines(dir.path()), None);
        assert_eq!(stamp(&dir.path().join(LINES_FILE)), None);
        std::fs::write(dir.path().join(LINES_FILE), Thresholds::builtin().to_file().unwrap()).unwrap();
        assert_eq!(read_lines(dir.path()), Some(Thresholds::builtin()));
        assert!(stamp(&dir.path().join(LINES_FILE)).is_some_and(|s| s.len > 0));
        assert_eq!(stamp(dir.path()), None, "a folder isn't a file");
    }

    #[test]
    fn learned_lines_replace_the_built_in_ones_without_a_restart() {
        use pickadee_engine::suggest::Choice;
        let dir = tempfile::tempdir().unwrap();
        let state = crate::state::tests::open_in(&dir.path().join("data"));
        let choice = Choice { keep_from: 50, stars_from: None };
        state.config.lock().unwrap().suggest = choice;
        let file = dir.path().join("data").join(LINES_FILE);
        let mut seen = Seen::default();
        assert!(!look_once(&state, &mut seen), "no file: the built-in lines");
        assert_eq!(state.lines().checks, Thresholds::builtin().checks);
        let mut learned = Thresholds::builtin();
        learned.checks[0].reject_below = 0.05;
        std::fs::write(&file, learned.to_file().unwrap()).unwrap();
        assert!(look_once(&state, &mut seen));
        assert_eq!(state.lines().checks, learned.checks);
        assert_eq!(state.lines().choice, choice, "the user's own lines from Settings stay");
        assert!(!look_once(&state, &mut seen), "unchanged");
        // A file that doesn't fit this build leaves the last lines that did.
        std::fs::write(&file, b"{}").unwrap();
        assert!(!look_once(&state, &mut seen));
        assert_eq!(state.lines().checks, learned.checks);
    }
}
