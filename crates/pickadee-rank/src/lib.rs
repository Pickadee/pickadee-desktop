//! The personal ranker, as Pickadee uses it (spec §15): a model of which frame of a burst the user
//! keeps, that puts a burst's frames in order. Pickadee Training, a separate program, learns it from
//! the user's own decisions on this computer; nothing here learns.
//!
//! - `features` turns a frame's engine facts into numbers, compared within its burst.
//! - `score` weighs them.
//! - `eval` is how the model did on bursts it wasn't trained on: its gate, and the lead at which a
//!   5★ may be proposed.
//! - `model` is the file both programs share (`ranker.json`) and the order it gives a burst
//!   (`ranking`).
//!
//! Nothing here reads a photo or the catalog: the callers hand over facts.

pub mod eval;
pub mod features;
pub mod model;
pub mod score;

pub use eval::{Eval, FiveStar, Gate, Holdout};
pub use features::FEATURES;
pub use model::{Counts, Learned, Model, ranking};

#[cfg(test)]
pub(crate) mod testkit;
