//! The Rust pipeline finds the eye and names the species as the spikes of plans 2d and 2f did
//! (Python, onnxruntime on the CPU, the same boxes), on real samples (read only); see
//! docs/superpowers/engine/eye-choice.md and species-choice.md. One test, so the models load once.
//! The JPEG decoders differ slightly, so each eye must land within 1% of the frame. Skips when
//! the models or the samples are missing.
//!
//! The birds' eyes are where they were marked by hand on the samples, or the spike's on DSC03062, which
//! shows too little of its eye to mark. The built-in learned model finds them. A mammal gets no eye.

use std::path::Path;

use pickadee_engine::pipeline::{Models, analyse};
use pickadee_engine::runtime::Runtime;

/// The subject's class and where its eye is.
type Eye = (&'static str, f64, f64);
/// The species and the spike's confidence in it.
type Species = (&'static str, f64);

const REFERENCE: &[(&str, Option<Eye>, Option<Species>)] = &[
    ("best__DSC04016.ARW", Some(("bird", 0.5910, 0.4406)), None),
    ("keep__DSC04815.ARW", Some(("bird", 0.5949, 0.3357)), None),
    ("keep__DSC03062.ARW", Some(("bird", 0.2059, 0.2367)), Some(("Common kingfisher", 0.91))),
    ("keep__DSC00011.ARW", None, Some(("Leopard", 0.98))),
    ("keep__DSC03539.ARW", None, Some(("Lion", 0.89))),
    ("keep__DSC05975.ARW", None, Some(("Little grebe", 0.99))),
    ("best__DSC04067.ARW", None, Some(("Great Egret", 0.70))),
];

#[test]
fn eyes_and_species_match_the_spikes() {
    let Some(root) = pickadee_engine::models::dir().filter(|d| {
        d.join("scene").is_dir() && d.join("detect").is_dir() && d.join("species").join("bioclip-2.json").is_file()
    }) else {
        println!("no models\\scene, models\\detect or models\\species\\bioclip-2: skipped");
        return;
    };
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    if !samples.join(REFERENCE[0].0).exists() {
        println!("no samples: skipped");
        return;
    }
    println!("models in {}", root.display());
    #[derive(serde::Deserialize)]
    struct Sidecar {
        taxa: Vec<[String; 8]>,
    }
    let sidecar: Sidecar =
        serde_json::from_slice(&std::fs::read(root.join("species").join("bioclip-2.json")).unwrap()).unwrap();
    let mut rt = Runtime::new(false).unwrap();
    let mut models = Models::load(&mut rt, pickadee_engine::DETECTOR);
    assert!(models.detector.is_some(), "{:?}", models.detector_error);
    assert_eq!(models.eyes.names().len(), 1, "{:?}", models.eyes.errors);
    assert!(models.species.is_some(), "{:?}", models.species_error);
    let mut off = Vec::new();
    for (file, eye, species) in REFERENCE {
        let path = samples.join(file);
        let head = pickadee_raw::read_prefix(&path, pickadee_raw::HEAD_LEN).unwrap();
        let af = pickadee_raw::read_metadata(&head).ok().and_then(|m| m.af_point).map(|a| a.fraction());
        let bytes = std::fs::read(&path).unwrap();
        let img = pickadee_raw::decode(&bytes).unwrap().cropped();
        let (f, look) = analyse(&mut models, &path, &bytes, &img, af, None, species.is_some()).unwrap();
        if let Some((class, x, y)) = eye {
            let subject = f.subject.as_ref().expect("a subject");
            println!(
                "{file}: {} eye {:?} seen {} window {:?} lap_eye {:?}; detect {:?} ms, eye {:?} ms",
                subject.class, f.eye, f.eyes_seen, f.eye_window, f.lap_eye, look.detect_ms, look.eye_ms
            );
            assert_eq!(subject.class, *class, "{file}");
            let (ex, ey) = f.eye.unwrap_or_else(|| panic!("{file}: no eye; head {:?}", f.head));
            if (ex - x).abs() >= 0.01 || (ey - y).abs() >= 0.01 {
                off.push(format!("{file}: eye at ({ex:.4}, {ey:.4}), expected ({x}, {y})"));
            }
            assert!(f.lap_eye.unwrap() > 0.0);
        }
        let class = f.subject.as_ref().map(|s| s.class.as_str());
        assert!(class == Some("bird") || f.head.is_none(), "{file}: an eye on a {class:?}");
        if let Some((name, p)) = species {
            println!(
                "{file}: {:?}; {:?} ms",
                f.species.iter().map(|g| (&g.name, g.p)).collect::<Vec<_>>(),
                look.species_ms
            );
            let top = f.species.first().unwrap_or_else(|| panic!("{file}: no species"));
            assert!(top.name.eq_ignore_ascii_case(name), "{file}: {} ({:.2}), spike {name} ({p})", top.name, top.p);
            assert!(top.p >= p - 0.05, "{file}: {:.2} against the spike's {p}", top.p);
            assert_eq!(f.species_taxa.len(), pickadee_engine::species::CANDIDATES, "{file}");
            let t = &sidecar.taxa[f.species_taxa[0].0 as usize];
            let first = if t[7].is_empty() { format!("{} {}", t[5], t[6]) } else { t[7].clone() };
            assert!(first.eq_ignore_ascii_case(&top.name), "{file}: the most likely taxon is {first}, not {}", top.name);
        }
    }
    println!("device: {:?}", rt.device());
    assert!(off.is_empty(), "{off:#?}");
}
