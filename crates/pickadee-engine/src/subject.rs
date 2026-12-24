//! Which animal is the subject (spec §11.3; Pickadee's locator rules, adapted from mask components
//! to boxes). In order, the first match wins:
//! - **af**: the AF point is inside a box (the smallest such box), or within 3% of the long edge
//!   of the nearest box;
//! - **mismatch**: there is an AF point but no box near it. The subject is the best-scoring box.
//!   An AF point off every animal is a sign of missed focus;
//! - **largest**: no AF point (Nikon, DNG); the largest box.

use serde::{Deserialize, Serialize};

use crate::detect::Detection;

/// How close (as a fraction of the long edge) the AF point must be to a box to pick it.
pub const NEAR: f64 = 0.03;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Rule {
    Af,
    Mismatch,
    Largest,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Subject {
    /// x0, y0, x1, y1 as fractions of the frame.
    pub bbox: [f64; 4],
    pub score: f64,
    pub class: String,
    pub rule: Rule,
}

fn area(b: &[f64; 4]) -> f64 {
    (b[2] - b[0]) * (b[3] - b[1])
}

/// The subject among `dets` (fractions of a frame `aspect` = width / height wide).
pub fn locate(dets: &[Detection], af: Option<(f64, f64)>, aspect: f64) -> Option<Subject> {
    let pick = |d: &Detection, rule| Some(Subject { bbox: d.bbox, score: d.score, class: d.class.clone(), rule });
    let Some((ax, ay)) = af else {
        return dets.iter().max_by(|a, b| area(&a.bbox).total_cmp(&area(&b.bbox))).and_then(|d| pick(d, Rule::Largest));
    };
    // Fractions of the width and height, in units of the long edge.
    let (kx, ky) = if aspect >= 1.0 { (1.0, 1.0 / aspect) } else { (aspect, 1.0) };
    let distance = |b: &[f64; 4]| {
        let dx = (b[0] - ax).max(ax - b[2]).max(0.0) * kx;
        let dy = (b[1] - ay).max(ay - b[3]).max(0.0) * ky;
        dx.hypot(dy)
    };
    let inside =
        dets.iter().filter(|d| distance(&d.bbox) == 0.0).min_by(|a, b| area(&a.bbox).total_cmp(&area(&b.bbox)));
    if let Some(d) = inside {
        return pick(d, Rule::Af);
    }
    let nearest = dets.iter().min_by(|a, b| distance(&a.bbox).total_cmp(&distance(&b.bbox)))?;
    if distance(&nearest.bbox) <= NEAR {
        return pick(nearest, Rule::Af);
    }
    dets.iter().max_by(|a, b| a.score.total_cmp(&b.score)).and_then(|d| pick(d, Rule::Mismatch))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(bbox: [f64; 4], score: f64) -> Detection {
        Detection { bbox, score, class: "bird".into() }
    }

    #[test]
    fn follows_pickadees_rules() {
        let dets = vec![d([0.1, 0.1, 0.3, 0.4], 0.9), d([0.5, 0.5, 0.9, 0.95], 0.6), d([0.55, 0.6, 0.65, 0.7], 0.5)];
        let aspect = 1.5;
        let s = locate(&dets, Some((0.6, 0.65)), aspect).unwrap();
        assert_eq!((s.bbox, s.rule), (dets[2].bbox, Rule::Af), "inside two boxes: the smaller");
        let s = locate(&dets, Some((0.31, 0.2)), aspect).unwrap();
        assert_eq!((s.bbox, s.rule), (dets[0].bbox, Rule::Af), "1% of the long edge outside");
        let s = locate(&dets, Some((0.1, 0.43)), aspect).unwrap();
        assert_eq!(s.rule, Rule::Af, "0.03 of the height is 0.02 of the long edge");
        let s = locate(&dets, Some((0.45, 0.05)), aspect).unwrap();
        assert_eq!((s.bbox, s.rule), (dets[0].bbox, Rule::Mismatch), "far from all: the best score");
        let s = locate(&dets, None, aspect).unwrap();
        assert_eq!((s.bbox, s.rule), (dets[1].bbox, Rule::Largest));
        assert_eq!(locate(&[], Some((0.5, 0.5)), aspect), None);
    }
}
