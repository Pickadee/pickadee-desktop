//! A frame's facts as numbers (spec §15: the features are the engine's facts). Sharpness goes in
//! as a logarithm, so the difference between two frames of a burst is the logarithm of their
//! ratio: every comparison is within the burst, as spec §11.3 asks. A fact a frame lacks takes
//! the mean of its burst, so it says nothing either way.

use pickadee_engine::eye::SEEN;
use pickadee_engine::facts::Facts;
use pickadee_engine::subject::Rule;

/// One number per frame, where more of it may be better or worse: the model learns which.
pub struct Feature {
    /// Its name in `ranker.json`.
    pub key: &'static str,
    /// Its name in Settings.
    pub label: &'static str,
    /// What a frame with more of it has, as in "prefers a sharper eye".
    pub more: &'static str,
    /// What a frame with less of it has.
    pub less: &'static str,
    pub get: fn(&Facts) -> Option<f64>,
}

/// The logarithm of a measure that is never negative; a flat zero counts as `floor`.
fn ln(v: Option<f64>, floor: f64) -> Option<f64> {
    v.filter(|v| v.is_finite()).map(|v| v.max(floor).ln())
}

fn flag(on: bool) -> Option<f64> {
    Some(if on { 1.0 } else { 0.0 })
}

/// The eye to the beak (a mammal's nose), over the subject box's long side: long in profile,
/// short with the head turned away or towards the camera.
fn beak_length(f: &Facts) -> Option<f64> {
    let (head, s) = (f.head.as_ref()?, f.subject.as_ref()?);
    let eye = head.eye()?;
    let tip = ["beak", "nose"].iter().filter_map(|n| head.get(n)).find(|k| k.conf >= SEEN)?;
    let long = (s.bbox[2] - s.bbox[0]).max(s.bbox[3] - s.bbox[1]);
    (long > 0.0).then(|| (tip.x - eye.x).hypot(tip.y - eye.y) / long)
}

/// The order is the model's: `ranker.json` names the keys it was trained with.
pub const FEATURES: &[Feature] = &[
    Feature {
        key: "eye_sharp",
        label: "Eye sharpness",
        more: "a sharper eye",
        less: "a softer eye",
        get: |f| ln(f.lap_eye, 1e-3),
    },
    Feature {
        key: "subject_sharp",
        label: "Subject sharpness",
        more: "a sharper subject",
        less: "a softer subject",
        get: |f| ln(f.lap_subject, 1e-3),
    },
    Feature {
        key: "background_sharp",
        label: "Background detail",
        more: "a busier background",
        less: "a smoother background",
        get: |f| ln(f.lap_background, 1e-3),
    },
    Feature {
        key: "frame_sharp",
        label: "Whole-frame sharpness",
        more: "a sharper frame overall",
        less: "a softer frame overall",
        get: |f| ln(Some(f.lap_full), 1e-3),
    },
    Feature {
        key: "af_sharp",
        label: "Sharpness at the AF point",
        more: "sharper at the AF point",
        less: "softer at the AF point",
        get: |f| ln(Some(f.lap_af), 1e-3),
    },
    Feature {
        key: "eye_seen",
        label: "Eye visible",
        more: "the eye showing",
        less: "the eye hidden",
        get: |f| f.eye_model.as_ref().and_then(|_| flag(f.eye.is_some())),
    },
    Feature {
        key: "both_eyes",
        label: "Both eyes",
        more: "facing the camera",
        less: "in profile",
        get: |f| f.eye_model.as_ref().and_then(|_| flag(f.eyes_seen >= 2)),
    },
    Feature {
        key: "eye_conf",
        label: "Eye clarity",
        more: "a clear, open eye",
        less: "a doubtful eye",
        get: |f| f.head.as_ref()?.eye().map(|k| k.conf),
    },
    Feature {
        key: "beak_length",
        label: "Head turn",
        more: "the head in profile",
        less: "the head turned away or towards you",
        get: beak_length,
    },
    Feature {
        key: "subject_size",
        label: "Subject size",
        more: "a larger subject",
        less: "a smaller subject",
        get: |f| ln(f.subject_area, 1e-6),
    },
    Feature {
        key: "box_aspect",
        label: "Subject shape",
        more: "a wider shape (wings out)",
        less: "a taller shape",
        get: |f| {
            let b = f.subject.as_ref()?.bbox;
            ln(Some((b[2] - b[0]) / (b[3] - b[1]).max(1e-9)), 1e-3)
        },
    },
    Feature {
        key: "centred",
        label: "Position",
        more: "nearer the centre",
        less: "nearer the edge",
        get: |f| {
            let b = f.subject.as_ref()?.bbox;
            Some(-((b[0] + b[2]) / 2.0 - 0.5).hypot((b[1] + b[3]) / 2.0 - 0.5))
        },
    },
    Feature {
        key: "inside_frame",
        label: "Inside the frame",
        more: "clear of the edges",
        less: "touching an edge",
        get: |f| f.subject.as_ref().and_then(|_| flag(f.edges.is_empty())),
    },
    Feature {
        key: "af_on_subject",
        label: "AF on the subject",
        more: "the AF point on it",
        less: "the AF point off it",
        get: |f| {
            let s = f.subject.as_ref()?;
            if !f.af_used {
                return None;
            }
            flag(s.rule != Rule::Mismatch)
        },
    },
    Feature {
        key: "detector_conf",
        label: "Subject clarity",
        more: "a clearly seen animal",
        less: "a doubtful animal",
        get: |f| f.subject.as_ref().map(|s| s.score),
    },
    Feature {
        key: "unclipped",
        label: "Highlights",
        more: "highlights held",
        less: "highlights clipped",
        get: |f| f.clipped_subject.map(|c| 1.0 - c),
    },
    Feature {
        key: "level",
        label: "Subject brightness",
        more: "a brighter subject",
        less: "a darker subject",
        get: |f| ln(f.level_subject, 1e-4),
    },
];

/// The keys in the model's order.
pub fn keys() -> Vec<String> {
    FEATURES.iter().map(|f| f.key.to_string()).collect()
}

/// One row of features per frame of a burst (None: no facts). A value a frame lacks is the mean of
/// the burst's frames that have it, or 0 when none has: either way it cancels in a difference.
pub fn matrix(burst: &[Option<&Facts>]) -> Vec<Option<Vec<f64>>> {
    let raw: Vec<Option<Vec<Option<f64>>>> = burst
        .iter()
        .map(|f| f.map(|f| FEATURES.iter().map(|x| (x.get)(f).filter(|v| v.is_finite())).collect()))
        .collect();
    let mean: Vec<f64> = (0..FEATURES.len())
        .map(|j| {
            let have: Vec<f64> = raw.iter().flatten().filter_map(|r| r[j]).collect();
            if have.is_empty() { 0.0 } else { have.iter().sum::<f64>() / have.len() as f64 }
        })
        .collect();
    raw.into_iter().map(|r| r.map(|r| r.iter().zip(&mean).map(|(v, m)| v.unwrap_or(*m)).collect())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{at, facts};

    #[test]
    fn keys_are_unique_and_every_feature_has_its_words() {
        let mut k = keys();
        k.sort();
        k.dedup();
        assert_eq!(k.len(), FEATURES.len());
        assert!(FEATURES.iter().all(|f| !f.label.is_empty() && !f.more.is_empty() && !f.less.is_empty()));
    }

    #[test]
    fn a_missing_fact_takes_the_mean_of_its_burst() {
        let (a, b) = (facts(8.0, Some(4.0), 0.1), facts(8.0, Some(1.0), 0.1));
        let mut c = facts(8.0, None, 0.1);
        c.eye = None;
        c.head = None;
        let m = matrix(&[Some(&a), Some(&b), None, Some(&c)]);
        assert!(m[2].is_none(), "no facts: no row");
        let (a, b, c) = (m[0].as_ref().unwrap(), m[1].as_ref().unwrap(), m[3].as_ref().unwrap());
        let eye = at("eye_sharp");
        assert!((a[eye] - 4f64.ln()).abs() < 1e-12 && (b[eye] - 0.0).abs() < 1e-12);
        assert!((c[eye] - (4f64.ln() / 2.0)).abs() < 1e-12, "the mean of the two that have an eye");
        assert_eq!((a[at("eye_seen")], c[at("eye_seen")]), (1.0, 0.0), "that it is missing is its own fact");
        // No frame has the fact: 0 for all, so it never tells two frames apart.
        let (mut x, mut y) = (facts(8.0, None, 0.1), facts(2.0, None, 0.2));
        (x.eye, x.head, y.eye, y.head) = (None, None, None, None);
        let m = matrix(&[Some(&x), Some(&y)]);
        assert_eq!((m[0].as_ref().unwrap()[eye], m[1].as_ref().unwrap()[eye]), (0.0, 0.0));
    }

    #[test]
    fn differences_within_a_burst_do_not_depend_on_the_scene() {
        // The same burst twice as sharp all over (a kingfisher on bokeh, a moon on clear sky).
        let (a, b) = (facts(10.0, Some(6.0), 0.1), facts(5.0, Some(2.0), 0.1));
        let (a2, b2) = (facts(20.0, Some(12.0), 0.1), facts(10.0, Some(4.0), 0.1));
        let (m, m2) = (matrix(&[Some(&a), Some(&b)]), matrix(&[Some(&a2), Some(&b2)]));
        for j in [at("eye_sharp"), at("subject_sharp")] {
            let d = m[0].as_ref().unwrap()[j] - m[1].as_ref().unwrap()[j];
            let d2 = m2[0].as_ref().unwrap()[j] - m2[1].as_ref().unwrap()[j];
            assert!((d - d2).abs() < 1e-12, "{}: {d} against {d2}", FEATURES[j].key);
        }
    }

    #[test]
    fn framing_facts_read_the_box_and_the_head() {
        let mut f = facts(8.0, Some(4.0), 0.08);
        let row = |f: &Facts| matrix(&[Some(f)])[0].clone().unwrap();
        // testkit's box is 0.4 wide and 0.2 high around the centre.
        assert!((row(&f)[at("box_aspect")] - 2f64.ln()).abs() < 1e-9);
        assert!(row(&f)[at("centred")].abs() < 1e-9);
        assert_eq!(row(&f)[at("inside_frame")], 1.0);
        assert!((row(&f)[at("beak_length")] - 0.25).abs() < 1e-9, "0.1 from eye to beak over a 0.4 box");
        f.edges = vec!["left".into()];
        f.subject.as_mut().unwrap().rule = Rule::Mismatch;
        f.clipped_subject = Some(0.25);
        let r = row(&f);
        assert_eq!((r[at("inside_frame")], r[at("af_on_subject")], r[at("unclipped")]), (0.0, 0.0, 0.75));
        // A flat window measures 0: it counts as very soft, not as missing.
        f.lap_eye = Some(0.0);
        assert!((row(&f)[at("eye_sharp")] - 1e-3f64.ln()).abs() < 1e-12);
    }
}
