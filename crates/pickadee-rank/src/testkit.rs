//! Made-up facts for this crate's tests.

use pickadee_engine::eye::{Head, Keypoint};
use pickadee_engine::facts::Facts;
use pickadee_engine::subject::{Rule, Subject};

use crate::features::FEATURES;

/// A feature's column.
pub fn at(key: &str) -> usize {
    FEATURES.iter().position(|f| f.key == key).unwrap_or_else(|| panic!("no feature {key}"))
}

/// A bird in the middle of the frame, its box twice as wide as high and `area` of the frame, with
/// one eye seen, in profile.
pub fn facts(lap_subject: f64, lap_eye: Option<f64>, area: f64) -> Facts {
    let (w, h) = ((2.0 * area).sqrt(), (area / 2.0).sqrt());
    let point = |name: &str, x: f64, conf: f64| Keypoint { name: name.into(), x, y: 0.5, conf };
    Facts {
        af_used: true,
        lap_af: 1.0,
        lap_af_smooth: 1.0,
        ten_af: 1.0,
        lap_full: 1.0,
        detector: Some("det".into()),
        animals: 1,
        subject: Some(Subject {
            bbox: [0.5 - w / 2.0, 0.5 - h / 2.0, 0.5 + w / 2.0, 0.5 + h / 2.0],
            score: 0.9,
            class: "bird".into(),
            rule: Rule::Af,
        }),
        lap_subject: Some(lap_subject),
        lap_background: Some(1.0),
        subject_area: Some(area),
        eye_model: Some("eyes".into()),
        head: Some(Head {
            model: "eyes".into(),
            // The beak a quarter of the box's width from the eye, whatever the box's size.
            keypoints: vec![
                point("left_eye", 0.5, 0.9),
                point("right_eye", 0.52, 0.1),
                point("beak", 0.5 + w / 4.0, 0.9),
            ],
            eye_r: None,
        }),
        eyes_seen: usize::from(lap_eye.is_some()),
        eye: lap_eye.map(|_| (0.5, 0.5)),
        lap_eye,
        clipped_subject: Some(0.0),
        level_subject: Some(0.2),
        ..Facts::default()
    }
}
