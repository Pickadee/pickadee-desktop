//! What Pickadee reads of each raw file, one tab-separated line per file: the camera and the capture
//! facts in its head, its small and its full embedded JPEG, and its sensor data. Each step is the
//! call the app makes. It only reads the files. tests/cameras.rs keeps its lines for the public
//! samples in a table.
//!
//!     cargo run --release -p pickadee-raw --example read_report -- <raw file or folder>...

use std::path::{Path, PathBuf};

pub const COLUMNS: &str = "file\tmake\tmodel\tyear\tfacts\tsmall jpeg\tfull jpeg\tsensor";

fn main() -> anyhow::Result<()> {
    let mut files = Vec::new();
    for arg in std::env::args().skip(1) {
        collect(Path::new(&arg), &mut files)?;
    }
    files.sort();
    // A decoder that panics on one file must not hide the others; its message is the result.
    std::panic::set_hook(Box::new(|_| {}));
    println!("{COLUMNS}");
    for path in &files {
        println!("{}", row(path));
    }
    Ok(())
}

/// The report's line for the raw at `path`.
pub fn row(path: &Path) -> String {
    // No camera and no year without the facts: the error stands where they would.
    let (make, model, year, facts) =
        step(|| facts(path)).unwrap_or_else(|e| (String::new(), String::new(), String::new(), format!("FAILED {e}")));
    let size = |jpeg: anyhow::Result<Vec<u8>>| {
        let (w, h) = pickadee_raw::jpeg_size(&jpeg?).ok_or_else(|| anyhow::anyhow!("not a JPEG"))?;
        Ok(format!("{w}x{h}"))
    };
    let small = step(|| size(pickadee_raw::read_small_jpeg(path, 320)));
    let full = step(|| size(pickadee_raw::read_embedded_jpeg(path)));
    let sensor = step(|| {
        let img = pickadee_raw::decode(&std::fs::read(path)?)?.cropped();
        Ok(format!("{}x{} {}", img.width, img.height, img.cfa))
    });
    let text = |r: Result<String, String>| r.unwrap_or_else(|e| format!("FAILED {e}"));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    format!("{name}\t{make}\t{model}\t{year}\t{facts}\t{}\t{}\t{}", text(small), text(full), text(sensor))
}

/// The camera, the year of the photo, and "ok" or what the app would miss: the capture time sorts
/// photos into shoot days.
fn facts(path: &Path) -> anyhow::Result<(String, String, String, String)> {
    let m = pickadee_raw::read_metadata_any(&pickadee_raw::read_head(path)?)?;
    let missing: Vec<&str> = [
        ("time", m.capture.is_none()),
        ("iso", m.iso.is_none()),
        ("exposure", m.exposure.is_none()),
        ("aperture", m.f_number.is_none()),
        ("focal", m.focal_mm.is_none()),
    ]
    .iter()
    .filter_map(|&(name, gone)| gone.then_some(name))
    .collect();
    let facts = if missing.is_empty() { "ok".to_string() } else { format!("no {}", missing.join(",")) };
    let year = m.capture.map(|c| c.local.format("%Y").to_string()).unwrap_or_default();
    Ok((m.make.unwrap_or_default(), m.model.unwrap_or_default(), year, facts))
}

/// A step's result, with what went wrong (the cause, without the file's path) or its panic as one line.
fn step<T>(f: impl FnOnce() -> anyhow::Result<T>) -> Result<T, String> {
    let one_line = |s: String| s.replace(['\t', '\n', '\r'], " ");
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r.map_err(|e| one_line(e.root_cause().to_string())),
        Err(p) => {
            let said = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()));
            Err(one_line(format!("panic: {}", said.unwrap_or_default())))
        }
    }
}

fn collect(path: &Path, files: &mut Vec<PathBuf>) -> anyhow::Result<()> {
    if path.is_dir() {
        for entry in std::fs::read_dir(path)? {
            collect(&entry?.path(), files)?;
        }
    } else {
        files.push(path.to_path_buf());
    }
    Ok(())
}
