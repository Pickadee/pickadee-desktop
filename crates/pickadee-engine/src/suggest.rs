//! Suggestions (spec §11.4): Keep with 3★, Reject with the reasons whose checks fail, or Unsure
//! when a check comes close. Each check is a measure where lower is worse, tied to a reject
//! reason; true/false checks measure 1 or 0.
//!
//! The measured frames of a burst are then put in order (spec: Cull two piles §3): by the fixed
//! rule (`rule_order`: frames with an eye by their eye against the burst's sharpest eye, then the
//! others by their subject against the burst's sharpest subject), or by the personal ranker once
//! its gate is passed. The other frames with facts, measured by neither eye nor subject (no animal
//! found, say), follow them: the larger subject first, then in capture order. The first frame no
//! check rejects is the pick (Keep pile, 4★, or 5★ when it is the ranker's top frame, leads by its
//! margin and no check doubts it). Every other frame keeps its own verdict, in the Keep pile unless
//! a check rejects it: a burst can hold several keepers.
//!
//! Thresholds come from `pickadee-cli eval --calibrate` (`thresholds.json`, built in). For each check,
//! from the keepers in `samples\`:
//! - reject below `MARGIN` × the lowest keeper value;
//! - unsure below the keeper value at `UNSURE_QUANTILE`, and never below the reject line.
//!
//! So no keeper is ever below a reject line (spec §11.1). A true/false check rejects only if no
//! keeper fails it, and stays Unsure while about 5% of keepers or fewer fail it. A check with no
//! threshold is off; a measure that doesn't apply (no eye, a single frame) abstains.
//!
//! Pickadee Training learns lines from the user's reject reasons
//! and writes them to `thresholds.json` in the data folder: they take the built-in ones' place.
//!
//! A photo measured on the camera's JPEG (`Facts::on_jpeg`) has built-in lines of its own
//! (`thresholds-jpeg.json`): the camera has taken the noise out and sharpened, so a soft part measures
//! far lower against a sharp one than on a raw.
//!
//! On top of these comes what the user chose in Settings (`Choice`): how sharp a frame must
//! be against its burst's sharpest to stay a keep, and to earn each star. Nothing until they do.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::facts::Facts;
use crate::region::Prior;
use crate::species::{Guess, burst_species};
use crate::subject::Rule;

/// A check rejects below this share of the lowest keeper's value.
pub const MARGIN: f64 = 0.9;
/// A check is unsure below the keeper value at this quantile.
pub const UNSURE_QUANTILE: f64 = 0.05;
/// Where `pickadee-cli eval --calibrate` writes the thresholds (this crate's folder).
pub const THRESHOLDS_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/thresholds.json");

/// A frame and what its burst's sharpest frames measured (bursts of two or more frames with
/// facts; None for a single).
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    pub facts: &'a Facts,
    pub best_subject: Option<f64>,
    pub best_eye: Option<f64>,
}

impl<'a> Frame<'a> {
    /// A frame with no burst to compare against.
    pub fn single(facts: &'a Facts) -> Frame<'a> {
        Frame { facts, best_subject: None, best_eye: None }
    }
}

/// One objective check.
pub struct Check {
    pub name: &'static str,
    /// The reject reason it stands for.
    pub reason: &'static str,
    /// Lower is worse; None when it doesn't apply.
    pub measure: fn(&Frame) -> Option<f64>,
    /// The line for the suggestion box, given the measure.
    pub say: fn(f64) -> String,
}

fn ratio(a: f64, b: f64) -> Option<f64> {
    (b > 0.0).then(|| a / b)
}

fn flag(ok: bool) -> Option<f64> {
    Some(if ok { 1.0 } else { 0.0 })
}

/// `frame_detail`'s reading of `detail_peak` against the ISO. Noise rises with the ISO,
/// so a sharp frame stands less far above it: the peak is scaled by (ISO / `DETAIL_ISO_AT`) to
/// `DETAIL_ISO_POWER`, and ISOs under `DETAIL_ISO_FLOOR` count as that, where the sensor's noise
/// no longer falls with them. Chosen on 935 photos the user decided by hand (2026-12-16): with
/// it, no keeper, at ISO 125 or at 12800, comes near the reject line, even with each event left out
/// of setting it; without it, dawn keepers at ISO 12800 sat with the missed frames of daytime.
pub const DETAIL_ISO_AT: f64 = 1600.0;
pub const DETAIL_ISO_POWER: f64 = 0.75;
pub const DETAIL_ISO_FLOOR: u32 = 400;

/// `detail_peak` scaled for the ISO; None without either.
pub fn frame_detail(f: &Facts) -> Option<f64> {
    let iso = f.iso?.max(DETAIL_ISO_FLOOR);
    Some(f.detail_peak? * (f64::from(iso) / DETAIL_ISO_AT).powf(DETAIL_ISO_POWER))
}

pub const CHECKS: &[Check] = &[
    Check {
        name: "subject_vs_best",
        reason: "soft",
        measure: |f| ratio(f.facts.lap_subject?, f.best_subject?),
        say: |v| format!("Subject at {:.0}% of the burst's sharpest", v * 100.0),
    },
    Check {
        name: "eye_vs_subject",
        reason: "soft-eye",
        measure: |f| ratio(f.facts.lap_eye?, f.facts.lap_subject?),
        say: |v| format!("Eye {v:.2}× as sharp as the body"),
    },
    Check {
        name: "subject_vs_background",
        reason: "missed-focus",
        measure: |f| ratio(f.facts.lap_subject?, f.facts.lap_background?),
        say: |v| format!("Subject only {v:.1}× as sharp as the background"),
    },
    // Nothing in the frame is in focus: a burst that missed, or empty sky. Every check
    // above compares within the frame or the burst, so a burst soft throughout passed them all.
    Check {
        name: "frame_detail",
        reason: "missed-focus",
        measure: |f| frame_detail(f.facts),
        say: |_| "Nothing in the frame in focus".into(),
    },
    Check {
        name: "af_on_subject",
        reason: "missed-focus",
        measure: |f| {
            let s = f.facts.subject.as_ref()?;
            if !f.facts.af_used {
                return None;
            }
            flag(s.rule != Rule::Mismatch)
        },
        say: |_| "AF point off the animal".into(),
    },
    Check {
        name: "subject_found",
        reason: "no-subject",
        measure: |f| {
            f.facts.detector.as_ref()?;
            flag(f.facts.subject.is_some())
        },
        say: |_| "No animal found".into(),
    },
    Check {
        name: "inside_frame",
        reason: "cut-off",
        measure: |f| {
            f.facts.subject.as_ref()?;
            flag(f.facts.edges.is_empty())
        },
        say: |_| "Subject touches the frame edge".into(),
    },
    Check {
        name: "eye_seen",
        reason: "eye-hidden",
        measure: |f| {
            f.facts.eye_model.as_ref()?;
            flag(f.facts.eye.is_some())
        },
        say: |_| "No eye seen".into(),
    },
    Check {
        name: "unclipped",
        reason: "overexposed",
        measure: |f| Some(1.0 - f.facts.clipped_subject?),
        say: |v| format!("{:.0}% of the subject clipped", (1.0 - v) * 100.0),
    },
    Check {
        name: "subject_level",
        reason: "underexposed",
        measure: |f| f.facts.level_subject,
        say: |_| "Subject very dark".into(),
    },
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Threshold {
    pub check: String,
    /// Reject below this (0 never rejects).
    pub reject_below: f64,
    /// Unsure below this and at or above `reject_below`.
    pub unsure_below: f64,
    /// Keepers it was calibrated on.
    pub keepers: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Thresholds {
    /// What they were calibrated on.
    pub source: String,
    pub checks: Vec<Threshold>,
    /// The burst confidence at which a species is written by itself; None: never (`pickadee-cli eval
    /// --calibrate` sets it, `calibrate` leaves it None).
    #[serde(default)]
    pub species_min: Option<f64>,
    /// The user's own, from Settings: never in a thresholds file.
    #[serde(skip)]
    pub choice: Choice,
}

/// The user's lines for a frame's sharpness: its eye, or its subject when no eye is seen, in percent
/// of the burst's sharpest (`rule_key`; the eye's is what Cull shows). A single, and a frame
/// measured by neither, have no such number and keep what the checks say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// A frame below this is suggested as a reject; 0: none is.
    pub keep_from: u8,
    /// Stars by sharpness: the lowest percent for 2, 3, 4 and 5 stars. None: no stars are suggested.
    pub stars_from: Option<[u8; 4]>,
}

impl Choice {
    /// Made safe: percents, and no star that asks for less than the one below it.
    pub fn tidy(self) -> Choice {
        let mut low = 0;
        let stars_from = self.stars_from.map(|s| {
            s.map(|v| {
                low = v.min(100).max(low);
                low
            })
        });
        Choice { keep_from: self.keep_from.min(100), stars_from }
    }

    /// The stars of a kept frame this sharp.
    fn stars(&self, percent: u8) -> Option<u8> {
        self.stars_from.map(|from| 1 + from.iter().filter(|&&f| percent >= f).count() as u8)
    }
}

impl Thresholds {
    /// The thresholds `pickadee-cli eval --calibrate` wrote last, built into the engine.
    pub fn builtin() -> Thresholds {
        serde_json::from_str(include_str!("../thresholds.json")).expect("thresholds.json is valid")
    }

    /// They fit this build when they give one line to each check its built-in lines have, and none
    /// to a check it doesn't know: a file can't turn a check off by leaving it out.
    pub fn fit(&self) -> bool {
        let builtin = Thresholds::builtin();
        let known = |name: &str| CHECKS.iter().any(|c| c.name == name);
        let once = |name: &str| self.checks.iter().filter(|l| l.check == name).count() == 1;
        self.checks.iter().all(|l| known(&l.check))
            && self.checks.len() == builtin.checks.len()
            && builtin.checks.iter().all(|l| once(&l.check))
    }

    /// The lines in the bytes of a file Training wrote, when they parse, were learned from this
    /// engine's facts (another's measure something else) and fit.
    pub fn from_file(bytes: &[u8]) -> Option<Thresholds> {
        let file: LinesFile = serde_json::from_slice(bytes).ok()?;
        Some(file.lines).filter(|t| file.engine == crate::ENGINE && t.fit())
    }

    /// The file Training writes: these lines and the engine whose facts they were learned from.
    pub fn to_file(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec_pretty(&LinesFile { engine: crate::ENGINE.into(), lines: self.clone() })
    }
}

/// The lines of photos measured on the camera's JPEG, in the format of `Thresholds`.
fn jpeg_lines() -> &'static [Threshold] {
    static LINES: LazyLock<Thresholds> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../thresholds-jpeg.json")).expect("thresholds-jpeg.json is valid")
    });
    &LINES.checks
}

/// `thresholds.json` in the data folder: the built-in file's format, and the engine.
#[derive(Serialize, Deserialize)]
struct LinesFile {
    engine: String,
    #[serde(flatten)]
    lines: Thresholds,
}

/// Thresholds from the keepers' frames (spec §11.1: no keeper below a reject line).
pub fn calibrate(keepers: &[Frame], source: String) -> Thresholds {
    let checks = CHECKS
        .iter()
        .filter_map(|c| {
            let mut v: Vec<f64> = keepers.iter().filter_map(|f| (c.measure)(f)).collect();
            if v.is_empty() {
                return None;
            }
            v.sort_by(f64::total_cmp);
            let reject_below = MARGIN * v[0];
            let q = v[((UNSURE_QUANTILE * v.len() as f64).floor() as usize).min(v.len() - 1)];
            Some(Threshold { check: c.name.into(), reject_below, unsure_below: q.max(reject_below), keepers: v.len() })
        })
        .collect();
    Thresholds { source, checks, species_min: None, choice: Choice::default() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    Keep,
    Reject,
    Unsure,
}

/// The pile a frame is in on Cull.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Pile {
    Keep,
    #[default]
    Reject,
}

/// A burst's order when it isn't the fixed rule's: the personal ranker's scores (stage 4), with
/// the lines its pick shows (the ranker's wording lives with the ranker, in `pickadee-rank`).
#[derive(Clone, Debug, PartialEq)]
pub struct Ranking {
    /// One per frame, None for a frame it couldn't score.
    pub scores: Vec<Option<f64>>,
    /// Its top frame leads by the proven margin (`eval.five_star`).
    pub five: bool,
    /// The pick's first line when it is the top frame,
    pub why: String,
    /// … when it is well ahead (`five`, and no check doubts it),
    pub why_five: String,
    /// … and when checks reject the frames above it.
    pub why_after_rejects: String,
}

/// The reason a frame was rejected for not being its burst's best. The engine no longer suggests
/// it (every frame no check rejects stays in the Keep pile); the user's own Shift+K (keep only
/// this) still writes it, and older decisions carry it.
pub const NOT_PICKED: &str = "not-picked";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub verdict: Verdict,
    /// Reject: the reasons. Unsure: the reasons it came close to. Keep: none.
    pub reasons: Vec<String>,
    /// The stars if it is kept (Keep, and Unsure too), from the user's Stars by sharpness. 0: none,
    /// as for a Reject, a frame with nothing to be compared with, and every frame while it is off.
    pub stars: u8,
    /// One plain line per fact behind it.
    pub why: Vec<String>,
}

/// A frame's suggestion and the numbers the facts pane shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Assessment {
    pub suggestion: Suggestion,
    /// Subject sharpness against the burst's sharpest; None for a single.
    pub subject_vs_best: Option<f64>,
    /// Eye sharpness against the burst's sharpest eye; None for a single or without an eye.
    pub eye_vs_best: Option<f64>,
    pub eye_vs_subject: Option<f64>,
    pub subject_vs_background: Option<f64>,
    /// The eye box shows orange: a `soft` or `soft-eye` check rejects the frame or doubts it.
    pub eye_soft: bool,
    /// The burst's species: its three most likely names (`burst_species`), the same on every
    /// frame.
    #[serde(default)]
    pub species: Vec<Guess>,
    /// The top name reaches `species_min`: it is written as the keyword by itself.
    #[serde(default)]
    pub species_confident: bool,
    /// 1-based place in its burst's order. None when it is left out of the order: a single, a
    /// frame without facts, and every frame of a burst where no frame is measured against the
    /// burst (no eye or subject sharpness). A frame with facts but measured by neither is ranked
    /// after the measured ones.
    #[serde(default)]
    pub rank: Option<u32>,
    /// The burst's pick: its first frame in order that no check rejects.
    #[serde(default)]
    pub pick: bool,
    /// Keep for every frame no check rejects, the pick and the rest of its burst alike; Reject
    /// otherwise.
    #[serde(default)]
    pub pile: Pile,
}

/// The burst's frames in order (None: no facts) with what its sharpest frames measured.
pub fn frames<'a>(burst: &[Option<&'a Facts>]) -> Vec<Option<Frame<'a>>> {
    let with: Vec<&Facts> = burst.iter().flatten().copied().collect();
    let best = |get: fn(&Facts) -> Option<f64>| {
        if with.len() < 2 {
            return None;
        }
        with.iter().filter_map(|f| get(f)).fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v))))
    };
    let (best_subject, best_eye) = (best(|f| f.lap_subject), best(|f| f.lap_eye));
    burst.iter().map(|f| f.map(|facts| Frame { facts, best_subject, best_eye })).collect()
}

/// Assessments for a burst's frames in order; None for frames without facts.
pub fn assess_burst(burst: &[Option<&Facts>], t: &Thresholds) -> Vec<Option<Assessment>> {
    assess_burst_in(burst, t, None)
}

/// The same, with the burst's species named in the event's region (`region::Prior`).
pub fn assess_burst_in(burst: &[Option<&Facts>], t: &Thresholds, prior: Option<&Prior>) -> Vec<Option<Assessment>> {
    assess_burst_ranked(burst, t, prior, None)
}

/// A burst's assessments, ordered by `ranking` when given, else by sharpness (`sort_burst`).
pub fn assess_burst_ranked(
    burst: &[Option<&Facts>],
    t: &Thresholds,
    prior: Option<&Prior>,
    ranking: Option<&Ranking>,
) -> Vec<Option<Assessment>> {
    let named: Vec<Vec<Guess>> =
        burst.iter().flatten().map(|f| prior.map_or_else(|| f.species.clone(), |p| p.guesses(f))).collect();
    let guesses: Vec<&[Guess]> = named.iter().map(Vec::as_slice).collect();
    let species = burst_species(&guesses);
    let species_confident = species.first().zip(t.species_min).is_some_and(|(g, min)| g.p >= min);
    let frames = frames(burst);
    let mut out: Vec<Option<Assessment>> = frames
        .iter()
        .map(|f| f.as_ref().map(|f| Assessment { species: species.clone(), species_confident, ..assess(f, t) }))
        .collect();
    sort_burst(burst, &mut out, ranking);
    for (f, a) in frames.iter().zip(&mut out) {
        let (Some(f), Some(a)) = (f, a) else { continue };
        if a.suggestion.verdict != Verdict::Reject {
            if let Some(stars) = sharpness(f).and_then(|(_, percent)| t.choice.stars(percent)) {
                a.suggestion.stars = stars;
            }
        }
    }
    out
}

/// A frame's sharpness as `Choice` reads it, in whole percent as Cull shows it, and whether it is
/// the eye's.
fn sharpness(f: &Frame) -> Option<(bool, u8)> {
    rule_key(f).map(|(eye, v, _)| (eye, (v * 100.0).round() as u8))
}

/// How the fixed rule places a frame against its burst: whether it goes by its eye (seen, and
/// measured against the burst's sharpest eye), that ratio or else its subject's ratio to the
/// burst's sharpest subject, and its subject's size. None when neither ratio exists (no animal
/// found, no preview, a single).
fn rule_key(f: &Frame) -> Option<(bool, f64, f64)> {
    let area = f.facts.subject_area.unwrap_or(0.0);
    match f.facts.eye.and(f.facts.lap_eye).zip(f.best_eye).and_then(|(e, best)| ratio(e, best)) {
        Some(v) => Some((true, v, area)),
        None => Some((false, ratio(f.facts.lap_subject?, f.best_subject?)?, area)),
    }
}

/// The fixed rule's order of a burst (spec: Cull two piles §3): the indices of its measured
/// frames, best first. Frames whose eye is seen come first, by eye sharpness against the burst's
/// sharpest eye, then the others by subject sharpness against the burst's sharpest subject; ties
/// go to the larger subject, then to the earlier frame. A frame measured by neither is left out
/// (`assess_burst` ranks it after these, `unmeasured`), as is every frame of a single. These
/// frames are the ones the personal ranker scores and its eval pairs.
///
/// The checks play no part here: the app's pick (`assess_burst`) is the first frame of this
/// order that no check rejects, while the ranker's eval, which has no thresholds, takes its first
/// frame as the rule's choice.
pub fn rule_order(burst: &[Option<&Facts>]) -> Vec<usize> {
    let keys: Vec<Option<(bool, f64, f64)>> = frames(burst).iter().map(|f| f.as_ref().and_then(rule_key)).collect();
    let mut order: Vec<usize> = (0..burst.len()).filter(|&i| keys[i].is_some()).collect();
    order.sort_by(|&a, &b| {
        let (ka, kb) = (keys[a].expect("ordered frames are measured"), keys[b].expect("ordered frames are measured"));
        kb.0.cmp(&ka.0).then(kb.1.total_cmp(&ka.1)).then(kb.2.total_cmp(&ka.2))
    });
    order
}

/// The frames with facts that `measured` (a `rule_order`) leaves out, measured by neither eye nor
/// subject (no animal found, say), in the order they follow it: the larger subject first, those
/// without one after, ties in capture order.
fn unmeasured(burst: &[Option<&Facts>], measured: &[usize]) -> Vec<usize> {
    let mut rest: Vec<usize> = (0..burst.len()).filter(|i| burst[*i].is_some() && !measured.contains(i)).collect();
    let area = |i: usize| burst[i].and_then(|f| f.subject_area).unwrap_or(f64::NEG_INFINITY);
    rest.sort_by(|&a, &b| area(b).total_cmp(&area(a)));
    rest
}

/// Puts a burst's frames with facts in order (spec: Cull two piles §3) and sets each one's rank
/// and the pick. The other frames keep their own verdict: a burst can hold several keepers, so a
/// frame no check rejects stays in the Keep pile (Unsure too), whatever its rank. It
/// runs once, on the fresh assessments `assess` made of `burst`, in the same order.
///
/// The order is the fixed rule's (`rule_order`), or with `ranking` its scores, highest first (a
/// frame it couldn't score goes last; ties keep the rule's order); the frames with facts that
/// neither measures follow (`unmeasured`), whatever their score. No measured frame, or fewer than
/// two ordered: no order, and every frame keeps its own verdict. A check's reject keeps its
/// reasons whatever its rank, and is never the pick. The pick keeps an Unsure
/// verdict.
fn sort_burst(burst: &[Option<&Facts>], assessed: &mut [Option<Assessment>], ranking: Option<&Ranking>) {
    debug_assert_eq!(burst.len(), assessed.len());
    let mut order = rule_order(burst);
    let measured = order.len();
    if let Some(r) = ranking {
        let score = |i: usize| r.scores.get(i).copied().flatten().unwrap_or(f64::NEG_INFINITY);
        order.sort_by(|&a, &b| score(b).total_cmp(&score(a)));
    }
    order.extend(unmeasured(burst, &order));
    if measured == 0 || order.len() < 2 {
        return;
    }
    let verdict = |i: usize| assessed[i].as_ref().map(|a| a.suggestion.verdict);
    let open: Vec<usize> = order.iter().copied().filter(|&i| verdict(i) != Some(Verdict::Reject)).collect();
    let pick = open.first().copied();
    // Well ahead: only the ranker's own top frame, past its margin, that no check doubts.
    let five =
        pick.is_some_and(|p| p == order[0] && verdict(p) == Some(Verdict::Keep)) && ranking.is_some_and(|r| r.five);
    // A pick measured by neither eye nor subject comes after every measured frame, which checks
    // all reject.
    let unmeasured_pick = pick.is_some_and(|p| !order[..measured].contains(&p));
    let mut pick_line = pick.map(|p| match ranking {
        _ if unmeasured_pick => match burst[p].and_then(|f| f.subject_area) {
            Some(_) => "Largest subject of the frames that pass the checks".to_string(),
            None => "First of the frames that pass the checks".to_string(),
        },
        Some(r) if p != order[0] => r.why_after_rejects.clone(),
        Some(r) if five => r.why_five.clone(),
        Some(r) => r.why.clone(),
        None => {
            let by_eye = burst[p].is_some_and(|f| f.eye.is_some())
                && assessed[p].as_ref().is_some_and(|a| a.eye_vs_best.is_some());
            let what = if by_eye { "eye" } else { "subject" };
            if p == order[0] {
                format!("Sharpest {what} in the burst")
            } else {
                format!("Sharpest {what} of the frames that pass the checks")
            }
        }
    });
    let pick_facts = pick.and_then(|p| burst[p]);
    for (place, &i) in order.iter().enumerate() {
        let a = assessed[i].as_mut().expect("ordered frames are assessed");
        a.rank = Some(place as u32 + 1);
        if Some(i) == pick {
            a.pick = true;
            a.pile = Pile::Keep;
            let line = pick_line.take().unwrap_or_default();
            // A Keep's one line compared it with the burst's sharpest, which the pick's line
            // says better; an Unsure pick's doubts stay under it.
            match a.suggestion.verdict {
                Verdict::Keep => a.suggestion.why = vec![line],
                _ => a.suggestion.why.insert(0, line),
            }
        } else if a.suggestion.verdict != Verdict::Reject {
            // It stays as it is (Keep, or Unsure), measured against the pick: that line
            // replaces a Keep's line against the burst's sharpest, and goes above an Unsure's
            // doubts.
            let f = burst[i].expect("ordered frames have facts");
            let p = pick_facts.expect("a frame no check rejects means there is a pick");
            match a.suggestion.verdict {
                Verdict::Keep => a.suggestion.why = vec![against_pick(f, p)],
                _ => a.suggestion.why.insert(0, against_pick(f, p)),
            }
        }
    }
}

/// The first line of a frame that isn't its burst's pick: how it compares with the pick, by the
/// eye when both have one measured, else by the subject.
fn against_pick(f: &Facts, pick: &Facts) -> String {
    let eye = |x: &Facts| x.eye.and(x.lap_eye);
    match (eye(f).zip(eye(pick)), f.lap_subject.zip(pick.lap_subject)) {
        (Some((e, pe)), _) if pe > 0.0 => format!("Eye at {:.0}% of the pick's", 100.0 * e / pe),
        (_, Some((s, ps))) if ps > 0.0 => format!("Subject at {:.0}% of the pick's", 100.0 * s / ps),
        _ => "Weaker than the pick".into(),
    }
}

fn assess(f: &Frame, t: &Thresholds) -> Assessment {
    let (mut fails, mut doubts, mut why) = (Vec::<String>::new(), Vec::<String>::new(), Vec::new());
    for th in if f.facts.on_jpeg { jpeg_lines() } else { &t.checks } {
        let Some(c) = CHECKS.iter().find(|c| c.name == th.check) else { continue };
        let Some(v) = (c.measure)(f) else { continue };
        let into = if v < th.reject_below {
            &mut fails
        } else if v < th.unsure_below {
            &mut doubts
        } else {
            continue;
        };
        if !into.iter().any(|r| r == c.reason) {
            into.push(c.reason.to_string());
        }
        why.push((c.say)(v));
    }
    if let Some((eye, percent)) = sharpness(f).filter(|(_, percent)| *percent < t.choice.keep_from) {
        let (reason, what) = if eye { ("soft-eye", "Eye") } else { ("soft", "Subject") };
        if !fails.iter().any(|r| r == reason) {
            fails.push(reason.into());
        }
        why.push(format!("{what} at {percent}% of the burst's sharpest"));
    }
    let subject_vs_best = f.facts.lap_subject.zip(f.best_subject).and_then(|(a, b)| ratio(a, b));
    let eye_soft = fails.iter().chain(&doubts).any(|r| r == "soft" || r == "soft-eye");
    // No stars here: only the user's Stars by sharpness gives them (`assess_burst_ranked`).
    let suggestion = if !fails.is_empty() {
        Suggestion { verdict: Verdict::Reject, reasons: fails, stars: 0, why }
    } else if !doubts.is_empty() {
        Suggestion { verdict: Verdict::Unsure, reasons: doubts, stars: 0, why }
    } else {
        let line = match subject_vs_best {
            Some(v) => format!("Subject at {:.0}% of the burst's sharpest", v * 100.0),
            None => "Passes every check".to_string(),
        };
        Suggestion { verdict: Verdict::Keep, reasons: vec![], stars: 0, why: vec![line] }
    };
    let pile = if suggestion.verdict == Verdict::Reject { Pile::Reject } else { Pile::Keep };
    Assessment {
        suggestion,
        subject_vs_best,
        eye_vs_best: f.facts.lap_eye.zip(f.best_eye).and_then(|(a, b)| ratio(a, b)),
        eye_vs_subject: f.facts.lap_eye.zip(f.facts.lap_subject).and_then(|(a, b)| ratio(a, b)),
        subject_vs_background: f.facts.lap_subject.zip(f.facts.lap_background).and_then(|(a, b)| ratio(a, b)),
        eye_soft,
        species: vec![],
        species_confident: false,
        rank: None,
        pick: false,
        pile,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subject::{Rule, Subject};

    fn facts(lap_subject: f64, lap_eye: Option<f64>) -> Facts {
        Facts {
            detector: Some("det".into()),
            subject: Some(Subject { bbox: [0.2, 0.2, 0.6, 0.6], score: 0.9, class: "bird".into(), rule: Rule::Af }),
            af_used: true,
            lap_subject: Some(lap_subject),
            lap_background: Some(lap_subject / 4.0),
            eye_model: Some("eyes".into()),
            eye: lap_eye.map(|_| (0.3, 0.3)),
            lap_eye,
            clipped_subject: Some(0.0),
            level_subject: Some(0.2),
            ..Facts::default()
        }
    }

    fn thresholds(checks: &[(&str, f64, f64)]) -> Thresholds {
        Thresholds {
            source: "test".into(),
            checks: checks
                .iter()
                .map(|&(c, r, u)| Threshold { check: c.into(), reject_below: r, unsure_below: u, keepers: 10 })
                .collect(),
            species_min: None,
            choice: Choice::default(),
        }
    }

    /// Five frames of a burst: sharp, a little soft, softer, no eye seen, and one a check rejects.
    fn mixed() -> Vec<Facts> {
        let mut off = facts(9.0, Some(4.0));
        off.lap_background = Some(90.0);
        vec![facts(10.0, Some(5.0)), facts(9.0, Some(4.0)), facts(8.0, Some(2.0)), facts(6.0, None), off]
    }

    #[test]
    fn the_user_lines_sort_a_burst_from_its_stored_facts() {
        let frames = mixed();
        let burst: Vec<Option<&Facts>> = frames.iter().map(Some).collect();
        let lines = thresholds(&[("subject_vs_background", 0.5, 0.6)]);
        let with = |keep_from: u8, stars_from: Option<[u8; 4]>| {
            let t = Thresholds { choice: Choice { keep_from, stars_from }, ..lines.clone() };
            let out = assess_burst(&burst, &t);
            out.into_iter().map(|a| a.unwrap()).collect::<Vec<_>>()
        };
        let seen = |a: &[Assessment]| a.iter().map(|a| (a.pile == Pile::Keep, a.suggestion.stars)).collect::<Vec<_>>();
        // Their sharpness: 100, 80 and 40% by the eye, 60% by the subject; the last one a check rejects.
        assert_eq!(seen(&with(0, None)), [(true, 0), (true, 0), (true, 0), (true, 0), (false, 0)], "no stars");
        let cut = with(61, None);
        assert_eq!(seen(&cut), [(true, 0), (true, 0), (false, 0), (false, 0), (false, 0)]);
        assert_eq!(cut[2].suggestion.reasons, ["soft-eye"]);
        assert_eq!(cut[2].suggestion.why, ["Eye at 40% of the burst's sharpest"]);
        assert_eq!(cut[3].suggestion.reasons, ["soft"]);
        assert_eq!(cut[4].suggestion.reasons, ["missed-focus"], "the checks still reject what they did");
        assert_eq!(seen(&with(60, None))[3], (true, 0), "at the line it is kept");
        let stars = with(0, Some([50, 70, 90, 100]));
        assert_eq!(seen(&stars), [(true, 5), (true, 3), (true, 1), (true, 2), (false, 0)]);
        assert!(stars[0].pick, "the pick stays the sharpest frame no check rejects");
        // A line of 100 keeps the sharpest frame: a cut-off never empties a burst by itself.
        assert_eq!(seen(&with(100, None))[0], (true, 0));
        // A single has nothing to be measured against: kept without stars, whatever the lines.
        let t = Thresholds { choice: Choice { keep_from: 100, stars_from: Some([100; 4]) }, ..thresholds(&[]) };
        let single = assess_burst(&[Some(&frames[2])], &t);
        assert_eq!((single[0].as_ref().unwrap().pile, single[0].as_ref().unwrap().suggestion.stars), (Pile::Keep, 0));
        // Nor has a frame of a burst with no animal found, beside one that is measured.
        let none = no_animal();
        let out = assess_burst(&[Some(&frames[0]), Some(&none), Some(&frames[1])], &t);
        let stars: Vec<u8> = out.iter().map(|a| a.as_ref().unwrap().suggestion.stars).collect();
        assert_eq!((out[1].as_ref().unwrap().pile, stars), (Pile::Keep, vec![5, 0, 0]), "the 80% one is under the cut-off");
    }

    /// The defaults change nothing, and are in no thresholds file: a file without them reads, one
    /// written has none (Training's and `pickadee-cli eval`'s stay as they are).
    #[test]
    fn the_user_lines_are_off_until_set() {
        assert_eq!(Choice::default(), Choice { keep_from: 0, stars_from: None });
        assert_eq!(Thresholds::builtin().choice, Choice::default());
        let set = Thresholds { choice: Choice { keep_from: 50, stars_from: None }, ..Thresholds::builtin() };
        let text = serde_json::to_string(&set).unwrap();
        assert!(!text.contains("choice") && !text.contains("keep_from"), "{text}");
        assert_eq!(serde_json::from_str::<Thresholds>(&text).unwrap(), Thresholds::builtin());
        let odd = Choice { keep_from: 130, stars_from: Some([40, 20, 200, 90]) };
        assert_eq!(odd.tidy(), Choice { keep_from: 100, stars_from: Some([40, 40, 100, 100]) });
    }

    #[test]
    fn every_frame_of_a_burst_gets_the_burst_species() {
        let guess = |name: &str, p: f64| Guess {
            name: name.into(),
            scientific: format!("Genus {name}"),
            family: "Family".into(),
            order: "Order".into(),
            class: "Aves".into(),
            p,
            names: None,
        };
        let mut a = facts(10.0, Some(5.0));
        a.species = vec![guess("Black kite", 0.9), guess("Red kite", 0.05)];
        let mut b = facts(8.0, Some(4.0));
        b.species = vec![guess("Black kite", 0.7), guess("Red kite", 0.2)];
        let c = facts(6.0, None); // no subject named: it still gets the burst's species
        let burst = [Some(&a), Some(&b), None, Some(&c)];
        let at = |min: Option<f64>| assess_burst(&burst, &Thresholds { species_min: min, ..thresholds(&[]) });
        let out = at(Some(0.8));
        let (x, y, z) = (out[0].as_ref().unwrap(), out[1].as_ref().unwrap(), out[3].as_ref().unwrap());
        assert_eq!(x.species, y.species);
        assert_eq!(x.species, z.species);
        assert_eq!(x.species[0].name, "Black kite");
        assert!((x.species[0].p - 0.8).abs() < 1e-9, "the mean of 0.9 and 0.7");
        assert!(x.species_confident && y.species_confident, "0.8 reaches the line of 0.8");
        assert!(!at(Some(0.81))[0].as_ref().unwrap().species_confident);
        assert!(!at(None)[0].as_ref().unwrap().species_confident, "no line: never by itself");
        let alone = assess_burst(&[Some(&c)], &Thresholds { species_min: Some(0.1), ..thresholds(&[]) });
        let alone = alone[0].as_ref().unwrap();
        assert!(alone.species.is_empty() && !alone.species_confident);
    }

    /// Chinese egret (0), Great egret (1), Little egret (2), Pacific reef heron (3, listed
    /// nowhere); France lists 1 and 2, China 0, 1 and 2 (as in `region`'s tests).
    fn regions() -> crate::region::Regions {
        use crate::region::{Country, Regions};
        let row = |genus: &str, species: &str, common: &str| {
            ["Animalia", "Chordata", "Aves", "Pelecaniformes", "Ardeidae", genus, species, common].map(String::from)
        };
        let taxa = vec![
            row("Egretta", "eulophotes", "Chinese egret"),
            row("Ardea", "alba", "Great egret"),
            row("Egretta", "garzetta", "Little egret"),
            row("Egretta", "sacra", "Pacific reef heron"),
        ];
        let c = |code: &str, name: &str, taxa: &[u32]| Country {
            code: code.into(),
            name: name.into(),
            taxa: taxa.to_vec(),
            counts: vec![],
        };
        Regions::new(taxa, vec![c("FR", "France", &[1, 2]), c("CN", "China", &[0, 1, 2])]).unwrap()
    }

    #[test]
    fn the_region_names_the_burst_species() {
        use crate::species::Candidate;
        let mut a = facts(10.0, Some(5.0));
        a.species = vec![Guess {
            name: "Chinese egret".into(),
            scientific: "Egretta eulophotes".into(),
            family: "Ardeidae".into(),
            order: "Pelecaniformes".into(),
            class: "Aves".into(),
            p: 0.70,
            names: None,
        }];
        a.species_taxa = vec![Candidate(0, 0.70), Candidate(1, 0.25), Candidate(2, 0.04)];
        let mut b = facts(8.0, Some(4.0));
        b.species = a.species.clone();
        b.species_taxa = a.species_taxa.clone();
        let burst = [Some(&a), Some(&b)];
        let t = Thresholds { species_min: Some(0.5), ..thresholds(&[]) };
        let plain = assess_burst(&burst, &t);
        assert_eq!(plain[0].as_ref().unwrap().species[0].name, "Chinese egret");
        let r = regions();
        let fr = r.prior(&["FR".into()]).unwrap();
        let out = assess_burst_in(&burst, &t, Some(&fr));
        let x = out[0].as_ref().unwrap();
        assert_eq!(x.species[0].name, "Great egret");
        assert!(x.species_confident, "0.746 reaches the line of 0.5");
        assert_eq!(out[1].as_ref().unwrap().species, x.species);
    }

    #[test]
    fn the_sharpest_eye_of_a_burst_is_the_pick() {
        let (a, b, c) = (facts(10.0, Some(5.0)), facts(4.0, Some(2.0)), facts(8.0, Some(4.0)));
        let out = assess_burst(&[Some(&a), Some(&b), None, Some(&c)], &thresholds(&[]));
        let s: Vec<Option<(Verdict, u8, Option<u32>)>> =
            out.iter().map(|x| x.as_ref().map(|a| (a.suggestion.verdict, a.suggestion.stars, a.rank))).collect();
        assert_eq!(
            s,
            vec![
                Some((Verdict::Keep, 0, Some(1))),
                Some((Verdict::Keep, 0, Some(3))),
                None,
                Some((Verdict::Keep, 0, Some(2)))
            ],
            "the frames after the pick stay keepers"
        );
        assert_eq!(
            out[0].as_ref().unwrap().suggestion.why,
            vec!["Sharpest eye in the burst".to_string()],
            "the pick's line replaces its subject line"
        );
        let b = out[1].as_ref().unwrap();
        assert!((b.subject_vs_best.unwrap() - 0.4).abs() < 1e-9 && (b.eye_vs_best.unwrap() - 0.4).abs() < 1e-9);
        assert_eq!(b.suggestion.why, vec!["Eye at 40% of the pick's".to_string()], "a Keep had no doubt to carry");
        let single = assess_burst(&[Some(&a)], &thresholds(&[]));
        let one = single[0].as_ref().unwrap();
        assert_eq!((one.suggestion.stars, one.subject_vs_best), (0, None), "a single has no burst to beat");
        assert_eq!((one.suggestion.verdict, one.pile, one.rank, one.pick), (Verdict::Keep, Pile::Keep, None, false));
    }

    #[test]
    fn a_burst_gets_one_pick_and_keeps_every_frame_that_passes_the_checks() {
        let f = [
            facts(10.0, Some(2.0)),
            facts(9.0, Some(5.0)),
            facts(8.0, Some(4.0)),
            facts(7.0, Some(3.0)),
            facts(12.0, None),
        ];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        let out = assess_burst(&burst, &thresholds(&[]));
        let a = |i: usize| out[i].as_ref().unwrap();
        assert_eq!((a(1).rank, a(1).pick, a(1).pile), (Some(1), true, Pile::Keep), "sharpest eye");
        assert_eq!((a(1).suggestion.verdict, a(1).suggestion.stars), (Verdict::Keep, 0));
        assert_eq!((a(2).rank, a(3).rank, a(0).rank), (Some(2), Some(3), Some(4)));
        assert_eq!(a(4).rank, Some(5), "no eye: after every frame with one");
        for i in [0, 2, 3, 4] {
            assert_eq!((a(i).pile, a(i).suggestion.verdict, a(i).suggestion.stars), (Pile::Keep, Verdict::Keep, 0));
            assert!(a(i).suggestion.reasons.is_empty() && !a(i).pick);
        }
        assert_eq!(a(2).suggestion.why[0], "Eye at 80% of the pick's");
        assert_eq!(a(4).suggestion.why[0], "Subject at 133% of the pick's", "no eye on it: by the subject");
    }

    #[test]
    fn a_check_reject_is_never_the_pick() {
        // Frame 1 has the sharpest eye but its eye is soft against its body: soft-eye rejects it.
        let mut soft = facts(9.0, Some(5.0));
        soft.lap_subject = Some(900.0);
        let f = [facts(10.0, Some(4.0)), soft, facts(8.0, Some(3.0))];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        let out = assess_burst(&burst, &thresholds(&[("eye_vs_subject", 0.01, 0.02)]));
        let a = |i: usize| out[i].as_ref().unwrap();
        assert!(a(0).pick && a(0).pile == Pile::Keep);
        assert_eq!((a(1).pile, a(1).suggestion.reasons.clone()), (Pile::Reject, vec!["soft-eye".to_string()]));
        assert_eq!(a(2).pile, Pile::Keep);
        assert_eq!((a(1).rank, a(0).rank, a(2).rank), (Some(1), Some(2), Some(3)), "a reject keeps its rank");
        assert_eq!(a(0).suggestion.why[0], "Sharpest eye of the frames that pass the checks");
        // Every frame rejected: ranks, and no pick.
        let all = assess_burst(&burst, &thresholds(&[("eye_vs_subject", 2.0, 2.0)]));
        assert!(all.iter().flatten().all(|a| !a.pick && a.pile == Pile::Reject && a.rank.is_some()));
        assert!(all.iter().flatten().all(|a| a.suggestion.reasons == vec!["soft-eye".to_string()]));
    }

    #[test]
    fn an_unsure_pick_stays_unsure_in_the_keep_pile_and_singles_keep_their_verdict() {
        let f = [facts(10.0, Some(5.0)), facts(9.0, Some(4.0))];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        // unclipped doubts every frame (clipped 0 → measure 1.0 < unsure line 1.5).
        let out = assess_burst(&burst, &thresholds(&[("unclipped", 0.5, 1.5)]));
        let pick = out[0].as_ref().unwrap();
        assert_eq!((pick.suggestion.verdict, pick.suggestion.stars, pick.pile), (Verdict::Unsure, 0, Pile::Keep));
        let next = out[1].as_ref().unwrap();
        assert_eq!((next.suggestion.verdict, next.suggestion.stars, next.pile), (Verdict::Unsure, 0, Pile::Keep));
        assert_eq!(next.suggestion.reasons, vec!["overexposed".to_string()], "its doubt, not a ranking");
        let single = facts(10.0, Some(5.0));
        let one = assess_burst(&[Some(&single)], &thresholds(&[("unclipped", 0.5, 1.5)]));
        let one = one[0].as_ref().unwrap();
        assert_eq!((one.rank, one.pick, one.pile, one.suggestion.stars), (None, false, Pile::Keep, 0));
    }

    fn ranking(scores: &[Option<f64>], five: bool) -> Ranking {
        Ranking {
            scores: scores.to_vec(),
            five,
            why: "top".into(),
            why_five: "top, well ahead".into(),
            why_after_rejects: "top of those that pass".into(),
        }
    }

    #[test]
    fn a_ranking_orders_the_burst_and_gives_no_stars() {
        let f = [facts(10.0, Some(5.0)), facts(9.0, Some(4.0))];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        let r = ranking(&[Some(0.1), Some(0.9)], true);
        let out = assess_burst_ranked(&burst, &thresholds(&[]), None, Some(&r));
        let b = out[1].as_ref().unwrap();
        assert_eq!(
            (b.pick, b.suggestion.stars, b.suggestion.why.clone()),
            (true, 0, vec!["top, well ahead".to_string()])
        );
        let other = out[0].as_ref().unwrap();
        assert_eq!((other.suggestion.verdict, other.suggestion.stars, other.pick), (Verdict::Keep, 0, false));
        let r = ranking(&[Some(0.1), Some(0.9)], false);
        let b = assess_burst_ranked(&burst, &thresholds(&[]), None, Some(&r))[1].clone().unwrap();
        assert_eq!((b.suggestion.stars, b.suggestion.why[0].as_str()), (0, "top"), "no lead");
        // Its top frame rejected by a check: the next one is the pick, and not as well ahead.
        let t = thresholds(&[("subject_level", 0.15, 0.15)]);
        let mut dark = facts(9.0, Some(4.0));
        dark.level_subject = Some(0.1);
        let f = [facts(10.0, Some(5.0)), dark, facts(8.0, Some(3.0))];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        let r = ranking(&[Some(0.1), Some(0.9), Some(0.5)], true);
        let out = assess_burst_ranked(&burst, &t, None, Some(&r));
        let a = |i: usize| out[i].as_ref().unwrap();
        assert_eq!((a(1).rank, a(1).suggestion.reasons.clone()), (Some(1), vec!["underexposed".to_string()]));
        assert_eq!((a(2).pick, a(2).suggestion.stars, a(2).rank), (true, 0, Some(2)));
        assert_eq!(a(2).suggestion.why[0], "top of those that pass");
        assert_eq!((a(0).rank, a(0).pile), (Some(3), Pile::Keep));
    }

    #[test]
    fn a_doubted_top_frame_is_the_pick_but_never_well_ahead() {
        let f = [facts(10.0, Some(5.0)), facts(9.0, Some(4.0))];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        // unclipped doubts every frame.
        let out = assess_burst_ranked(
            &burst,
            &thresholds(&[("unclipped", 0.5, 1.5)]),
            None,
            Some(&ranking(&[Some(0.1), Some(0.9)], true)),
        );
        let b = out[1].as_ref().unwrap();
        assert_eq!((b.pick, b.pile, b.suggestion.verdict, b.suggestion.stars), (true, Pile::Keep, Verdict::Unsure, 0));
        assert_eq!(b.suggestion.why[0], "top", "the plain line, its doubt under it");
        assert_eq!(b.suggestion.why.len(), 2);
    }

    #[test]
    fn a_frame_the_ranking_could_not_score_goes_last() {
        let f = [facts(10.0, Some(5.0)), facts(9.0, Some(4.0)), facts(8.0, Some(3.0))];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        let out =
            assess_burst_ranked(&burst, &thresholds(&[]), None, Some(&ranking(&[Some(0.1), None, Some(0.9)], false)));
        let ranks: Vec<Option<u32>> = out.iter().map(|a| a.as_ref().unwrap().rank).collect();
        assert_eq!(ranks, vec![Some(2), Some(3), Some(1)]);
        // Scores for only some frames: the missing ones last, in the rule's order.
        let out = assess_burst_ranked(&burst, &thresholds(&[]), None, Some(&ranking(&[None, None, Some(0.9)], false)));
        let ranks: Vec<Option<u32>> = out.iter().map(|a| a.as_ref().unwrap().rank).collect();
        assert_eq!(ranks, vec![Some(2), Some(3), Some(1)]);
    }

    #[test]
    fn a_frame_compared_with_the_pick_by_nothing_is_weaker_than_it() {
        // Frame 0 is measured by its eye only, the ranker's pick by its subject only.
        let mut eye_only = facts(10.0, Some(5.0));
        eye_only.lap_subject = None;
        let f = [eye_only, facts(9.0, None)];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        let out = assess_burst_ranked(&burst, &thresholds(&[]), None, Some(&ranking(&[Some(0.1), Some(0.9)], false)));
        assert!(out[1].as_ref().unwrap().pick);
        assert_eq!(out[0].as_ref().unwrap().suggestion.why, vec!["Weaker than the pick".to_string()]);
    }

    /// A frame where no animal was found: no subject, so no sharpness to rank it by.
    fn no_animal() -> Facts {
        let mut f = facts(10.0, None);
        (f.subject, f.lap_subject, f.lap_background) = (None, None, None);
        f
    }

    /// A frame where the animal was found but its sharpness wasn't measured (no preview, say).
    fn unmeasured_subject(area: f64) -> Facts {
        let mut f = facts(10.0, None);
        (f.lap_subject, f.lap_background, f.subject_area) = (None, None, Some(area));
        f
    }

    #[test]
    fn frames_measured_by_neither_eye_nor_subject_are_ranked_last() {
        let t = thresholds(&[("subject_found", 0.0, 1.0)]); // no animal: Unsure
        // No frame measured: no order, no pick; each keeps its own verdict and pile.
        let f = [no_animal(), no_animal(), no_animal()];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        for a in assess_burst(&burst, &t).iter().flatten() {
            assert_eq!((a.rank, a.pick, a.pile), (None, false, Pile::Keep));
            assert_eq!((a.suggestion.verdict, a.suggestion.stars), (Verdict::Unsure, 0));
            assert_eq!(a.suggestion.reasons, vec!["no-subject".to_string()]);
        }
        let keep = assess_burst(&burst, &thresholds(&[]));
        assert!(keep.iter().flatten().all(|a| {
            (a.suggestion.verdict, a.suggestion.stars, a.rank, a.pick, a.pile)
                == (Verdict::Keep, 0, None, false, Pile::Keep)
        }));
        // A mixed burst: the frame with no animal comes after the measured ones, still doubted, its
        // doubt kept under its line.
        let f = [facts(10.0, Some(5.0)), no_animal(), facts(8.0, Some(4.0))];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        let out = assess_burst(&burst, &t);
        let a = |i: usize| out[i].as_ref().unwrap();
        assert_eq!((a(0).rank, a(0).pick, a(0).suggestion.stars), (Some(1), true, 0));
        assert_eq!((a(2).rank, a(2).suggestion.verdict, a(2).pile), (Some(2), Verdict::Keep, Pile::Keep));
        assert_eq!((a(1).rank, a(1).pick, a(1).pile), (Some(3), false, Pile::Keep));
        assert_eq!(
            (a(1).suggestion.verdict, a(1).suggestion.reasons.clone(), a(1).suggestion.stars),
            (Verdict::Unsure, vec!["no-subject".to_string()], 0)
        );
        assert_eq!(a(1).suggestion.why, vec!["Weaker than the pick".to_string(), "No animal found".to_string()]);
        // The ranker can't bring it forward, whatever its score, and doesn't score it in its pool.
        let out = assess_burst_ranked(&burst, &t, None, Some(&ranking(&[Some(0.1), Some(0.9), Some(0.5)], true)));
        let a = |i: usize| out[i].as_ref().unwrap();
        assert_eq!((a(2).rank, a(2).pick, a(0).rank), (Some(1), true, Some(2)));
        assert_eq!((a(1).rank, a(1).suggestion.reasons.clone()), (Some(3), vec!["no-subject".to_string()]));
        assert_eq!(rule_order(&burst), vec![0, 2], "the measured frames only");
        // Among themselves: the larger subject first, then capture order.
        let f = [facts(10.0, Some(5.0)), no_animal(), unmeasured_subject(0.1), no_animal(), unmeasured_subject(0.3)];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        let ranks: Vec<Option<u32>> = assess_burst(&burst, &t).iter().map(|a| a.as_ref().unwrap().rank).collect();
        assert_eq!(ranks, vec![Some(1), Some(4), Some(3), Some(5), Some(2)]);
    }

    #[test]
    fn one_measured_frame_and_three_without_an_animal_give_one_pick() {
        let t = thresholds(&[("subject_found", 0.0, 1.0)]); // no animal: Unsure
        let f = [no_animal(), facts(10.0, None), no_animal(), no_animal()];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        let out = assess_burst(&burst, &t);
        let a = |i: usize| out[i].as_ref().unwrap();
        assert_eq!((a(1).rank, a(1).pick, a(1).pile), (Some(1), true, Pile::Keep));
        assert_eq!((a(1).suggestion.verdict, a(1).suggestion.stars), (Verdict::Keep, 0));
        assert_eq!(a(1).suggestion.why, vec!["Sharpest subject in the burst".to_string()]);
        assert_eq!((a(0).rank, a(2).rank, a(3).rank), (Some(2), Some(3), Some(4)), "in capture order");
        for i in [0, 2, 3] {
            assert_eq!((a(i).pick, a(i).pile, a(i).suggestion.verdict), (false, Pile::Keep, Verdict::Unsure));
            assert_eq!((a(i).suggestion.reasons.clone(), a(i).suggestion.stars), (vec!["no-subject".to_string()], 0));
            assert_eq!(a(i).suggestion.why, vec!["Weaker than the pick".to_string(), "No animal found".to_string()]);
        }
    }

    #[test]
    fn a_frame_not_measured_is_the_pick_when_checks_reject_every_measured_one() {
        // The measured frame is very dark: underexposed rejects it. The frames with no animal are
        // doubted.
        let t = thresholds(&[("subject_found", 0.0, 1.0), ("subject_level", 0.15, 0.15)]);
        let mut dark = facts(10.0, None);
        dark.level_subject = Some(0.1);
        let f = [dark, no_animal(), no_animal()];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        let out = assess_burst(&burst, &t);
        let a = |i: usize| out[i].as_ref().unwrap();
        assert_eq!(
            (a(0).rank, a(0).pick, a(0).suggestion.reasons.clone()),
            (Some(1), false, vec!["underexposed".to_string()])
        );
        assert_eq!((a(1).rank, a(1).pick, a(1).pile), (Some(2), true, Pile::Keep));
        assert_eq!(
            (a(1).suggestion.verdict, a(1).suggestion.stars),
            (Verdict::Unsure, 0),
            "a doubted pick stays the pick"
        );
        assert_eq!(
            a(1).suggestion.why,
            vec!["First of the frames that pass the checks".to_string(), "No animal found".to_string()]
        );
        assert_eq!(
            (a(2).rank, a(2).pile, a(2).suggestion.reasons.clone()),
            (Some(3), Pile::Keep, vec!["no-subject".to_string()])
        );
        // With a subject found, by its size.
        let f = [f[0].clone(), unmeasured_subject(0.1), unmeasured_subject(0.3)];
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        let out = assess_burst(&burst, &thresholds(&[("subject_level", 0.15, 0.15)]));
        let pick = out[2].as_ref().unwrap();
        assert_eq!((pick.rank, pick.pick, pick.suggestion.stars), (Some(2), true, 0));
        assert_eq!(pick.suggestion.why, vec!["Largest subject of the frames that pass the checks".to_string()]);
        // A ranker's line isn't given to a frame it didn't order.
        let r = ranking(&[Some(0.9), Some(0.1), Some(0.5)], true);
        let out = assess_burst_ranked(&burst, &thresholds(&[("subject_level", 0.15, 0.15)]), None, Some(&r));
        let pick = out[2].as_ref().unwrap();
        assert_eq!((pick.pick, pick.suggestion.stars), (true, 0));
        assert_eq!(pick.suggestion.why[0], "Largest subject of the frames that pass the checks");
    }

    #[test]
    fn a_frame_still_being_measured_stays_out_of_the_order() {
        let t = thresholds(&[("subject_found", 0.0, 1.0)]);
        let (a, b, x) = (facts(10.0, Some(5.0)), facts(8.0, Some(4.0)), no_animal());
        let out = assess_burst(&[Some(&a), None, Some(&b), Some(&x)], &t);
        assert!(out[1].is_none(), "no facts: no assessment");
        let ranks: Vec<Option<u32>> = out.iter().map(|a| a.as_ref().and_then(|a| a.rank)).collect();
        assert_eq!(ranks, vec![Some(1), None, Some(2), Some(3)]);
        // Only one frame with facts beside one waiting: no burst to measure against, no order.
        let out = assess_burst(&[Some(&a), None], &t);
        let one = out[0].as_ref().unwrap();
        assert_eq!((one.rank, one.pick, one.pile, one.suggestion.stars), (None, false, Pile::Keep, 0));
    }

    #[test]
    fn frames_without_an_eye_go_by_their_subject_then_its_size() {
        let mut f = [facts(8.0, None), facts(10.0, None), facts(10.0, None)];
        f[1].subject_area = Some(0.1);
        f[2].subject_area = Some(0.3);
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        let out = assess_burst(&burst, &thresholds(&[]));
        let a = |i: usize| out[i].as_ref().unwrap();
        assert_eq!((a(2).rank, a(1).rank, a(0).rank), (Some(1), Some(2), Some(3)), "a tie goes to the larger subject");
        assert_eq!(a(2).suggestion.why[0], "Sharpest subject in the burst");
        assert_eq!(a(0).suggestion.why[0], "Subject at 80% of the pick's");
    }

    #[test]
    fn checks_reject_below_the_line_and_doubt_just_above_it() {
        let t = thresholds(&[("subject_vs_best", 0.3, 0.5), ("eye_vs_subject", 0.2, 0.3)]);
        let (best, soft, near) = (facts(10.0, Some(5.0)), facts(2.0, Some(1.0)), facts(4.0, Some(2.0)));
        let out = assess_burst(&[Some(&best), Some(&soft), Some(&near)], &t);
        let soft = &out[1].as_ref().unwrap().suggestion;
        assert_eq!((soft.verdict, soft.reasons.clone(), soft.stars), (Verdict::Reject, vec!["soft".to_string()], 0));
        assert!(!soft.why.is_empty());
        // Doubted, and not the pick: Unsure in the Keep pile, its doubt under the line.
        let near = out[2].as_ref().unwrap();
        assert_eq!(
            (near.suggestion.verdict, near.suggestion.reasons.clone(), near.pile),
            (Verdict::Unsure, vec!["soft".to_string()], Pile::Keep)
        );
        assert_eq!(
            near.suggestion.why,
            vec!["Eye at 40% of the pick's".to_string(), "Subject at 40% of the burst's sharpest".to_string()]
        );
        assert!(near.eye_soft, "a soft or soft-eye doubt turns the eye box orange");
        let eye = facts(10.0, Some(1.0)); // eye 0.1× the body: below 0.2
        let out = assess_burst(&[Some(&eye)], &t);
        assert_eq!(out[0].as_ref().unwrap().suggestion.reasons, vec!["soft-eye".to_string()]);
    }

    #[test]
    fn true_false_checks_measure_one_or_zero() {
        let mut none = facts(10.0, None);
        none.subject = None;
        let f = |name: &str, x: &Facts| (CHECKS.iter().find(|c| c.name == name).unwrap().measure)(&Frame::single(x));
        assert_eq!(f("subject_found", &none), Some(0.0));
        assert_eq!(f("subject_found", &facts(1.0, None)), Some(1.0));
        assert_eq!(f("eye_seen", &facts(1.0, None)), Some(0.0), "the eye model looked and saw none");
        let mut no_model = facts(1.0, None);
        no_model.eye_model = None;
        assert_eq!(f("eye_seen", &no_model), None, "no model looked: abstain");
        let mut edge = facts(1.0, None);
        edge.edges = vec!["left".into()];
        assert_eq!(f("inside_frame", &edge), Some(0.0));
        let mut off = facts(1.0, None);
        off.subject.as_mut().unwrap().rule = Rule::Mismatch;
        assert_eq!(f("af_on_subject", &off), Some(0.0));
        let mut no_af = facts(1.0, None);
        no_af.af_used = false;
        assert_eq!(f("af_on_subject", &no_af), None);
    }

    #[test]
    fn a_frame_with_nothing_in_focus_is_rejected_with_the_built_in_lines() {
        // _DSC0636: a gull soft all over against grey sky at ISO 1250, which passed every
        // check that compares within the frame or the burst. Its sharpest tile stood 0.53 above
        // the noise; the frames shot a second later, in focus, about 4.3.
        let t = Thresholds::builtin();
        let at = |peak: f64, iso: u32| Facts { detail_peak: Some(peak), iso: Some(iso), ..facts(10.0, None) };
        let (missed, focused) = (at(0.53, 1250), at(4.3, 1250));
        let out = assess_burst(&[Some(&missed), Some(&focused)], &t);
        let missed = &out[0].as_ref().unwrap().suggestion;
        assert_eq!((missed.verdict, missed.reasons.clone()), (Verdict::Reject, vec!["missed-focus".to_string()]));
        assert!(missed.why.contains(&"Nothing in the frame in focus".to_string()), "{:?}", missed.why);
        assert_ne!(out[1].as_ref().unwrap().suggestion.verdict, Verdict::Reject);
        // Noise rises with the ISO: the dawn keepers at ISO 12800 stood only 0.77 above it.
        let dawn = assess_burst(&[Some(&at(0.77, 12800))], &t);
        assert_ne!(dawn[0].as_ref().unwrap().suggestion.verdict, Verdict::Reject);
        // A sharp frame at ISO 125 stands far above its little noise; ISOs under the floor count
        // as the floor, so it isn't scaled down to nothing.
        let bright = assess_burst(&[Some(&at(20.4, 125))], &t);
        assert_eq!(bright[0].as_ref().unwrap().suggestion.verdict, Verdict::Keep);
        // Older facts, or no ISO: the check abstains.
        let f = |x: &Facts| frame_detail(x);
        assert_eq!(f(&Facts { iso: None, ..at(0.1, 1250) }), None);
        assert_eq!(f(&Facts { detail_peak: None, ..at(0.1, 1250) }), None);
        assert!((f(&at(1.0, 1600)).unwrap() - 1.0).abs() < 1e-12);
        assert_eq!(f(&at(1.0, 100)), f(&at(1.0, DETAIL_ISO_FLOOR)));
    }

    #[test]
    fn calibration_never_puts_a_keeper_below_a_reject_line() {
        let keepers: Vec<Facts> = [4.0, 1.0, 2.0, 8.0].iter().map(|&e| facts(10.0, Some(e))).collect();
        let frames: Vec<Frame> = keepers.iter().map(Frame::single).collect();
        let t = calibrate(&frames, "test".into());
        let eye = t.checks.iter().find(|c| c.check == "eye_vs_subject").unwrap();
        assert!((eye.reject_below - 0.09).abs() < 1e-9, "0.9 × the lowest keeper (0.1)");
        assert!((eye.unsure_below - 0.1).abs() < 1e-9, "the 5% quantile of four keepers is the lowest");
        let found = t.checks.iter().find(|c| c.check == "subject_found").unwrap();
        assert_eq!((found.reject_below, found.unsure_below), (0.9, 1.0), "no keeper fails: reject");
        assert!(t.checks.iter().all(|c| c.check != "subject_vs_best"), "singles never measure it");
        for k in &keepers {
            let a = assess_burst(&[Some(k)], &t);
            assert_ne!(a[0].as_ref().unwrap().suggestion.verdict, Verdict::Reject);
        }
    }

    #[test]
    fn a_true_false_check_that_some_keepers_fail_only_doubts_or_turns_off() {
        // 1 keeper of 40 has its subject at the edge: the 5% quantile (index 2) is 1 → Unsure.
        let mut keepers: Vec<Facts> = (0..40).map(|_| facts(10.0, None)).collect();
        keepers[0].edges = vec!["top".into()];
        let frames: Vec<Frame> = keepers.iter().map(Frame::single).collect();
        let t = calibrate(&frames, "test".into());
        let edge = t.checks.iter().find(|c| c.check == "inside_frame").unwrap();
        assert_eq!((edge.reject_below, edge.unsure_below), (0.0, 1.0));
        // 4 of 40: index 2 is 0 → off.
        for k in keepers.iter_mut().take(4) {
            k.edges = vec!["top".into()];
        }
        let frames: Vec<Frame> = keepers.iter().map(Frame::single).collect();
        let edge = calibrate(&frames, "test".into()).checks.into_iter().find(|c| c.check == "inside_frame").unwrap();
        assert_eq!((edge.reject_below, edge.unsure_below), (0.0, 0.0));
    }

    #[test]
    fn the_built_in_thresholds_name_known_checks() {
        let t = Thresholds::builtin();
        assert!(t.checks.iter().all(|c| CHECKS.iter().any(|k| k.name == c.check)), "{t:?}");
        assert!(t.checks.iter().all(|c| c.reject_below <= c.unsure_below));
    }

    /// Training's lines come from raws: they never judge a photo measured on the camera's JPEG.
    #[test]
    fn a_photo_measured_on_the_cameras_jpeg_has_lines_of_its_own() {
        let known = |name: &str| CHECKS.iter().any(|c| c.name == name);
        assert!(jpeg_lines().iter().all(|l| known(&l.check) && l.reject_below <= l.unsure_below));
        let line = |lines: &[Threshold], name: &str| lines.iter().find(|l| l.check == name).unwrap().reject_below;
        let (raw, jpeg) = (Thresholds::builtin(), jpeg_lines());
        // An eye between the two lines: too soft for a raw, not for a JPEG.
        let (high, low) = (line(&raw.checks, "eye_vs_subject"), line(jpeg, "eye_vs_subject"));
        assert!(low < high, "a JPEG's soft parts measure lower: {low} {high}");
        let on = |on_jpeg: bool, eye: f64| {
            let f = Facts { on_jpeg, ..facts(10.0, Some(10.0 * eye)) };
            assess_burst(&[Some(&f)], &raw)[0].as_ref().unwrap().suggestion.verdict
        };
        let between = (low + high) / 2.0;
        assert_eq!(on(false, between), Verdict::Reject);
        assert_ne!(on(true, between), Verdict::Reject);
        assert_eq!(on(true, low / 2.0), Verdict::Reject);
    }

    #[test]
    fn a_lines_file_is_used_only_when_it_fits_this_build() {
        let file = |t: &Thresholds| Thresholds::from_file(&t.to_file().unwrap());
        let mut t = Thresholds::builtin();
        t.checks[0].reject_below = 0.123456789012345678;
        assert_eq!(file(&t), Some(t.clone()), "the numbers come back exact");
        let other = String::from_utf8(t.to_file().unwrap()).unwrap().replace(crate::ENGINE, "facts-0");
        assert_eq!(Thresholds::from_file(other.as_bytes()), None, "learned from another engine's facts");
        assert_eq!(Thresholds::from_file(&serde_json::to_vec(&t).unwrap()), None, "no engine named");
        assert_eq!(Thresholds::from_file(b"{\"source\":"), None, "half a file");
        assert_eq!(Thresholds::from_file(b"[1, 2]"), None, "not lines");
        let mut newer = t.clone();
        newer.checks[0].check = "a_check_from_a_newer_build".into();
        assert_eq!(file(&newer), None);
        assert_eq!(file(&Thresholds { checks: vec![], ..t.clone() }), None, "no lines would turn every check off");
        let mut short = t.clone();
        short.checks.pop();
        assert_eq!(file(&short), None, "a check without its line");
        let mut twice = t.clone();
        twice.checks.push(twice.checks[0].clone());
        assert_eq!(file(&twice), None, "a check with two lines");
        // The user's own lines from Settings are never in it.
        t.choice.keep_from = 50;
        assert_eq!(file(&t).unwrap().choice, Choice::default());
    }
}
