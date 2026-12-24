//! `pickadee-cli eval <samples folder> [--threads N] [--detector NAME] [--calibrate] [--species-labels
//! PATH]`: scores the engine's measures, suggestions and species on the labelled samples and
//! writes `target\eval\<time>.md` and `.json` (`<time>_<detector>` with a detector from
//! `models\detect`; with a detector, the eye models and the species model in
//! `models\species` too). Numbers only, never images.
//!
//! The suggestions are scored with the thresholds built into the engine. `--calibrate` (which
//! needs `--detector`) first makes new thresholds from the keepers and the species line from the
//! species labels, writes them to `crates\pickadee-engine\thresholds.json` (built in at the next build)
//! and scores with those. The species labels default to `docs\superpowers\engine\species-labels.csv`
//! when it exists.

use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use pickadee_engine::eval::{calibrate_samples, calibrate_species, read_species_labels};
use pickadee_engine::pipeline::Models;
use pickadee_engine::runtime::Runtime;
use pickadee_engine::suggest::{THRESHOLDS_PATH, Thresholds};

/// The species labels `pickadee-cli eval` reads unless told otherwise.
pub const SPECIES_LABELS: &str = "docs/superpowers/engine/species-labels.csv";

/// The runtime's models with detector `name` (the eye and species models come with it), saying
/// what loaded and on which device. Fails when the detector doesn't load.
pub fn load_models(name: &str) -> Result<Mutex<Models>> {
    let mut rt = Runtime::new(false)?;
    let m = Models::load(&mut rt, name);
    if let Some(error) = &m.detector_error {
        bail!("detector {name}: {error}");
    }
    println!(
        "detector {name}, eye models {:?}, species model {:?} on {:?}",
        m.eyes.names(),
        m.species.as_ref().map(|s| s.name().to_string()),
        rt.device()
    );
    for e in &m.eyes.errors {
        println!("no eye model: {e}");
    }
    if let Some(e) = &m.species_error {
        println!("no species model: {e}");
    }
    Ok(Mutex::new(m))
}

pub fn run(
    folder: &str,
    threads: usize,
    detector: Option<&str>,
    calibrate: bool,
    species_labels: Option<&str>,
) -> Result<()> {
    if calibrate && detector.is_none() {
        bail!("--calibrate needs --detector");
    }
    let start = std::time::Instant::now();
    let labels_path = match species_labels {
        Some(p) => Some(Path::new(p).to_path_buf()),
        None => Some(Path::new(SPECIES_LABELS).to_path_buf()).filter(|p| p.is_file()),
    };
    let labels = labels_path.as_deref().map(read_species_labels).transpose()?;
    if let (Some(p), Some(l)) = (&labels_path, &labels) {
        println!("species labels: {} ({} photos)", p.display(), l.len());
    }
    let models = detector.map(load_models).transpose()?;
    let samples = pickadee_engine::eval::load_samples(Path::new(folder), threads, models.as_ref())?;
    let thresholds = match detector {
        Some(detector) if calibrate => {
            let keepers = samples.iter().filter(|s| s.label.is_keeper()).count();
            let date = chrono::Local::now().format("%Y-%m-%d");
            let mut t = calibrate_samples(
                &samples,
                format!("{} samples, {keepers} keepers, {detector} ({date})", samples.len()),
            );
            t.species_min = labels.as_ref().and_then(|l| calibrate_species(&samples, l));
            match t.species_min {
                Some(v) => println!("species line: {v:.3}"),
                None => println!("species line: none (too few labelled bursts reach 95% precision)"),
            }
            std::fs::write(THRESHOLDS_PATH, serde_json::to_string_pretty(&t)? + "\n")
                .with_context(|| format!("writing {THRESHOLDS_PATH}"))?;
            println!("thresholds written to {THRESHOLDS_PATH}");
            t
        }
        _ => Thresholds::builtin(),
    };
    let report = pickadee_engine::eval::evaluate(&samples, &thresholds, labels.as_ref());
    let md = pickadee_engine::eval::markdown(&report);
    let time = chrono::Local::now().format("%Y-%m-%d_%H%M%S").to_string();
    let loaded = models.as_ref().and_then(|m| m.lock().unwrap().detector.as_ref().map(|d| d.name().to_string()));
    let stamp = match loaded {
        Some(name) => format!("{time}_{name}"),
        None => time,
    };
    let dir = Path::new("target").join("eval");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(format!("{stamp}.md")), &md)?;
    std::fs::write(
        dir.join(format!("{stamp}.json")),
        serde_json::to_string_pretty(&serde_json::json!({ "report": report, "samples": samples }))?,
    )?;
    println!("{md}");
    println!(
        "{} samples in {:.1} s; written to target\\eval\\{stamp}.md and .json",
        samples.len(),
        start.elapsed().as_secs_f64()
    );
    Ok(())
}
