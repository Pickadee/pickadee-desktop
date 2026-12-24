//! Finding the eye (spec §11.3 step 3) on a crop of the subject from the detector's picture:
//! - birds: a model learned from eyes marked by hand (`learned_eye`): the user's own, from Pickadee
//!   Training, when there is one, else the one that comes with Pickadee;
//! - any other animal gets no eye, and the eye checks abstain. Mammals had a model until facts-9, trained in
//!   part on photos given for research only: they wait for one learned from marks, like the birds'.
//!
//! Keypoints come back as fractions of the frame with the model's confidence. An eye at `SEEN`
//! or above is seen (plan 2d's spike: eyes on hidden heads scored 0.36–0.48).

use std::path::Path;

use anyhow::Result;
use image::RgbImage;
use serde::{Deserialize, Serialize};

use crate::learned_eye::{LearnedEyes, Model};
use crate::models;
use crate::runtime::Runtime;
use crate::subject::Subject;

/// The bird model until facts-9, gone from Pickadee: only facts measured then still name it.
pub const BIRD_MODEL: &str = "eye-pose-v0-640";
/// A keypoint at or above this confidence is seen.
pub const SEEN: f64 = 0.5;
/// BIRD_MODEL's eye is seen (drawn, measured, ranked by) at or above this confidence; its
/// other keypoints keep SEEN. On 109 hand-labelled heads of the samples, 0.7 instead of 0.5 took
/// out 4 more of 32 eyes that were a wing, the sky or no head at all, and 2 of 58 real ones
/// (docs/superpowers/cull-two-piles.md). Higher costs more real eyes than it takes out.
pub const BIRD_EYE_SEEN: f64 = 0.7;
/// `eye`: the learned model says where the eye is, not which.
const EYES: [&str; 3] = ["left_eye", "right_eye", "eye"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keypoint {
    pub name: String,
    /// Fractions of the frame.
    pub x: f64,
    pub y: f64,
    pub conf: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Head {
    /// The model that found it.
    pub model: String,
    pub keypoints: Vec<Keypoint>,
    /// The eye's radius as a fraction of the frame's width; only the learned model says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_r: Option<f64>,
}

impl Head {
    pub fn get(&self, name: &str) -> Option<&Keypoint> {
        self.keypoints.iter().find(|k| k.name == name)
    }

    /// The confidence at which this head's eyes are seen: BIRD_EYE_SEEN for BIRD_MODEL, else SEEN.
    pub fn eye_line(&self) -> f64 {
        if self.model == BIRD_MODEL { BIRD_EYE_SEEN } else { SEEN }
    }

    /// The more confident eye, if it is seen.
    pub fn eye(&self) -> Option<&Keypoint> {
        let line = self.eye_line();
        EYES.iter().filter_map(|n| self.get(n)).filter(|k| k.conf >= line).max_by(|a, b| a.conf.total_cmp(&b.conf))
    }

    /// Eyes seen: 1 in profile, 2 facing the camera.
    pub fn eyes_seen(&self) -> usize {
        let line = self.eye_line();
        EYES.iter().filter_map(|n| self.get(n)).filter(|k| k.conf >= line).count()
    }
}

/// The birds' eye model. It may be missing, with the reason in `errors`.
#[derive(Default)]
pub struct EyeFinder {
    pub bird: Option<LearnedEyes>,
    pub errors: Vec<String>,
}

impl EyeFinder {
    /// Loads the birds' model, the user's own (`models::own_eye`) before the built-in one, on the search model in
    /// `root` (`models`); one that doesn't load is left out, with the reason.
    pub fn load(rt: &mut Runtime, root: &Path) -> EyeFinder {
        let mut f = EyeFinder::default();
        let own = match models::own_eye().map(|file| Model::own(&file)) {
            Some(Err(e)) => {
                f.errors.push(format!("{e:#}"));
                None
            }
            own => own.and_then(Result::ok).flatten(),
        };
        let model = own.unwrap_or_else(Model::built_in);
        let name = model.name.clone();
        match LearnedEyes::load(rt, model, &root.join("scene")) {
            Ok(m) => f.bird = Some(m),
            Err(e) => f.errors.push(format!("{name}: {e:#}")),
        }
        f
    }

    /// The models that loaded.
    pub fn names(&self) -> Vec<String> {
        self.model_for("bird").map(str::to_string).into_iter().collect()
    }

    /// The name of the loaded model that takes animals of this class.
    pub fn model_for(&self, class: &str) -> Option<&str> {
        self.bird.as_ref().filter(|_| class == "bird").map(|m| m.model.name.as_str())
    }

    /// True when a loaded model takes animals of this class.
    pub fn takes(&self, class: &str) -> bool {
        self.model_for(class).is_some()
    }

    /// The subject's head in `pic`, a photo of this EXIF orientation, by its class; None for animals no
    /// loaded model takes.
    pub fn find(&mut self, pic: &RgbImage, subject: &Subject, orientation: u16) -> Result<Option<Head>> {
        match &mut self.bird {
            Some(m) if subject.class == "bird" => m.find(pic, subject.bbox, orientation).map(Some),
            _ => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kp(name: &str, x: f64, y: f64, conf: f64) -> Keypoint {
        Keypoint { name: name.into(), x, y, conf }
    }

    #[test]
    fn the_seen_eye_with_the_best_confidence_is_measured() {
        let head = |l: f64, r: f64| Head {
            model: "m".into(),
            keypoints: vec![kp("beak", 0.1, 0.1, 1.0), kp("left_eye", 0.2, 0.2, l), kp("right_eye", 0.3, 0.3, r)],
            eye_r: None,
        };
        let h = head(0.4, 0.9);
        assert_eq!((h.eye().map(|k| k.name.as_str()), h.eyes_seen()), (Some("right_eye"), 1));
        let h = head(1.6, 1.3);
        assert_eq!((h.eye().map(|k| k.name.as_str()), h.eyes_seen()), (Some("left_eye"), 2));
        let h = head(0.3, 0.2);
        assert_eq!((h.eye(), h.eyes_seen()), (None, 0));
    }

    #[test]
    fn the_old_bird_models_eye_needs_more_confidence() {
        let head = |model: &str, conf: f64| Head {
            model: model.into(),
            keypoints: vec![kp("left_eye", 0.2, 0.2, conf)],
            eye_r: None,
        };
        assert_eq!(head(BIRD_MODEL, 0.65).eye(), None, "under the bird line: not seen");
        assert_eq!(head(BIRD_MODEL, 0.65).eyes_seen(), 0);
        assert!(head(BIRD_MODEL, 0.7).eye().is_some());
        assert!(head("learned-eye", 0.65).eye().is_some(), "the others keep SEEN");
    }
}
