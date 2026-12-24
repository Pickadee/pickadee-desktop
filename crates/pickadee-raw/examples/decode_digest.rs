//! Before and after a change of raw decoder: one line per raw with what it decodes to (sizes, levels,
//! white balance, a digest of every sensor value), so that two runs can be compared with a diff. The
//! decode times go to stderr, as they differ from run to run. It only reads the raws.
//!
//!     cargo run --release -p pickadee-raw --example decode_digest -- <raw file or folder>...

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let mut files = Vec::new();
    for arg in std::env::args().skip(1) {
        collect(Path::new(&arg), &mut files)?;
    }
    files.sort();
    for path in &files {
        let bytes = std::fs::read(path)?;
        let start = Instant::now();
        let decoded = pickadee_raw::decode(&bytes);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        eprintln!("{name}: {ms:.0} ms, {:.1} MB", bytes.len() as f64 / 1e6);
        match decoded {
            Ok(img) => {
                let mut digest = DefaultHasher::new();
                img.data.hash(&mut digest);
                println!(
                    "{name}: {} {}x{} {} crop {:?} black {:?} white {:?} wb {:?} orientation {} matrix {:?} data {:016x}",
                    img.model,
                    img.width,
                    img.height,
                    img.cfa,
                    img.crop,
                    img.black,
                    img.white,
                    img.wb,
                    img.orientation,
                    img.matrix,
                    digest.finish()
                );
            }
            Err(e) => println!("{name}: {e:#}"),
        }
    }
    Ok(())
}

fn collect(path: &Path, files: &mut Vec<PathBuf>) -> anyhow::Result<()> {
    if path.is_dir() {
        for entry in std::fs::read_dir(path)? {
            collect(&entry?.path(), files)?;
        }
    } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("arw") || e.eq_ignore_ascii_case("nef")) {
        files.push(path.to_path_buf());
    }
    Ok(())
}
