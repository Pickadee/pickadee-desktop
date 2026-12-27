//! The facts of one photo (spec §11.3):
//! - plain sharpness (plan 2a): in Pickadee's 640×640 window at the AF point (on the green plane that
//!   is 320×320), and over the whole frame;
//! - subject facts (plan 2c), when a detector ran: which animal is the subject (`subject`), the
//!   sharpness inside its box and of the background around it, its share of the frame and the
//!   frame edges it touches.
//! - eye facts (plan 2d), when an eye model found the subject's head: its keypoints, the eye it
//!   measures, and the sharpness in a window around that eye sized from the head;
//! - exposure facts (plan 2e): the share of the subject box that is clipped and its median level,
//!   and the name of the eye model that looked at the subject, even when it found no head;
//! - the user's eye mark (Cull two piles): when a photo has one, the eye is measured there instead,
//!   and `eye_source` says so;
//! - whether anything in the frame is in focus at all: its sharpest part against the
//!   sensor's noise, with the ISO it is read against;
//! - species facts (plan 2f): the species model's five most likely names for the subject
//!   (`pipeline::with_look` copies them in), and its 64 most likely taxa, for the region filter
//!   (plan 2g).

use pickadee_raw::CfaImage;
use serde::{Deserialize, Serialize};

use crate::detect::Detection;
use crate::eye::{Head, Keypoint, SEEN};
use crate::green::{Plane, detail_peak, green_plane};
use crate::measures::{laplacian_variance, laplacian_variance_outside, smoothed_laplacian_variance, tenengrad};
use crate::species::{Candidate, Guess};
use crate::subject::{Subject, locate};

/// Window side on the green plane: 320 cells = Pickadee's 640×640 photosites.
pub const WINDOW: usize = 320;
/// Smallest eye window, in green cells.
pub const EYE_WINDOW_MIN: usize = 24;
/// Head keypoints the eye window is sized from, and that say whether a mark is on the head.
const HEAD_POINTS: [&str; 6] = ["left_eye", "right_eye", "eye", "beak", "head_top", "nose"];
/// The eye window's side over the eye's radius, when the model says the eye's size (the learned one): about what
/// the window sized from the head comes to, so sharpness stays comparable between the two.
const WINDOW_BY_RADIUS: f64 = 8.0;

/// Where a photo's measured eye comes from: the eye model, or the user's mark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EyeSource {
    #[default]
    Model,
    Mark,
}

/// Facts as the engine measured them. Read back (saved in the catalog, the samples' cache or the
/// worker's answer), the eye is taken as today's eye line has it (`trust_eyes`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Facts {
    /// False when the photo has no AF point and the window sat at the centre.
    pub af_used: bool,
    pub lap_af: f64,
    pub lap_af_smooth: f64,
    pub ten_af: f64,
    pub lap_full: f64,
    /// The detector that ran; None when there was none (no models, no preview).
    #[serde(default)]
    pub detector: Option<String>,
    /// Animals the detector found.
    #[serde(default)]
    pub animals: usize,
    #[serde(default)]
    pub subject: Option<Subject>,
    /// Laplacian variance inside the subject box, on the green plane.
    #[serde(default)]
    pub lap_subject: Option<f64>,
    /// The same outside the subject box grown by 10% on each side.
    #[serde(default)]
    pub lap_background: Option<f64>,
    /// The box's share of the frame.
    #[serde(default)]
    pub subject_area: Option<f64>,
    /// Frame edges the box touches (within 0.5%): "left", "top", "right", "bottom".
    #[serde(default)]
    pub edges: Vec<String>,
    /// The subject's head: keypoints from the eye model, as fractions of the frame.
    #[serde(default)]
    pub head: Option<Head>,
    /// Eyes seen: 0, 1 (profile) or 2 (facing the camera).
    #[serde(default)]
    pub eyes_seen: usize,
    /// The measured eye (the more confident seen one), as fractions of the frame.
    #[serde(default)]
    pub eye: Option<(f64, f64)>,
    /// Where `eye` comes from: the eye model, or the user's mark (measured there instead).
    #[serde(default)]
    pub eye_source: EyeSource,
    /// The eye window's side in green cells (2 sensor pixels each).
    #[serde(default)]
    pub eye_window: Option<usize>,
    /// Laplacian variance in the eye window, on the green plane.
    #[serde(default)]
    pub lap_eye: Option<f64>,
    /// The eye model that looked at the subject (even if it found no head); None when none did.
    #[serde(default)]
    pub eye_model: Option<String>,
    /// Share of the subject box's green cells at or above `CLIP` of white.
    #[serde(default)]
    pub clipped_subject: Option<f64>,
    /// Median green level in the subject box: linear, 0–1 between black and white.
    #[serde(default)]
    pub level_subject: Option<f64>,
    /// The species model that named the subject; None when none did.
    #[serde(default)]
    pub species_model: Option<String>,
    /// Its five most likely names for the subject, most likely first.
    #[serde(default)]
    pub species: Vec<Guess>,
    /// The species model's most likely taxa (`species::CANDIDATES`) before names add up, for the
    /// region filter (plan 2g).
    #[serde(default)]
    pub species_taxa: Vec<Candidate>,
    /// The raw's width over its height (cropped), so the species model can find the subject on
    /// the preview again once its burst is measured (`species::to_name`); None in older facts.
    #[serde(default)]
    pub aspect: Option<f64>,
    /// How far the sharpest part of the frame stands above the sensor's noise
    /// (`green::detail_peak`); None in older facts.
    #[serde(default)]
    pub detail_peak: Option<f64>,
    /// The ISO the photo was taken at, which `detail_peak` is read against; set by the caller from
    /// the raw's metadata (`facts` sees only the sensor data). None when unknown.
    #[serde(default)]
    pub iso: Option<u32>,
    /// Measured on the camera's own picture, not on sensor data (`worker::measured_on`): it is judged by
    /// lines of its own (`suggest`). False in older facts, a HEIF's too.
    #[serde(default)]
    pub on_jpeg: bool,
    /// That picture was too small to read sharpness on (`worker::MIN_PICTURE`).
    #[serde(default)]
    pub small_jpeg: bool,
}

impl Serialize for Facts {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        Facts::serialize(self, s)
    }
}

impl<'de> Deserialize<'de> for Facts {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Facts, D::Error> {
        let mut f = Facts::deserialize(d)?;
        f.trust_eyes();
        Ok(f)
    }
}

impl Facts {
    /// The eye as the head's eye line has it now (`Head::eye`): facts measured when the bird
    /// model's eye counted from SEEN lose an eye under BIRD_EYE_SEEN, with its window and its
    /// sharpness, and count the eyes seen again. The user's mark is never dropped. Doing it again
    /// changes nothing.
    fn trust_eyes(&mut self) {
        let Some(head) = &self.head else { return };
        self.eyes_seen = head.eyes_seen();
        if self.eye_source == EyeSource::Model && self.eye.is_some() && head.eye().is_none() {
            self.eye = None;
            self.eye_window = None;
            self.lap_eye = None;
        }
    }
}

/// A green cell at or above this share of white counts as clipped.
pub const CLIP: f32 = 0.98;

/// The share of cells at or above `CLIP` and the median, from a 1024-bin histogram (a full sort
/// of a big box would take too long).
pub fn exposure(p: &Plane) -> (f64, f64) {
    const BINS: usize = 1024;
    let mut hist = [0usize; BINS];
    let mut clipped = 0usize;
    for &v in &p.data {
        hist[((v.clamp(0.0, 1.0) * (BINS - 1) as f32).round()) as usize] += 1;
        clipped += usize::from(v >= CLIP);
    }
    let n = p.data.len().max(1);
    let (mut seen, mut median) = (0usize, 0.0);
    for (i, c) in hist.iter().enumerate() {
        seen += c;
        if seen * 2 >= n {
            median = i as f64 / (BINS - 1) as f64;
            break;
        }
    }
    (clipped as f64 / n as f64, median)
}

/// The eye window's side in green cells for an eye of radius `r`, a fraction of the frame's width of `w` cells.
pub fn sized_window(r: f64, w: f64) -> usize {
    ((WINDOW_BY_RADIUS * r * w).round() as usize).clamp(EYE_WINDOW_MIN, WINDOW)
}

/// The eye window's side in green cells: from the eye's size when the model says it, else twice the
/// distance from the eye to the nearest other seen head keypoint (the head's scale), or a tenth of the
/// subject box's long side when no other is seen; between EYE_WINDOW_MIN and WINDOW. `w`×`h` is the green
/// plane.
pub fn eye_window(head: &Head, eye: &Keypoint, bbox: [f64; 4], w: usize, h: usize) -> usize {
    let (w, h) = (w as f64, h as f64);
    if let Some(r) = head.eye_r {
        return sized_window(r, w);
    }
    let nearest = HEAD_POINTS
        .iter()
        .filter(|n| **n != eye.name)
        .filter_map(|n| head.get(n))
        .filter(|k| k.conf >= SEEN)
        .map(|k| ((k.x - eye.x) * w).hypot((k.y - eye.y) * h))
        .filter(|d| *d > 0.0)
        .min_by(f64::total_cmp);
    let side = match nearest {
        Some(d) => 2.0 * d,
        None => 0.1 * ((bbox[2] - bbox[0]) * w).max((bbox[3] - bbox[1]) * h),
    };
    (side.round() as usize).clamp(EYE_WINDOW_MIN, WINDOW)
}

/// Facts for a cropped sensor image; `af` is the AF point as fractions of the image. `found` is
/// the detector's name and its boxes (fractions of the same image), when one ran. `eye` is the
/// eye model that looked at the subject and the head it found there, if any (the caller ran the
/// same `locate`). `mark` is the user's eye mark, as fractions of the image: the eye is then
/// measured there instead of where the model put it.
pub fn facts(
    img: &CfaImage,
    af: Option<(f64, f64)>,
    found: Option<(&str, &[Detection])>,
    eye: Option<(&str, Option<&Head>)>,
    mark: Option<(f64, f64)>,
) -> Option<Facts> {
    let plane = green_plane(img)?;
    let (fx, fy) = af.unwrap_or((0.5, 0.5));
    let cx = (fx.clamp(0.0, 1.0) * plane.width as f64) as usize;
    let cy = (fy.clamp(0.0, 1.0) * plane.height as f64) as usize;
    let window = plane.window(cx, cy, WINDOW);
    let mut f = Facts {
        af_used: af.is_some(),
        lap_af: laplacian_variance(&window),
        lap_af_smooth: smoothed_laplacian_variance(&window),
        ten_af: tenengrad(&window),
        lap_full: laplacian_variance(&plane),
        detail_peak: detail_peak(img),
        ..Facts::default()
    };
    if let Some((detector, dets)) = found {
        f.detector = Some(detector.to_string());
        f.animals = dets.len();
        f.subject = locate(dets, af, img.width as f64 / img.height as f64);
        if let Some(s) = &f.subject {
            let [x0, y0, x1, y1] = s.bbox;
            let cell = |v: f64, n: usize| ((v.clamp(0.0, 1.0) * n as f64).round() as usize).min(n);
            let (w, h) = (plane.width, plane.height);
            let rect = [cell(x0, w), cell(y0, h), cell(x1, w), cell(y1, h)];
            let region = plane.region(rect);
            f.lap_subject = Some(laplacian_variance(&region));
            let (clipped, level) = exposure(&region);
            f.clipped_subject = Some(clipped);
            f.level_subject = Some(level);
            let (gx, gy) = ((x1 - x0) * 0.1, (y1 - y0) * 0.1);
            let grown = [cell(x0 - gx, w), cell(y0 - gy, h), cell(x1 + gx, w), cell(y1 + gy, h)];
            f.lap_background = Some(laplacian_variance_outside(&plane, grown));
            f.subject_area = Some((x1 - x0) * (y1 - y0));
            const EDGE: f64 = 0.005;
            for (touches, name) in
                [(x0 <= EDGE, "left"), (y0 <= EDGE, "top"), (x1 >= 1.0 - EDGE, "right"), (y1 >= 1.0 - EDGE, "bottom")]
            {
                if touches {
                    f.edges.push(name.to_string());
                }
            }
            if let Some((model, _)) = eye {
                f.eye_model = Some(model.to_string());
            }
            if let Some(head) = eye.and_then(|(_, h)| h) {
                f.eyes_seen = head.eyes_seen();
                if let Some(eye) = head.eye() {
                    let side = eye_window(head, eye, s.bbox, plane.width, plane.height);
                    let cx = (eye.x.clamp(0.0, 1.0) * plane.width as f64) as usize;
                    let cy = (eye.y.clamp(0.0, 1.0) * plane.height as f64) as usize;
                    f.eye = Some((eye.x, eye.y));
                    f.eye_window = Some(side);
                    f.lap_eye = Some(laplacian_variance(&plane.window(cx, cy, side)));
                }
                f.head = Some(head.clone());
            }
        }
    }
    // The user's mark. Inside the head (the seen head keypoints' box, grown by half its size, at
    // least by the model's window, on each side): the model's window if it has one, else a window
    // sized from the head at the mark. Outside the head: a tenth of the subject box's long side
    // (clamped). No subject: EYE_WINDOW_MIN * 2.
    if let Some((mx, my)) = mark {
        let (mx, my) = (mx.clamp(0.0, 1.0), my.clamp(0.0, 1.0));
        let (w, h) = (plane.width, plane.height);
        let in_head = f.head.as_ref().and_then(|head| {
            let seen: Vec<&Keypoint> =
                head.keypoints.iter().filter(|k| k.conf >= SEEN && HEAD_POINTS.contains(&k.name.as_str())).collect();
            if seen.is_empty() {
                return None;
            }
            let min = |v: fn(&Keypoint) -> f64| seen.iter().map(|k| v(k)).fold(f64::INFINITY, f64::min);
            let max = |v: fn(&Keypoint) -> f64| seen.iter().map(|k| v(k)).fold(f64::NEG_INFINITY, f64::max);
            let (x0, x1, y0, y1) = (min(|k| k.x), max(|k| k.x), min(|k| k.y), max(|k| k.y));
            let m = f.eye_window.unwrap_or(EYE_WINDOW_MIN) as f64;
            let gx = ((x1 - x0) / 2.0).max(m / w as f64);
            let gy = ((y1 - y0) / 2.0).max(m / h as f64);
            let inside = mx >= x0 - gx && mx <= x1 + gx && my >= y0 - gy && my <= y1 + gy;
            inside.then_some(head)
        });
        let from_subject = |s: &Option<Subject>| match s {
            Some(s) => {
                let long = ((s.bbox[2] - s.bbox[0]) * w as f64).max((s.bbox[3] - s.bbox[1]) * h as f64);
                ((0.1 * long).round() as usize).clamp(EYE_WINDOW_MIN, WINDOW)
            }
            None => EYE_WINDOW_MIN * 2,
        };
        let side = match (in_head, f.eye_window, &f.subject) {
            (Some(_), Some(model), _) => model,
            (Some(head), None, Some(s)) => {
                let at_mark = Keypoint { name: "mark".into(), x: mx, y: my, conf: 1.0 };
                eye_window(head, &at_mark, s.bbox, w, h)
            }
            _ => from_subject(&f.subject),
        };
        let cx = (mx * w as f64) as usize;
        let cy = (my * h as f64) as usize;
        f.eye = Some((mx, my));
        f.eye_window = Some(side);
        f.eye_source = EyeSource::Mark;
        f.lap_eye = Some(laplacian_variance(&plane.window(cx, cy, side)));
    }
    Some(f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::Detection;
    use crate::green::tests::cfa;
    use crate::subject::Rule;
    use pickadee_raw::CfaImage;

    #[test]
    fn sharpness_is_measured_at_the_af_point() {
        // Left half: fine detail; right half: flat.
        let img = cfa(1600, 800, "RGGB", |x, _| if x < 800 && (x / 2) % 2 == 0 { 900 } else { 300 });
        let left = facts(&img, Some((0.25, 0.5)), None, None, None).unwrap();
        let right = facts(&img, Some((0.75, 0.5)), None, None, None).unwrap();
        assert!(left.af_used && right.af_used);
        assert!(left.lap_af > 0.0 && right.lap_af == 0.0, "{left:?} {right:?}");
        assert_eq!(left.lap_full, right.lap_full, "the whole-frame value doesn't depend on the AF point");
        let centre = facts(&img, None, None, None, None).unwrap();
        assert!(!centre.af_used);
    }

    #[test]
    fn subject_facts_come_from_the_box() {
        // Detail in the left half, flat on the right.
        let img = cfa(1600, 800, "RGGB", |x, _| if x < 800 && (x / 2) % 2 == 0 { 900 } else { 300 });
        let bird = Detection { bbox: [0.0, 0.25, 0.4, 0.75], score: 0.9, class: "bird".into() };
        let f = facts(&img, Some((0.2, 0.5)), Some(("test-det", &[bird][..])), None, None).unwrap();
        let s = f.subject.clone().unwrap();
        assert_eq!((s.rule, f.animals, f.detector.as_deref()), (Rule::Af, 1, Some("test-det")));
        assert!(f.lap_subject.unwrap() > 0.0);
        assert!((f.subject_area.unwrap() - 0.2).abs() < 1e-9);
        assert_eq!(f.edges, vec!["left".to_string()]);
        assert!(f.lap_background.unwrap() < f.lap_subject.unwrap());
        let none = facts(&img, None, Some(("test-det", &[][..])), None, None).unwrap();
        assert_eq!((none.subject, none.animals, none.lap_subject), (None, 0, None));
        let no_detector = facts(&img, None, None, None, None).unwrap();
        assert_eq!(no_detector.detector, None);
    }

    fn head(points: &[(&str, f64, f64, f64)]) -> Head {
        Head {
            model: "test-eye".into(),
            keypoints: points.iter().map(|&(n, x, y, c)| Keypoint { name: n.into(), x, y, conf: c }).collect(),
            eye_r: None,
        }
    }

    #[test]
    fn the_eye_window_is_sized_from_the_head() {
        let bbox = [0.4, 0.4, 0.6, 0.8];
        // The head top 0.05 of the height (25 cells of 500) above the eye: a 50-cell window.
        let h = head(&[("left_eye", 0.5, 0.5, 0.9), ("head_top", 0.5, 0.45, 0.9), ("beak", 0.9, 0.5, 0.9)]);
        assert_eq!(eye_window(&h, h.eye().unwrap(), bbox, 1000, 500), 50, "the nearest seen keypoint");
        // Nothing else seen: a tenth of the box's long side (200 cells) is 20, raised to the minimum.
        let h = head(&[("left_eye", 0.5, 0.5, 0.9), ("head_top", 0.5, 0.45, 0.2)]);
        assert_eq!(eye_window(&h, h.eye().unwrap(), bbox, 1000, 500), EYE_WINDOW_MIN);
        // A nose far away: capped at Pickadee's window.
        let h = head(&[("right_eye", 0.1, 0.5, 1.2), ("nose", 0.9, 0.5, 1.0)]);
        assert_eq!(eye_window(&h, h.eye().unwrap(), bbox, 1000, 500), WINDOW);
        // A model that says the eye's size: 0.01 of 1000 cells is a radius of 10.
        let h = Head { eye_r: Some(0.01), ..head(&[("eye", 0.5, 0.5, 0.9)]) };
        assert_eq!((h.eyes_seen(), eye_window(&h, h.eye().unwrap(), bbox, 1000, 500)), (1, 80));
    }

    #[test]
    fn eye_facts_come_from_the_head() {
        // Detail in the left half, flat on the right.
        let img = cfa(1600, 800, "RGGB", |x, _| if x < 800 && (x / 2) % 2 == 0 { 900 } else { 300 });
        let birds = [Detection { bbox: [0.0, 0.25, 0.9, 0.75], score: 0.9, class: "bird".into() }];
        let found = Some(("test-det", &birds[..]));
        let sharp = head(&[("left_eye", 0.2, 0.5, 0.95), ("right_eye", 0.25, 0.5, 0.1), ("head_top", 0.2, 0.45, 0.9)]);
        let f = facts(&img, Some((0.2, 0.5)), found, Some(("test-eye", Some(&sharp))), None).unwrap();
        assert_eq!((f.eye, f.eyes_seen), (Some((0.2, 0.5)), 1));
        assert_eq!(f.eye_window, Some(40), "twice the 20 cells (0.05 of 400) to the head top");
        assert!(f.lap_eye.unwrap() > 0.0);
        assert_eq!(f.head.as_ref().map(|h| h.model.as_str()), Some("test-eye"));
        let soft = head(&[("left_eye", 0.75, 0.5, 0.95), ("head_top", 0.75, 0.45, 0.9)]);
        let f = facts(&img, Some((0.2, 0.5)), found, Some(("test-eye", Some(&soft))), None).unwrap();
        assert_eq!(f.lap_eye, Some(0.0), "the eye sits in the flat half");
        let hidden = head(&[("left_eye", 0.2, 0.5, 0.3)]);
        let f = facts(&img, Some((0.2, 0.5)), found, Some(("test-eye", Some(&hidden))), None).unwrap();
        assert_eq!((f.eye, f.eyes_seen, f.lap_eye, f.head.is_some()), (None, 0, None, true));
        let f = facts(&img, Some((0.2, 0.5)), found, None, None).unwrap();
        assert_eq!((f.head, f.eye), (None, None));
    }

    #[test]
    fn a_mark_moves_the_eye_window() {
        let img = cfa(1600, 800, "RGGB", |x, _| if x < 800 && (x / 2) % 2 == 0 { 900 } else { 300 });
        let bird = Detection { bbox: [0.0, 0.25, 0.6, 0.75], score: 0.9, class: "bird".into() };
        let dets = [bird];
        let at = |mark| facts(&img, Some((0.2, 0.5)), Some(("det", &dets[..])), Some(("eyes", None)), mark).unwrap();
        let none = at(None);
        assert_eq!((none.eye, none.eye_source), (None, EyeSource::Model), "no head, no mark: no eye");
        let detail = at(Some((0.2, 0.5)));
        assert_eq!((detail.eye, detail.eye_source), (Some((0.2, 0.5)), EyeSource::Mark));
        assert!(detail.lap_eye.unwrap() > 0.0);
        let flat = at(Some((0.55, 0.5)));
        assert_eq!(flat.lap_eye, Some(0.0), "measured where the mark is");
        assert_eq!(
            flat.eye_window,
            Some(((0.6 * 800.0) * 0.1_f64).round() as usize),
            "a tenth of the box's long side without a head"
        );
    }

    #[test]
    fn a_mark_near_the_head_keeps_the_models_window() {
        let img = cfa(1600, 800, "RGGB", |x, _| if x < 800 && (x / 2) % 2 == 0 { 900 } else { 300 });
        let birds = [Detection { bbox: [0.0, 0.25, 0.9, 0.75], score: 0.9, class: "bird".into() }];
        let found = Some(("det", &birds[..]));
        let h = head(&[("left_eye", 0.2, 0.5, 0.95), ("beak", 0.25, 0.5, 0.9)]);
        let at = |mark| facts(&img, Some((0.2, 0.5)), found, Some(("eyes", Some(&h))), mark).unwrap();
        let model = at(None);
        let window = model.eye_window.unwrap();
        let near = at(Some((0.21, 0.5)));
        assert_eq!((near.eye, near.eye_window, near.eye_source), (Some((0.21, 0.5)), Some(window), EyeSource::Mark));
        assert_eq!(near.head, model.head, "the model's own eye stays recoverable");
        let far = at(Some((0.5, 0.5)));
        assert_eq!(far.eye_window, Some(((0.9 * 800.0) * 0.1_f64).round() as usize));
        assert_ne!(far.eye_window, Some(window));
        // The learned model says one eye and its size: a mark beside it is on the head too.
        let h = Head { eye_r: Some(0.01), ..head(&[("eye", 0.2, 0.5, 0.95)]) };
        let near = facts(&img, None, found, Some(("eyes", Some(&h))), Some((0.21, 0.5))).unwrap();
        assert_eq!(near.eye_window, Some(64), "8 of its radius of 8 cells");
    }

    #[test]
    fn a_doubtful_birds_eye_saved_under_the_old_line_reads_as_no_eye() {
        let doubtful = Head {
            model: crate::eye::BIRD_MODEL.into(),
            keypoints: vec![
                Keypoint { name: "left_eye".into(), x: 0.3, y: 0.3, conf: 0.6 },
                Keypoint { name: "beak".into(), x: 0.35, y: 0.3, conf: 0.9 },
            ],
            eye_r: None,
        };
        let saved = Facts {
            head: Some(doubtful.clone()),
            eyes_seen: 1,
            eye: Some((0.3, 0.3)),
            eye_window: Some(40),
            lap_eye: Some(12.0),
            ..Facts::default()
        };
        let read: Facts = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!((read.eye, read.eye_window, read.lap_eye, read.eyes_seen), (None, None, None, 0));
        assert_eq!(read.head, Some(doubtful.clone()), "the head and its keypoints stay");
        let again: Facts = serde_json::from_str(&serde_json::to_string(&read).unwrap()).unwrap();
        assert_eq!(again, read, "read twice, the same");
        // The user's mark on that head stays: it is measured where they put it.
        let marked = Facts { eye_source: EyeSource::Mark, ..saved.clone() };
        let read: Facts = serde_json::from_str(&serde_json::to_string(&marked).unwrap()).unwrap();
        assert_eq!((read.eye, read.eye_window, read.lap_eye), (Some((0.3, 0.3)), Some(40), Some(12.0)));
        // A clear eye stays as it was.
        let mut clear = saved.clone();
        clear.head.as_mut().unwrap().keypoints[0].conf = 0.95;
        let read: Facts = serde_json::from_str(&serde_json::to_string(&clear).unwrap()).unwrap();
        assert_eq!(read, clear);
    }

    #[test]
    fn facts_saved_before_marks_read_as_the_models_eye() {
        let json = serde_json::to_string(&Facts::default()).unwrap();
        let mut v: serde_json::Value = serde_json::from_str(&json).unwrap();
        v.as_object_mut().unwrap().remove("eye_source");
        let f: Facts = serde_json::from_value(v).unwrap();
        assert_eq!(f.eye_source, EyeSource::Model);
    }

    fn marked(img: &CfaImage, h: Option<&Head>, birds: &[Detection], mark: Option<(f64, f64)>) -> Facts {
        let found = Some(("det", birds));
        facts(img, Some((0.2, 0.5)), found, Some(("eyes", h)), mark).unwrap()
    }

    fn detail_left() -> CfaImage {
        cfa(1600, 800, "RGGB", |x, _| if x < 800 && (x / 2) % 2 == 0 { 900 } else { 300 })
    }

    #[test]
    fn a_mark_in_a_head_with_no_eye_is_sized_from_the_head() {
        let img = detail_left();
        let birds = [Detection { bbox: [0.0, 0.25, 0.9, 0.75], score: 0.9, class: "bird".into() }];
        let h = head(&[("beak", 0.25, 0.5, 0.9), ("head_top", 0.2, 0.45, 0.9)]);
        let f = marked(&img, Some(&h), &birds, Some((0.2, 0.5)));
        // The nearest head point is the head top, 0.05 of the 400 rows = 20 cells away.
        assert_eq!(f.eye_window, Some(40), "twice the distance to the nearest head point, not a tenth of the box");
    }

    #[test]
    fn without_a_subject_the_window_is_the_minimum_doubled() {
        let img = detail_left();
        let f = facts(&img, Some((0.2, 0.5)), None, None, Some((0.2, 0.5))).unwrap();
        assert_eq!((f.eye_window, f.eye_source), (Some(EYE_WINDOW_MIN * 2), EyeSource::Mark));
    }

    #[test]
    fn a_mark_off_the_eye_beak_axis_keeps_the_models_window() {
        let img = detail_left();
        let birds = [Detection { bbox: [0.0, 0.25, 0.9, 0.75], score: 0.9, class: "bird".into() }];
        let h = head(&[("left_eye", 0.2, 0.5, 0.95), ("beak", 0.25, 0.5, 0.9)]);
        let model = marked(&img, Some(&h), &birds, None).eye_window;
        let f = marked(&img, Some(&h), &birds, Some((0.21, 0.507)));
        assert_eq!(f.eye_window, model);
    }

    #[test]
    fn shoulders_are_not_a_head() {
        let img = detail_left();
        let birds = [Detection { bbox: [0.0, 0.25, 0.9, 0.75], score: 0.9, class: "bird".into() }];
        let h = head(&[("left_shoulder", 0.1, 0.4, 0.9), ("right_shoulder", 0.4, 0.6, 0.9)]);
        let f = marked(&img, Some(&h), &birds, Some((0.25, 0.5)));
        assert_eq!(f.eye_window, Some(72), "a tenth of the box's 720 cells");
    }

    #[test]
    fn a_mark_outside_the_frame_is_clamped() {
        let img = detail_left();
        let birds = [Detection { bbox: [0.0, 0.25, 0.9, 0.75], score: 0.9, class: "bird".into() }];
        let f = marked(&img, None, &birds, Some((-0.01, 1.02)));
        assert_eq!(f.eye, Some((0.0, 1.0)));
        assert!(f.lap_eye.is_some());
        let f = marked(&img, None, &birds, Some((1.0, 0.0)));
        assert_eq!(f.eye, Some((1.0, 0.0)));
    }

    #[test]
    fn the_eye_is_measured_at_the_mark_not_the_models_eye() {
        let img = detail_left();
        let birds = [Detection { bbox: [0.0, 0.25, 0.9, 0.75], score: 0.9, class: "bird".into() }];
        let flat_eye = head(&[("left_eye", 0.75, 0.5, 0.95), ("head_top", 0.75, 0.45, 0.9)]);
        let f = marked(&img, Some(&flat_eye), &birds, Some((0.2, 0.5)));
        assert!(f.lap_eye.unwrap() > 0.0, "the mark sits in the detail");
        let detail_eye = head(&[("left_eye", 0.2, 0.5, 0.95), ("head_top", 0.2, 0.45, 0.9)]);
        let f = marked(&img, Some(&detail_eye), &birds, Some((0.75, 0.5)));
        assert_eq!(f.lap_eye, Some(0.0), "the mark sits in the flat half");
    }

    #[test]
    fn exposure_is_measured_on_the_subject() {
        // Left half white (clipped), right half at 300 of 1000.
        let img = cfa(1600, 800, "RGGB", |x, _| if x < 800 { 1000 } else { 300 });
        let half = [Detection { bbox: [0.25, 0.0, 0.75, 1.0], score: 0.9, class: "bird".into() }];
        let f = facts(&img, Some((0.5, 0.5)), Some(("d", &half[..])), None, None).unwrap();
        assert!((f.clipped_subject.unwrap() - 0.5).abs() < 0.01, "{:?}", f.clipped_subject);
        let right = [Detection { bbox: [0.6, 0.0, 1.0, 1.0], score: 0.9, class: "bird".into() }];
        let f = facts(&img, Some((0.8, 0.5)), Some(("d", &right[..])), None, None).unwrap();
        assert_eq!(f.clipped_subject, Some(0.0));
        assert!((f.level_subject.unwrap() - 0.3).abs() < 0.002, "{:?}", f.level_subject);
    }

    #[test]
    fn the_eye_model_is_named_even_when_it_found_no_head() {
        let img = cfa(1600, 800, "RGGB", |x, _| if (x / 2) % 2 == 0 { 900 } else { 300 });
        let birds = [Detection { bbox: [0.1, 0.1, 0.9, 0.9], score: 0.9, class: "bird".into() }];
        let f = facts(&img, Some((0.5, 0.5)), Some(("d", &birds[..])), Some(("eye-model", None)), None).unwrap();
        assert_eq!((f.eye_model.as_deref(), f.head.is_none(), f.eye), (Some("eye-model"), true, None));
        let f = facts(&img, Some((0.5, 0.5)), Some(("d", &birds[..])), None, None).unwrap();
        assert_eq!(f.eye_model, None, "no model looked");
    }
}
