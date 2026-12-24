//! The bird's eye from a model learned from eyes marked by hand: the one that comes with Pickadee,
//! or the user's own. Here it is only loaded and asked; how it is learned is Pickadee Training's.
//!
//! It reads what the search model sees in each cell of a picture (`cells`) and looks twice, with a small
//! network for each: at the whole bird, for about where the eye is and how large, then at a close-up cut
//! there. Both networks are three layers: 1×1 to `HIDDEN` channels, 3×3, then 1×1 to `MAPS` maps (is the eye
//! in this cell, how far from its middle across and down, the logarithm of its radius); "no eye" is read
//! from the mean of the second layer.

use std::ops::Range;
use std::path::Path;

use anyhow::{Context, Result};
use image::RgbImage;
use image::imageops::{crop_imm, overlay, rotate90, rotate180, rotate270};
use serde::Deserialize;

use crate::cells::{Cells, GRID, WIDTH};
use crate::eye::{Head, Keypoint};
use crate::runtime::Runtime;

pub const HIDDEN: usize = 64;
pub const MAPS: usize = 4;
/// The whole bird's square: the detector's box's long side times this.
pub const WHOLE: f64 = 1.25;
/// The close-up's side over the eye's radius: the median of the heads the user marked.
pub const CLOSE: f64 = 33.3;
/// The close-up's side, as shares of the whole bird's square, and at least this share of the picture's
/// shorter side.
const CLOSE_LEAST: f64 = 0.12;
const CLOSE_MOST: f64 = 0.8;
const CLOSE_FLOOR: f64 = 0.062;
/// What stands where a square runs past the picture's edge.
const GREY: u8 = 114;

/// `out` = `a` × `b` + `keep` × `out`: `a` is m×k and `b` k×n, row by row, or turned over when `at`, `bt`.
#[allow(clippy::too_many_arguments)]
pub fn mul(m: usize, k: usize, n: usize, a: &[f32], at: bool, b: &[f32], bt: bool, keep: f32, out: &mut [f32]) {
    assert!(a.len() >= m * k && b.len() >= k * n && out.len() >= m * n);
    let (ra, ca) = if at { (1, m as isize) } else { (k as isize, 1) };
    let (rb, cb) = if bt { (1, k as isize) } else { (n as isize, 1) };
    // SAFETY: the three slices hold the sizes and steps given, as asserted.
    unsafe {
        matrixmultiply::sgemm(m, k, n, 1.0, a.as_ptr(), ra, ca, b.as_ptr(), rb, cb, keep, out.as_mut_ptr(), n as isize, 1)
    }
}

/// One look's network: its weights in one list, layer by layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Net {
    /// The numbers it reads for each cell.
    pub inputs: usize,
    /// The picture's side in cells.
    pub grid: usize,
    pub weights: Vec<f32>,
}

/// What a network says of a picture, as fractions of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Says {
    /// The chance that an eye shows.
    pub eye: f32,
    pub at: (f32, f32),
    /// The eye's radius.
    pub r: f32,
}

/// What each layer gives for one picture.
#[derive(Default)]
pub struct Pass {
    pub first: Vec<f32>,
    /// `first` seen through a 3×3 window: a row for each channel and place of the window.
    pub around: Vec<f32>,
    pub second: Vec<f32>,
    pub maps: Vec<f32>,
    pub none: f32,
}

/// Each layer's weights, then its offsets: how many, and how many numbers one result reads.
pub fn parts(inputs: usize) -> [(usize, usize); 8] {
    let wide = 9 * HIDDEN;
    [
        (HIDDEN * inputs, inputs),
        (HIDDEN, inputs),
        (HIDDEN * wide, wide),
        (HIDDEN, wide),
        (MAPS * HIDDEN, HIDDEN),
        (MAPS, HIDDEN),
        (HIDDEN, HIDDEN),
        (1, HIDDEN),
    ]
}

/// Where each part is in the list.
pub fn places(inputs: usize) -> [Range<usize>; 8] {
    let mut end = 0;
    parts(inputs).map(|(n, _)| {
        end += n;
        end - n..end
    })
}

fn add_offsets(rows: &mut [f32], offsets: &[f32], n: usize, cut: bool) {
    for (row, b) in rows.chunks_exact_mut(n).zip(offsets) {
        for v in row {
            *v = if cut { (*v + b).max(0.0) } else { *v + b };
        }
    }
}

/// Calls `f(place in the window, cell, cell seen there)` for each neighbour on the grid.
pub fn window(g: usize, mut f: impl FnMut(usize, usize, usize)) {
    for k in 0..9 {
        for y in 0..g {
            for x in 0..g {
                let (sy, sx) = (y + k / 3, x + k % 3);
                if (1..=g).contains(&sy) && (1..=g).contains(&sx) {
                    f(k, y * g + x, (sy - 1) * g + sx - 1);
                }
            }
        }
    }
}

/// The chance of each cell, then of no eye.
pub fn chances(place: &[f32], none: f32) -> Vec<f32> {
    let top = place.iter().copied().fold(none, f32::max);
    let mut p: Vec<f32> = place.iter().chain([&none]).map(|v| (v - top).exp()).collect();
    let sum: f32 = p.iter().sum();
    p.iter_mut().for_each(|v| *v /= sum);
    p
}

impl Net {
    /// The network of a saved list of weights; None when the list isn't of its size.
    pub fn of(inputs: usize, grid: usize, weights: Vec<f32>) -> Option<Self> {
        let whole = weights.len() == places(inputs)[7].end && weights.iter().all(|w| w.is_finite());
        whole.then_some(Net { inputs, grid, weights })
    }

    /// `cells`: a row of cells for each number it reads.
    pub fn forward(&self, cells: &[f32], p: &mut Pass) {
        let n = self.grid * self.grid;
        let w = &self.weights;
        let [a, ab, b, bb, c, cb, no, nob] = places(self.inputs);
        p.first.resize(HIDDEN * n, 0.0);
        p.second.resize(HIDDEN * n, 0.0);
        p.maps.resize(MAPS * n, 0.0);
        mul(HIDDEN, self.inputs, n, &w[a], false, cells, false, 0.0, &mut p.first);
        add_offsets(&mut p.first, &w[ab], n, true);
        p.around.clear();
        p.around.resize(9 * HIDDEN * n, 0.0);
        for (from, to) in p.first.chunks_exact(n).zip(p.around.chunks_exact_mut(9 * n)) {
            window(self.grid, |k, cell, seen| to[k * n + cell] = from[seen]);
        }
        mul(HIDDEN, 9 * HIDDEN, n, &w[b], false, &p.around, false, 0.0, &mut p.second);
        add_offsets(&mut p.second, &w[bb], n, true);
        mul(MAPS, HIDDEN, n, &w[c], false, &p.second, false, 0.0, &mut p.maps);
        add_offsets(&mut p.maps, &w[cb], n, false);
        let mean = |row: &[f32]| row.iter().sum::<f32>() / n as f32;
        p.none = w[nob.start] + p.second.chunks_exact(n).zip(&w[no]).map(|(r, w)| w * mean(r)).sum::<f32>();
    }

    /// What it says of a picture, from `inputs` rows of cells.
    pub fn says(&self, cells: &[f32]) -> Says {
        let (mut p, n) = (Pass::default(), self.grid * self.grid);
        self.forward(cells, &mut p);
        let chance = chances(&p.maps[..n], p.none);
        let k = (0..n).max_by(|&a, &b| chance[a].total_cmp(&chance[b])).unwrap_or(0);
        let on = |cell: usize, map: usize| (cell as f32 + 0.5 + p.maps[map * n + k]) / self.grid as f32;
        Says { eye: 1.0 - chance[n], at: (on(k % self.grid, 1), on(k / self.grid, 2)), r: p.maps[3 * n + k].exp() }
    }
}

/// A square of a picture, in its pixels: its middle and its side. It may run past the edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Square {
    pub x: f64,
    pub y: f64,
    pub side: f64,
}

impl Square {
    /// The whole bird's, from the detector's box (fractions of a `w`×`h` picture).
    pub fn whole(bbox: [f64; 4], (w, h): (u32, u32)) -> Square {
        let (w, h) = (f64::from(w), f64::from(h));
        let side = ((bbox[2] - bbox[0]) * w).max((bbox[3] - bbox[1]) * h) * WHOLE;
        Square { x: (bbox[0] + bbox[2]) / 2.0 * w, y: (bbox[1] + bbox[3]) / 2.0 * h, side }
    }

    /// The close-up around an eye of radius `r` (a fraction of this square) at `at`, in pixels.
    pub fn close(&self, at: (f64, f64), r: f64, (w, h): (u32, u32)) -> Square {
        let side = (CLOSE * r * self.side)
            .max(CLOSE_LEAST * self.side)
            .max(CLOSE_FLOOR * f64::from(w.min(h)))
            .min(CLOSE_MOST * self.side);
        Square { x: at.0, y: at.1, side }
    }

    /// The pixel of the picture that the square's upright picture shows at `at`, for a photo of this EXIF
    /// orientation.
    pub fn at(&self, orientation: u16, (u, v): (f64, f64)) -> (f64, f64) {
        let (u, v) = match orientation {
            3 => (1.0 - u, 1.0 - v),
            6 => (v, 1.0 - u),
            8 => (1.0 - v, u),
            _ => (u, v),
        };
        (self.x + (u - 0.5) * self.side, self.y + (v - 0.5) * self.side)
    }

    /// The square's picture, upright, grey past the edges.
    pub fn cut(&self, pic: &RgbImage, orientation: u16) -> RgbImage {
        let side = (self.side.round() as u32).max(1);
        let (x0, y0) = ((self.x - self.side / 2.0).round() as i64, (self.y - self.side / 2.0).round() as i64);
        let within = |v: i64, n: u32| v.clamp(0, i64::from(n)) as u32;
        let (l, t) = (within(x0, pic.width()), within(y0, pic.height()));
        let (r, b) = (within(x0 + i64::from(side), pic.width()), within(y0 + i64::from(side), pic.height()));
        let mut out = RgbImage::from_pixel(side, side, image::Rgb([GREY; 3]));
        if r > l && b > t {
            overlay(&mut out, &*crop_imm(pic, l, t, r - l, b - t), i64::from(l) - x0, i64::from(t) - y0);
        }
        match orientation {
            3 => rotate180(&out),
            6 => rotate90(&out),
            8 => rotate270(&out),
            _ => out,
        }
    }
}

/// The cells of `Cells::run` as a network reads them: a row of cells for each number.
pub fn rows(seen: &[Vec<f32>; 2]) -> Vec<f32> {
    seen.iter().flat_map(|c| (0..WIDTH).flat_map(|k| c.iter().skip(k).step_by(WIDTH).copied())).collect()
}

/// The two looks' networks.
#[derive(Clone, Debug, PartialEq)]
pub struct Looks {
    pub whole: Net,
    pub close: Net,
}

/// An eye in a picture, as fractions of its width and height; the radius is one of the width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    /// The chance that it shows.
    pub conf: f64,
    pub at: (f64, f64),
    pub r: f64,
}

impl Looks {
    /// None when the weights aren't of this version's size.
    pub fn of(whole: Vec<f32>, close: Vec<f32>) -> Option<Looks> {
        let net = |w| Net::of(2 * WIDTH, GRID, w);
        Some(Looks { whole: net(whole)?, close: net(close)? })
    }

    /// The eye of the bird in `bbox` (fractions of `pic`), a photo of this EXIF orientation. `see` is the
    /// search model (`Cells::run`).
    pub fn find(
        &self,
        see: &mut dyn FnMut(&RgbImage) -> Result<[Vec<f32>; 2]>,
        pic: &RgbImage,
        bbox: [f64; 4],
        orientation: u16,
    ) -> Result<Found> {
        let size = pic.dimensions();
        let on = |s: &Square, says: &Says| s.at(orientation, (f64::from(says.at.0), f64::from(says.at.1)));
        let whole = Square::whole(bbox, size);
        let far = self.whole.says(&rows(&see(&whole.cut(pic, orientation))?));
        let close = whole.close(on(&whole, &far), f64::from(far.r), size);
        let near = self.close.says(&rows(&see(&close.cut(pic, orientation))?));
        let ((x, y), w, h) = (on(&close, &near), f64::from(size.0), f64::from(size.1));
        Ok(Found { conf: f64::from(near.eye), at: (x / w, y / h), r: f64::from(near.r) * close.side / w })
    }
}

/// The model that comes with Pickadee, learned from its maintainer's marks: numbers only.
const BUILT_IN: &[u8] = include_bytes!("../learned_eye.json");

/// The part of Training's file that is the model.
#[derive(Deserialize)]
struct File {
    /// When it was learned.
    at: String,
    whole: Vec<f32>,
    close: Vec<f32>,
    /// On the user's test, the built-in model finds clearly more eyes.
    #[serde(default)]
    behind: bool,
}

/// A learned model.
pub struct Model {
    pub name: String,
    pub looks: Looks,
}

impl Model {
    fn of(f: File) -> Result<Model> {
        let looks = Looks::of(f.whole, f.close).context("the learned eye model isn't of this version")?;
        Ok(Model { name: format!("learned-eye {}", f.at), looks })
    }

    pub fn built_in() -> Model {
        let file = serde_json::from_slice(BUILT_IN).expect("the built-in eye model reads");
        Model::of(file).expect("the built-in eye model is of this version")
    }

    /// The user's own in `file`, as Training writes it; None when the built-in one does better.
    pub fn own(file: &Path) -> Result<Option<Model>> {
        let reading = || format!("reading {}", file.display());
        let f: File = serde_json::from_slice(&std::fs::read(file).with_context(reading)?).with_context(reading)?;
        if f.behind { Ok(None) } else { Model::of(f).map(Some) }
    }
}

/// A learned model with the search model it stands on.
pub struct LearnedEyes {
    pub model: Model,
    cells: Cells,
}

impl LearnedEyes {
    /// `model`, on the search model of `scene` (`models\scene`).
    pub fn load(rt: &mut Runtime, model: Model, scene: &Path) -> Result<Self> {
        Ok(LearnedEyes { model, cells: Cells::load(rt, scene)? })
    }

    /// The head of the bird in `bbox`: its eye, seen or not by its confidence, and the eye's size.
    pub fn find(&mut self, pic: &RgbImage, bbox: [f64; 4], orientation: u16) -> Result<Head> {
        let f = self.model.looks.find(&mut |p| self.cells.run(p), pic, bbox, orientation)?;
        let eye = Keypoint { name: "eye".into(), x: f.at.0, y: f.at.1, conf: f.conf };
        Ok(Head { model: self.model.name.clone(), keypoints: vec![eye], eye_r: Some(f.r) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A photo with a dark spot, however the camera was held: the cut is upright, and what is seen on it is
    /// put back on the spot.
    #[test]
    fn a_square_is_cut_upright_and_its_places_go_back_to_the_photo() {
        let mut pic = RgbImage::from_pixel(300, 200, image::Rgb([200; 3]));
        for y in 58..63 {
            (238..243).for_each(|x| pic.put_pixel(x, y, image::Rgb([0; 3])));
        }
        let square = Square { x: 230.0, y: 70.0, side: 80.0 };
        for orientation in [1, 3, 6, 8] {
            let cut = square.cut(&pic, orientation);
            assert_eq!(cut.dimensions(), (80, 80));
            let dark: Vec<_> = cut.enumerate_pixels().filter(|(_, _, p)| p[0] < 50).map(|(x, y, _)| (x, y)).collect();
            assert_eq!(dark.len(), 25);
            let mean = |f: fn(&(u32, u32)) -> u32| dark.iter().map(|p| f64::from(f(p)) + 0.5).sum::<f64>() / 25.0 / 80.0;
            let (x, y) = square.at(orientation, (mean(|p| p.0), mean(|p| p.1)));
            assert!((x - 240.5).abs() < 1e-6 && (y - 60.5).abs() < 1e-6, "{orientation}: {x} {y}");
        }
        // Turned a quarter clockwise to stand upright, the photo's left side is up.
        assert!(square.cut(&pic, 6).get_pixel(79 - 10, 10 + 40)[0] > 0);
        // Past the edges it is grey, and a square with no photo in it is all grey.
        let edge = Square { x: 0.0, y: 0.0, side: 10.0 }.cut(&pic, 1);
        assert_eq!((edge.get_pixel(0, 0)[0], edge.get_pixel(9, 9)[0]), (GREY, 200));
        assert!(Square { x: -50.0, y: 0.0, side: 10.0 }.cut(&pic, 1).pixels().all(|p| p[0] == GREY));
    }

    #[test]
    fn the_close_up_is_sized_by_the_eye_within_the_bird() {
        let whole = Square::whole([0.25, 0.25, 0.75, 0.5], (1600, 1000));
        assert_eq!(whole, Square { x: 800.0, y: 375.0, side: 1000.0 });
        let side = |r: f64| whole.close((700.0, 300.0), r, (1600, 1000)).side;
        assert!((side(0.01) - 333.0).abs() < 1e-6);
        assert_eq!((side(0.0001), side(0.5)), (120.0, 800.0));
    }

    /// Weights that say one thing: the numbers come out where they should.
    #[test]
    fn a_network_says_the_cell_the_way_from_its_middle_and_the_size() {
        let (inputs, grid) = (2, 4);
        let [a, _, b, _, c, cb, _, nob] = places(inputs);
        let mut w = vec![0.0; nob.end];
        w[a.start] = 1.0; // channel 0 is the first number
        w[b.start + 4] = 1.0; // seen in the middle of the window
        w[c.start] = 10.0; // the more of it, the surer
        w[cb.start + 1] = 0.25;
        w[cb.start + 2] = -0.25;
        w[cb.start + 3] = 0.1f32.ln();
        let net = Net::of(inputs, grid, w.clone()).unwrap();
        let mut cells = vec![0.0; inputs * grid * grid];
        cells[2 * grid + 1] = 3.0;
        let says = net.says(&cells);
        assert!(says.eye > 0.99);
        assert!((says.at.0 - 1.75 / 4.0).abs() < 1e-6 && (says.at.1 - 2.25 / 4.0).abs() < 1e-6, "{says:?}");
        assert!((says.r - 0.1).abs() < 1e-6);
        assert!(Net::of(inputs, grid, w[1..].to_vec()).is_none(), "another size");
        w[0] = f32::NAN;
        assert!(Net::of(inputs, grid, w).is_none(), "not a number");
    }

    /// This repository is public: the file holds the numbers and their day, nothing of the photos.
    #[test]
    fn the_built_in_model_loads_and_holds_nothing_else() {
        assert!(Model::built_in().name.starts_with("learned-eye 20"));
        let file: std::collections::BTreeMap<String, serde_json::Value> = serde_json::from_slice(BUILT_IN).unwrap();
        assert_eq!(file.keys().collect::<Vec<_>>(), ["at", "close", "whole"]);
    }

    #[test]
    fn the_users_own_model_is_taken_unless_the_built_in_one_does_better() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("eye.json");
        let mut own: serde_json::Value = serde_json::from_slice(BUILT_IN).unwrap();
        own["at"] = "mine".into();
        let read = |own: &serde_json::Value| {
            std::fs::write(&file, own.to_string()).unwrap();
            Model::own(&file).map(|m| m.map(|m| m.name))
        };
        assert_eq!(read(&own).unwrap().as_deref(), Some("learned-eye mine"));
        own["behind"] = true.into();
        assert_eq!(read(&own).unwrap(), None);
        own["behind"] = false.into();
        own["close"] = serde_json::json!([1.0]);
        assert!(read(&own).is_err(), "another size, as an older Training wrote it");
    }
}
