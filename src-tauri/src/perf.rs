//! The perf log (fast-newest-events spec §4): one JSON line per measure in
//! `<data>\cache\logs\perf-<yyyy-mm>.jsonl`. There is one file a month, so nothing is ever renamed
//! or removed (the never-delete guard forbids both). The page posts its measures to `POST /perf`
//! (screen, grid, preview, raw); the host adds its own (eye insets, stalls). `tools/perf/summary.py`
//! and the report (report.rs) read them.
//!
//! A line is anonymous: no photo, event, folder or place, by name or by number. `Measure`
//! has no field for one, so what a page sends or an older version wrote there is dropped.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Local, SecondsFormat};
use serde::{Deserialize, Serialize};

/// What is measured: a screen change, an event's grid, a preview or a raw on screen, an eye inset,
/// a photo search (its words are never kept), a thread held too long (a `stall`, see stall.rs).
pub const WHATS: &[&str] = &["screen", "grid", "preview", "raw", "inset", "search", "stall"];
/// Where it came from: pictures from `memory`, the local `pack` or raw `window` (stages B and C),
/// or the `library`; a screen's data from the `catalog` or the page's `snapshot` (stage A); a
/// stall's thread, the `main` one or the `commands` one.
pub const SOURCES: &[&str] =
    &["memory", "ahead", "pack", "window", "library", "catalog", "snapshot", "main", "commands"];
/// The screens, as the page's router names them.
const SCREENS: &[&str] = &["home", "lifelist", "search", "cull", "viewer"];
/// Longer than this is no measure (ten minutes).
const MAX_MS: f64 = 600_000.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    /// Stamped by the host when written; whatever the page sends is replaced.
    #[serde(default)]
    pub at: Option<String>,
    /// The app's version, stamped as the time is; none on lines older than 0.39.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v: Option<String>,
    pub what: String,
    pub ms: f64,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
    /// How many photos the screen or grid had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<u64>,
    /// The command a stalled thread was running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

impl Measure {
    /// A measure the log takes: a known `what`, `source` and screen, and a time from 0 to ten
    /// minutes.
    pub fn check(&self) -> Result<()> {
        if !WHATS.contains(&self.what.as_str()) {
            bail!("unknown measure {:?}", self.what);
        }
        if !SOURCES.contains(&self.source.as_str()) {
            bail!("unknown source {:?}", self.source);
        }
        if !self.ms.is_finite() || self.ms < 0.0 || self.ms > MAX_MS {
            bail!("{} ms is no time", self.ms);
        }
        if let Some(screen) = &self.screen
            && !SCREENS.contains(&screen.as_str())
        {
            bail!("that is no screen of ours");
        }
        if let Some(command) = &self.command
            && (command.is_empty()
                || command.len() > 64
                || !command.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
        {
            bail!("that is no command name");
        }
        Ok(())
    }
}

/// The month's file for a measure taken at `at`.
pub fn file(data: &Path, at: DateTime<Local>) -> PathBuf {
    data.join("cache").join("logs").join(format!("perf-{}.jsonl", at.format("%Y-%m")))
}

/// One writer at a time, so lines from the page and the host never interleave; it holds the open
/// month file, reopened only when the wanted path changes (a new month, another data folder).
static WRITING: Mutex<Option<(PathBuf, File)>> = Mutex::new(None);

/// Checks `m`, stamps it with `at`, and appends it to the month's file under `data`.
pub fn record(data: &Path, mut m: Measure, at: DateTime<Local>) -> Result<()> {
    m.check()?;
    m.at = Some(at.to_rfc3339_opts(SecondsFormat::Millis, false));
    m.v = Some(crate::problems::VERSION.into());
    let mut line = serde_json::to_vec(&m)?;
    line.push(b'\n');
    let path = file(data, at);
    let mut open = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    if open.as_ref().is_none_or(|(p, _)| *p != path) {
        std::fs::create_dir_all(path.parent().expect("the file is in cache\\logs"))?;
        let f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("opening {}", path.display()))?;
        *open = Some((path.clone(), f));
    }
    let (_, out) = open.as_mut().expect("opened above");
    if let Err(e) = out.write_all(&line) {
        *open = None; // reopen next time
        return Err(e).with_context(|| format!("writing {}", path.display()));
    }
    Ok(())
}

/// A measure the page posted: one JSON object. Only the host knows which command ran.
pub fn from_page(body: &[u8]) -> Result<Measure> {
    let m: Measure =
        serde_json::from_slice(body).context("a perf measure is one JSON object with what, ms and source")?;
    Ok(Measure { command: None, ..m })
}

/// The host's own measure since `start` (an eye inset). The log is best effort:
/// a failure to write it is printed, never passed on.
pub fn host(data: &Path, what: &str, start: Instant, source: &str) {
    let m = Measure {
        what: what.into(),
        ms: (start.elapsed().as_secs_f64() * 10_000.0).round() / 10.0,
        source: source.into(),
        ..Measure::default()
    };
    if let Err(e) = record(data, m, Local::now()) {
        eprintln!("perf log: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(month: u32, day: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, month, day, 10, 30, 0).unwrap()
    }

    fn measure(what: &str, source: &str, ms: f64) -> Measure {
        Measure { what: what.into(), source: source.into(), ms, ..Measure::default() }
    }

    fn lines(path: &Path) -> Vec<serde_json::Value> {
        std::fs::read_to_string(path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[test]
    fn measures_go_to_the_months_file_one_line_each() {
        let dir = tempfile::tempdir().unwrap();
        record(dir.path(), measure("preview", "library", 41.25), at(11, 26)).unwrap();
        record(dir.path(), measure("raw", "memory", 120.0), at(11, 27)).unwrap();
        let file = dir.path().join("cache").join("logs").join("perf-2026-11.jsonl");
        let got = lines(&file);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0]["what"], "preview");
        assert_eq!(got[0]["source"], "library");
        assert_eq!(got[0]["ms"], 41.25);
        assert!(got[0]["at"].as_str().unwrap().starts_with("2026-11-26T10:30:00.000"), "{}", got[0]["at"]);
        assert_eq!(got[1]["v"], crate::problems::VERSION);
        assert!(got[0].get("screen").is_none(), "fields not given are left out");
    }

    #[test]
    fn a_new_month_starts_a_new_file_and_none_is_touched_again() {
        let dir = tempfile::tempdir().unwrap();
        record(dir.path(), measure("screen", "catalog", 300.0), at(11, 30)).unwrap();
        record(dir.path(), measure("screen", "catalog", 200.0), at(12, 1)).unwrap();
        let logs = dir.path().join("cache").join("logs");
        assert_eq!(lines(&logs.join("perf-2026-11.jsonl")).len(), 1);
        assert_eq!(lines(&logs.join("perf-2026-12.jsonl")).len(), 1);
    }

    #[test]
    fn the_page_cannot_set_the_time_nor_say_which_event_or_photo() {
        let dir = tempfile::tempdir().unwrap();
        let m = from_page(
            br#"{"at":"1999-01-01","what":"grid","ms":480,"source":"catalog","event":3,"photo":9,
                "name":"Heron lake","command":"heron_lake","n":2630}"#,
        )
        .unwrap();
        record(dir.path(), m, at(11, 26)).unwrap();
        let got = lines(&dir.path().join("cache").join("logs").join("perf-2026-11.jsonl"));
        assert!(got[0]["at"].as_str().unwrap().starts_with("2026-11-26"));
        assert_eq!(got[0]["n"], 2630);
        for gone in ["event", "photo", "name", "command"] {
            assert!(got[0].get(gone).is_none(), "{gone} is kept");
        }
    }

    #[test]
    fn unknown_or_impossible_measures_are_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [
            measure("thumb", "library", 10.0),
            measure("preview", "nas", 10.0),
            measure("preview", "library", -1.0),
            measure("preview", "library", f64::NAN),
            measure("preview", "library", 700_000.0),
            Measure { screen: Some("x".repeat(40)), ..measure("screen", "catalog", 10.0) },
            Measure { screen: Some("HeronLake".into()), ..measure("screen", "catalog", 10.0) },
            Measure { command: Some("save open tabs".into()), ..measure("stall", "main", 300.0) },
        ] {
            assert!(record(dir.path(), bad.clone(), at(11, 26)).is_err(), "{bad:?}");
        }
        assert!(from_page(b"not json").is_err());
        assert!(from_page(br#"{"what":"preview"}"#).is_err(), "ms and source are needed");
        assert!(!dir.path().join("cache").exists(), "nothing written");
    }
}
