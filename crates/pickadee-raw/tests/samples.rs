//! Checks against the real photos in samples\ (git-ignored). Skips when the folder is absent.

use std::path::PathBuf;

fn samples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples")
}

fn raw_samples() -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(samples_dir()) else {
        eprintln!("no samples folder, skipping");
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| x.eq_ignore_ascii_case("arw") || x.eq_ignore_ascii_case("nef"))
        })
        .collect();
    files.sort();
    files
}

#[test]
fn every_sample_has_a_full_size_embedded_jpeg() {
    for path in raw_samples() {
        let jpeg = pickadee_raw::read_embedded_jpeg(&path).unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
        let (w, h) = pickadee_raw::jpeg_size(&jpeg).unwrap_or_else(|| panic!("{}: no JPEG frame header", path.display()));
        assert!(w.max(h) >= 6000, "{}: embedded JPEG is only {w}x{h}", path.display());
    }
}

#[test]
fn a6700_and_d5300_samples_decode() {
    for name in ["best__DSC03743.ARW", "keep__DSC_4761.NEF"] {
        let path = samples_dir().join(name);
        if !path.exists() {
            eprintln!("{name} missing, skipping");
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let image = pickadee_raw::decode(&bytes).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        assert_eq!(image.data.len(), image.width * image.height, "{name}");
        assert!(image.width >= 6000, "{name}: {}x{}", image.width, image.height);
        assert_eq!(image.cfa.len(), 4, "{name}: pattern {}", image.cfa);
        assert!(image.white[0] > image.black[0], "{name}: white {:?} black {:?}", image.white, image.black);
        assert!(pickadee_raw::rgb_from_cam(&image.matrix).is_some(), "{name}: matrix {:?}", image.matrix);
        eprintln!(
            "{name}: {} {}x{} {} black {:?} white {:?} wb {:?}",
            image.model, image.width, image.height, image.cfa, image.black, image.white, image.wb
        );
    }
}

#[test]
fn sample_raws_crop_to_their_jpeg_size() {
    for (name, size) in [("best__DSC03743.ARW", (6192, 4128)), ("keep__DSC_4761.NEF", (6000, 4000))] {
        let path = samples_dir().join(name);
        if !path.exists() {
            continue;
        }
        let image = pickadee_raw::decode(&std::fs::read(&path).unwrap()).unwrap().cropped();
        assert_eq!((image.width, image.height), size, "{name}");
        assert_eq!(image.data.len(), image.width * image.height);
        let h = pickadee_raw::histogram(&image);
        let total: u32 = h.bins.iter().flatten().sum();
        assert_eq!(total as usize, image.data.len(), "{name}: every photosite counted once");
    }
}

#[test]
fn a6700_thumbnail_source_is_the_small_preview() {
    let path = samples_dir().join("best__DSC03743.ARW");
    if !path.exists() {
        return;
    }
    let jpeg = pickadee_raw::read_small_jpeg(&path, 320).unwrap();
    let (w, h) = pickadee_raw::jpeg_size(&jpeg).unwrap();
    assert!(w >= 320 && w < 6192, "{w}x{h}");
}

#[test]
fn sample_metadata_matches_pickadee_af_points() {
    let pickadee: Option<serde_json::Value> =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/af_points.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
    let mut compared = 0;
    for path in raw_samples() {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let head = pickadee_raw::read_prefix(&path, pickadee_raw::HEAD_LEN).unwrap();
        let meta = pickadee_raw::read_metadata(&head).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        assert!(meta.capture.is_some(), "{name}: no capture time");
        assert!(meta.iso.is_some(), "{name}: no ISO");
        if name.to_ascii_uppercase().ends_with(".ARW") {
            assert_eq!(meta.model.as_deref(), Some("ILCE-6700"), "{name}");
        }
        let Some(pickadee) = &pickadee else { continue };
        let original = name.rsplit("__").next().unwrap();
        let entry = pickadee.as_object().unwrap().iter().find(|(k, _)| k.rsplit('/').next() == Some(original));
        let Some(af) = entry.and_then(|(_, v)| v["af"].as_array()) else { continue };
        let ours = meta.af_point.unwrap_or_else(|| panic!("{name}: Pickadee has an AF point, we found none")).fraction();
        let theirs = (af[0].as_f64().unwrap(), af[1].as_f64().unwrap());
        assert!(
            (ours.0 - theirs.0).abs() < 0.002 && (ours.1 - theirs.1).abs() < 0.002,
            "{name}: ours {ours:?}, Pickadee's {theirs:?}"
        );
        compared += 1;
    }
    eprintln!("compared {compared} AF points with Pickadee's");
}

/// The A7R VI's lossy compressed mode (Sony ARW 6, TIFF compression 32766): rawler 0.8.0 knew it and
/// could not decode it. The file is in data\dev (git-ignored), not in samples\, which training reads.
#[test]
fn a7r6_lossy_compressed_raw_decodes() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/dev/arw6/_DSC0602.ARW");
    if !path.exists() {
        eprintln!("no lossy compressed A7R VI raw in data\\dev\\arw6, skipping");
        return;
    }
    let image = pickadee_raw::decode(&std::fs::read(&path).unwrap()).unwrap().cropped();
    assert_eq!(image.model, "ILCE-7RM6");
    let jpeg = pickadee_raw::jpeg_size(&pickadee_raw::read_embedded_jpeg(&path).unwrap()).unwrap();
    assert_eq!((image.width, image.height), (jpeg.0 as usize, jpeg.1 as usize), "the camera's own JPEG size");
    assert_eq!(image.cfa, "RGGB");
    assert!(image.data.iter().any(|&v| f32::from(v) > 2.0 * image.black[0]), "not an empty picture");
    // A picture, not noise: two greens of the same 2x2 cell see nearly the same light.
    let (mut apart, mut spread, mut n) = (0f64, 0f64, 0f64);
    for y in (0..image.height - 1).step_by(64) {
        for x in (0..image.width - 1).step_by(2) {
            let green = |x: usize, y: usize| f64::from(image.data[y * image.width + x]);
            let far = (x + image.width / 2) % (image.width - 1) | 1;
            apart += (green(x + 1, y) - green(x, y + 1)).abs();
            spread += (green(x + 1, y) - green(far, y)).abs();
            n += 1.0;
        }
    }
    assert!(apart < spread / 2.0, "neighbours {:.0} apart, far photosites {:.0}", apart / n, spread / n);
}
