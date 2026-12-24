//! Scene search (engine/scene-search-spike.md, docs/superpowers/scene-search.md): SigLIP 2 puts a
//! photo and a sentence in the same space, so "a cormorant with a fish in its beak" finds the
//! bursts that show one, in any language the model reads.
//!
//! The image tower runs in the worker on the GPU, on a few frames per burst (`to_embed`: every 4th
//! frame plus the one with the largest subject, once every frame has its facts), as two views: the
//! whole frame and a square 1.6 times the subject's box. The text tower runs in the app on the CPU,
//! only when searching. A burst scores its best embedded frame and view; results are ranked, never
//! cut at a threshold (the model's probability does not tell present from absent).
//!
//! `tools/export_scene_models.py` writes the models to `models\scene`.

use std::path::Path;

use anyhow::{Context, Result, bail};
use image::RgbImage;
use ort::session::Session;
use ort::value::Tensor;
use serde::{Deserialize, Serialize};

use crate::facts::Facts;
use crate::runtime::Runtime;
use crate::species::{clip_input, f16_to_f32, square_crop};

pub const MODEL: &str = "siglip2-b16-384";
/// The subject view: a square this many times the box's long side.
pub const GROW: f64 = 1.6;
/// Every this-many-th frame of a burst is embedded, plus the one with the largest subject.
pub const EVERY: usize = 4;

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct VisionInfo {
    pub file: String,
    pub input_name: String,
    pub input_shape: Vec<usize>,
    output_name: String,
    pub mean: [f32; 3],
    pub std: [f32; 3],
}

#[derive(Clone, Debug, Deserialize)]
struct TextInfo {
    file: String,
    input_name: String,
    tokens: usize,
    output_name: String,
    tokenizer: String,
}

#[derive(Clone, Debug, Deserialize)]
struct Info {
    name: String,
    vision: VisionInfo,
    text: TextInfo,
    embedding: usize,
}

fn info(dir: &Path) -> Result<Info> {
    let sidecar = dir.join(format!("{MODEL}.json"));
    serde_json::from_slice(&std::fs::read(&sidecar).with_context(|| format!("reading {}", sidecar.display()))?)
        .with_context(|| format!("reading {}", sidecar.display()))
}

/// The image tower's part of it.
pub(crate) fn vision(dir: &Path) -> Result<VisionInfo> {
    let v = info(dir)?.vision;
    if !matches!(v.input_shape.as_slice(), [1, 3, a, b] if a == b) {
        bail!("expected a square input, got {:?}", v.input_shape);
    }
    Ok(v)
}

fn normalised(v: &[f32]) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
    v.iter().map(|x| x / n).collect()
}

/// One photo's embeddings: the whole frame, and the subject's square when there is a subject.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Embedded {
    pub model: String,
    pub frame: Vec<f32>,
    pub subject: Option<Vec<f32>>,
    /// Both views: crop, run.
    pub ms: f64,
}

/// The image tower (in the worker).
pub struct SceneImage {
    info: Info,
    session: Session,
}

impl SceneImage {
    pub fn load(rt: &mut Runtime, dir: &Path) -> Result<Self> {
        let info = info(dir)?;
        if !matches!(info.vision.input_shape.as_slice(), [1, 3, a, b] if a == b) {
            bail!("expected a square input, got {:?}", info.vision.input_shape);
        }
        let model = std::fs::read(dir.join(&info.vision.file)).with_context(|| format!("reading {}", info.vision.file))?;
        let session = rt.session(&model)?;
        Ok(SceneImage { info, session })
    }

    pub fn name(&self) -> &str {
        &self.info.name
    }

    fn run(&mut self, view: &RgbImage) -> Result<Vec<f32>> {
        let v = &self.info.vision;
        let side = v.input_shape[3];
        let input = Tensor::from_array(([1usize, 3, side, side], clip_input(view, side, v.mean, v.std)))?;
        let outputs = self.session.run(ort::inputs![v.input_name.as_str() => input])?;
        let (_, f) = outputs[v.output_name.as_str()].try_extract_tensor::<f32>()?;
        if f.len() != self.info.embedding {
            bail!("expected an embedding of {}, got {}", self.info.embedding, f.len());
        }
        Ok(normalised(f))
    }

    /// The whole picture (squashed to the square, as the model was trained) and, with a subject
    /// box (fractions), the square around it.
    pub fn embed(&mut self, pic: &RgbImage, bbox: Option<[f64; 4]>) -> Result<Embedded> {
        let start = std::time::Instant::now();
        let frame = self.run(pic)?;
        let subject = match bbox {
            Some(b) => Some(self.run(&square_crop(pic, b, GROW))?),
            None => None,
        };
        Ok(Embedded { model: self.info.name.clone(), frame, subject, ms: start.elapsed().as_secs_f64() * 1000.0 })
    }
}

/// The text tower and its tokenizer (in the app, on the CPU).
pub struct SceneText {
    info: Info,
    session: Session,
    tokenizer: tokenizers::Tokenizer,
}

impl SceneText {
    /// Loads from `dir` on the CPU: a query is one short run, and the GPU stays the worker's.
    pub fn load(dir: &Path) -> Result<Self> {
        let info = info(dir)?;
        let tokenizer = tokenizers::Tokenizer::from_file(dir.join(&info.text.tokenizer))
            .map_err(|e| anyhow::anyhow!("reading {}: {e}", info.text.tokenizer))?;
        let model = std::fs::read(dir.join(&info.text.file)).with_context(|| format!("reading {}", info.text.file))?;
        let session = Runtime::new(true)?.session(&model)?;
        Ok(SceneText { info, session, tokenizer })
    }

    /// The tokens of `query`: the text, `<eos>`, then padding to the model's length (the
    /// tokenizer file sets both); a longer query is cut, keeping `<eos>` last.
    pub fn tokens(&self, query: &str) -> Result<Vec<i64>> {
        let enc = self.tokenizer.encode(query, true).map_err(|e| anyhow::anyhow!("tokenizing: {e}"))?;
        let n = self.info.text.tokens;
        let mut ids: Vec<i64> = enc.get_ids().iter().map(|&i| i64::from(i)).collect();
        if ids.len() > n {
            let eos = enc.get_ids().iter().rev().find(|&&i| i != 0).copied().unwrap_or(1);
            ids.truncate(n);
            ids[n - 1] = i64::from(eos);
        }
        ids.resize(n, 0);
        Ok(ids)
    }

    pub fn embed(&mut self, query: &str) -> Result<Vec<f32>> {
        let t = &self.info.text;
        let ids = self.tokens(query)?;
        let input = Tensor::from_array(([1usize, t.tokens], ids))?;
        let outputs = self.session.run(ort::inputs![t.input_name.as_str() => input])?;
        let (_, f) = outputs[t.output_name.as_str()].try_extract_tensor::<f32>()?;
        if f.len() != self.info.embedding {
            bail!("expected an embedding of {}, got {}", self.info.embedding, f.len());
        }
        Ok(normalised(f))
    }
}

/// The frames of a measured burst to embed, by position, that `done` doesn't hold yet: every
/// `EVERY`th and the one with the largest subject. A frame with no facts (it failed) is never
/// picked. The caller waits until no frame waits for its facts: the largest isn't known before.
pub fn to_embed(burst: &[Option<&Facts>], done: &[bool]) -> Vec<usize> {
    let area = |f: &Option<&Facts>| f.and_then(|f| f.subject_area).unwrap_or(0.0);
    let mut pick: Vec<usize> = (0..burst.len()).step_by(EVERY).collect();
    let largest = burst
        .iter()
        .enumerate()
        .filter(|(_, f)| f.and_then(|f| f.subject.as_ref()).is_some())
        .max_by(|a, b| area(a.1).total_cmp(&area(b.1)))
        .map(|(i, _)| i);
    if let Some(i) = largest.filter(|i| !pick.contains(i)) {
        pick.push(i);
        pick.sort_unstable();
    }
    pick.retain(|&i| burst[i].is_some() && !done.get(i).copied().unwrap_or(false));
    pick
}

/// A vector as little-endian float16, for the catalog (half the size; the ranking doesn't move).
pub fn to_f16_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|&x| f32_to_f16(x).to_le_bytes()).collect()
}

pub fn from_f16_bytes(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(2).map(|c| f16_to_f32(u16::from_le_bytes([c[0], c[1]]))).collect()
}

/// Single to half precision, rounding to nearest (embedding values are within ±1).
pub fn f32_to_f16(x: f32) -> u16 {
    let bits = x.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x7f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if mant != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = (mant | 0x80_0000) >> (1 - e);
        let half = (m + 0x1000) >> 13;
        return sign | half as u16;
    }
    let half = ((e as u32) << 10) | (mant >> 13);
    let round = mant & 0x1fff;
    let half = if round > 0x1000 || (round == 0x1000 && half & 1 == 1) { half + 1 } else { half };
    sign | half as u16
}

/// The cosine of normalised `a` and `b`.
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subject::{Rule, Subject};

    fn with_subject(area: f64) -> Facts {
        Facts {
            subject: Some(Subject { bbox: [0.1, 0.1, 0.5, 0.5], score: 0.9, class: "bird".into(), rule: Rule::Af }),
            subject_area: Some(area),
            ..Facts::default()
        }
    }

    #[test]
    fn embeds_every_fourth_frame_and_the_largest_subject() {
        let f: Vec<Facts> = [0.1, 0.2, 0.9, 0.3, 0.1, 0.2].into_iter().map(with_subject).collect();
        let burst: Vec<Option<&Facts>> = f.iter().map(Some).collect();
        assert_eq!(to_embed(&burst, &[false; 6]), vec![0, 2, 4]);
        assert_eq!(to_embed(&burst, &[true, false, false, false, false, false]), vec![2, 4]);
        let one = [Some(&f[0])];
        assert_eq!(to_embed(&one, &[false]), vec![0]);
        let failed = [None, Some(&f[0])];
        assert_eq!(to_embed(&failed, &[false, false]), vec![1], "a frame without facts is passed over");
        let plain = [Facts::default(), Facts::default(), Facts::default(), Facts::default(), Facts::default()];
        let burst: Vec<Option<&Facts>> = plain.iter().map(Some).collect();
        assert_eq!(to_embed(&burst, &[false; 5]), vec![0, 4], "no subject: every fourth frame only");
    }

    #[test]
    fn half_precision_round_trips_embedding_values() {
        for x in [0.0f32, 1.0, -1.0, 0.5, 0.0123, -0.3333, 6.1e-5, 1e-7] {
            let back = f16_to_f32(f32_to_f16(x));
            assert!((back - x).abs() <= x.abs() / 1024.0 + 6e-8, "{x} -> {back}");
        }
        let v = vec![0.25f32, -0.125, 0.0625];
        assert_eq!(from_f16_bytes(&to_f16_bytes(&v)), v);
    }
}
