//! What the model's weights say of a frame (spec §15): each feature divided by its scale, times its
//! weight. The chance that the user keeps one frame over another is `sigmoid` of their scores' lead.

use pickadee_engine::facts::Facts;

use crate::features::matrix;

pub fn sigmoid(z: f64) -> f64 {
    1.0 / (1.0 + (-z).exp())
}

/// Each frame's score (None: no facts): higher is the frame the user would rather keep. Scores
/// compare only within the burst.
pub fn scores(weights: &[f64], scale: &[f64], burst: &[Option<&Facts>]) -> Vec<Option<f64>> {
    matrix(burst)
        .into_iter()
        .map(|row| row.map(|x| x.iter().zip(weights.iter().zip(scale)).map(|(x, (w, s))| w * x / s).sum()))
        .collect()
}
