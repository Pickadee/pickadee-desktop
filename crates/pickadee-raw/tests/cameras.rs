//! What Pickadee reads of the public raw samples of raw.pixls.us, against the table beside this
//! file: one line per sample, as the example read_report prints it. `python tools/rawpixls/fetch.py`
//! downloads the samples into data\dev\rawpixls\files (git-ignored); a sample that isn't there is
//! skipped. After a change that reads more, the table is written again from the samples there, the
//! lines of the others kept:
//!
//!     $env:PICKADEE_CAMERAS = "write"; cargo test --release -p pickadee-raw --test cameras

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

// The example is the report; here it is checked.
#[allow(dead_code)]
#[path = "../examples/read_report.rs"]
mod report;

const TABLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cameras.tsv");

fn samples(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            samples(&path, found);
        } else if path.extension().is_some_and(|e| e != "part") {
            found.push(path);
        }
    }
}

/// The report's row of each file, on half the processor's threads: all the samples are 20 GB.
fn rows(files: &[&PathBuf]) -> Vec<String> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2));
    std::thread::scope(|s| {
        let part =
            |n| s.spawn(move || files.iter().skip(n).step_by(threads).map(|f| report::row(f)).collect::<Vec<_>>());
        let parts: Vec<_> = (0..threads).map(part).collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    })
}

#[test]
fn every_downloaded_sample_reads_what_the_table_says() {
    let mut files = Vec::new();
    samples(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/dev/rawpixls/files"), &mut files);
    let name = |line: &str| line.split('\t').next().unwrap_or_default().to_string();
    let table = std::fs::read_to_string(TABLE).unwrap_or_default();
    let mut lines: BTreeMap<String, String> = table.lines().skip(1).map(|l| (name(l), l.to_string())).collect();

    if std::env::var("PICKADEE_CAMERAS").is_ok_and(|v| v == "write") {
        lines.extend(rows(&files.iter().collect::<Vec<_>>()).into_iter().map(|row| (name(&row), row)));
        let rows: Vec<&str> = lines.values().map(String::as_str).collect();
        std::fs::write(TABLE, format!("{}\n{}\n", report::COLUMNS, rows.join("\n"))).unwrap();
        return;
    }
    // A sample downloaded since the table was written is no failure: it waits for the next writing.
    let (known, new): (Vec<&PathBuf>, Vec<_>) =
        files.iter().partition(|f| lines.contains_key(&*f.file_name().unwrap_or_default().to_string_lossy()));
    let wrong: Vec<String> = rows(&known)
        .into_iter()
        .filter(|row| lines.get(&name(row)) != Some(row))
        .map(|row| format!("  table: {}\n  now:   {row}", lines.get(&name(&row)).map_or("", String::as_str)))
        .collect();
    eprintln!(
        "{} samples here, {} of them not in the table yet, which has {} lines",
        files.len(),
        new.len(),
        lines.len()
    );
    assert!(wrong.is_empty(), "{} samples read differently:\n{}", wrong.len(), wrong.join("\n"));
}
