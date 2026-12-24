//! Finding animals (spec §11.3 step 2) with a detector exported by `tools/export_detectors.py`.
//! Its sidecar JSON says the input size, tensor names and which classes are animals. Output rows
//! are x1, y1, x2, y2 in input pixels, then score and class; anything after is ignored (YOLOE's
//! mask coefficients). Boxes come back as fractions of the picture, best first, with overlapping
//! boxes of any class merged (YOLOE can call one bird both "bird" and "insect").

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use anyhow::{Context, Result, bail};
use image::RgbImage;
use image::imageops::FilterType;
use ort::session::Session;
use ort::value::Tensor;
use serde::{Deserialize, Serialize};

use crate::runtime::Runtime;

/// Detections below this score are dropped.
pub const MIN_SCORE: f32 = 0.25;
/// Boxes overlapping a better one by more than this are the same animal.
const SAME_ANIMAL_IOU: f64 = 0.7;

/// The sidecar JSON written by tools/export_detectors.py.
#[derive(Clone, Debug, Deserialize)]
pub struct DetectorInfo {
    pub name: String,
    pub file: String,
    pub input: usize,
    pub input_name: String,
    pub output_name: String,
    pub letterbox_fill: u8,
    pub classes: BTreeMap<String, String>,
    pub animal_classes: Vec<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Detection {
    /// x0, y0, x1, y1 as fractions of the picture.
    pub bbox: [f64; 4],
    pub score: f64,
    pub class: String,
}

/// How the picture sits in the square input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letterbox {
    pub scale: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub width: u32,
    pub height: u32,
}

pub struct Detector {
    info: DetectorInfo,
    animals: HashMap<i64, String>,
    session: Session,
}

impl Detector {
    /// Loads `<dir>/<name>.json` and its model on the runtime's device.
    pub fn load(rt: &mut Runtime, dir: &Path, name: &str) -> Result<Self> {
        let sidecar = dir.join(format!("{name}.json"));
        let info: DetectorInfo =
            serde_json::from_slice(&std::fs::read(&sidecar).with_context(|| format!("reading {}", sidecar.display()))?)
                .with_context(|| format!("reading {}", sidecar.display()))?;
        let model = std::fs::read(dir.join(&info.file)).with_context(|| format!("reading {}", info.file))?;
        let animals = info
            .animal_classes
            .iter()
            .filter_map(|id| info.classes.get(&id.to_string()).map(|n| (*id, n.clone())))
            .collect();
        let session = rt.session(&model)?;
        Ok(Detector { info, animals, session })
    }

    pub fn name(&self) -> &str {
        &self.info.name
    }

    /// From now on ONNX Runtime refuses every run, as it does once the graphics card is gone.
    #[cfg(test)]
    pub(crate) fn fail_from_now(&mut self) {
        self.info.input_name = "gone".into();
    }

    pub fn detect(&mut self, img: &RgbImage) -> Result<Vec<Detection>> {
        let side = self.info.input;
        let (data, lb) = letterbox(img, side, self.info.letterbox_fill);
        let input = Tensor::from_array(([1usize, 3, side, side], data))?;
        let outputs = self.session.run(ort::inputs![self.info.input_name.as_str() => input])?;
        let (shape, rows) = outputs[self.info.output_name.as_str()].try_extract_tensor::<f32>()?;
        let cols = *shape.last().context("the output has no shape")? as usize;
        if cols < 6 {
            bail!("expected rows of at least 6 values, got {cols}");
        }
        Ok(decode(rows, cols, &lb, &self.animals, MIN_SCORE))
    }
}

/// The picture resized into a `side`×`side` square, centred on `fill` grey; RGB planes, 0–1.
pub fn letterbox(img: &RgbImage, side: usize, fill: u8) -> (Vec<f32>, Letterbox) {
    let (w, h) = img.dimensions();
    let scale = side as f32 / w.max(h) as f32;
    let nw = ((w as f32 * scale).round() as u32).clamp(1, side as u32);
    let nh = ((h as f32 * scale).round() as u32).clamp(1, side as u32);
    let resized = image::imageops::resize(img, nw, nh, FilterType::Triangle);
    let (pad_x, pad_y) = ((side as u32 - nw) / 2, (side as u32 - nh) / 2);
    let plane = side * side;
    let mut data = vec![f32::from(fill) / 255.0; 3 * plane];
    for (x, y, p) in resized.enumerate_pixels() {
        let i = (y + pad_y) as usize * side + (x + pad_x) as usize;
        for c in 0..3 {
            data[c * plane + i] = f32::from(p[c]) / 255.0;
        }
    }
    (data, Letterbox { scale, pad_x: pad_x as f32, pad_y: pad_y as f32, width: w, height: h })
}

/// Animal boxes from output rows of `cols` values, best first, overlaps merged.
pub fn decode(
    rows: &[f32],
    cols: usize,
    lb: &Letterbox,
    animals: &HashMap<i64, String>,
    min_score: f32,
) -> Vec<Detection> {
    let fx = |v: f32| f64::from(((v - lb.pad_x) / lb.scale / lb.width as f32).clamp(0.0, 1.0));
    let fy = |v: f32| f64::from(((v - lb.pad_y) / lb.scale / lb.height as f32).clamp(0.0, 1.0));
    let mut found: Vec<Detection> = rows
        .chunks_exact(cols)
        .filter(|r| r[4] >= min_score)
        .filter_map(|r| {
            let class = animals.get(&(r[5].round() as i64))?;
            Some(Detection {
                bbox: [fx(r[0]), fy(r[1]), fx(r[2]), fy(r[3])],
                score: f64::from(r[4]),
                class: class.clone(),
            })
        })
        .collect();
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Detection> = Vec::new();
    for d in found {
        if kept.iter().all(|k| iou(&k.bbox, &d.bbox) < SAME_ANIMAL_IOU) {
            kept.push(d);
        }
    }
    kept
}

/// Intersection over union of two boxes.
pub fn iou(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let w = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
    let h = (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    let inter = w * h;
    let union = (a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - inter;
    if union > 0.0 { inter / union } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterbox_keeps_the_picture_centred_on_grey() {
        let img = RgbImage::from_pixel(200, 100, image::Rgb([255, 0, 0]));
        let (data, lb) = letterbox(&img, 64, 114);
        assert_eq!(data.len(), 3 * 64 * 64);
        assert_eq!((lb.pad_x, lb.pad_y, lb.width, lb.height), (0.0, 16.0, 200, 100));
        assert!((lb.scale - 0.32).abs() < 1e-6);
        let at = |c: usize, x: usize, y: usize| data[c * 64 * 64 + y * 64 + x];
        assert_eq!((at(0, 10, 20), at(1, 10, 20)), (1.0, 0.0), "red inside");
        assert!((at(0, 10, 5) - 114.0 / 255.0).abs() < 1e-6, "grey in the bar");
    }

    #[test]
    fn rows_become_animal_boxes_in_picture_fractions() {
        // A 1280×960 picture letterboxed into 640: scale 0.5, 80 px bars top and bottom.
        let lb = Letterbox { scale: 0.5, pad_x: 0.0, pad_y: 80.0, width: 1280, height: 960 };
        let animals: HashMap<i64, String> = [(14, "bird".to_string()), (15, "cat".to_string())].into();
        #[rustfmt::skip]
        let rows = [
            64.0, 128.0, 320.0, 320.0, 0.9, 14.0, 7.0,  // bird, with an extra column
            66.0, 130.0, 318.0, 322.0, 0.6, 15.0, 7.0,  // the same animal as a cat: merged away
            0.0, 80.0, 10.0, 90.0, 0.1, 14.0, 7.0,      // too faint
            100.0, 100.0, 200.0, 200.0, 0.95, 0.0, 7.0, // a person: not an animal
            400.0, 320.0, 600.0, 480.0, 0.5, 15.0, 7.0, // a cat
        ];
        let found = decode(&rows, 7, &lb, &animals, MIN_SCORE);
        assert_eq!(found.len(), 2);
        let close = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
        assert!(close(found[0].bbox, [0.1, 0.1, 0.5, 0.5]), "{:?}", found[0]);
        assert_eq!((found[0].class.as_str(), found[0].score > 0.89), ("bird", true));
        assert!(close(found[1].bbox, [0.625, 0.5, 0.9375, 0.83333]), "{:?}", found[1]);
    }

    #[test]
    fn iou_ignores_how_the_axes_are_scaled() {
        assert!((iou(&[0.0, 0.0, 0.5, 0.5], &[0.25, 0.0, 0.75, 0.5]) - 1.0 / 3.0).abs() < 1e-9);
        assert_eq!(iou(&[0.0, 0.0, 0.1, 0.1], &[0.5, 0.5, 0.6, 0.6]), 0.0);
    }
}
