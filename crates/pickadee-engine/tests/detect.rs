//! The app's detector finds a bird on real samples (read only). Skips when `models\detect`
//! is missing (the models are not in git; tools/export_detectors.py makes them). The other exported
//! detectors, and the small kingfisher in `keep__DSC03062`, are left to `pickadee-cli eval`.

use std::path::Path;

use pickadee_engine::DETECTOR;
use pickadee_engine::detect::Detector;
use pickadee_engine::runtime::Runtime;

#[test]
fn the_detector_finds_the_bird_on_best_samples() {
    let Some(dir) = pickadee_engine::models::dir().map(|d| d.join("detect")).filter(|d| d.is_dir()) else {
        println!("no models\\detect folder: skipped");
        return;
    };
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    let photos: Vec<_> = ["best__DSC03743.ARW", "best__DSC03933.ARW", "best__DSC04016.ARW"]
        .iter()
        .map(|n| samples.join(n))
        .filter(|p| p.exists())
        .collect();
    if photos.is_empty() {
        println!("no samples: skipped");
        return;
    }
    let mut rt = Runtime::new(false).unwrap();
    let mut detector = Detector::load(&mut rt, &dir, DETECTOR).unwrap();
    for photo in &photos {
        let raw = pickadee_raw::decode(&std::fs::read(photo).unwrap()).unwrap().cropped();
        let img = pickadee_engine::preview::detection_image(photo, raw.width, raw.height).unwrap();
        let start = std::time::Instant::now();
        let found = detector.detect(&img).unwrap();
        println!("{DETECTOR} on {}: {:?} in {:?}", photo.display(), found.first(), start.elapsed());
        assert!(found.iter().any(|d| d.score > 0.3), "{DETECTOR} found no animal on {}", photo.display());
    }
    println!("device: {:?}", rt.device());
}
