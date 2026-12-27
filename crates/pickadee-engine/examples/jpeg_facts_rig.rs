//! What the checks measure on the camera's own full-size JPEG, against what they measured on the raw of
//! the same photo: the lines for photos whose raw can't be decoded come from these pairs.
//!
//!     cargo run --release -p pickadee-engine --example jpeg_facts_rig -- <in.jsonl> <out.jsonl> [threads]
//!
//! `in.jsonl`: one object per line with `id`, `path` and the raw's `facts`. The subject and its head are
//! taken from those, so only the measuring differs. Many cameras keep a smaller JPEG than the photo, so each
//! is measured again at `SHARES` of its width. Numbers only, never images.
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result};
use pickadee_engine::detect::Detection;
use pickadee_engine::facts::{EyeSource, Facts, facts};
use pickadee_engine::preview::as_sensor;
use serde::Deserialize;

/// Full size; what Fujifilm's and Nikon's recent cameras keep (57% to 71%); what older Fujifilms do (32% to 39%).
const SHARES: [f64; 3] = [1.0, 0.6, 0.35];

#[derive(Deserialize)]
struct Job {
    id: i64,
    path: String,
    facts: Facts,
}

/// The picture at `share` of its width, as a JPEG a camera would have kept.
fn smaller(img: &image::RgbImage, share: f64) -> Result<Vec<u8>> {
    let side = |n: u32| (f64::from(n) * share).round() as u32;
    let small = image::imageops::thumbnail(img, side(img.width()), side(img.height()));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode_image(&small)?;
    Ok(out)
}

fn run(job: &Job) -> Result<String> {
    let full = pickadee_raw::read_embedded_jpeg(job.path.as_ref())?;
    let raw = &job.facts;
    let found: Vec<Detection> =
        raw.subject.iter().map(|s| Detection { bbox: s.bbox, score: s.score, class: s.class.clone() }).collect();
    let eye = raw.eye_model.as_deref().map(|m| (m, raw.head.as_ref()));
    let mark = raw.eye.filter(|_| raw.eye_source == EyeSource::Mark);
    let picture = image::load_from_memory(&full)?.into_rgb8();
    let mut measured = Vec::new();
    for share in SHARES {
        let img = if share == 1.0 { as_sensor(&full)? } else { as_sensor(&smaller(&picture, share)?)? };
        measured.push(facts(&img, None, raw.detector.as_deref().map(|d| (d, &found[..])), eye, mark).context("no facts")?);
    }
    Ok(serde_json::json!({ "id": job.id, "shares": SHARES, "facts": measured }).to_string())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let threads: usize = args.get(2).and_then(|t| t.parse().ok()).unwrap_or(4);
    let jobs: Vec<Job> = std::fs::read_to_string(&args[0])?.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;
    let out = Mutex::new(std::fs::File::create(&args[1])?);
    let next = AtomicUsize::new(0);
    let start = std::time::Instant::now();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(job) = jobs.get(next.fetch_add(1, Ordering::SeqCst)) {
                    match run(job) {
                        Ok(row) => writeln!(out.lock().unwrap(), "{row}").unwrap(),
                        Err(e) => eprintln!("{}: {e:#}", job.id),
                    }
                }
            });
        }
    });
    eprintln!("{} photos in {:.0} s", jobs.len(), start.elapsed().as_secs_f64());
    Ok(())
}
