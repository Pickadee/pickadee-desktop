//! The problems log: one JSON line per crash, page error, failed command or engine stop,
//! in `<data>\cache\logs\problems-<yyyy-mm>.jsonl`, beside the perf log. Nothing here is ever sent.
//!
//! A line says when, which version, and where in the code. It never holds an error's own words:
//! they can name a photo, an event or a folder. So `place` and `what` come from the program (a
//! source line, a command of ours, an error's type), and what the page posts is checked for that.

use std::collections::{BTreeSet, HashMap};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Local, SecondsFormat};
use serde::{Deserialize, Serialize};

/// The app's version, on every line of both logs.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Tells the engine's process, this program again, which data folder to log in.
pub const DATA_VAR: &str = "PICKADEE_PROBLEMS_DATA";

/// A panic or a Windows exception, an error in the page, a command that failed, the engine's
/// process stopping on its own.
pub const KINDS: &[&str] = &["crash", "page", "command", "engine"];

/// The error types a page error is named by; any other is `Error`.
const PAGE_ERRORS: &[&str] = &[
    "Error",
    "TypeError",
    "ReferenceError",
    "RangeError",
    "SyntaxError",
    "AbortError",
    "InvalidStateError",
    "NotAllowedError",
    "NotFoundError",
    "NotSupportedError",
    "QuotaExceededError",
    "SecurityError",
];

/// What the standard library says before the part that can quote a value.
const PANICS: &[&str] = &[
    "called `Result::unwrap()` on an `Err` value",
    "index out of bounds",
    "range start index",
    "range end index",
    "byte index",
];

/// The same problem is written once in this long: a status asked every second must not fill the log.
const AGAIN: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    /// Stamped when written, as the version is.
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub v: Option<String>,
    pub kind: String,
    /// A source line (`src/commands.rs:120`), a page file and line, a command, the engine's work.
    pub place: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub what: Option<String>,
    /// Windows' error number, or the exit code of the engine's process.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<i64>,
}

impl Problem {
    pub fn new(kind: &str, place: impl Into<String>) -> Self {
        Self { kind: kind.into(), place: place.into(), ..Self::default() }
    }

    /// A line the log takes: a known kind, and no field that can be a sentence or a Windows path.
    pub fn check(&self) -> Result<()> {
        if !KINDS.contains(&self.kind.as_str()) {
            bail!("unknown kind of problem");
        }
        let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:+".contains(c);
        if self.place.is_empty() || self.place.len() > 120 || !self.place.chars().all(plain) {
            bail!("that is no place in the code");
        }
        Ok(())
    }
}

/// The month's file for a problem at `at`.
pub fn file(data: &Path, at: DateTime<Local>) -> PathBuf {
    data.join("cache").join("logs").join(format!("problems-{}.jsonl", at.format("%Y-%m")))
}

/// Checks `p`, stamps it, and appends it to the month's file. Opened for each line: problems are
/// rare, and the engine's process writes to the same file.
pub fn record(data: &Path, mut p: Problem, at: DateTime<Local>) -> Result<()> {
    p.check()?;
    p.at = Some(at.to_rfc3339_opts(SecondsFormat::Millis, false));
    p.v = Some(VERSION.into());
    let mut line = serde_json::to_vec(&p)?;
    line.push(b'\n');
    let path = file(data, at);
    std::fs::create_dir_all(path.parent().expect("the file is in cache\\logs"))?;
    OpenOptions::new().create(true).append(true).open(&path)?.write_all(&line)?;
    Ok(())
}

/// Records `p` unless the same was recorded within `AGAIN`. Best effort: never a reason to fail.
pub fn note(data: &Path, p: Problem) {
    static LAST: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let last = last.get_or_insert_default();
        last.retain(|_, at| at.elapsed() < AGAIN);
        let key = format!("{}|{}|{:?}|{:?}", p.kind, p.place, p.what, p.code);
        if last.insert(key, Instant::now()).is_some() {
            return;
        }
    }
    let _ = record(data, p, Local::now());
}

/// The commands this run has answered: the only names a page may report as failed.
static COMMANDS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// `stall::dispatch` ran `command`, one of ours.
pub fn ran(command: &str) {
    let mut seen = COMMANDS.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(command) {
        seen.insert(command.into());
    }
}

/// A problem the page posted: one JSON object. Only an error of the page itself or a command that
/// failed; its place must be one of the page's scripts (`ours` knows them) or a command of ours, its
/// type one we know.
pub fn from_page(body: &[u8], ours: impl Fn(&str) -> bool) -> Result<Problem> {
    let p: Problem = serde_json::from_slice(body).context("a problem is one JSON object with kind and place")?;
    let what = match p.kind.as_str() {
        "command" => {
            if !COMMANDS.lock().unwrap_or_else(|e| e.into_inner()).contains(&p.place) {
                bail!("not a command of ours");
            }
            None
        }
        "page" => {
            if !page_place(&p.place, ours) {
                bail!("not a place in the page");
            }
            let known = p.what.as_deref().filter(|w| PAGE_ERRORS.contains(w));
            Some(known.unwrap_or("Error").to_string())
        }
        _ => bail!("the page reports its own errors and failed commands only"),
    };
    Ok(Problem { at: None, v: None, what, ..p })
}

/// `index-Bx3_k.js:12:340`: a script of the page, its line and column; or `unknown`.
fn page_place(place: &str, ours: impl Fn(&str) -> bool) -> bool {
    if place == "unknown" {
        return true;
    }
    let mut parts = place.split(':');
    let script = parts.next().unwrap_or("");
    let numbers: Vec<&str> = parts.collect();
    !script.is_empty()
        && ours(script)
        && numbers.len() == 2
        && numbers.iter().all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Where a panic happened, without the folders of the computer that built the app.
fn source_place(file: &str, line: u32) -> String {
    let file = file.replace('\\', "/");
    let parts: Vec<&str> = file.split('/').collect();
    // From the crate's folder on: what comes before `src` by one, or the last three parts.
    let from = parts.iter().rposition(|p| *p == "src").map_or(parts.len().saturating_sub(3), |i| i.saturating_sub(1));
    let kept: String =
        parts[from..].join("/").chars().filter(|c| c.is_ascii_alphanumeric() || "_-./".contains(*c)).collect();
    format!("{kept}:{line}")
}

/// What a panic said, when that is only the program's own text. A formatted message can quote a
/// path, so only the standard library's own opening words are kept of one.
fn panic_words(payload: &(dyn std::any::Any + Send)) -> Option<String> {
    if let Some(literal) = payload.downcast_ref::<&'static str>() {
        return Some(literal.chars().take(160).collect());
    }
    let message = payload.downcast_ref::<String>()?;
    PANICS.iter().find(|p| message.starts_with(**p)).map(|p| p.to_string())
}

/// From here on a panic on any thread, and an exception that ends the process, is noted in `data`.
/// What happened before on a panic still happens.
pub fn watch_crashes(data: PathBuf) {
    let before = std::panic::take_hook();
    let logs = data.clone();
    std::panic::set_hook(Box::new(move |info| {
        let place = info.location().map_or_else(|| "unknown".into(), |l| source_place(l.file(), l.line()));
        note(&logs, Problem { what: panic_words(info.payload()), ..Problem::new("crash", place) });
        before(info);
    }));
    #[cfg(windows)]
    native::watch(data);
    #[cfg(not(windows))]
    drop(data);
}

/// Exceptions Windows ends the process for (a bad read in a driver or a decoder, a full stack):
/// no panic, so no hook. The module and the offset in it say where.
#[cfg(windows)]
mod native {
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::Diagnostics::Debug::{EXCEPTION_POINTERS, SetUnhandledExceptionFilter};
    use windows::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
        GetModuleHandleExW,
    };
    use windows::core::PCWSTR;

    use super::Problem;

    static DATA: OnceLock<PathBuf> = OnceLock::new();
    /// Go on to Windows' own handling: the process ends as it would have.
    const CONTINUE_SEARCH: i32 = 0;

    pub fn watch(data: PathBuf) {
        let _ = DATA.set(data);
        // SAFETY: `ended` is a plain function that lives as long as the process.
        unsafe { SetUnhandledExceptionFilter(Some(ended)) };
    }

    unsafe extern "system" fn ended(info: *const EXCEPTION_POINTERS) -> i32 {
        // SAFETY: Windows passes valid pointers for the length of the call; null is checked.
        let record = unsafe { info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) };
        if let (Some(data), Some(record)) = (DATA.get(), record) {
            let place = module_place(record.ExceptionAddress as usize).unwrap_or_else(|| "unknown".into());
            let code = Some(i64::from(record.ExceptionCode.0 as u32));
            super::note(data, Problem { what: Some("exception".into()), code, ..Problem::new("crash", place) });
        }
        CONTINUE_SEARCH
    }

    /// `pickadee.exe+0x1a2b`: the module `address` is in, its file name only, and how far in.
    fn module_place(address: usize) -> Option<String> {
        let mut module = HMODULE::default();
        let mut name = [0u16; 1024];
        // SAFETY: the address is only looked up, never read; `name` is written within its length.
        let len = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                PCWSTR(address as *const u16),
                &mut module,
            )
            .ok()?;
            GetModuleFileNameW(Some(module), &mut name) as usize
        };
        let path = String::from_utf16_lossy(&name[..len]);
        let file = Path::new(&path).file_name()?.to_string_lossy().replace(' ', "_");
        Some(format!("{file}+0x{:x}", address.wrapping_sub(module.0 as usize)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(data: &Path) -> String {
        std::fs::read_to_string(file(data, Local::now())).unwrap_or_default()
    }

    #[test]
    fn a_problem_is_one_line_with_its_time_and_version() {
        let dir = tempfile::tempdir().unwrap();
        record(dir.path(), Problem { code: Some(5), ..Problem::new("command", "start_import") }, Local::now()).unwrap();
        let line: serde_json::Value = serde_json::from_str(text(dir.path()).trim()).unwrap();
        assert_eq!((line["kind"].as_str(), line["place"].as_str()), (Some("command"), Some("start_import")));
        assert_eq!((line["v"].as_str(), line["code"].as_i64()), (Some(VERSION), Some(5)));
        assert!(line["at"].as_str().is_some());
    }

    #[test]
    fn names_and_paths_never_reach_the_log() {
        let dir = tempfile::tempdir().unwrap();
        ran("photos");
        let ours = |script: &str| script == "index-Bx3_k.js";
        for body in [
            // A message in any field is refused or dropped.
            r#"{"kind":"command","place":"D:\\Photos\\Heron lake\\DSC01234.ARW"}"#,
            r#"{"kind":"command","place":"HeronLake"}"#,
            r#"{"kind":"page","place":"DSC01234.ARW:1:2"}"#,
            r#"{"kind":"page","place":"Heron lake.js:1:2"}"#,
            r#"{"kind":"page","place":"HeronLake.js:1:2"}"#,
            r#"{"kind":"page","place":":1:2"}"#,
            r#"{"kind":"crash","place":"HeronLake"}"#,
            r#"{"kind":"HeronLake","place":"photos"}"#,
        ] {
            assert!(from_page(body.as_bytes(), ours).is_err(), "{body}");
        }
        for body in [
            r#"{"kind":"command","place":"photos","what":"DSC01234.ARW in Heron lake","code":5,"event":"Heron lake"}"#,
            r#"{"kind":"page","place":"index-Bx3_k.js:12:340","what":"can't open DSC01234.ARW in Heron lake"}"#,
        ] {
            record(dir.path(), from_page(body.as_bytes(), ours).unwrap(), Local::now()).unwrap();
        }
        let text = text(dir.path());
        assert_eq!(text.lines().count(), 2);
        assert!(!text.contains("Heron") && !text.contains("DSC01234"), "{text}");
    }

    #[test]
    fn a_panic_keeps_the_programs_words_and_never_a_value() {
        assert_eq!(panic_words(&"no catalog").as_deref(), Some("no catalog"));
        let quoted = r#"called `Result::unwrap()` on an `Err` value: "D:\\Photos\\Heron lake""#.to_string();
        assert_eq!(panic_words(&quoted).as_deref(), Some("called `Result::unwrap()` on an `Err` value"));
        assert_eq!(panic_words(&"can't read Heron lake".to_string()), None);
    }

    #[test]
    fn a_place_leaves_out_the_folders_of_the_pc_that_built_it() {
        assert_eq!(source_place(r"src-tauri\src\commands.rs", 12), "src-tauri/src/commands.rs:12");
        let dep = r"C:\Users\someone\.cargo\registry\src\index.crates.io-1\serde_json-1.0.1\src\de.rs";
        assert_eq!(source_place(dep, 7), "serde_json-1.0.1/src/de.rs:7");
        assert_eq!(source_place("/rustc/abc/library/core/src/option.rs", 3), "core/src/option.rs:3");
    }

    #[test]
    fn the_same_problem_again_within_a_minute_is_one_line() {
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..5 {
            note(dir.path(), Problem::new("command", "only_in_this_test"));
        }
        assert_eq!(text(dir.path()).lines().count(), 1);
    }

    /// Run by the two tests below in a process of its own, since it ends that process.
    #[test]
    #[ignore = "ends the process"]
    fn crash_for_the_test() {
        let Ok(data) = std::env::var("PICKADEE_TEST_CRASH") else { return };
        watch_crashes(data.into());
        if std::env::var("PICKADEE_TEST_CRASH_HOW").as_deref() == Ok("panic") {
            // Read at run time: a literal here would be folded into the program's own text.
            panic!("opening {}", std::env::var("PICKADEE_TEST_CRASH_NAME").unwrap());
        }
        // SAFETY: none: the bad read is the point.
        unsafe { std::ptr::read_volatile(std::hint::black_box(8 as *const u64)) };
    }

    fn crashed(how: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "problems::tests::crash_for_the_test", "--ignored", "--test-threads=1"])
            .env("PICKADEE_TEST_CRASH", dir.path())
            .env("PICKADEE_TEST_CRASH_HOW", how)
            .env("PICKADEE_TEST_CRASH_NAME", "Heron lake")
            .output()
            .unwrap();
        assert!(!out.status.success());
        text(dir.path())
    }

    #[test]
    fn a_panic_leaves_a_line_without_its_message() {
        let text = crashed("panic");
        assert!(text.contains(r#""kind":"crash""#) && text.contains("problems.rs:"), "{text}");
        assert!(!text.contains("Heron"), "{text}");
    }

    #[cfg(windows)]
    #[test]
    fn an_exception_that_ends_the_process_leaves_a_line() {
        let text = crashed("exception");
        assert!(text.contains(r#""code":3221225477"#) && text.contains("+0x"), "{text}");
    }
}
