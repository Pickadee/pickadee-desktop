//! The report: the last 30 days of the perf and problems logs as a page of text the user
//! reads, then saves or copies, and sends by hand if they want to. The app sends nothing.
//!
//! It is made of numbers and of the program's own words only. A log line is read into `Measure`
//! or `Problem`, which have no field for an event or a photo: what an older version wrote there
//! is dropped on reading, and a line that doesn't pass their checks is left out.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Local};
use serde::de::DeserializeOwned;
use tauri::{AppHandle, Manager, State};

use crate::perf::Measure;
use crate::problems::{Problem, VERSION};
use crate::state::AppState;

const DAYS: i64 = 30;
/// The problems listed, most often first; the rest are counted.
const PROBLEMS: usize = 60;

/// The computer, as the report names it: nothing that tells one computer from another of the same make.
#[derive(Clone, Debug, Default)]
pub struct Pc {
    pub system: String,
    pub processor: String,
    pub threads: usize,
    pub memory_gb: u64,
}

/// The lines of the monthly files `<name>-<yyyy-mm>.jsonl` from `since` on, oldest first.
fn lines<T: DeserializeOwned>(
    data: &Path,
    name: &str,
    since: DateTime<Local>,
    at: impl Fn(&T) -> Option<&str>,
) -> Vec<T> {
    let Ok(dir) = std::fs::read_dir(data.join("cache").join("logs")) else { return Vec::new() };
    let first = format!("{name}-{}.jsonl", since.format("%Y-%m"));
    let mut files: Vec<PathBuf> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let file = p.file_name().unwrap_or_default().to_string_lossy();
            file.starts_with(&format!("{name}-")) && file.ends_with(".jsonl") && *file >= *first
        })
        .collect();
    files.sort();
    let recent = |line: &T| {
        at(line).and_then(|a| DateTime::parse_from_rfc3339(a).ok()).is_some_and(|a| a.with_timezone(&Local) >= since)
    };
    files
        .iter()
        .filter_map(|f| std::fs::read(f).ok())
        .flat_map(|bytes| {
            String::from_utf8_lossy(&bytes).lines().filter_map(|l| serde_json::from_str(l).ok()).collect::<Vec<T>>()
        })
        .filter(recent)
        .collect()
}

/// `480 ms`, `1.2 s`.
fn time(ms: f64) -> String {
    if ms < 1000.0 { format!("{ms:.0} ms") } else { format!("{:.1} s", ms / 1000.0) }
}

/// The value `p` (0 to 1) of the way through `sorted`.
fn at_share(sorted: &[f64], p: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

/// The times under one name, each with its day (`12-06`).
type Groups = BTreeMap<String, Vec<(f64, String)>>;

fn day(at: &Option<String>) -> String {
    at.as_deref().and_then(|a| a.get(5..10)).unwrap_or("").into()
}

/// One row per name: how many, the middle one, the slowest 5% from, the longest and its day.
fn table(out: &mut String, head: &str, groups: Groups) {
    let _ = writeln!(out, "{head:<38}{:>7}{:>10}{:>10}{:>10}  on", "times", "median", "95%", "longest");
    for (name, mut times) in groups {
        times.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ms: Vec<f64> = times.iter().map(|t| t.0).collect();
        let (longest, on) = times.last().expect("a group has a line");
        let _ = writeln!(
            out,
            "{name:<38}{:>7}{:>10}{:>10}{:>10}  {on}",
            ms.len(),
            time(at_share(&ms, 0.5)),
            time(at_share(&ms, 0.95)),
            time(*longest)
        );
    }
}

/// The report of `data`'s logs as of `now`.
pub fn text(data: &Path, pc: &Pc, now: DateTime<Local>) -> String {
    let since = now - Duration::days(DAYS);
    let measures: Vec<Measure> = lines(data, "perf", since, |m: &Measure| m.at.as_deref())
        .into_iter()
        .filter(|m: &Measure| m.check().is_ok())
        .collect();
    let problems: Vec<Problem> = lines(data, "problems", since, |p: &Problem| p.at.as_deref())
        .into_iter()
        .filter(|p: &Problem| p.check().is_ok())
        .collect();

    let mut out = String::new();
    let _ = writeln!(out, "Pickadee report, {}", now.format("%Y-%m-%d %H:%M"));
    let _ = writeln!(out, "The last {DAYS} days\n");
    let _ = writeln!(out, "Pickadee {VERSION}");
    let _ = writeln!(out, "{}", pc.system);
    let _ = writeln!(out, "{}, {} threads, {} GB of memory\n", pc.processor, pc.threads, pc.memory_gb);

    let (stalls, delays): (Vec<_>, Vec<_>) = measures.into_iter().partition(|m| m.what == "stall");
    let mut groups = Groups::new();
    for m in delays {
        let what = match (m.what.as_str(), &m.screen) {
            (_, Some(screen)) => format!("{screen} screen"),
            ("grid", _) => "event grid".into(),
            ("inset", _) => "eye crop".into(),
            ("search", _) => "photo search".into(),
            (what, _) => what.to_string(),
        };
        let name = format!("{what}, {}", m.source);
        groups.entry(name).or_default().push((m.ms, day(&m.at)));
    }
    if groups.is_empty() {
        let _ = writeln!(out, "DELAYS\nnone recorded");
    } else {
        table(&mut out, "DELAYS", groups);
    }

    let mut groups = Groups::new();
    for m in stalls {
        let thread = if m.source == "main" { "window" } else { "commands" };
        let name = format!("{thread}, {}", m.command.as_deref().unwrap_or("unknown"));
        groups.entry(name).or_default().push((m.ms, day(&m.at)));
    }
    out.push('\n');
    if groups.is_empty() {
        let _ = writeln!(out, "HELD UP OVER 0.2 S\nnone recorded");
    } else {
        table(&mut out, "HELD UP OVER 0.2 S", groups);
    }

    // The same problem in the same version: one row, with how often and when last.
    let mut rows: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for p in problems {
        let mut name = format!("{} {}", p.kind, p.place);
        if let Some(what) = &p.what {
            let _ = write!(name, ", {what}");
        }
        if let Some(code) = p.code {
            // Windows' exceptions and exit codes of a crash read as 0xC0000005.
            let _ = if code > 0xFFFF { write!(name, ", code 0x{code:X}") } else { write!(name, ", code {code}") };
        }
        let _ = write!(name, " ({})", p.v.as_deref().unwrap_or("?"));
        let row = rows.entry(name).or_default();
        row.0 += 1;
        row.1 = p.at.as_deref().and_then(|a| a.get(..16)).unwrap_or("").replace('T', " ");
    }
    let _ = writeln!(out, "\nPROBLEMS");
    if rows.is_empty() {
        let _ = writeln!(out, "none recorded");
    }
    let mut rows: Vec<_> = rows.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1.0));
    for (name, (times, last)) in rows.iter().take(PROBLEMS) {
        let _ = writeln!(out, "{times:>5} x  last {last}  {name}");
    }
    if rows.len() > PROBLEMS {
        let _ = writeln!(out, "and {} more", rows.len() - PROBLEMS);
    }
    out
}

/// Writes `text` to a new file in `<data>\reports`; a report already there is never replaced.
pub fn save(data: &Path, text: &str, now: DateTime<Local>) -> Result<PathBuf> {
    use std::io::Write as _;
    let folder = data.join("reports");
    std::fs::create_dir_all(&folder).context("making the reports folder")?;
    let name = format!("pickadee-report-{}", now.format("%Y-%m-%d-%H%M%S"));
    for n in 1..100 {
        let path = folder.join(if n == 1 { format!("{name}.txt") } else { format!("{name}-{n}.txt") });
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(text.as_bytes()).context("writing the report")?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e).context("writing the report"),
        }
    }
    anyhow::bail!("no free name for the report")
}

#[cfg(windows)]
pub fn this_pc() -> Pc {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows::core::HSTRING;

    let read = |key: &str, value: &str| {
        let mut text = [0u16; 256];
        let mut bytes = std::mem::size_of_val(&text) as u32;
        // SAFETY: `text` is written within `bytes`, its size.
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(key),
                &HSTRING::from(value),
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
        r.is_ok().then(|| String::from_utf16_lossy(&text[..end]).trim().to_string())
    };
    let build = read(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuild").unwrap_or_default();
    // Windows 11 still calls itself 10 there; it starts at build 22000.
    let windows = if build.parse::<u32>().is_ok_and(|b| b >= 22000) { "Windows 11" } else { "Windows 10" };
    let mut memory = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `memory` is ours, its length set as the call asks.
    let known = unsafe { GlobalMemoryStatusEx(&mut memory) }.is_ok();
    Pc {
        system: format!("{windows}, build {build}"),
        processor: read(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString")
            .unwrap_or_else(|| "Unknown processor".into()),
        threads: std::thread::available_parallelism().map_or(0, usize::from),
        memory_gb: if known { (memory.ullTotalPhys as f64 / f64::from(1 << 30)).round() as u64 } else { 0 },
    }
}

#[cfg(not(windows))]
pub fn this_pc() -> Pc {
    Pc {
        system: std::env::consts::OS.into(),
        processor: std::env::consts::ARCH.into(),
        threads: std::thread::available_parallelism().map_or(0, usize::from),
        memory_gb: 0,
    }
}

/// The report last shown: what is saved is this, whatever was logged since.
static SHOWN: Mutex<Option<String>> = Mutex::new(None);

#[tauri::command]
pub async fn problem_report(state: State<'_, AppState>) -> Result<String, String> {
    let data = state.config.lock().unwrap().data.clone();
    let text = tauri::async_runtime::spawn_blocking(move || text(&data, &this_pc(), Local::now()))
        .await
        .map_err(|e| e.to_string())?;
    *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.clone());
    Ok(text)
}

/// Saves the report on screen and shows the file in Explorer.
#[tauri::command]
pub async fn save_problem_report(app: AppHandle) -> Result<(), String> {
    let shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or("No report is shown")?;
    let data = app.state::<AppState>().config.lock().unwrap().data.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let file = save(&data, &shown, Local::now())?;
        crate::platform::select_files(file.parent().expect("it is in the reports folder"), &[file.clone()])
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pc() -> Pc {
        Pc { system: "Windows 11, build 26100".into(), processor: "A processor".into(), threads: 12, memory_gb: 32 }
    }

    fn write(data: &Path, file: PathBuf, lines: &[String]) {
        assert!(file.starts_with(data));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, lines.join("\n") + "\n").unwrap();
    }

    #[test]
    fn older_lines_lose_their_numbers_and_names_never_show() {
        let dir = tempfile::tempdir().unwrap();
        let now = Local::now();
        let at = now.to_rfc3339();
        write(
            dir.path(),
            crate::perf::file(dir.path(), now),
            &[
                format!(r#"{{"at":"{at}","what":"grid","ms":480,"source":"catalog","event":987654,"n":1300}}"#),
                format!(
                    r#"{{"at":"{at}","what":"raw","ms":1500,"source":"library","photo":876543,"name":"DSC01234.ARW"}}"#
                ),
                format!(r#"{{"at":"{at}","what":"screen","ms":90,"source":"catalog","screen":"HeronLake"}}"#),
                format!(r#"{{"at":"{at}","what":"stall","ms":900,"source":"commands","command":"Heron lake"}}"#),
                "half a li".into(),
            ],
        );
        write(
            dir.path(),
            crate::problems::file(dir.path(), now),
            &[
                format!(r#"{{"at":"{at}","v":"0.39.0","kind":"command","place":"start_import","code":5}}"#),
                format!(r#"{{"at":"{at}","v":"0.39.0","kind":"command","place":"D:\\Photos\\Heron lake"}}"#),
            ],
        );
        let text = text(dir.path(), &pc(), now);
        for secret in ["987654", "876543", "DSC01234", "Heron", "Photos"] {
            assert!(!text.contains(secret), "{secret} in:\n{text}");
        }
        assert!(text.contains("grid, catalog") && text.contains("480 ms"), "{text}");
        assert!(text.contains("raw, library") && text.contains("1.5 s"), "{text}");
        assert!(text.contains("command start_import, code 5 (0.39.0)"), "{text}");
    }

    #[test]
    fn only_the_last_30_days_count() {
        let dir = tempfile::tempdir().unwrap();
        let now = Local::now();
        for (days, ms) in [(1, 111.0), (29, 222.0), (31, 333.0), (90, 444.0)] {
            let m = Measure { what: "raw".into(), source: "library".into(), ms, ..Measure::default() };
            crate::perf::record(dir.path(), m, now - Duration::days(days)).unwrap();
        }
        let text = text(dir.path(), &pc(), now);
        assert!(text.contains("111 ms") || text.contains("222 ms"), "{text}");
        assert!(!text.contains("333 ms") && !text.contains("444 ms"), "{text}");
        let row = text.lines().find(|l| l.starts_with("raw, library")).unwrap();
        assert_eq!(row.split_whitespace().nth(2), Some("2"), "{row}");
    }

    #[test]
    fn with_no_logs_it_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let text = text(dir.path(), &pc(), Local::now());
        assert_eq!(text.matches("none recorded").count(), 3, "{text}");
        assert!(text.contains("A processor, 12 threads, 32 GB of memory"));
    }

    #[test]
    fn a_saved_report_is_the_text_shown_and_replaces_none() {
        let dir = tempfile::tempdir().unwrap();
        let now = Local::now();
        let first = save(dir.path(), "first", now).unwrap();
        let second = save(dir.path(), "second", now).unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read_to_string(first).unwrap(), "first");
        assert_eq!(std::fs::read_to_string(second).unwrap(), "second");
    }

    /// The report of real logs, printed:
    /// `PICKADEE_REPORT_DATA=<data folder> cargo test -p pickadee-app report_of_real_logs -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads a real data folder's logs"]
    fn report_of_real_logs() {
        let Ok(data) = std::env::var("PICKADEE_REPORT_DATA") else { return };
        println!("{}", text(Path::new(&data), &this_pc(), Local::now()));
    }
}
