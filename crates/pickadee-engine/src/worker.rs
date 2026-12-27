//! The engine worker (spec §11.2): a separate process, so a GPU driver reset can't take the app
//! down. The app starts itself with `--engine-worker` (the CLI: `pickadee-cli engine-worker`). It talks
//! JSON lines: the first line out is `ready` with the device, the detector, the eye models and the
//! species model (or why they are missing), then each job line in gets exactly one answer line
//! out: `result` with the photo's facts, or `named` for a job that only names a subject's species
//! (the app names a burst's species once its frames are measured, `species::to_name`), or
//! `embedded` for a job that only embeds a photo for scene search (`scene::to_embed`). Stdout
//! carries nothing else; the worker ends when stdin closes.

use std::borrow::Cow;
use std::io::{BufRead, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use pickadee_raw::CfaImage;
use serde::{Deserialize, Serialize};

use crate::facts::Facts;
use crate::pack::{self, PackJob, Places};
use crate::pipeline::{self, Models, Named};
use crate::runtime::{Device, Runtime};
use crate::scene::Embedded;
use crate::{DETECTOR, ENGINE, preview};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// The photo's catalog id.
    pub id: i64,
    pub path: PathBuf,
    /// AF point as fractions of the sensor, unrotated.
    pub af: Option<(f64, f64)>,
    /// The user's eye mark as fractions of the stored image: the eye is measured there.
    #[serde(default)]
    pub eye: Option<(f64, f64)>,
    /// Name the species in the same pass. The app sends false: it names them per burst afterwards.
    #[serde(default = "yes")]
    pub species: bool,
    /// Only name the species of the subject in this box: nothing else is measured, and the answer
    /// is `named`.
    #[serde(default)]
    pub name: Option<NameJob>,
    /// Only embed the photo for scene search: nothing else is measured, and the answer is
    /// `embedded`.
    #[serde(default)]
    pub embed: Option<EmbedJob>,
    /// Keep the photo's small pictures on the computer too, from the bytes read for its facts
    /// (fast-newest-events spec §6.2). The app sends it when there is room for them.
    #[serde(default)]
    pub pack: Option<PackJob>,
}

/// A photo to embed: its subject's box (fractions of the frame), if it has one, and the raw's
/// width over its height, as the photo's facts have them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmbedJob {
    pub bbox: Option<[f64; 4]>,
    pub aspect: f64,
}

fn yes() -> bool {
    true
}

/// A subject to name: its box (fractions of the frame) and the raw's width over its height, as
/// the photo's facts have them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NameJob {
    pub bbox: [f64; 4],
    pub aspect: f64,
}

impl Job {
    /// A job measuring the photo at `path`.
    pub fn photo(id: i64, path: PathBuf, af: Option<(f64, f64)>, eye: Option<(f64, f64)>, species: bool) -> Job {
        Job { id, path, af, eye, species, name: None, embed: None, pack: None }
    }

    /// A job naming the subject of the photo at `path`.
    pub fn name(id: i64, path: PathBuf, name: NameJob) -> Job {
        Job { id, path, af: None, eye: None, species: true, name: Some(name), embed: None, pack: None }
    }

    /// A job embedding the photo at `path` for scene search.
    pub fn embed(id: i64, path: PathBuf, embed: EmbedJob) -> Job {
        Job { id, path, af: None, eye: None, species: false, name: None, embed: Some(embed), pack: None }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Message {
    #[serde(rename_all = "camelCase")]
    Ready {
        engine: String,
        device: Device,
        check_ms: Option<f64>,
        /// The detector's name; None when it didn't load.
        #[serde(default)]
        detector: Option<String>,
        /// Why there is no detector.
        #[serde(default)]
        detector_error: Option<String>,
        /// The eye models that loaded.
        #[serde(default)]
        eye_models: Vec<String>,
        /// Why an eye model didn't load, one entry each.
        #[serde(default)]
        eye_errors: Vec<String>,
        /// The species model's name; None when it didn't load.
        #[serde(default)]
        species_model: Option<String>,
        /// Why there is no species model.
        #[serde(default)]
        species_error: Option<String>,
        /// The scene search model's name; None when it didn't load.
        #[serde(default)]
        scene_model: Option<String>,
        /// Why there is no scene model.
        #[serde(default)]
        scene_error: Option<String>,
    },
    Result {
        id: i64,
        facts: Option<Facts>,
        error: Option<String>,
    },
    /// The answer to a job with `name`.
    Named {
        id: i64,
        named: Option<Named>,
        error: Option<String>,
    },
    /// The answer to a job with `embed`.
    Embedded {
        id: i64,
        embedded: Option<Embedded>,
        error: Option<String>,
    },
    /// The answer to any job when a model failed on the graphics card: the job is not done, and
    /// the app starts the worker again on the CPU to do it.
    GpuFailed {
        id: i64,
        error: String,
    },
}

impl Message {
    /// The answer to job `id` that measured a photo.
    pub fn result(id: i64, r: Result<Facts>) -> Message {
        match r {
            Ok(f) => Message::Result { id, facts: Some(f), error: None },
            Err(e) => Message::Result { id, facts: None, error: Some(format!("{e:#}")) },
        }
    }

    /// The answer to job `id` that named a subject.
    pub fn named(id: i64, r: Result<Named>) -> Message {
        match r {
            Ok(n) => Message::Named { id, named: Some(n), error: None },
            Err(e) => Message::Named { id, named: None, error: Some(format!("{e:#}")) },
        }
    }

    /// The answer to job `id` that embedded a photo.
    pub fn embedded(id: i64, r: Result<Embedded>) -> Message {
        match r {
            Ok(e) => Message::Embedded { id, embedded: Some(e), error: None },
            Err(e) => Message::Embedded { id, embedded: None, error: Some(format!("{e:#}")) },
        }
    }
}

/// Writes `ready`, then answers every job line from `input` until it ends.
pub fn serve(
    input: impl BufRead,
    mut output: impl Write,
    ready: Message,
    mut answer: impl FnMut(&Job) -> Message,
) -> Result<()> {
    writeln!(output, "{}", serde_json::to_string(&ready)?)?;
    output.flush()?;
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let job: Job = serde_json::from_str(&line).context("reading a job")?;
        writeln!(output, "{}", serde_json::to_string(&answer(&job))?)?;
        output.flush()?;
    }
    Ok(())
}

/// The answer to one job: the subject's species for a job with `name`, else the photo's facts.
/// When the graphics card failed on it, that instead: facts with a model's part missing would be
/// kept as if the photo had no subject.
pub fn answer(job: &Job, models: &mut Models) -> Message {
    let done = match (job.embed, job.name) {
        (Some(e), _) => Message::embedded(job.id, models.embed(&job.path, e.bbox, e.aspect)),
        (None, Some(n)) => Message::named(job.id, models.name(&job.path, n.bbox, n.aspect)),
        (None, None) => Message::result(job.id, analyse(job, models)),
    };
    match models.gpu_error.take() {
        Some(error) => Message::GpuFailed { id: job.id, error },
        None => done,
    }
}

/// The narrowest camera's picture (its long side) sharpness is read on. Fujifilm's cameras before the X-T3 keep
/// one of 1920 pixels: on real pairs of a raw and its JPEG, pictures of 1900 to 2300 pixels put the eyes of a
/// burst in the raws' order as well as full-size ones do. Narrower ones were not measured.
pub const MIN_PICTURE: u32 = 1900;

/// What a photo is measured on: its sensor data, or the camera's own picture (`preview::as_sensor`), with that
/// picture, for a HEIF and for a raw of a camera or a compression Pickadee can't decode. A damaged raw is an
/// error, as is one with no JPEG in it: the decoder's own.
fn measured_on(bytes: &[u8]) -> Result<(CfaImage, Option<Cow<'_, [u8]>>)> {
    if pickadee_raw::is_heif(bytes) {
        let jpeg = pickadee_raw::full_jpeg_in(bytes)?;
        return Ok((preview::as_sensor(&jpeg)?, Some(jpeg)));
    }
    let why = match pickadee_raw::decode(bytes) {
        Ok(img) => return Ok((img.cropped(), None)),
        Err(e) if pickadee_raw::damaged(&e) => return Err(e),
        Err(e) => e,
    };
    // Said in these words, so the photo isn't tried again at every start (`retry_passing_failures`).
    let Ok(jpeg) = pickadee_raw::full_jpeg_in(bytes) else { return Err(why.context("no JPEG in it either")) };
    let Ok(mut img) = preview::as_sensor(&jpeg) else { return Err(why.context("no JPEG in it either")) };
    // Stored as the sensor read it, unlike a HEIF's.
    img.orientation = pickadee_raw::read_metadata_any(bytes).ok().and_then(|m| m.orientation).unwrap_or(1);
    Ok((img, Some(jpeg)))
}

/// The facts of one photo, read from what it is `measured_on`, through the pipeline.
/// With a detector, the subject and eye facts too: a missing or unreadable preview or a failed model
/// leaves those facts out, not an error. With `pack`, the photo's small pictures are kept as well, the
/// inset at the eye the cull grid shows: the mark, else the one just measured. One that can't be made is made later by
/// the app or left out; the facts never fail for it.
pub fn analyse(job: &Job, models: &mut Models) -> Result<Facts> {
    let bytes = std::fs::read(&job.path).with_context(|| format!("reading {}", job.path.display()))?;
    let (img, jpeg) = measured_on(&bytes).with_context(|| format!("decoding {}", job.path.display()))?;
    let mut facts = pipeline::analyse(models, &job.path, &bytes, &img, job.af, job.eye, job.species)
        .map(|(f, _)| f)
        .context("the raw is not a Bayer image")?;
    if jpeg.is_some() {
        facts.on_jpeg = true;
        // Read against the noise of a raw (`suggest::frame_detail`), which the camera has taken out here.
        facts.detail_peak = None;
        facts.small_jpeg = img.width.max(img.height) < MIN_PICTURE as usize;
        if facts.small_jpeg {
            // Its animal, its species and where its eye is still hold.
            (facts.lap_subject, facts.lap_background, facts.lap_eye) = (None, None, None);
        }
    }
    if let Some(p) = job.pack.as_ref().filter(|_| models.gpu_error.is_none()) {
        let _ = pack::from_raw(&Places::new(&p.cache), job.id, &bytes, jpeg.as_deref(), p.orientation, job.eye.or(facts.eye));
    }
    Ok(facts)
}

/// The worker process: checks the device, loads the detector and the eye models, then serves jobs
/// from stdin. Plain facts need no GPU, so a runtime that won't start or a model that won't load
/// still leaves a working worker (on the CPU or without those facts, saying why).
pub fn main() -> Result<()> {
    let force_cpu = std::env::var_os("PICKADEE_ENGINE_CPU").is_some();
    let (device, check_ms, mut models) = match Runtime::new(force_cpu) {
        Ok(mut rt) => {
            let ms = rt.check().ok();
            let models = Models::load(&mut rt, DETECTOR);
            // After loading: a DirectML failure while loading moves the runtime to the CPU.
            (rt.device(), ms, models)
        }
        Err(e) => {
            let why = format!("ONNX Runtime did not start: {e:#}");
            let models = Models {
                detector_error: Some(why.clone()),
                species_error: Some(why.clone()),
                scene_error: Some(why.clone()),
                ..Models::none()
            };
            (Device::cpu(why), None, models)
        }
    };
    let ready = Message::Ready {
        engine: ENGINE.into(),
        device,
        check_ms,
        detector: models.detector.as_ref().map(|d| d.name().to_string()),
        detector_error: models.detector_error.clone(),
        eye_models: models.eyes.names(),
        eye_errors: models.eyes.errors.clone(),
        species_model: models.species.as_ref().map(|s| s.name().to_string()),
        species_error: models.species_error.clone(),
        scene_model: models.scene.as_ref().map(|s| s.name().to_string()),
        scene_error: models.scene_error.clone(),
    };
    serve(std::io::stdin().lock(), std::io::stdout().lock(), ready, |job| answer(job, &mut models))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Device;

    fn facts(lap: f64) -> Facts {
        Facts { af_used: true, lap_af: lap, lap_af_smooth: lap, ten_af: lap, lap_full: lap, ..Facts::default() }
    }

    #[test]
    fn answers_each_job_after_saying_ready() {
        let input = b"{\"id\":7,\"path\":\"a.ARW\",\"af\":[0.5,0.4]}\n\n{\"id\":8,\"path\":\"bad.ARW\",\"af\":null}\n";
        let mut out = Vec::new();
        let ready = Message::Ready {
            engine: ENGINE.into(),
            device: Device::cpu("test"),
            check_ms: None,
            detector: None,
            detector_error: None,
            eye_models: vec![],
            eye_errors: vec![],
            species_model: None,
            species_error: None,
            scene_model: None,
            scene_error: None,
        };
        serve(&input[..], &mut out, ready, |job| {
            assert!(job.species && job.name.is_none(), "a job names the species unless told not to");
            if job.path.to_str() == Some("a.ARW") {
                assert_eq!(job.af, Some((0.5, 0.4)));
                Message::result(job.id, Ok(facts(3.0)))
            } else {
                Message::result(job.id, Err(anyhow::anyhow!("not a raw")))
            }
        })
        .unwrap();
        let lines: Vec<Message> =
            String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 3, "ready, then one result per job; blank lines are ignored");
        assert!(matches!(&lines[0], Message::Ready { .. }));
        assert_eq!(lines[1], Message::Result { id: 7, facts: Some(facts(3.0)), error: None });
        assert_eq!(lines[2], Message::Result { id: 8, facts: None, error: Some("not a raw".into()) });
    }

    #[test]
    fn a_missing_file_is_an_error_not_a_crash() {
        let job = Job::photo(1, "D:/nowhere/x.ARW".into(), None, None, false);
        assert!(analyse(&job, &mut Models::none()).is_err());
        let name = Job::name(2, "D:/nowhere/x.ARW".into(), NameJob { bbox: [0.1, 0.1, 0.5, 0.5], aspect: 1.5 });
        let back: Job = serde_json::from_str(&serde_json::to_string(&name).unwrap()).unwrap();
        assert_eq!(back, name);
        match answer(&name, &mut Models::none()) {
            Message::Named { id: 2, named: None, error: Some(e) } => assert_eq!(e, "no species model"),
            other => panic!("{other:?}"),
        }
        let embed = Job::embed(3, "D:/nowhere/x.ARW".into(), EmbedJob { bbox: None, aspect: 1.5 });
        let back: Job = serde_json::from_str(&serde_json::to_string(&embed).unwrap()).unwrap();
        assert_eq!(back, embed);
        match answer(&embed, &mut Models::none()) {
            Message::Embedded { id: 3, embedded: None, error: Some(e) } => assert_eq!(e, "no scene model"),
            other => panic!("{other:?}"),
        }
    }

    /// A raw of a camera no decoder knows, its JPEG `jpeg` inside, held as the EXIF `orientation` says.
    fn unknown_raw(jpeg: &[u8], orientation: u32) -> Vec<u8> {
        let make = b"Nobody\0\0";
        let entries = if jpeg.is_empty() { 2 } else { 4 };
        let make_at = 8 + 2 + entries * 12 + 4;
        let mut out = b"II*\0\x08\0\0\0".to_vec();
        out.extend((entries as u16).to_le_bytes());
        let mut entry = |tag: u16, kind: u16, count: usize, value: u32| {
            out.extend(tag.to_le_bytes());
            out.extend(kind.to_le_bytes());
            out.extend((count as u32).to_le_bytes());
            out.extend(value.to_le_bytes());
        };
        entry(0x010F, 2, make.len(), make_at as u32);
        entry(0x0112, 3, 1, orientation);
        if !jpeg.is_empty() {
            entry(0x0201, 4, 1, (make_at + make.len()) as u32);
            entry(0x0202, 4, 1, jpeg.len() as u32);
        }
        out.extend([0; 4]);
        out.extend(make);
        out.extend(jpeg);
        out
    }

    #[test]
    fn a_raw_nothing_decodes_is_measured_on_its_jpeg() {
        let striped = |w: u32| {
            let img = image::RgbImage::from_fn(w, w * 2 / 3, |x, _| image::Rgb([if x / 2 % 2 == 0 { 40 } else { 200 }; 3]));
            let mut jpeg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95).encode_image(&img).unwrap();
            jpeg
        };
        let dir = tempfile::tempdir().unwrap();
        let measure = |name: &str, raw: Vec<u8>| {
            let path = dir.path().join(name);
            std::fs::write(&path, raw).unwrap();
            analyse(&Job::photo(1, path, None, Some((0.5, 0.5)), false), &mut Models::none())
        };
        let jpeg = striped(MIN_PICTURE);
        let (img, _) = measured_on(&unknown_raw(&jpeg, 8)).unwrap();
        assert_eq!((img.width as u32, img.orientation), (MIN_PICTURE, 8), "turned as the camera was held");
        let f = measure("a.RAW", unknown_raw(&jpeg, 1)).unwrap();
        assert!(f.on_jpeg && !f.small_jpeg && f.lap_eye.is_some_and(|v| v > 0.0) && f.detail_peak.is_none(), "{f:?}");

        let f = measure("b.RAW", unknown_raw(&striped(MIN_PICTURE - 2), 1)).unwrap();
        assert!(f.on_jpeg && f.small_jpeg);
        assert_eq!((f.eye, f.lap_eye), (Some((0.5, 0.5)), None), "too small for its sharpness");

        let none = format!("{:#}", measure("c.RAW", unknown_raw(b"", 1)).unwrap_err());
        assert!(none.starts_with("decoding ") && none.contains("no JPEG in it either"), "{none}");
    }

    /// With the public samples downloaded: Fujifilm's X-Trans and Nikon's High efficiency raws, which nothing
    /// here decodes, are measured on the JPEG inside.
    #[test]
    fn fujifilm_and_nikon_raws_nothing_decodes_are_measured() {
        let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/dev/rawpixls/files");
        for camera in ["Fujifilm/X-T5", "Nikon/Z 9"] {
            let Ok(mut samples) = std::fs::read_dir(files.join(camera)) else {
                eprintln!("no sample of {camera}, skipping");
                continue;
            };
            let path = samples.next().unwrap().unwrap().path();
            let f = analyse(&Job::photo(1, path, None, Some((0.5, 0.5)), false), &mut Models::none()).unwrap();
            assert!(f.on_jpeg && f.lap_full > 0.0 && f.lap_eye.is_some(), "{camera}: {f:?}");
        }
    }

    /// A real raw in a folder and under a name in Chinese is analysed, its path sent to the
    /// worker as JSON.
    #[test]
    fn a_raw_under_chinese_names_is_analysed() {
        let samples = std::env::var_os("PICKADEE_TEST_SAMPLES")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples"));
        let sample = samples.join("best__DSC03743.ARW");
        if !sample.exists() {
            eprintln!("{} missing, skipping", sample.display());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("东湾");
        std::fs::create_dir(&folder).unwrap();
        let raw = folder.join("翠鸟 一号.ARW");
        std::fs::copy(&sample, &raw).unwrap();
        let cache = dir.path().join("缓存");
        let job = Job {
            pack: Some(PackJob { cache: cache.clone(), orientation: 1 }),
            ..Job::photo(5, raw, None, Some((0.5, 0.4)), false)
        };
        let back: Job = serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
        assert!(analyse(&back, &mut Models::none()).unwrap().lap_full > 0.0);
        assert!(Places::new(cache).thumb(5).exists());
    }

    /// With the real models on this computer's graphics card: a model that fails there is said, for every
    /// kind of job it breaks, and no facts come without their subject. A worker on the CPU then finds
    /// the same animal, and a failure there leaves the part out, as before.
    #[test]
    fn a_failure_on_the_graphics_card_is_said_not_stored() {
        let samples = std::env::var_os("PICKADEE_TEST_SAMPLES")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples"));
        let sample = samples.join("best__DSC04016.ARW");
        let models_there = crate::models::dir().is_some_and(|d| d.join("detect").is_dir());
        if !sample.exists() || !models_there {
            eprintln!("no samples or no models, skipping");
            return;
        }
        let mut rt = Runtime::new(false).unwrap();
        let mut models = Models::load(&mut rt, DETECTOR);
        if !rt.on_gpu() {
            eprintln!("no graphics card here ({:?}), skipping", rt.device());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let job = Job {
            pack: Some(PackJob { cache: cache.clone(), orientation: 1 }),
            ..Job::photo(5, sample, None, None, false)
        };
        let facts = |m: Message| match m {
            Message::Result { id: 5, facts: Some(f), error: None } => f,
            other => panic!("{other:?}"),
        };
        let before = facts(answer(&Job { pack: None, ..job.clone() }, &mut models));
        assert!(before.subject.is_some() && before.eye.is_some());

        models.detector.as_mut().unwrap().fail_from_now();
        for _ in 0..2 {
            match answer(&job, &mut models) {
                Message::GpuFailed { id: 5, error } => assert!(!error.is_empty()),
                other => panic!("{other:?}"),
            }
        }
        assert!(!cache.exists(), "nothing kept from a job that is not done");
        // A photo that can't be read is still the photo's own failure.
        let gone = Job::photo(6, "D:/nowhere/x.ARW".into(), None, None, false);
        assert!(matches!(answer(&gone, &mut models), Message::Result { id: 6, facts: None, error: Some(_) }));

        let mut rt = Runtime::new(true).unwrap();
        let mut models = Models::load(&mut rt, DETECTOR);
        assert!(!rt.on_gpu() && !models.on_gpu);
        let after = facts(answer(&job, &mut models));
        let (a, b) = (before.subject.unwrap(), after.subject.unwrap());
        assert_eq!(a.class, b.class);
        assert!(crate::detect::iou(&a.bbox, &b.bbox) > 0.95, "{a:?} {b:?}");
        models.detector.as_mut().unwrap().fail_from_now();
        assert!(facts(answer(&job, &mut models)).subject.is_none(), "on the CPU a failed model leaves its part out");
    }

    /// With a real raw: the facts are the same with a pack as without, the pack's pictures are
    /// there, and a cache that can't be written fails nothing.
    #[test]
    fn a_job_with_a_pack_keeps_the_pictures_and_the_same_facts() {
        let samples = std::env::var_os("PICKADEE_TEST_SAMPLES")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples"));
        let sample = samples.join("best__DSC03743.ARW");
        if !sample.exists() {
            eprintln!("{} missing, skipping", sample.display());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let places = Places::new(dir.path().join("cache"));
        let plain = Job::photo(5, sample, None, Some((0.5, 0.4)), false);
        let with = |cache: PathBuf| Job { pack: Some(PackJob { cache, orientation: 1 }), ..plain.clone() };
        let job = with(places.cache.clone());
        let back: Job = serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
        assert_eq!(back, job);
        let facts = analyse(&plain, &mut Models::none()).unwrap();
        assert!(!places.cache.exists(), "no pack asked, none made");
        let same = |a: &Facts, b: &Facts| assert_eq!((a.lap_af, a.lap_full, a.eye), (b.lap_af, b.lap_full, b.eye));
        same(&analyse(&job, &mut Models::none()).unwrap(), &facts);
        assert!(places.thumb(5).exists() && places.preview(5).exists() && places.eye(5, (0.5, 0.4)).exists());
        std::fs::write(dir.path().join("a-file"), b"").unwrap();
        same(&analyse(&with(dir.path().join("a-file")), &mut Models::none()).unwrap(), &facts);
    }
}
