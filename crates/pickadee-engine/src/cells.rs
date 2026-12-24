//! What the search model (`scene`) sees of a picture, cell by cell, half way through and at its end: what
//! the learned eye model reads. The search uses the model's one answer for the whole picture;
//! an eye needs to know where, which the model holds before that answer.
//!
//! The model file stays as it is. Its bytes are read with a few more behind them that ask for the two inner
//! layers as well: an ONNX file is a protobuf message, where a part given twice is joined.

use std::path::Path;

use anyhow::{Context, Result, bail};
use image::RgbImage;
use ort::session::Session;
use ort::value::Tensor;

use crate::runtime::Runtime;
use crate::scene::{MODEL, VisionInfo, vision};
use crate::species::clip_input;

/// The picture's side in cells, and the numbers each layer gives for one.
pub const GRID: usize = 24;
pub const WIDTH: usize = 768;
/// The layers read, counted from 0 of 12.
pub const LAYERS: [usize; 2] = [5, 11];
const NAMES: [&str; 2] = ["cells0", "cells1"];

pub struct Cells {
    info: VisionInfo,
    session: Session,
}

impl Cells {
    /// The model from `dir` (`models\scene`).
    pub fn load(rt: &mut Runtime, dir: &Path) -> Result<Self> {
        let info = vision(dir)?;
        let mut model = std::fs::read(dir.join(&info.file)).with_context(|| format!("reading {}", info.file))?;
        model.extend(also_the_layers());
        let session = rt.session(&model).with_context(|| format!("reading the layers of {MODEL}"))?;
        Ok(Cells { info, session })
    }

    /// The side in pixels of the square pictures it reads.
    pub fn side(&self) -> usize {
        self.info.input_shape[3]
    }

    /// The numbers of each layer in turn: `WIDTH` a cell, the cells row by row.
    pub fn run(&mut self, pic: &RgbImage) -> Result<[Vec<f32>; 2]> {
        let v = &self.info;
        let side = v.input_shape[3];
        let input = Tensor::from_array(([1usize, 3, side, side], clip_input(pic, side, v.mean, v.std)))?;
        let outputs = self.session.run(ort::inputs![v.input_name.as_str() => input])?;
        let mut out = [Vec::new(), Vec::new()];
        for (name, o) in NAMES.iter().zip(&mut out) {
            let (_, f) = outputs[*name].try_extract_tensor::<f32>()?;
            if f.len() != GRID * GRID * WIDTH || !f.iter().all(|v| v.is_finite()) {
                bail!("{MODEL} gave {} numbers for {name}, or some that are none", f.len());
            }
            *o = f.to_vec();
        }
        Ok(out)
    }
}

fn varint(out: &mut Vec<u8>, mut v: usize) {
    while v > 127 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}

/// A protobuf field holding bytes: text, or another message.
fn field(number: usize, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    varint(&mut out, number << 3 | 2);
    varint(&mut out, bytes.len());
    out.extend(bytes);
    out
}

/// A second `graph` part for the model: each layer made single precision (the file holds halves) and given
/// out under its name. The numbers are onnx.proto's fields.
fn also_the_layers() -> Vec<u8> {
    const FLOAT: u8 = 1;
    let mut graph = Vec::new();
    for (layer, name) in LAYERS.iter().zip(NAMES) {
        // AttributeProto: name, i (3, a number), type (20) INT (2).
        let to = [field(1, b"to"), vec![3 << 3, FLOAT], vec![0xa0, 0x01, 2]].concat();
        let cast = [
            field(1, format!("/vision_model/encoder/layers.{layer}/Add_1_output_0").as_bytes()),
            field(2, name.as_bytes()),
            field(3, name.as_bytes()),
            field(4, b"Cast"),
            field(5, &to),
        ];
        graph.extend(field(1, &cast.concat()));
        // ValueInfoProto: name, type { tensor_type { elem_type } }.
        let kind = field(1, &[1 << 3, FLOAT]);
        graph.extend(field(12, &[field(1, name.as_bytes()), field(2, &kind)].concat()));
    }
    field(7, &graph)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On the real model (skipped without `models\scene`): two layers of numbers that follow the picture.
    #[test]
    fn the_layers_come_out_of_the_model_as_it_is() {
        let Some(dir) = crate::models::dir().map(|d| d.join("scene")).filter(|d| d.join(format!("{MODEL}.json")).exists())
        else {
            eprintln!("skipped: no scene model");
            return;
        };
        let mut cells = Cells::load(&mut Runtime::new(true).unwrap(), &dir).unwrap();
        let side = cells.side() as u32;
        let grey = RgbImage::from_pixel(side, side, image::Rgb([128; 3]));
        let mut spot = grey.clone();
        // A bright square on the cell of column 18, row 6.
        for (x, y) in (0..32).flat_map(|x| (0..32).map(move |y| (x, y))) {
            spot.put_pixel(18 * 16 + x, 6 * 16 + y, image::Rgb([255, 40, 0]));
        }
        let (a, b) = (cells.run(&grey).unwrap(), cells.run(&spot).unwrap());
        let moved = |cell: usize| -> f32 {
            let at = cell * WIDTH..(cell + 1) * WIDTH;
            a[0][at.clone()].iter().zip(&b[0][at]).map(|(a, b)| (a - b).powi(2)).sum()
        };
        assert!(moved(6 * GRID + 18) > 3.0 * moved(18 * GRID + 4), "the cells are where the picture is");
        assert_ne!(a[0], a[1]);
    }
}
