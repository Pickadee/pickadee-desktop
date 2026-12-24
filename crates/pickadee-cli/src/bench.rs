//! `pickadee-cli bench raw`: how long each step of opening a raw takes, on real files.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};

use crate::stats::{Summary, summary};

struct Timing {
    model: String,
    /// Header plus embedded JPEG: what the first paint needs.
    head_ms: f64,
    /// The whole file.
    read_ms: f64,
    /// rawler, from memory.
    decode_ms: f64,
}

/// Times the viewer's steps on up to `limit` raw files in `folder` (not recursive),
/// then decodes them all again on `threads` threads to see how read-ahead would keep up.
pub fn raw(folder: &Path, limit: usize, threads: usize) -> Result<()> {
    let files = raw_files(folder, limit)?;
    if files.is_empty() {
        bail!("no ARW or NEF files in {}", folder.display());
    }
    println!("{:<44} {:<12} {:>8} {:>8} {:>10} {:>6}", "file", "model", "head ms", "read ms", "decode ms", "MB");
    let mut timings = Vec::new();
    let mut buffers = Vec::new();
    for path in &files {
        let start = Instant::now();
        let jpeg = pickadee_raw::read_embedded_jpeg(path)?;
        let head_ms = ms(start);
        let start = Instant::now();
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let read_ms = ms(start);
        let start = Instant::now();
        let image = pickadee_raw::decode(&bytes).with_context(|| format!("decoding {}", path.display()))?;
        let decode_ms = ms(start);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        println!(
            "{name:<44} {:<12} {head_ms:>8.1} {read_ms:>8.1} {decode_ms:>10.1} {:>6.1}",
            image.model,
            bytes.len() as f64 / 1e6
        );
        drop(jpeg);
        timings.push(Timing { model: image.model, head_ms, read_ms, decode_ms });
        buffers.push(bytes);
    }
    print_summary(&timings);
    parallel(&buffers, threads)
}

fn raw_files(folder: &Path, limit: usize) -> Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .with_context(|| format!("listing {}", folder.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| is_raw(p))
        .collect();
    files.sort();
    files.truncate(limit);
    Ok(files)
}

fn is_raw(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("arw") || e.eq_ignore_ascii_case("nef"))
}

fn print_summary(timings: &[Timing]) {
    let mut models: Vec<&str> = timings.iter().map(|t| t.model.as_str()).collect();
    models.sort();
    models.dedup();
    println!("\nmedian/p95 in ms");
    for model in models {
        let of_model: Vec<&Timing> = timings.iter().filter(|t| t.model == model).collect();
        let stat = |f: fn(&Timing) -> f64| fmt(summary(&of_model.iter().map(|t| f(t)).collect::<Vec<_>>()));
        println!(
            "{model} x{}: head {}, read {}, decode {}, read+decode {}",
            of_model.len(),
            stat(|t| t.head_ms),
            stat(|t| t.read_ms),
            stat(|t| t.decode_ms),
            stat(|t| t.read_ms + t.decode_ms)
        );
    }
}

fn parallel(buffers: &[Vec<u8>], threads: usize) -> Result<()> {
    let threads = threads.max(1);
    let chunk = buffers.len().div_ceil(threads);
    let start = Instant::now();
    std::thread::scope(|s| -> Result<()> {
        let handles: Vec<_> = buffers
            .chunks(chunk)
            .map(|part| {
                s.spawn(move || -> Result<()> {
                    for bytes in part {
                        pickadee_raw::decode(bytes)?;
                    }
                    Ok(())
                })
            })
            .collect();
        for handle in handles {
            handle.join().expect("decode thread panicked")?;
        }
        Ok(())
    })?;
    let total = ms(start);
    println!(
        "parallel: {} files decoded on {threads} threads in {total:.0} ms = {:.0} ms per file",
        buffers.len(),
        total / buffers.len() as f64
    );
    Ok(())
}

fn fmt(s: Option<Summary>) -> String {
    s.map_or_else(|| "-".to_string(), |s| format!("{:.0}/{:.0}", s.median, s.p95))
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_raw_files_by_extension() {
        assert!(is_raw(Path::new(r"D:\a\DSC03743.ARW")));
        assert!(is_raw(Path::new(r"D:\a\DSC_4761.nef")));
        assert!(!is_raw(Path::new(r"D:\a\DSC03743.xmp")));
        assert!(!is_raw(Path::new(r"D:\a\README")));
    }
}
