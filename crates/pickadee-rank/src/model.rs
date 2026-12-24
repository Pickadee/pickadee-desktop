//! The trained ranker as Pickadee Training writes it (`ranker.json` in the data folder), and what it does
//! with it: once its gate is passed, its scores order each burst's measured frames (`ranking`,
//! applied by `suggest::assess_burst_ranked`), so the pick is its top-ranked frame that no check
//! rejects, with 4★ (5★ when that is its top frame, it leads by the proven margin and no check
//! doubts it), and the frames after it are the close calls and `not-picked`. A check's Reject and
//! Unsure never come from the ranker: those stay with the objective checks (spec §11.1).

use pickadee_engine::facts::Facts;
use pickadee_engine::suggest;
use serde::{Deserialize, Serialize};

use crate::eval::Eval;
use crate::features::{FEATURES, keys};
use crate::score::{self, sigmoid};

/// The file's format. A file of another version is trained again.
pub const VERSION: u32 = 1;
/// A weight smaller than this says nothing worth a sentence.
const SLIGHT: f64 = 0.02;

/// What it learned from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    /// Catalog events with a burst that gave a pair.
    pub events: usize,
    /// Bursts that gave a pair: from the catalog's decisions,
    pub catalog_bursts: usize,
    /// and from the samples.
    pub sample_bursts: usize,
    /// Frames measured and decided, in those bursts.
    pub frames: usize,
    /// "This frame over that one".
    pub pairs: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub version: u32,
    /// The engine version whose facts it was trained on.
    pub engine: String,
    /// RFC 3339.
    pub trained_at: String,
    /// The features' keys, in the order of the weights.
    pub features: Vec<String>,
    pub weights: Vec<f64>,
    pub scale: Vec<f64>,
    pub counts: Counts,
    pub eval: Eval,
}

/// One feature as Settings shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Learned {
    pub key: String,
    pub label: String,
    /// Above 0: it prefers more of it; below: less.
    pub weight: f64,
    /// "Prefers a sharper eye".
    pub says: String,
}

impl Model {
    /// It gives the bursts their order (and so their picks and stars): its gate is passed.
    pub fn active(&self) -> bool {
        self.eval.gate.passed
    }

    /// The file fits this build: its format, its features and the engine version of the facts.
    pub fn fits(&self, engine: &str) -> bool {
        self.version == VERSION
            && self.engine == engine
            && self.features == keys()
            && self.weights.len() == FEATURES.len()
            && self.scale.len() == FEATURES.len()
    }

    /// Each frame's score within its burst (None: no facts).
    pub fn scores(&self, burst: &[Option<&Facts>]) -> Vec<Option<f64>> {
        score::scores(&self.weights, &self.scale, burst)
    }

    /// The features by how much they weigh, heaviest first.
    pub fn learned(&self) -> Vec<Learned> {
        let mut out: Vec<Learned> = FEATURES
            .iter()
            .zip(&self.weights)
            .map(|(f, &weight)| Learned {
                key: f.key.to_string(),
                label: f.label.to_string(),
                weight,
                says: if weight.abs() < SLIGHT {
                    "No clear preference".to_string()
                } else {
                    format!("Prefers {}", if weight > 0.0 { f.more } else { f.less })
                },
            })
            .collect();
        out.sort_by(|a, b| b.weight.abs().total_cmp(&a.weight.abs()));
        out
    }
}

/// The line the suggestion box shows on the ranker's top frame, the burst's pick with 4★.
pub const TOP_FRAME: &str = "Your ranker's top frame of this burst";
/// The same when it proposes 5★.
pub const TOP_FRAME_AHEAD: &str = "Your ranker's top frame, well ahead of the rest of this burst";
/// The line on the pick when checks reject the frames the ranker put above it.
pub const TOP_FRAME_AFTER_REJECTS: &str = "Your ranker's top frame of those that pass the checks";

/// The burst's order by the model once its gate is passed (`suggest::assess_burst_ranked`
/// applies it). Only the frames the fixed rule orders count (`suggest::rule_order`: measured by eye
/// or subject); a frame measured by neither, which the app ranks after them, is never the top frame
/// nor the runner-up. None while learning or with fewer than two of those frames scored. Its top
/// frame, when no check rejects or doubts it, gets 5★ if it leads the runner-up by the proven
/// margin (`five`).
pub fn ranking(model: &Model, burst: &[Option<&Facts>]) -> Option<suggest::Ranking> {
    if !model.active() {
        return None;
    }
    let scores = model.scores(burst);
    let mut ranked: Vec<f64> =
        suggest::rule_order(burst).into_iter().filter_map(|i| scores.get(i).copied().flatten()).collect();
    if ranked.len() < 2 {
        return None;
    }
    ranked.sort_by(|a, b| b.total_cmp(a));
    let five = model.eval.five_star.as_ref().is_some_and(|f| sigmoid(ranked[0] - ranked[1]) >= f.margin);
    Some(suggest::Ranking {
        scores,
        five,
        why: TOP_FRAME.into(),
        why_five: TOP_FRAME_AHEAD.into(),
        why_after_rejects: TOP_FRAME_AFTER_REJECTS.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::{FiveStar, Gate, Holdout};
    use crate::testkit::{at, facts};
    use pickadee_engine::suggest::{Assessment, Thresholds, Verdict, assess_burst, assess_burst_ranked};

    /// A model that only looks at the subject's size, with its gate open or closed.
    fn by_size(passed: bool, five_star: Option<f64>) -> Model {
        let mut weights = vec![0.0; FEATURES.len()];
        weights[at("subject_size")] = 1.0;
        Model {
            version: VERSION,
            engine: "facts-9".into(),
            trained_at: "2026-11-11T10:00:00+08:00".into(),
            features: keys(),
            weights,
            scale: vec![1.0; FEATURES.len()],
            counts: Counts { events: 4, catalog_bursts: 24, sample_bursts: 0, frames: 120, pairs: 96 },
            eval: Eval {
                holdout: Holdout::Events,
                groups: 4,
                bursts: 24,
                ranker: 24,
                eye: 5,
                rule: 5,
                chance: 4.8,
                top_pick: 9,
                five_star: five_star.map(|margin| FiveStar { margin, picks: 10, right: 9 }),
                gate: Gate { passed, why: "test".into() },
            },
        }
    }

    #[test]
    fn the_file_round_trips_and_a_stale_one_is_told_apart() {
        let mut m = by_size(true, Some(0.7));
        // Weights as training gives them: numbers with no short decimal form.
        for (j, w) in m.weights.iter_mut().enumerate() {
            *w = (j as f64 + 1.0).ln() / 3.0 - 0.1;
        }
        let back: Model = serde_json::from_str(&serde_json::to_string_pretty(&m).unwrap()).unwrap();
        assert_eq!(back, m, "the weights read back are the weights written");
        assert!(m.fits("facts-9"));
        assert!(!m.fits("facts-10"), "the facts changed meaning");
        let mut other = m.clone();
        other.features[0] = "something_else".into();
        assert!(!other.fits("facts-9"));
        let mut old = m.clone();
        old.version = 0;
        assert!(!old.fits("facts-9"));
    }

    #[test]
    fn it_says_what_it_prefers_heaviest_first() {
        let mut m = by_size(true, None);
        m.weights[at("eye_sharp")] = -0.5;
        let learned = m.learned();
        assert_eq!((learned[0].key.as_str(), learned[0].says.as_str()), ("subject_size", "Prefers a larger subject"));
        assert_eq!(learned[1].key, "eye_sharp");
        assert!(learned[1].weight < 0.0 && learned[1].says.starts_with("Prefers "));
        assert_eq!(learned[2].says, "No clear preference");
    }

    fn stars(a: &[Option<Assessment>]) -> Vec<Option<u8>> {
        a.iter().map(|a| a.as_ref().map(|a| a.suggestion.stars)).collect()
    }

    fn picks(a: &[Option<Assessment>]) -> Vec<Option<bool>> {
        a.iter().map(|a| a.as_ref().map(|a| a.pick)).collect()
    }

    #[test]
    fn the_top_ranked_frame_is_the_pick() {
        // Frame 0 is the sharpest, frame 2 the largest.
        let (a, b, c) = (facts(10.0, Some(5.0), 0.05), facts(6.0, Some(3.0), 0.08), facts(8.0, Some(4.0), 0.2));
        let burst = [Some(&a), None, Some(&b), Some(&c)];
        let none = Thresholds { source: "test".into(), checks: vec![], species_min: None, choice: Default::default() };
        let fixed = assess_burst(&burst, &none);
        assert_eq!(stars(&fixed), vec![Some(4), None, Some(3), Some(3)], "the fixed rule: the sharpest eye, the others kept too");
        assert_eq!(picks(&fixed), vec![Some(true), None, Some(false), Some(false)]);

        assert_eq!(ranking(&by_size(false, None), &burst), None, "the gate is closed: no order of its own");

        let r = ranking(&by_size(true, None), &burst).unwrap();
        assert_eq!((r.scores.len(), r.scores[1], r.five), (4, None, false));
        assert_eq!(
            (r.why.as_str(), r.why_five.as_str(), r.why_after_rejects.as_str()),
            (TOP_FRAME, TOP_FRAME_AHEAD, TOP_FRAME_AFTER_REJECTS)
        );
        let open = assess_burst_ranked(&burst, &none, None, Some(&r));
        assert_eq!(stars(&open), vec![Some(3), None, Some(3), Some(4)]);
        assert_eq!(picks(&open), vec![Some(false), None, Some(false), Some(true)]);
        let ranks: Vec<Option<u32>> = open.iter().map(|a| a.as_ref().and_then(|a| a.rank)).collect();
        assert_eq!(ranks, vec![Some(3), None, Some(2), Some(1)], "by size, largest first");
        assert_eq!(open[3].as_ref().unwrap().suggestion.why[0], TOP_FRAME);
        assert!(open[0].as_ref().unwrap().suggestion.reasons.is_empty(), "kept, not rejected as not picked");

        // It leads by σ(ln(0.2 / 0.08)) = 0.71: past a margin of 0.7, not past 0.8.
        let five = ranking(&by_size(true, Some(0.7)), &burst).unwrap();
        assert!(five.five);
        let five = assess_burst_ranked(&burst, &none, None, Some(&five));
        assert_eq!(stars(&five), vec![Some(3), None, Some(3), Some(5)]);
        assert_eq!(five[3].as_ref().unwrap().suggestion.why[0], TOP_FRAME_AHEAD);
        let four = ranking(&by_size(true, Some(0.8)), &burst).unwrap();
        assert!(!four.five);
        assert_eq!(
            stars(&assess_burst_ranked(&burst, &none, None, Some(&four))),
            vec![Some(3), None, Some(3), Some(4)]
        );
    }

    #[test]
    fn rejects_and_doubts_stay_with_the_checks() {
        // The largest frame is very dark: the exposure check doubts it.
        let (a, b) = (facts(10.0, Some(5.0), 0.05), facts(8.0, Some(4.0), 0.2));
        let mut dark = b.clone();
        dark.level_subject = Some(0.01);
        let t: Thresholds = serde_json::from_str(
            r#"{"source":"test","checks":[{"check":"subject_level","reject_below":0.001,"unsure_below":0.05,"keepers":10}]}"#,
        )
        .unwrap();
        let burst = [Some(&a), Some(&dark)];
        let r = ranking(&by_size(true, Some(0.5)), &burst).unwrap();
        let out = assess_burst_ranked(&burst, &t, None, Some(&r));
        let top = out[1].as_ref().unwrap();
        assert_eq!(top.suggestion.verdict, Verdict::Unsure, "the ranker never clears a doubt");
        assert!(top.pick, "a doubted top frame is still the pick");
        assert!(r.five, "it leads by σ(ln(0.2 / 0.05)) = 0.8");
        assert_eq!(stars(&out), vec![Some(3), Some(4)], "a doubted pick: 4★, never 5★");
        assert_eq!(top.suggestion.why[0], TOP_FRAME);
        // A dark frame below the reject line is never the pick, whatever its score.
        let mut black = b.clone();
        black.level_subject = Some(0.0001);
        let burst = [Some(&a), Some(&black)];
        let r = ranking(&by_size(true, Some(0.5)), &burst).unwrap();
        let out = assess_burst_ranked(&burst, &t, None, Some(&r));
        assert_eq!(out[1].as_ref().unwrap().suggestion.reasons, vec!["underexposed".to_string()]);
        assert_eq!(
            (picks(&out), stars(&out)),
            (vec![Some(true), Some(false)], vec![Some(4), Some(0)]),
            "4★: not its top frame"
        );
        assert_eq!(out[0].as_ref().unwrap().suggestion.why[0], TOP_FRAME_AFTER_REJECTS);
        // A single has no burst to be ranked in.
        assert_eq!(ranking(&by_size(true, Some(0.5)), &[Some(&a)]), None);
    }

    /// A frame the ranker doesn't score in its pool (no eye or subject sharpness: the app ranks it
    /// after the measured frames), here with the largest subject of its burst.
    fn unmeasured(area: f64) -> Facts {
        let mut f = facts(8.0, None, area);
        (f.lap_subject, f.eye, f.head) = (None, None, None);
        f
    }

    #[test]
    fn a_frame_left_out_of_the_order_never_sets_the_lead() {
        // By size: x leads b by σ(ln(0.9 / 0.2)) = 0.82; b, the top ordered frame, leads a by
        // σ(ln(0.2 / 0.15)) = 0.57.
        let (a, b, x) = (facts(10.0, Some(5.0), 0.15), facts(8.0, Some(4.0), 0.2), unmeasured(0.9));
        let burst = [Some(&a), Some(&b), Some(&x)];
        let none = Thresholds { source: "test".into(), checks: vec![], species_min: None, choice: Default::default() };
        let r = ranking(&by_size(true, Some(0.7)), &burst).unwrap();
        assert_eq!(r.scores.len(), 3, "one score per frame");
        assert!(!r.five, "0.57 is short of 0.7: x isn't in the ranker's order");
        let out = assess_burst_ranked(&burst, &none, None, Some(&r));
        assert_eq!(
            (picks(&out), stars(&out)),
            (vec![Some(false), Some(true), Some(false)], vec![Some(3), Some(4), Some(3)])
        );
        let last = out[2].as_ref().unwrap();
        assert_eq!((last.rank, last.suggestion.reasons.is_empty()), (Some(3), true));
        // The ordered frames' own lead passes a lower margin.
        let r = ranking(&by_size(true, Some(0.5)), &burst).unwrap();
        assert!(r.five);
        assert_eq!(stars(&assess_burst_ranked(&burst, &none, None, Some(&r))), vec![Some(3), Some(5), Some(3)]);
        // Fewer than two ordered frames: no order of its own.
        assert_eq!(ranking(&by_size(true, Some(0.5)), &[Some(&a), Some(&x)]), None);
    }
}
