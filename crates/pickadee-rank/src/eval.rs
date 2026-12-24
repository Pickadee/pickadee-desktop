//! How good the ranker is (spec §15's gate), as its file says: Pickadee Training tests it on bursts
//! it wasn't trained on and writes the result with the model. Pickadee gives bursts the ranker's
//! order only once the gate is passed, and a 5★ only past the lead proven there.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Holdout {
    /// Each event judged by a model trained on the other events.
    Events,
    /// Too few events: each burst judged by a model trained on the other bursts.
    Bursts,
}

/// The lead at which a 5★ is proposed, and its record on held-out bursts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FiveStar {
    /// The top frame's chance of beating the runner-up, from 0.5 to 1.
    pub margin: f64,
    /// Held-out bursts at or past the margin.
    pub picks: usize,
    /// … whose top frame was the user's top pick (5★, or a sample's `best`).
    pub right: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gate {
    pub passed: bool,
    /// One sentence for Settings.
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Eval {
    pub holdout: Holdout,
    /// Events and sample days with scored bursts.
    pub groups: usize,
    /// Scored bursts: each was judged by a model that hadn't seen it.
    pub bursts: usize,
    /// Bursts whose top frame is a keeper: by the ranker (among the frames the app orders, as
    /// `model::ranking` does),
    pub ranker: usize,
    /// by eye sharpness alone,
    pub eye: usize,
    /// by the fixed rule, whose pick the ranker's would replace (`rule_order`'s first decided
    /// frame; the checks play no part here, as the eval has no thresholds),
    pub rule: usize,
    /// and what picking a frame at random would score, in bursts.
    pub chance: f64,
    /// Bursts whose ranker top frame is the user's top pick.
    pub top_pick: usize,
    pub five_star: Option<FiveStar>,
    pub gate: Gate,
}
