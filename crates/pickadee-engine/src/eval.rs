//! The eval tool (spec §12): decode every sample, measure its facts, group bursts with the
//! catalog's rule, and score each measure. Reports contain numbers only, never images.
//!
//! For each measure, within bursts of two or more frames, a frame's value is divided by its
//! burst's best ("ratio"). The report gives:
//! - AUC of keepers against technical rejects (soft, missed-focus, soft-eye) on the ratio;
//! - the safe threshold (no keeper below it) and how many of those rejects it would catch;
//! - top-1: how often the burst's sharpest frame is a keeper, against chance;
//! - for single photos, the AUC on the absolute value (for reference only).
//!
//! With a detector (plan 2c), it also scores how well it finds the subject on the labels: keepers
//! with an animal, AF point on it, `no-subject` and `cut-off` rejects, keepers at a frame edge,
//! and the time per photo.
//!
//! With the eye models (plan 2d), it also scores eye finding: keepers with an eye seen,
//! `soft-eye` rejects with an eye seen, and the time per photo.
//!
//! With a detector (plan 2e), it also scores the suggestions against the keeper gate (spec
//! §11.1): keepers a check rejects (with the thresholds given, and with each keeper judged by
//! thresholds calibrated without it), Unsure frames, rejects caught per reason, and how often a
//! burst's pick (its 4★ frame) is a keeper. The gate covers the objective checks only:
//! `not-picked` (the user's own Shift+K) is a ranking, never counted against it. The piles (spec:
//! Cull two piles §7) say, over the bursts with a keeper that the engine puts in order, how often
//! a keeper is the pick, how many keepers stay in the Keep pile, and how many rejects stay there
//! with them for the user to reject; they are reported, not a gate. `calibrate_samples` makes the
//! thresholds from the keepers.
//!
//! With the species model and the species labels file (plan 2f), it also scores the species at
//! each label's rank: the photo's own top guess, its top three and the burst's top guess, per
//! rank, with the misses and the time per photo. `calibrate_species` sets the confidence line at
//! which the app writes a species by itself.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use pickadee_library::bursts::{self, frame_number, group};
use serde::Serialize;

use crate::facts::{Facts, facts};
use crate::labels::{Label, parse_label};
use crate::pipeline::{Look, Models, with_look};
use crate::species::{Guess, burst_species, to_name};
use crate::stats::{auc, caught, safe_threshold};
use crate::subject::Rule;
use crate::suggest::{self, Assessment, Frame, Thresholds, Verdict};

pub const TECHNICAL: &[&str] = &["soft", "missed-focus", "soft-eye"];
/// The reject reasons a check stands for.
pub const REASONS_SUGGESTED: &[&str] =
    &["soft", "missed-focus", "soft-eye", "eye-hidden", "cut-off", "no-subject", "overexposed", "underexposed"];
const RAW_EXTENSIONS: &[&str] = &["ARW", "NEF", "DNG"];

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sample {
    pub file: String,
    pub label: Label,
    pub number: Option<u32>,
    pub captured_ms: Option<i64>,
    pub focal_mm: Option<f64>,
    pub iso: Option<u32>,
    /// None when the raw couldn't be decoded.
    pub facts: Option<Facts>,
    /// The detection time (letterbox and run), measured while holding the detector; None when no
    /// detector ran.
    pub detect_ms: Option<f64>,
    /// Crop and run of the eye model; None when none took the subject.
    pub eye_ms: Option<f64>,
    /// Crop, run and ranking of the species model; None when it didn't look.
    pub species_ms: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MeasureScore {
    pub name: String,
    /// Keepers against technical rejects, on the ratio to the burst's best.
    pub auc: Option<f64>,
    pub safe_threshold: Option<f64>,
    pub caught: usize,
    pub technical_rejects: usize,
    /// Caught per reason (a reject with several reasons counts for each).
    pub caught_by_reason: Vec<(String, usize, usize)>,
    /// Share of bursts with a keeper whose sharpest frame is a keeper.
    pub top1_keeper: f64,
    /// Keepers against technical rejects among single photos, on the absolute value.
    pub singles_auc: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub photos: usize,
    pub decoded: usize,
    pub keepers: usize,
    pub bursts: usize,
    pub singles: usize,
    /// Mean share of keepers per burst: what picking a frame at random scores on top-1.
    pub top1_chance: f64,
    pub measures: Vec<MeasureScore>,
    /// None when no detector ran.
    pub detection: Option<DetectionScore>,
    /// None when no eye model found a head.
    pub eyes: Option<EyeScore>,
    /// None when no detector ran.
    pub suggestions: Option<SuggestionScore>,
    /// None when no detector ran (the order needs the subject and the eye).
    pub piles: Option<PileScore>,
    /// None without species labels or species guesses.
    pub species: Option<SpeciesScore>,
}

/// A label from the species labels file: the photo's animal at the rank that can be told.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeciesLabel {
    pub rank: String,
    pub taxon: String,
}

/// Reads `file,rank,taxon,note` lines (a header first).
pub fn read_species_labels(path: &Path) -> Result<HashMap<String, SpeciesLabel>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(text
        .lines()
        .skip(1)
        .filter_map(|l| {
            let mut parts = l.splitn(4, ',');
            let (file, rank, taxon) = (parts.next()?, parts.next()?, parts.next()?);
            Some((
                file.trim().to_string(),
                SpeciesLabel { rank: rank.trim().to_string(), taxon: taxon.trim().to_string() },
            ))
        })
        .collect())
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SpeciesScore {
    pub model: String,
    /// Labelled samples whose burst has species guesses.
    pub labelled: usize,
    /// Photos the species model looked at (`species::to_name`), labelled or not, of `photos`
    /// with a subject.
    pub looked: usize,
    pub photos: usize,
    /// Labelled samples the species model looked at, …
    pub labelled_looked: usize,
    /// … whose own top guess is right at the label's rank,
    pub photo_top1: usize,
    /// … or one of their top three.
    pub photo_top3: usize,
    /// The burst's top guess is right.
    pub burst_top1: usize,
    /// Per rank: (rank, burst top-1 right, labelled).
    pub by_rank: Vec<(String, usize, usize)>,
    /// The confidence line in use; of the labelled samples, how many have a burst guess that
    /// reaches it, and of those how many are right.
    pub species_min: Option<f64>,
    pub confident: usize,
    pub confident_right: usize,
    /// Bursts and singles with guesses (labelled or not), and those whose guess reaches the line:
    /// the ones the app would label by themselves.
    pub groups: usize,
    pub groups_confident: usize,
    /// Labelled samples whose burst guess is wrong: (file, label as "rank taxon", the guess and
    /// its probability).
    pub misses: Vec<(String, String, String, f64)>,
    pub median_ms: f64,
}

/// Ranks in the labels file, most precise first.
const RANKS: [&str; 5] = ["species", "genus", "family", "order", "class"];

/// Each sample's burst species (`burst_species` over its group's frames).
fn burst_guesses(samples: &[Sample], groups: &[Vec<usize>]) -> Vec<Vec<Guess>> {
    let mut out = vec![vec![]; samples.len()];
    for g in groups {
        let guesses: Vec<&[Guess]> =
            g.iter().filter_map(|&i| samples[i].facts.as_ref()).map(|f| f.species.as_slice()).collect();
        let burst = burst_species(&guesses);
        for &i in g {
            out[i] = burst.clone();
        }
    }
    out
}

/// Labelled samples whose burst has species guesses (`burst`, from `burst_guesses`): (sample, its
/// label).
fn species_labelled<'a>(
    samples: &[Sample],
    burst: &[Vec<Guess>],
    labels: &'a HashMap<String, SpeciesLabel>,
) -> Vec<(usize, &'a SpeciesLabel)> {
    (0..samples.len())
        .filter(|&i| !burst[i].is_empty())
        .filter_map(|i| Some((i, labels.get(&samples[i].file)?)))
        .collect()
}

/// Species accuracy on the labels at each label's rank, per photo and per burst; None when no
/// labelled sample has guesses.
pub fn species_score(
    samples: &[Sample],
    labels: &HashMap<String, SpeciesLabel>,
    t: &Thresholds,
) -> Option<SpeciesScore> {
    let groups = groups(samples);
    let burst = burst_guesses(samples, &groups);
    let labelled = species_labelled(samples, &burst, labels);
    labelled.first()?;
    let model = samples.iter().filter_map(|s| s.facts.as_ref()?.species_model.clone()).next().unwrap_or_default();
    let own = |i: usize| samples[i].facts.as_ref().map_or(&[][..], |f| f.species.as_slice());
    let looked_at = |i: usize| samples[i].facts.as_ref().is_some_and(|f| f.species_model.is_some());
    let own_labelled: Vec<&(usize, &SpeciesLabel)> = labelled.iter().filter(|(i, _)| looked_at(*i)).collect();
    let right = |g: Option<&Guess>, l: &SpeciesLabel| g.is_some_and(|g| g.matches(&l.rank, &l.taxon));
    let burst_right = |i: usize, l: &SpeciesLabel| right(burst[i].first(), l);
    let reaches = |g: &[Guess]| g.first().zip(t.species_min).is_some_and(|(g, min)| g.p >= min);
    let by_rank = RANKS
        .iter()
        .filter_map(|&rank| {
            let of: Vec<&(usize, &SpeciesLabel)> = labelled.iter().filter(|(_, l)| l.rank == rank).collect();
            (!of.is_empty())
                .then(|| (rank.to_string(), of.iter().filter(|(i, l)| burst_right(*i, l)).count(), of.len()))
        })
        .collect();
    let confident: Vec<&(usize, &SpeciesLabel)> = labelled.iter().filter(|(i, _)| reaches(&burst[*i])).collect();
    let named: Vec<&Vec<usize>> = groups.iter().filter(|g| !burst[g[0]].is_empty()).collect();
    let misses = labelled
        .iter()
        .filter(|(i, l)| !burst_right(*i, l))
        .map(|(i, l)| {
            let (name, p) = burst[*i].first().map_or((String::new(), 0.0), |g| (g.name.clone(), g.p));
            (samples[*i].file.clone(), format!("{} {}", l.rank, l.taxon), name, p)
        })
        .collect();
    Some(SpeciesScore {
        model,
        labelled: labelled.len(),
        looked: (0..samples.len()).filter(|&i| looked_at(i)).count(),
        photos: samples.iter().filter(|s| s.facts.as_ref().is_some_and(|f| f.subject.is_some())).count(),
        labelled_looked: own_labelled.len(),
        photo_top1: own_labelled.iter().filter(|(i, l)| right(own(*i).first(), l)).count(),
        photo_top3: own_labelled.iter().filter(|(i, l)| own(*i).iter().take(3).any(|g| right(Some(g), l))).count(),
        burst_top1: labelled.iter().filter(|(i, l)| burst_right(*i, l)).count(),
        by_rank,
        species_min: t.species_min,
        confident: confident.len(),
        confident_right: confident.iter().filter(|(i, l)| burst_right(*i, l)).count(),
        groups: named.len(),
        groups_confident: named.iter().filter(|g| reaches(&burst[g[0]])).count(),
        misses,
        median_ms: median(&mut samples.iter().filter_map(|s| s.species_ms).collect::<Vec<f64>>()),
    })
}

/// Precision the species line keeps on the labelled samples.
pub const SPECIES_PRECISION: f64 = 0.95;
/// Labelled samples the line needs at or above it.
pub const SPECIES_MIN_SAMPLES: usize = 10;
/// The line never goes below this (the user's choice, 2026-11-07). The labelled samples are mostly
/// right, so precision alone let the line fall to 0.20, and the engine then wrote a keyword for
/// almost every burst, including "Chinese egret" on great egrets.
pub const SPECIES_MIN_FLOOR: f64 = 0.5;

/// The species line: the lowest burst confidence at which every labelled sample at or above it
/// (frames of a burst share their burst's confidence) is right with `SPECIES_PRECISION`, over at
/// least `SPECIES_MIN_SAMPLES` samples, and never below `SPECIES_MIN_FLOOR`; None when no line
/// keeps the precision.
pub fn calibrate_species(samples: &[Sample], labels: &HashMap<String, SpeciesLabel>) -> Option<f64> {
    let burst = burst_guesses(samples, &groups(samples));
    let mut v: Vec<(f64, bool)> = species_labelled(samples, &burst, labels)
        .into_iter()
        .filter_map(|(i, l)| burst[i].first().map(|g| (g.p, g.matches(&l.rank, &l.taxon))))
        .collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (mut right, mut line) = (0usize, None);
    for (k, (p, ok)) in v.iter().enumerate() {
        right += usize::from(*ok);
        let n = k + 1;
        // A line at p takes every sample tied with it, so only the last of a tie counts.
        let last_of_tie = v.get(k + 1).is_none_or(|next| next.0 < *p);
        if last_of_tie && n >= SPECIES_MIN_SAMPLES && right as f64 >= SPECIES_PRECISION * n as f64 {
            line = Some(*p);
        }
    }
    line.map(|l| l.max(SPECIES_MIN_FLOOR))
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SuggestionScore {
    /// Where the thresholds came from.
    pub thresholds: String,
    /// Frames with facts.
    pub frames: usize,
    pub keepers: usize,
    /// Keepers a check rejects (Reject with a reason other than `not-picked`): the gate (spec
    /// §11.1) wants 0 while there are under 100.
    pub keepers_rejected: usize,
    /// The same, each keeper judged by thresholds calibrated without it.
    pub keepers_rejected_loo: usize,
    /// Keepers suggested Unsure: a check doubts them.
    pub keepers_unsure: usize,
    /// Frames suggested Unsure.
    pub unsure: usize,
    /// Per reject reason: rejects with it, those a check rejects, those a check rejects for it.
    /// `not-picked` is no check's: it has no row.
    pub by_reason: Vec<(String, usize, usize, usize)>,
    /// Share of the bursts with a keeper that the engine orders (`PileScore::bursts`) whose pick
    /// (the 4★ frame) is a keeper.
    pub top1: f64,
}

/// Where the keepers fall in the engine's piles (spec: Cull two piles §7), over the bursts with a
/// keeper that the engine puts in order: two or more frames with facts, at least one measured
/// against their burst (`rank` set). Reported, not a gate.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PileScore {
    /// Those bursts,
    pub bursts: usize,
    /// … whose pick is a keeper.
    pub pick: usize,
    /// The keepers in those bursts,
    pub keepers: usize,
    /// … and those the engine leaves in the Keep pile.
    pub keepers_kept: usize,
    /// The rejects in those bursts,
    pub rejects: usize,
    /// … and those the engine leaves in the Keep pile: what the user still rejects by hand.
    pub rejects_kept: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DetectionScore {
    pub detector: String,
    pub keepers: usize,
    /// Keepers where the detector found a subject (the gate: ≥ 95%).
    pub keepers_found: usize,
    /// Keepers whose AF point sits on the subject (rule `af`).
    pub keepers_on_af: usize,
    pub no_subject: usize,
    /// `no-subject` rejects where an animal was found anyway.
    pub no_subject_found: usize,
    pub cut_off: usize,
    /// `cut-off` rejects whose subject touches a frame edge.
    pub cut_off_at_edge: usize,
    /// Keepers whose subject touches a frame edge (would be false alarms for a cut-off rule).
    pub keepers_at_edge: usize,
    pub median_ms: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EyeScore {
    /// The eye models that found heads.
    pub models: Vec<String>,
    /// Keepers whose subject is a bird (the eye model takes it).
    pub keepers: usize,
    /// … of them with an eye seen.
    pub keepers_eye: usize,
    /// … of them with both eyes seen.
    pub keepers_both: usize,
    pub soft_eye: usize,
    /// `soft-eye` rejects with an eye seen (their eye can be measured).
    pub soft_eye_seen: usize,
    pub median_ms: f64,
}

/// Decodes every labelled raw in `dir` on `threads` threads (files are only read). With models,
/// each photo's preview is decoded in parallel and looked at (detector, then eye) one at a time.
pub fn load_samples(dir: &Path, threads: usize, models: Option<&Mutex<Models>>) -> Result<Vec<Sample>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("listing {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| RAW_EXTENSIONS.contains(&e.to_ascii_uppercase().as_str()))
        })
        .collect();
    paths.sort();
    let chunk = paths.len().div_ceil(threads.max(1)).max(1);
    let mut out: Vec<Sample> = std::thread::scope(|s| {
        let handles: Vec<_> = paths
            .chunks(chunk)
            .map(|part| s.spawn(move || part.iter().filter_map(|p| load_one(p, models)).collect::<Vec<_>>()))
            .collect();
        handles.into_iter().flat_map(|h| h.join().expect("a decode thread panicked")).collect()
    });
    out.sort_by(|a, b| a.file.cmp(&b.file));
    if let Some(m) = models {
        name_bursts(dir, &mut out, &mut m.lock().unwrap());
    }
    Ok(out)
}

/// Names the species burst by burst as the app does once a burst is measured
/// (`species::to_name`): the largest subjects first, the rest only when they disagree.
fn name_bursts(dir: &Path, samples: &mut [Sample], models: &mut Models) {
    if models.species.is_none() {
        return;
    }
    for g in groups(samples) {
        let mut tried = vec![];
        loop {
            let facts: Vec<Option<&Facts>> = g.iter().map(|&i| samples[i].facts.as_ref()).collect();
            let next = to_name(&facts, &tried);
            if next.is_empty() {
                break;
            }
            for k in next {
                let s = &mut samples[g[k]];
                let f = s.facts.as_mut().expect("to_name picks frames with facts");
                let named = match (&f.subject, f.aspect) {
                    (Some(sub), Some(aspect)) => models.name(&dir.join(&s.file), sub.bbox, aspect).ok(),
                    _ => None,
                };
                match named {
                    Some(n) => {
                        s.species_ms = Some(n.ms);
                        n.into_facts(f);
                    }
                    None => tried.push(k),
                }
            }
        }
    }
}

fn load_one(path: &Path, models: Option<&Mutex<Models>>) -> Option<Sample> {
    let file = path.file_name()?.to_str()?.to_string();
    let label = parse_label(&file)?;
    let head = pickadee_raw::read_prefix(path, pickadee_raw::HEAD_LEN).ok()?;
    let meta = pickadee_raw::read_metadata(&head).ok();
    let af = meta.as_ref().and_then(|m| m.af_point).map(|a| a.fraction());
    let img = std::fs::read(path).ok().and_then(|bytes| pickadee_raw::decode(&bytes).ok()).map(|i| i.cropped());
    // The raw and the preview are decoded outside the lock; the lock is held only to look.
    // The species is named afterwards, burst by burst (`name_bursts`).
    let aspect = img.as_ref().map(|img| img.width as f64 / img.height as f64);
    let look = match (models, &img) {
        (Some(m), Some(img)) => crate::preview::detection_image(path, img.width, img.height)
            .ok()
            .map(|pic| m.lock().unwrap().look(&pic, af, img.width as f64 / img.height as f64, img.orientation, false))
            .unwrap_or_default(),
        _ => Look::default(),
    };
    let found = look.found.as_ref().map(|(n, d)| (n.as_str(), d.as_slice()));
    let eye = look.eye_model.as_deref().map(|m| (m, look.head.as_ref()));
    let facts =
        img.as_ref().and_then(|img| facts(img, af, found, eye, None)).map(|f| Facts {
            aspect,
            iso: meta.as_ref().and_then(|m| m.iso),
            ..with_look(f, &look)
        });
    Some(Sample {
        detect_ms: look.detect_ms,
        eye_ms: look.eye_ms,
        species_ms: look.species_ms,
        number: frame_number(&label.original),
        captured_ms: meta.as_ref().and_then(|m| m.capture).map(|c| c.epoch_ms()),
        focal_mm: meta.as_ref().and_then(|m| m.focal_mm),
        iso: meta.as_ref().and_then(|m| m.iso),
        file,
        label,
        facts,
    })
}

type Measure = (&'static str, fn(&Facts) -> Option<f64>);
const MEASURES: [Measure; 9] = [
    ("lap_af", |f| Some(f.lap_af)),
    ("lap_af_smooth", |f| Some(f.lap_af_smooth)),
    ("ten_af", |f| Some(f.ten_af)),
    ("lap_full", |f| Some(f.lap_full)),
    ("lap_subject", |f| f.lap_subject),
    ("subject_vs_background", |f| match (f.lap_subject, f.lap_background) {
        (Some(s), Some(b)) if b > 0.0 => Some(s / b),
        _ => None,
    }),
    ("lap_eye", |f| f.lap_eye),
    ("eye_vs_subject", |f| match (f.lap_eye, f.lap_subject) {
        (Some(e), Some(s)) if s > 0.0 => Some(e / s),
        _ => None,
    }),
    ("frame_detail", crate::suggest::frame_detail),
];

fn is_technical(label: &Label) -> bool {
    !label.is_keeper() && label.reasons.iter().any(|r| TECHNICAL.contains(&r.as_str()))
}

/// The samples grouped into bursts with the catalog's rule, singles included, in capture order.
fn groups(samples: &[Sample]) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..samples.len()).collect();
    // Frames without a number can't join a burst, so they go last instead of sitting between
    // two frames of a burst taken at the same instant.
    order.sort_by_key(|&i| {
        let s = &samples[i];
        (s.number.is_none(), s.captured_ms.is_none(), s.captured_ms, s.number)
    });
    let frames: Vec<bursts::Frame> = order
        .iter()
        .map(|&i| bursts::Frame {
            number: samples[i].number,
            captured_ms: samples[i].captured_ms,
            focal_mm: samples[i].focal_mm,
        })
        .collect();
    group(&frames).into_iter().map(|g| g.into_iter().map(|k| order[k]).collect()).collect()
}

/// Each sample's frame within its burst (None without facts).
fn sample_frames<'a>(samples: &'a [Sample], groups: &[Vec<usize>]) -> Vec<Option<Frame<'a>>> {
    let mut out = vec![None; samples.len()];
    for g in groups {
        let facts: Vec<Option<&Facts>> = g.iter().map(|&i| samples[i].facts.as_ref()).collect();
        for (k, f) in suggest::frames(&facts).into_iter().enumerate() {
            out[g[k]] = f;
        }
    }
    out
}

/// Thresholds from every keeper with facts (`pickadee-cli eval --calibrate`).
pub fn calibrate_samples(samples: &[Sample], source: String) -> Thresholds {
    let frames = sample_frames(samples, &groups(samples));
    let keepers: Vec<Frame> =
        frames.iter().zip(samples).filter(|(_, s)| s.label.is_keeper()).filter_map(|(f, _)| *f).collect();
    suggest::calibrate(&keepers, source)
}

/// Each burst's assessments, by sample.
fn assess_groups(samples: &[Sample], groups: &[Vec<usize>], t: &Thresholds) -> Vec<Option<Assessment>> {
    let mut out = vec![None; samples.len()];
    for g in groups {
        let facts: Vec<Option<&Facts>> = g.iter().map(|&i| samples[i].facts.as_ref()).collect();
        for (k, a) in suggest::assess_burst(&facts, t).into_iter().enumerate() {
            out[g[k]] = a;
        }
    }
    out
}

/// A check rejects the frame: its suggestion is Reject with a reason other than `not-picked`.
/// The keeper gate (spec §11.1) covers the objective checks only; `not-picked` is a ranking the
/// user confirms burst by burst.
fn check_rejects(a: &Assessment) -> bool {
    a.suggestion.verdict == Verdict::Reject && a.suggestion.reasons.iter().any(|r| r != suggest::NOT_PICKED)
}

/// The suggestions scored against the labels and the keeper gate; None when no detector ran.
pub fn suggestion_score(samples: &[Sample], t: &Thresholds) -> Option<SuggestionScore> {
    score_suggestions(samples, t).map(|(s, _)| s)
}

/// The suggestions' score and the piles', from one assessment of every burst; None when no
/// detector ran.
fn score_suggestions(samples: &[Sample], t: &Thresholds) -> Option<(SuggestionScore, PileScore)> {
    if !samples.iter().any(|s| s.facts.as_ref().is_some_and(|f| f.detector.is_some())) {
        return None;
    }
    let groups = groups(samples);
    let assessed = assess_groups(samples, &groups, t);
    let verdict = |i: usize| assessed[i].as_ref().map(|a| a.suggestion.verdict);
    let keepers: Vec<usize> =
        (0..samples.len()).filter(|&i| samples[i].label.is_keeper() && assessed[i].is_some()).collect();
    let count = |of: &[usize], v: Verdict| of.iter().filter(|&&i| verdict(i) == Some(v)).count();
    let all: Vec<usize> = (0..samples.len()).collect();

    // Leave-one-out: each keeper judged by thresholds calibrated on the other keepers.
    let frames = sample_frames(samples, &groups);
    let keeper_frames: Vec<(usize, Frame)> = frames
        .iter()
        .enumerate()
        .filter(|(i, _)| samples[*i].label.is_keeper())
        .filter_map(|(i, f)| Some((i, (*f)?)))
        .collect();
    let keepers_rejected_loo = keepers
        .iter()
        .filter(|&&i| {
            let others: Vec<Frame> = keeper_frames.iter().filter(|(j, _)| *j != i).map(|(_, f)| *f).collect();
            let t = suggest::calibrate(&others, String::new());
            let Some(g) = groups.iter().find(|g| g.contains(&i)) else { return false };
            let facts: Vec<Option<&Facts>> = g.iter().map(|&j| samples[j].facts.as_ref()).collect();
            let k = g.iter().position(|&j| j == i).unwrap_or_default();
            suggest::assess_burst(&facts, &t)[k].as_ref().is_some_and(check_rejects)
        })
        .count();

    let by_reason = REASONS_SUGGESTED
        .iter()
        .map(|&reason| {
            let with: Vec<usize> = (0..samples.len())
                .filter(|&i| !samples[i].label.is_keeper() && samples[i].label.reasons.iter().any(|r| r == reason))
                .filter(|&i| assessed[i].is_some())
                .collect();
            let rejected = with.iter().filter(|&&i| assessed[i].as_ref().is_some_and(check_rejects)).count();
            let right = with
                .iter()
                .filter(|&&i| {
                    assessed[i].as_ref().is_some_and(|a| {
                        a.suggestion.verdict == Verdict::Reject && a.suggestion.reasons.iter().any(|r| r == reason)
                    })
                })
                .count();
            (reason.to_string(), with.len(), rejected, right)
        })
        .collect();

    let p = piles(samples, &groups, &assessed);
    let s = SuggestionScore {
        thresholds: t.source.clone(),
        frames: assessed.iter().flatten().count(),
        keepers: keepers.len(),
        keepers_rejected: keepers.iter().filter(|&&i| assessed[i].as_ref().is_some_and(check_rejects)).count(),
        keepers_rejected_loo,
        keepers_unsure: count(&keepers, Verdict::Unsure),
        unsure: count(&all, Verdict::Unsure),
        by_reason,
        top1: if p.bursts == 0 { 0.0 } else { p.pick as f64 / p.bursts as f64 },
    };
    Some((s, p))
}

/// The pile score of `groups`, assessed as `assessed`.
fn piles(samples: &[Sample], groups: &[Vec<usize>], assessed: &[Option<Assessment>]) -> PileScore {
    let mut out = PileScore::default();
    let ranked = |g: &[usize]| g.iter().filter(|&&i| assessed[i].as_ref().is_some_and(|a| a.rank.is_some())).count();
    for g in groups.iter().filter(|g| ranked(g) >= 2 && g.iter().any(|&i| samples[i].label.is_keeper())) {
        let in_keep = |i: &usize| assessed[*i].as_ref().is_some_and(|a| a.pile == suggest::Pile::Keep);
        let (keepers, rejects): (Vec<usize>, Vec<usize>) = g.iter().partition(|&&i| samples[i].label.is_keeper());
        out.bursts += 1;
        if keepers.iter().any(|&i| assessed[i].as_ref().is_some_and(|a| a.pick)) {
            out.pick += 1;
        }
        out.keepers += keepers.len();
        out.keepers_kept += keepers.iter().filter(|i| in_keep(i)).count();
        out.rejects += rejects.len();
        out.rejects_kept += rejects.iter().filter(|i| in_keep(i)).count();
    }
    out
}

/// Over the bursts with a keeper that the engine puts in order, whether its pick is a keeper and
/// which frames it leaves in the Keep pile.
pub fn pile_score(samples: &[Sample], t: &Thresholds) -> PileScore {
    let groups = groups(samples);
    piles(samples, &groups, &assess_groups(samples, &groups, t))
}

/// The report; species accuracy needs `labels` (the species labels file).
pub fn evaluate(samples: &[Sample], t: &Thresholds, labels: Option<&HashMap<String, SpeciesLabel>>) -> Report {
    let groups = groups(samples);
    let bursts: Vec<&Vec<usize>> = groups.iter().filter(|g| g.len() >= 2).collect();
    let singles: Vec<usize> = groups.iter().filter(|g| g.len() == 1).map(|g| g[0]).collect();
    let with_keeper: Vec<&&Vec<usize>> =
        bursts.iter().filter(|b| b.iter().any(|&i| samples[i].label.is_keeper())).collect();
    let top1_chance = if with_keeper.is_empty() {
        0.0
    } else {
        with_keeper
            .iter()
            .map(|b| b.iter().filter(|&&i| samples[i].label.is_keeper()).count() as f64 / b.len() as f64)
            .sum::<f64>()
            / with_keeper.len() as f64
    };

    let measures = MEASURES
        .iter()
        .map(|(name, get)| {
            let (mut keeper_ratios, mut technical_ratios, mut technical_labels) = (vec![], vec![], vec![]);
            let mut top1_hits = 0;
            for b in &bursts {
                let values: Vec<Option<f64>> = b.iter().map(|&i| samples[i].facts.as_ref().and_then(get)).collect();
                let best = values.iter().flatten().cloned().fold(0.0, f64::max);
                if best <= 0.0 {
                    continue;
                }
                for (k, &i) in b.iter().enumerate() {
                    let Some(v) = values[k] else { continue };
                    let ratio = v / best;
                    if samples[i].label.is_keeper() {
                        keeper_ratios.push(ratio);
                    } else if is_technical(&samples[i].label) {
                        technical_ratios.push(ratio);
                        technical_labels.push(&samples[i].label);
                    }
                }
                let sharpest =
                    b.iter().zip(&values).filter_map(|(&i, v)| v.map(|v| (i, v))).max_by(|a, c| a.1.total_cmp(&c.1));
                if b.iter().any(|&i| samples[i].label.is_keeper())
                    && sharpest.is_some_and(|(i, _)| samples[i].label.is_keeper())
                {
                    top1_hits += 1;
                }
            }
            let threshold = safe_threshold(&keeper_ratios, 0);
            let caught_n = threshold.map_or(0, |t| caught(&technical_ratios, t));
            let caught_by_reason = TECHNICAL
                .iter()
                .map(|reason| {
                    let of_reason: Vec<f64> = technical_ratios
                        .iter()
                        .zip(&technical_labels)
                        .filter(|(_, l)| l.reasons.iter().any(|r| r == reason))
                        .map(|(v, _)| *v)
                        .collect();
                    (reason.to_string(), threshold.map_or(0, |t| caught(&of_reason, t)), of_reason.len())
                })
                .collect();
            let single_keepers: Vec<f64> = singles
                .iter()
                .filter(|&&i| samples[i].label.is_keeper())
                .filter_map(|&i| samples[i].facts.as_ref().and_then(get))
                .collect();
            let single_technical: Vec<f64> = singles
                .iter()
                .filter(|&&i| is_technical(&samples[i].label))
                .filter_map(|&i| samples[i].facts.as_ref().and_then(get))
                .collect();
            MeasureScore {
                name: name.to_string(),
                auc: auc(&keeper_ratios, &technical_ratios),
                safe_threshold: threshold,
                caught: caught_n,
                technical_rejects: technical_ratios.len(),
                caught_by_reason,
                top1_keeper: if with_keeper.is_empty() { 0.0 } else { top1_hits as f64 / with_keeper.len() as f64 },
                singles_auc: auc(&single_keepers, &single_technical),
            }
        })
        .collect();

    let (suggestions, piles) = score_suggestions(samples, t).unzip();
    Report {
        suggestions,
        piles,
        photos: samples.len(),
        decoded: samples.iter().filter(|s| s.facts.is_some()).count(),
        keepers: samples.iter().filter(|s| s.label.is_keeper()).count(),
        bursts: bursts.len(),
        singles: singles.len(),
        top1_chance,
        measures,
        detection: detection_score(samples),
        eyes: eye_score(samples),
        species: labels.and_then(|l| species_score(samples, l, t)),
    }
}

/// The median; 0 when empty, the mean of the middle two for an even count.
fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    match v.len() {
        0 => 0.0,
        n if n % 2 == 1 => v[n / 2],
        n => (v[n / 2 - 1] + v[n / 2]) / 2.0,
    }
}

/// How the detector did on the labels, over the samples it ran on; None when it ran on none.
fn detection_score(samples: &[Sample]) -> Option<DetectionScore> {
    let ran: Vec<(&Sample, &Facts)> =
        samples.iter().filter_map(|s| s.facts.as_ref().filter(|f| f.detector.is_some()).map(|f| (s, f))).collect();
    let detector = ran.first()?.1.detector.clone()?;
    let has = |s: &Sample, reason: &str| s.label.reasons.iter().any(|x| x == reason);
    let count = |keep: &dyn Fn(&Sample, &Facts) -> bool| ran.iter().filter(|(s, f)| keep(s, f)).count();
    let median_ms = median(&mut ran.iter().filter_map(|(s, _)| s.detect_ms).collect::<Vec<f64>>());
    Some(DetectionScore {
        detector,
        keepers: count(&|s, _| s.label.is_keeper()),
        keepers_found: count(&|s, f| s.label.is_keeper() && f.subject.is_some()),
        keepers_on_af: count(&|s, f| s.label.is_keeper() && f.subject.as_ref().is_some_and(|x| x.rule == Rule::Af)),
        no_subject: count(&|s, _| has(s, "no-subject")),
        no_subject_found: count(&|s, f| has(s, "no-subject") && f.subject.is_some()),
        cut_off: count(&|s, _| has(s, "cut-off")),
        cut_off_at_edge: count(&|s, f| has(s, "cut-off") && f.subject.is_some() && !f.edges.is_empty()),
        keepers_at_edge: count(&|s, f| s.label.is_keeper() && f.subject.is_some() && !f.edges.is_empty()),
        median_ms,
    })
}

/// How the eye models did on the labels, over the samples the detector ran on; None when no eye
/// model found a head.
fn eye_score(samples: &[Sample]) -> Option<EyeScore> {
    let ran: Vec<(&Sample, &Facts)> =
        samples.iter().filter_map(|s| s.facts.as_ref().filter(|f| f.detector.is_some()).map(|f| (s, f))).collect();
    let mut models: Vec<String> = ran.iter().filter_map(|(_, f)| f.head.as_ref().map(|h| h.model.clone())).collect();
    models.sort();
    models.dedup();
    if models.is_empty() {
        return None;
    }
    let taken = |f: &Facts| f.subject.as_ref().is_some_and(|s| s.class == "bird");
    let soft_eye = |s: &Sample| s.label.reasons.iter().any(|r| r == "soft-eye");
    let count = |keep: &dyn Fn(&Sample, &Facts) -> bool| ran.iter().filter(|(s, f)| keep(s, f)).count();
    Some(EyeScore {
        models,
        keepers: count(&|s, f| s.label.is_keeper() && taken(f)),
        keepers_eye: count(&|s, f| s.label.is_keeper() && taken(f) && f.eye.is_some()),
        keepers_both: count(&|s, f| s.label.is_keeper() && taken(f) && f.eyes_seen >= 2),
        soft_eye: count(&|s, _| soft_eye(s)),
        soft_eye_seen: count(&|s, f| soft_eye(s) && f.eye.is_some()),
        median_ms: median(&mut ran.iter().filter_map(|(s, _)| s.eye_ms).collect::<Vec<f64>>()),
    })
}

pub fn markdown(r: &Report) -> String {
    let f = |v: Option<f64>| v.map_or("–".to_string(), |v| format!("{v:.3}"));
    let mut s = format!(
        "# Eval\n\n{} photos ({} decoded), {} keepers; {} bursts of 2+ frames, {} singles. Top-1 by chance: {:.2}.\n\n\
         | Measure | AUC (bursts) | Safe threshold | Caught | soft | missed-focus | soft-eye | Top-1 keeper | AUC (singles) |\n\
         |---|---|---|---|---|---|---|---|---|\n",
        r.photos, r.decoded, r.keepers, r.bursts, r.singles, r.top1_chance
    );
    for m in &r.measures {
        let by = |reason: &str| {
            m.caught_by_reason
                .iter()
                .find(|(n, _, _)| n == reason)
                .map_or("–".to_string(), |(_, c, t)| format!("{c}/{t}"))
        };
        s += &format!(
            "| {} | {} | {} | {}/{} | {} | {} | {} | {:.2} | {} |\n",
            m.name,
            f(m.auc),
            f(m.safe_threshold),
            m.caught,
            m.technical_rejects,
            by("soft"),
            by("missed-focus"),
            by("soft-eye"),
            m.top1_keeper,
            f(m.singles_auc)
        );
    }
    if let Some(d) = &r.detection {
        s += &format!(
            "\n## Detector `{}`\n\n| Keepers with an animal | AF point on it | no-subject with an animal | cut-off at an edge | keepers at an edge | ms per photo |\n|---|---|---|---|---|---|\n| {}/{} | {}/{} | {}/{} | {}/{} | {}/{} | {:.0} |\n",
            d.detector,
            d.keepers_found,
            d.keepers,
            d.keepers_on_af,
            d.keepers,
            d.no_subject_found,
            d.no_subject,
            d.cut_off_at_edge,
            d.cut_off,
            d.keepers_at_edge,
            d.keepers,
            d.median_ms
        );
    }
    if let Some(e) = &r.eyes {
        s += &format!(
            "\n## Eyes ({})\n\n| Keepers with an eye seen | both eyes | soft-eye with an eye seen | ms per photo |\n|---|---|---|---|\n| {}/{} | {}/{} | {}/{} | {:.0} |\n",
            e.models.iter().map(|m| format!("`{m}`")).collect::<Vec<_>>().join(", "),
            e.keepers_eye,
            e.keepers,
            e.keepers_both,
            e.keepers,
            e.soft_eye_seen,
            e.soft_eye,
            e.median_ms
        );
    }
    if let Some(g) = &r.suggestions {
        s += &format!(
            "\n## Suggestions ({})\n\nThe keeper gate counts the checks' rejects only, never `not-picked`.\n\n| Keepers a check rejects | leave-one-out | keepers Unsure | Unsure (all) | pick (4★) is a keeper |\n|---|---|---|---|---|\n| {}/{} | {}/{} | {}/{} | {}/{} | {:.2} |\n\n| Reason | Rejects | a check rejects | for that reason |\n|---|---|---|---|\n",
            g.thresholds,
            g.keepers_rejected,
            g.keepers,
            g.keepers_rejected_loo,
            g.keepers,
            g.keepers_unsure,
            g.keepers,
            g.unsure,
            g.frames,
            g.top1
        );
        for (reason, n, rejected, right) in &g.by_reason {
            s += &format!("| {reason} | {n} | {rejected} | {right} |\n");
        }
    }
    if let Some(p) = &r.piles {
        s += &format!(
            "\n## Piles\n\nBursts with a keeper that the engine puts in order (2+ frames with facts, 1+ measured). Every frame no check rejects stays in the Keep pile. Reported, not a gate.\n\n| Bursts with a keeper | a keeper is the pick | Keepers | in the Keep pile | Rejects | in the Keep pile |\n|---|---|---|---|---|---|\n| {} | {} | {} | {} | {} | {} |\n",
            p.bursts, p.pick, p.keepers, p.keepers_kept, p.rejects, p.rejects_kept
        );
    }
    if let Some(sp) = &r.species {
        s += &format!(
            "\n## Species (`{}`)\n\nRight at the label's rank. The model looks at {} of the {} photos with a subject (per burst, `species::to_name`); photo top-1 and top-3 are over the labelled photos it looked at.\n\n| Labelled | burst top-1 | looked at | photo top-1 | photo top-3 | ms per look |\n|---|---|---|---|---|---|\n| {} | {} | {} | {} | {} | {:.0} |\n\n| Rank | burst top-1 right | labelled |\n|---|---|---|\n",
            sp.model,
            sp.looked,
            sp.photos,
            sp.labelled,
            sp.burst_top1,
            sp.labelled_looked,
            sp.photo_top1,
            sp.photo_top3,
            sp.median_ms
        );
        for (rank, right, n) in &sp.by_rank {
            s += &format!("| {rank} | {right} | {n} |\n");
        }
        s += &format!(
            "\nLine: {}; confident: {}, right: {}. Bursts and singles named by themselves: {} of {}.\n",
            sp.species_min.map_or("none".to_string(), |v| format!("{v:.3}")),
            sp.confident,
            sp.confident_right,
            sp.groups_confident,
            sp.groups
        );
        if !sp.misses.is_empty() {
            s += "\n| Miss | label | burst guess | p |\n|---|---|---|---|\n";
            for (file, label, guess, p) in &sp.misses {
                s += &format!("| {file} | {label} | {guess} | {p:.2} |\n");
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::labels::parse_label;
    use crate::subject::{Rule, Subject};

    fn sample(name: &str, number: u32, ms: i64, lap: f64) -> Sample {
        Sample {
            file: name.into(),
            label: parse_label(name).unwrap(),
            number: Some(number),
            captured_ms: Some(ms),
            focal_mm: Some(600.0),
            iso: Some(800),
            detect_ms: None,
            eye_ms: None,
            species_ms: None,
            facts: Some(Facts {
                af_used: true,
                lap_af: lap,
                lap_af_smooth: lap,
                ten_af: lap,
                lap_full: lap,
                ..Facts::default()
            }),
        }
    }

    #[test]
    fn scores_measures_within_bursts() {
        let samples = vec![
            sample("best__DSC1.ARW", 1, 0, 10.0),
            sample("reject__soft__DSC2.ARW", 2, 100, 2.0),
            sample("keep__DSC3.ARW", 3, 200, 8.0),
            sample("reject__not-picked__DSC4.ARW", 4, 300, 9.0),
            sample("keep__DSC9.ARW", 9, 60_000, 5.0), // a single
        ];
        let report = evaluate(&samples, &Thresholds::builtin(), None);
        assert_eq!((report.photos, report.bursts, report.singles), (5, 1, 1));
        let lap = report.measures.iter().find(|m| m.name == "lap_af").unwrap();
        assert_eq!(lap.auc, Some(1.0), "keepers (1.0, 0.8) beat the soft reject (0.2)");
        assert_eq!(lap.safe_threshold, Some(0.8));
        assert_eq!(lap.caught, 1);
        assert_eq!(lap.technical_rejects, 1);
        assert_eq!(lap.top1_keeper, 1.0, "the sharpest frame (DSC1) is a keeper");
        assert!((report.top1_chance - 0.5).abs() < 1e-9, "2 keepers of 4 frames");
        assert!(markdown(&report).contains("lap_af"));
    }

    #[test]
    fn a_frame_without_a_number_never_splits_a_burst() {
        // A renamed copy taken at the same instant as DSC2 (samples has one such duplicate).
        let copy = Sample { number: None, ..sample("keep__1779513063387.ARW", 0, 100, 5.0) };
        let samples = vec![
            sample("best__DSC1.ARW", 1, 0, 10.0),
            copy,
            sample("keep__DSC2.ARW", 2, 100, 8.0),
            sample("reject__not-picked__DSC3.ARW", 3, 200, 9.0),
        ];
        let report = evaluate(&samples, &Thresholds::builtin(), None);
        assert_eq!((report.bursts, report.singles), (1, 1), "DSC1–3 stay one burst; the copy is a single");
    }

    #[test]
    fn scores_the_detector_on_labels() {
        let with = |name: &str, subject: Option<[f64; 4]>, rule: Rule, edges: &[&str]| {
            let mut s = sample(name, 0, 0, 1.0);
            let f = s.facts.as_mut().unwrap();
            f.detector = Some("det".into());
            f.subject = subject.map(|bbox| Subject { bbox, score: 0.9, class: "bird".into(), rule });
            f.animals = usize::from(subject.is_some());
            f.edges = edges.iter().map(|e| e.to_string()).collect();
            s.detect_ms = Some(20.0);
            s
        };
        let b = [0.1, 0.1, 0.5, 0.5];
        let samples = vec![
            with("keep__A1.ARW", Some(b), Rule::Af, &[]),
            with("keep__A2.ARW", Some(b), Rule::Mismatch, &["left"]),
            with("best__A3.ARW", None, Rule::Af, &[]),
            with("reject__no-subject__A4.ARW", None, Rule::Af, &[]),
            with("reject__cut-off__A5.ARW", Some(b), Rule::Af, &["top"]),
        ];
        let d = evaluate(&samples, &Thresholds::builtin(), None).detection.unwrap();
        assert_eq!(d.detector, "det");
        assert_eq!((d.keepers_found, d.keepers, d.keepers_on_af), (2, 3, 1));
        assert_eq!((d.no_subject_found, d.no_subject), (0, 1));
        assert_eq!((d.cut_off_at_edge, d.cut_off, d.keepers_at_edge), (1, 1, 1));
        assert_eq!(d.median_ms, 20.0);
        assert!(markdown(&evaluate(&samples, &Thresholds::builtin(), None)).contains("Detector `det`"));
    }

    #[test]
    fn scores_the_eyes_on_labels() {
        use crate::eye::{Head, Keypoint};
        let with = |name: &str, eye: Option<(f64, f64)>, seen: usize, lap_eye: f64| {
            let mut s = sample(name, 0, 0, 1.0);
            let f = s.facts.as_mut().unwrap();
            f.detector = Some("det".into());
            f.subject = Some(Subject { bbox: [0.1, 0.1, 0.5, 0.5], score: 0.9, class: "bird".into(), rule: Rule::Af });
            f.lap_subject = Some(2.0);
            f.head = Some(Head {
                model: "bird-eyes".into(),
                keypoints: vec![Keypoint { name: "left_eye".into(), x: 0.2, y: 0.2, conf: 0.9 }],
                eye_r: None,
            });
            f.eye = eye;
            f.eyes_seen = seen;
            f.lap_eye = eye.map(|_| lap_eye);
            s.eye_ms = Some(10.0);
            s
        };
        let samples = vec![
            with("keep__E1.ARW", Some((0.2, 0.2)), 1, 4.0),
            with("best__E2.ARW", Some((0.2, 0.2)), 2, 3.0),
            with("keep__E3.ARW", None, 0, 0.0),
            with("reject__soft-eye__E4.ARW", Some((0.2, 0.2)), 2, 1.0),
            with("reject__soft-eye__E5.ARW", None, 0, 0.0),
        ];
        let r = evaluate(&samples, &Thresholds::builtin(), None);
        let e = r.eyes.clone().unwrap();
        assert_eq!(e.models, vec!["bird-eyes".to_string()]);
        assert_eq!((e.keepers_eye, e.keepers, e.keepers_both), (2, 3, 1));
        assert_eq!((e.soft_eye_seen, e.soft_eye), (1, 2));
        assert_eq!(e.median_ms, 10.0);
        let names: Vec<&str> = r.measures.iter().map(|m| m.name.as_str()).collect();
        assert!(names.contains(&"lap_eye") && names.contains(&"eye_vs_subject"));
        let md = markdown(&r);
        assert!(md.contains("## Eyes") && md.contains("2/3"));
    }

    #[test]
    fn scores_suggestions_against_the_gate() {
        use crate::suggest::{Threshold, Thresholds};
        let with = |name: &str, number: u32, ms: i64, lap: f64, subject: bool| {
            let mut s = sample(name, number, ms, lap);
            let f = s.facts.as_mut().unwrap();
            f.detector = Some("det".into());
            f.subject = subject.then(|| Subject {
                bbox: [0.2, 0.2, 0.6, 0.6],
                score: 0.9,
                class: "bird".into(),
                rule: Rule::Af,
            });
            f.lap_subject = subject.then_some(lap);
            s
        };
        let samples = vec![
            with("best__B1.ARW", 1, 0, 10.0, true),
            with("reject__not-picked__B2.ARW", 2, 100, 9.0, true),
            with("keep__B3.ARW", 3, 200, 6.0, true),
            with("reject__no-subject__S1.ARW", 0, 90_000, 1.0, false),
        ];
        let t = Thresholds {
            source: "test".into(),
            checks: vec![Threshold { check: "subject_found".into(), reject_below: 0.9, unsure_below: 1.0, keepers: 2 }],
            species_min: None,
            choice: Default::default(),
        };
        let s = suggestion_score(&samples, &t).unwrap();
        assert_eq!((s.keepers, s.keepers_rejected, s.frames), (2, 0, 4));
        let ns = s.by_reason.iter().find(|r| r.0 == "no-subject").unwrap();
        assert_eq!((ns.1, ns.2, ns.3), (1, 1, 1), "one no-subject reject, suggested reject, for that reason");
        assert_eq!(s.top1, 1.0, "the pick (B1, 4★) is a keeper");
        let c = calibrate_samples(&samples, "test".into());
        assert!(c.checks.iter().any(|x| x.check == "subject_found"));
    }

    #[test]
    fn the_piles_say_whether_a_keeper_is_the_pick_and_what_stays_in_keep() {
        let with = |name: &str, number: u32, ms: i64, lap: f64| {
            let mut s = sample(name, number, ms, lap);
            let f = s.facts.as_mut().unwrap();
            f.detector = Some("det".into());
            f.subject = Some(Subject { bbox: [0.2, 0.2, 0.6, 0.6], score: 0.9, class: "bird".into(), rule: Rule::Af });
            f.lap_subject = Some(lap);
            s
        };
        let mut samples = vec![
            // The keeper is the second sharpest: not the pick, but it stays in the Keep pile.
            with("keep__P1.ARW", 1, 0, 8.0),
            with("reject__not-picked__P2.ARW", 2, 100, 10.0),
            with("reject__not-picked__P3.ARW", 3, 200, 6.0),
            // A burst without a keeper isn't scored.
            with("reject__not-picked__Q1.ARW", 10, 90_000, 5.0),
            with("reject__soft__Q2.ARW", 11, 90_100, 2.0),
        ];
        let t = Thresholds { source: "test".into(), checks: vec![], species_min: None, choice: Default::default() };
        let s = suggestion_score(&samples, &t).unwrap();
        assert_eq!(
            (s.keepers, s.keepers_rejected, s.keepers_rejected_loo, s.keepers_unsure),
            (1, 0, 0, 0),
            "not the pick, and no check's reject"
        );
        assert_eq!(s.top1, 0.0, "the pick (P2) isn't the keeper");
        let soft = s.by_reason.iter().find(|r| r.0 == "soft").unwrap();
        assert_eq!((soft.1, soft.2, soft.3), (1, 0, 0), "no check caught Q2");
        assert!(s.by_reason.iter().all(|r| r.0 != "not-picked"));
        let one = PileScore { bursts: 1, pick: 0, keepers: 1, keepers_kept: 1, rejects: 2, rejects_kept: 2 };
        assert_eq!(pile_score(&samples, &t), one);

        // A burst whose keeper is the pick, and one whose keeper is fourth.
        samples.extend([
            with("best__R1.ARW", 20, 200_000, 9.0),
            with("reject__not-picked__R2.ARW", 21, 200_100, 4.0),
            with("reject__not-picked__S1.ARW", 30, 300_000, 10.0),
            with("reject__not-picked__S2.ARW", 31, 300_100, 9.0),
            with("reject__not-picked__S3.ARW", 32, 300_200, 8.0),
            with("keep__S4.ARW", 33, 300_300, 7.0),
            // Two frames, one without facts: no order, so not scored.
            with("keep__U1.ARW", 40, 400_000, 8.0),
            Sample { facts: None, ..with("reject__not-picked__U2.ARW", 41, 400_100, 9.0) },
        ]);
        let three = PileScore { bursts: 3, pick: 1, keepers: 3, keepers_kept: 3, rejects: 6, rejects_kept: 6 };
        assert_eq!(pile_score(&samples, &t), three);
        let r = evaluate(&samples, &t, None);
        assert_eq!(r.piles, Some(three));
        assert!((r.suggestions.unwrap().top1 - 1.0 / 3.0).abs() < 1e-9, "the same bursts: one pick is a keeper");
        let md = markdown(&evaluate(&samples, &t, None));
        assert!(md.contains("## Piles") && md.contains("| 3 | 1 | 3 | 3 | 6 | 6 |"), "{md}");
        // Without a detector there's no order to score.
        let plain = vec![sample("keep__T1.ARW", 1, 0, 8.0), sample("reject__not-picked__T2.ARW", 2, 100, 9.0)];
        assert_eq!(evaluate(&plain, &t, None).piles, None);
    }

    #[test]
    fn reads_the_species_labels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("labels.csv");
        std::fs::write(
            &path,
            "file,rank,taxon,note\nkeep__A.ARW,genus,Milvus,kite, in flight\nbest__B.ARW, species ,Milvus migrans,\nkeep__C.ARW,family,Ardeidae\n",
        )
        .unwrap();
        let labels = read_species_labels(&path).unwrap();
        assert_eq!(labels.len(), 3);
        assert_eq!(labels["keep__A.ARW"], SpeciesLabel { rank: "genus".into(), taxon: "Milvus".into() });
        assert_eq!(labels["best__B.ARW"], SpeciesLabel { rank: "species".into(), taxon: "Milvus migrans".into() });
        assert_eq!(labels["keep__C.ARW"].taxon, "Ardeidae");
        assert!(read_species_labels(&dir.path().join("none.csv")).is_err());
    }

    fn guess(name: &str, scientific: &str, p: f64) -> Guess {
        Guess {
            name: name.into(),
            scientific: scientific.into(),
            family: if scientific.starts_with("Milvus") { "Accipitridae" } else { "Ardeidae" }.into(),
            order: "Order".into(),
            class: "Aves".into(),
            p,
            names: None,
        }
    }

    fn named(name: &str, number: u32, ms: i64, species: Vec<Guess>) -> Sample {
        let mut s = sample(name, number, ms, 1.0);
        let f = s.facts.as_mut().unwrap();
        f.species_model = Some("clip".into());
        f.species = species;
        s.species_ms = Some(150.0);
        s
    }

    fn labels_of(rows: &[(&str, &str, &str)]) -> HashMap<String, SpeciesLabel> {
        rows.iter().map(|&(f, r, t)| (f.to_string(), SpeciesLabel { rank: r.into(), taxon: t.into() })).collect()
    }

    #[test]
    fn scores_species_per_photo_and_per_burst() {
        let samples = vec![
            // A burst of two kites: 0.9 and 0.7, so 0.8 over the burst.
            named("keep__A1.ARW", 1, 0, vec![guess("Black kite", "Milvus migrans", 0.9)]),
            named(
                "reject__soft__A2.ARW",
                2,
                100,
                vec![guess("Black kite", "Milvus migrans", 0.7), guess("Red kite", "Milvus milvus", 0.2)],
            ),
            // A single egret named wrong first, right second.
            named(
                "keep__S1.ARW",
                50,
                90_000,
                vec![guess("Chinese egret", "Egretta eulophotes", 0.6), guess("Great Egret", "Ardea alba", 0.3)],
            ),
            // Unlabelled, and labelled without guesses: neither is scored.
            named("keep__U1.ARW", 60, 200_000, vec![guess("Great Egret", "Ardea alba", 0.95)]),
            named("keep__N1.ARW", 70, 300_000, vec![]),
        ];
        let labels = labels_of(&[
            ("keep__A1.ARW", "genus", "Milvus"),
            ("reject__soft__A2.ARW", "genus", "Milvus"),
            ("keep__S1.ARW", "genus", "Ardea"),
            ("keep__N1.ARW", "family", "Ardeidae"),
        ]);
        let t = Thresholds { species_min: Some(0.75), ..Thresholds::builtin() };
        let s = species_score(&samples, &labels, &t).unwrap();
        assert_eq!(s.model, "clip");
        assert_eq!((s.labelled, s.photo_top1, s.photo_top3, s.burst_top1), (3, 2, 3, 2));
        assert_eq!(s.by_rank, vec![("genus".to_string(), 2, 3)]);
        assert_eq!((s.species_min, s.confident, s.confident_right), (Some(0.75), 2, 2));
        assert_eq!((s.groups, s.groups_confident), (3, 2), "the kites and the unlabelled egret");
        assert_eq!(s.misses.len(), 1);
        assert_eq!(
            (s.misses[0].0.as_str(), s.misses[0].1.as_str(), s.misses[0].2.as_str()),
            ("keep__S1.ARW", "genus Ardea", "Chinese egret")
        );
        assert_eq!(s.median_ms, 150.0);
        let md = markdown(&evaluate(&samples, &t, Some(&labels)));
        assert!(md.contains("## Species (`clip`)") && md.contains("confident: 2, right: 2"), "{md}");
        assert!(evaluate(&samples, &t, None).species.is_none());
        assert!(species_score(&samples, &HashMap::new(), &t).is_none());
        // A frame the model didn't look at is scored by its burst's guess, not by its own.
        let mut part = samples.clone();
        let f = part[1].facts.as_mut().unwrap();
        (f.species_model, f.species) = (None, vec![]);
        let s = species_score(&part, &labels, &t).unwrap();
        assert_eq!((s.labelled, s.labelled_looked, s.burst_top1, s.looked), (3, 2, 2, 4));
        assert!(markdown(&evaluate(&part, &t, Some(&labels))).contains("looks at 4 of the 0 photos"));
    }

    #[test]
    fn the_species_line_keeps_its_precision() {
        // Singles at 0.99, 0.98, …: all right but the 13th and 14th (0.87 and 0.86).
        let singles = |n: usize| -> (Vec<Sample>, HashMap<String, SpeciesLabel>) {
            let mut samples = vec![];
            let mut rows = vec![];
            for k in 0..n {
                let file = format!("keep__K{k}.ARW");
                let p = 0.99 - 0.01 * k as f64;
                let g = if k == 12 || k == 13 {
                    guess("Great Egret", "Ardea alba", p)
                } else {
                    guess("Black kite", "Milvus migrans", p)
                };
                samples.push(named(&file, 100 * (k as u32 + 1), 60_000 * k as i64, vec![g]));
                rows.push(file);
            }
            let labels = rows
                .iter()
                .map(|f| (f.clone(), SpeciesLabel { rank: "genus".into(), taxon: "Milvus".into() }))
                .collect();
            (samples, labels)
        };
        let (samples, labels) = singles(14);
        let line = calibrate_species(&samples, &labels).unwrap();
        assert!((line - 0.88).abs() < 1e-9, "12 right at or above 0.88; {line}");
        let (samples, labels) = singles(9);
        assert_eq!(calibrate_species(&samples, &labels), None, "fewer than 10 samples");
        // Ten right singles, then a burst at 0.85 with one frame right and one wrong: the line can't
        // take half the burst.
        let (mut samples, mut labels) = singles(10);
        samples.push(named("keep__T1.ARW", 5000, 5_000_000, vec![guess("Black kite", "Milvus migrans", 0.85)]));
        samples.push(named("reject__soft__T2.ARW", 5001, 5_000_100, vec![guess("Black kite", "Milvus migrans", 0.85)]));
        labels.insert("keep__T1.ARW".into(), SpeciesLabel { rank: "genus".into(), taxon: "Milvus".into() });
        labels.insert("reject__soft__T2.ARW".into(), SpeciesLabel { rank: "genus".into(), taxon: "Ardea".into() });
        let line = calibrate_species(&samples, &labels).unwrap();
        assert!((line - 0.90).abs() < 1e-9, "11 of 12 at 0.85 is below 95%; {line}");
        // All right down to 0.29: the line stops at the floor.
        let (mut low, mut low_labels) = (vec![], HashMap::new());
        for k in 0..12 {
            let file = format!("keep__L{k}.ARW");
            let g = guess("Black kite", "Milvus migrans", 0.40 - 0.01 * k as f64);
            low.push(named(&file, 100 * (k as u32 + 1), 60_000 * k as i64, vec![g]));
            low_labels.insert(file, SpeciesLabel { rank: "genus".into(), taxon: "Milvus".into() });
        }
        assert_eq!(calibrate_species(&low, &low_labels), Some(SPECIES_MIN_FLOOR));
    }
}
