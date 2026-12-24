//! Species (spec §11.5): BioCLIP 2 on a square around the subject from the detector's picture,
//! compared with the text embeddings of 36,399 taxa (birds, mammals, reptiles, amphibians and
//! dragonflies; tools/export_species_models.py writes them to `models\species`).
//!
//! The keyword is the English name, so taxa that share one (TreeOfLife lists "Black Kite" under
//! both *Milvus aegyptius* and *M. migrans*) add up their probabilities. Taxa without an English
//! name go by their scientific name. The five most likely names are kept. A burst's species
//! averages its frames.
//!
//! The model looks at only `LOOKS` frames of a burst, those with the largest subject, once every
//! frame has its facts (`to_name`); when their top names disagree it looks at the rest too. On the
//! samples that is 55% fewer looks for the same names (engine/kestrel-experiments.md).

use std::path::Path;

use anyhow::{Context, Result, bail};
use image::RgbImage;
use image::imageops::FilterType;
use ort::session::Session;
use ort::value::Tensor;
use serde::{Deserialize, Serialize};

use crate::facts::Facts;
use crate::runtime::Runtime;

pub const MODEL: &str = "bioclip-2";
/// The square around the subject: this many times the box's long side.
pub const GROW: f64 = 1.1;
/// Names kept per photo.
pub const TOP: usize = 5;
/// Names kept per burst.
pub const BURST_TOP: usize = 3;
/// Taxa kept per photo for the region filter (`region`): the most likely, before names add up.
pub const CANDIDATES: usize = 64;

/// One taxon and its probability: a row of the taxa file, stored as `[row, p]`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate(pub u32, pub f32);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guess {
    /// The keyword: the English name, or the scientific name when there is none.
    pub name: String,
    /// "Genus species" of the most likely taxon under this name.
    pub scientific: String,
    pub family: String,
    pub order: String,
    pub class: String,
    pub p: f64,
    /// The name in French and Chinese (plan 2h). The app fills it in when it shows the guess; it
    /// is never stored in the facts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<crate::names::Names>,
}

impl Guess {
    /// True when the guess is `taxon` at `rank` (species, genus, family, order or class),
    /// ignoring case.
    pub fn matches(&self, rank: &str, taxon: &str) -> bool {
        let got = match rank {
            "species" => self.scientific.as_str(),
            "genus" => self.scientific.split(' ').next().unwrap_or(""),
            "family" => &self.family,
            "order" => &self.order,
            "class" => &self.class,
            _ => return false,
        };
        !got.is_empty() && got.eq_ignore_ascii_case(taxon.trim())
    }
}

#[derive(Clone, Debug, Deserialize)]
struct Info {
    name: String,
    file: String,
    input_name: String,
    input_shape: Vec<usize>,
    output_name: String,
    mean: [f32; 3],
    std: [f32; 3],
    embedding: usize,
    logit_scale: f32,
    taxa_file: String,
    /// kingdom, phylum, class, order, family, genus, species (epithet), common_name.
    taxa: Vec<[String; 8]>,
}

pub struct SpeciesModel {
    info: Info,
    session: Session,
    /// One normalised embedding per taxon, row after row.
    text: Vec<f32>,
}

impl SpeciesModel {
    pub fn load(rt: &mut Runtime, dir: &Path) -> Result<Self> {
        let sidecar = dir.join(format!("{MODEL}.json"));
        let info: Info =
            serde_json::from_slice(&std::fs::read(&sidecar).with_context(|| format!("reading {}", sidecar.display()))?)
                .with_context(|| format!("reading {}", sidecar.display()))?;
        if !matches!(info.input_shape.as_slice(), [1, 3, a, b] if a == b) {
            bail!("expected a square input, got {:?}", info.input_shape);
        }
        let bytes = std::fs::read(dir.join(&info.taxa_file)).with_context(|| format!("reading {}", info.taxa_file))?;
        if bytes.len() != info.taxa.len() * info.embedding * 2 {
            bail!(
                "{} holds {} bytes, expected {} taxa of {}",
                info.taxa_file,
                bytes.len(),
                info.taxa.len(),
                info.embedding
            );
        }
        let mut text: Vec<f32> = bytes.chunks_exact(2).map(|b| f16_to_f32(u16::from_le_bytes([b[0], b[1]]))).collect();
        for row in text.chunks_exact_mut(info.embedding) {
            let n = row.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
            row.iter_mut().for_each(|v| *v /= n);
        }
        let model = std::fs::read(dir.join(&info.file)).with_context(|| format!("reading {}", info.file))?;
        let session = rt.session(&model)?;
        Ok(SpeciesModel { info, session, text })
    }

    pub fn name(&self) -> &str {
        &self.info.name
    }

    /// The five most likely names, and the `CANDIDATES` most likely taxa, for the subject in box
    /// `bbox` (fractions of `pic`).
    pub fn guess(&mut self, pic: &RgbImage, bbox: [f64; 4]) -> Result<(Vec<Guess>, Vec<Candidate>)> {
        let side = self.info.input_shape[3];
        let data = clip_input(&square_crop(pic, bbox, GROW), side, self.info.mean, self.info.std);
        let input = Tensor::from_array(([1usize, 3, side, side], data))?;
        let outputs = self.session.run(ort::inputs![self.info.input_name.as_str() => input])?;
        let (_, f) = outputs[self.info.output_name.as_str()].try_extract_tensor::<f32>()?;
        if f.len() != self.info.embedding {
            bail!("expected an embedding of {}, got {}", self.info.embedding, f.len());
        }
        let n = f.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
        let scores: Vec<f32> = self
            .text
            .chunks_exact(self.info.embedding)
            .map(|row| row.iter().zip(f).map(|(a, b)| a * b).sum::<f32>() / n)
            .collect();
        let p = softmax(&scores, self.info.logit_scale);
        Ok((group(p.iter().copied().enumerate(), &self.info.taxa, TOP), candidates(&p, CANDIDATES)))
    }
}

/// IEEE half to single precision (the taxa file is little-endian float16).
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from((h >> 10) & 0x1f);
    let frac = f32::from(h & 0x3ff);
    match exp {
        0 => sign * frac * 2f32.powi(-24),
        31 => {
            if frac == 0.0 {
                sign * f32::INFINITY
            } else {
                f32::NAN
            }
        }
        e => sign * (1.0 + frac / 1024.0) * 2f32.powi(e - 15),
    }
}

/// A square around box `bbox` (fractions), `grow` times its long side, black where it runs past
/// the picture.
pub fn square_crop(pic: &RgbImage, bbox: [f64; 4], grow: f64) -> RgbImage {
    let (w, h) = (f64::from(pic.width()), f64::from(pic.height()));
    let (x0, y0, x1, y1) = (bbox[0] * w, bbox[1] * h, bbox[2] * w, bbox[3] * h);
    let side = ((x1 - x0).max(y1 - y0) * grow).round().max(1.0) as u32;
    let left = ((x0 + x1) / 2.0 - f64::from(side) / 2.0).round() as i64;
    let top = ((y0 + y1) / 2.0 - f64::from(side) / 2.0).round() as i64;
    let mut out = RgbImage::new(side, side);
    for y in 0..side {
        let sy = top + i64::from(y);
        if sy < 0 || sy >= i64::from(pic.height()) {
            continue;
        }
        for x in 0..side {
            let sx = left + i64::from(x);
            if sx >= 0 && sx < i64::from(pic.width()) {
                out.put_pixel(x, y, *pic.get_pixel(sx as u32, sy as u32));
            }
        }
    }
    out
}

/// The crop resized to `side` × `side` (bicubic) as RGB planes of (value / 255 − mean) / std.
pub fn clip_input(crop: &RgbImage, side: usize, mean: [f32; 3], std: [f32; 3]) -> Vec<f32> {
    let small = image::imageops::resize(crop, side as u32, side as u32, FilterType::CatmullRom);
    let plane = side * side;
    let mut out = vec![0f32; 3 * plane];
    for (x, y, p) in small.enumerate_pixels() {
        for c in 0..3 {
            out[c * plane + y as usize * side + x as usize] = (f32::from(p[c]) / 255.0 - mean[c]) / std[c];
        }
    }
    out
}

/// A softmax over the taxa at `scale`.
pub fn softmax(scores: &[f32], scale: f32) -> Vec<f64> {
    let top = scores.iter().fold(f32::MIN, |m, &s| m.max(s));
    let e: Vec<f64> = scores.iter().map(|&s| f64::from((s - top) * scale).exp()).collect();
    let total: f64 = e.iter().sum();
    e.into_iter().map(|v| v / total).collect()
}

/// The `k` most likely taxa, most likely first.
pub fn candidates(p: &[f64], k: usize) -> Vec<Candidate> {
    let k = k.min(p.len());
    if k == 0 {
        return vec![];
    }
    let mut idx: Vec<usize> = (0..p.len()).collect();
    idx.select_nth_unstable_by(k - 1, |&a, &b| p[b].total_cmp(&p[a]));
    idx.truncate(k);
    idx.sort_by(|&a, &b| p[b].total_cmp(&p[a]));
    idx.into_iter().map(|i| Candidate(i as u32, p[i] as f32)).collect()
}

/// The `k` most likely names from (taxon row, probability) pairs: taxa sharing a name (ignoring
/// case) add up, and each name keeps the spelling and taxonomy of its most likely taxon.
pub fn group(pairs: impl IntoIterator<Item = (usize, f64)>, taxa: &[[String; 8]], k: usize) -> Vec<Guess> {
    // Per name: the summed probability, its most likely taxon and that taxon's probability.
    let mut by_name: std::collections::HashMap<String, (f64, usize, f64)> = std::collections::HashMap::new();
    for (i, p) in pairs {
        let t = &taxa[i];
        let key = if t[7].is_empty() { format!("{} {}", t[5], t[6]) } else { t[7].to_lowercase() };
        let entry = by_name.entry(key).or_insert((0.0, i, p));
        entry.0 += p;
        if p > entry.2 {
            entry.1 = i;
            entry.2 = p;
        }
    }
    let mut names: Vec<(f64, usize, f64)> = by_name.into_values().collect();
    names.sort_by(|a, b| b.0.total_cmp(&a.0));
    names
        .into_iter()
        .take(k)
        .map(|(p, i, _)| {
            let t = &taxa[i];
            let scientific = format!("{} {}", t[5], t[6]);
            Guess {
                name: if t[7].is_empty() { scientific.clone() } else { t[7].clone() },
                scientific,
                family: t[4].clone(),
                order: t[3].clone(),
                class: t[2].clone(),
                p,
                names: None,
            }
        })
        .collect()
}

/// The `k` most likely names: a softmax over the taxa at `scale`, grouped by name (`group`).
pub fn rank(scores: &[f32], scale: f32, taxa: &[[String; 8]], k: usize) -> Vec<Guess> {
    group(softmax(scores, scale).into_iter().enumerate(), taxa, k)
}

/// Frames of a burst the species model looks at: this many, those with the largest subject.
pub const LOOKS: usize = 2;

/// The frames of a burst the species model should look at next (indices into `burst`, largest
/// subject first), given each frame's facts (None: no result yet, or failed) and the frames it
/// already failed on (`tried`):
/// - fewer than `LOOKS` frames named: the next largest subjects not named yet, up to `LOOKS`;
/// - else, when the named frames' top names disagree: every other frame with a subject;
/// - else none. Bursts named on every frame (by builds before 0.6.6) need none.
pub fn to_name(burst: &[Option<&Facts>], tried: &[usize]) -> Vec<usize> {
    let named: Vec<&Facts> = burst.iter().flatten().copied().filter(|f| f.species_model.is_some()).collect();
    let mut waiting: Vec<usize> = (0..burst.len())
        .filter(|i| !tried.contains(i))
        .filter(|&i| burst[i].is_some_and(|f| f.subject.is_some() && f.species_model.is_none()))
        .collect();
    let area = |i: usize| burst[i].and_then(|f| f.subject_area).unwrap_or(0.0);
    waiting.sort_by(|&a, &b| area(b).total_cmp(&area(a)).then(a.cmp(&b)));
    if named.len() < LOOKS {
        waiting.truncate(LOOKS - named.len());
        return waiting;
    }
    let mut tops = named.iter().filter_map(|f| f.species.first()).map(|g| g.name.to_lowercase());
    let first = tops.next();
    if tops.any(|t| Some(&t) != first.as_ref()) { waiting } else { vec![] }
}

/// A burst's species: each name's probability averaged over the frames that have guesses (a
/// name missing from a frame's top five counts 0 there); the three most likely.
pub fn burst_species(frames: &[&[Guess]]) -> Vec<Guess> {
    let with: Vec<&[Guess]> = frames.iter().copied().filter(|g| !g.is_empty()).collect();
    // Per name: the summed probability, and the guess of the frame most sure of it (its
    // spelling and taxonomy are the ones kept).
    let mut sum: Vec<(f64, Guess)> = Vec::new();
    for g in with.iter().flat_map(|f| f.iter()) {
        match sum.iter_mut().find(|(_, best)| best.name.eq_ignore_ascii_case(&g.name)) {
            Some((total, best)) => {
                *total += g.p;
                if g.p > best.p {
                    *best = g.clone();
                }
            }
            None => sum.push((g.p, g.clone())),
        }
    }
    let n = with.len().max(1) as f64;
    let mut out: Vec<Guess> = sum
        .into_iter()
        .map(|(total, mut g)| {
            g.p = total / n;
            g
        })
        .collect();
    out.sort_by(|a, b| b.p.total_cmp(&a.p));
    out.truncate(BURST_TOP);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(class: &str, family: &str, genus: &str, species: &str, common: &str) -> [String; 8] {
        ["Animalia", "Chordata", class, "Order", family, genus, species, common].map(String::from)
    }

    #[test]
    fn the_square_is_centred_on_the_box_and_black_outside() {
        let pic = RgbImage::from_pixel(100, 50, image::Rgb([200, 100, 50]));
        // Box 40×20 px at (10, 10): side 44, centred on (30, 20), so it runs from (8, -2).
        let sq = square_crop(&pic, [0.1, 0.2, 0.5, 0.6], 1.1);
        assert_eq!(sq.dimensions(), (44, 44));
        assert_eq!(sq.get_pixel(0, 0).0, [0, 0, 0], "above the picture: black");
        assert_eq!(sq.get_pixel(10, 10).0, [200, 100, 50]);
    }

    #[test]
    fn the_input_is_normalised_planes() {
        let crop = RgbImage::from_pixel(10, 10, image::Rgb([255, 0, 51]));
        let x = clip_input(&crop, 4, [0.5, 0.0, 0.2], [0.5, 1.0, 0.1]);
        assert_eq!(x.len(), 3 * 16);
        assert!((x[0] - 1.0).abs() < 1e-5 && x[16].abs() < 1e-5 && x[32].abs() < 1e-5, "{:?}", &x[..1]);
    }

    #[test]
    fn names_add_up_and_the_best_taxon_names_them() {
        let rows = vec![
            row("Aves", "Accipitridae", "Milvus", "migrans", "Black kite"),
            row("Aves", "Accipitridae", "Milvus", "aegyptius", "Black Kite"),
            row("Aves", "Accipitridae", "Milvus", "milvus", "Red kite"),
            row("Aves", "Ardeidae", "Ardea", "alba", ""),
        ];
        // At scale 100: e^-1 + e^0 for the two black kites (1.37) beats e^-0.5 for the red (0.61).
        let g = rank(&[0.31, 0.32, 0.315, 0.0], 100.0, &rows, 3);
        assert_eq!(g[0].name, "Black Kite", "named after its more likely taxon");
        assert_eq!(g[0].scientific, "Milvus aegyptius");
        assert_eq!(g[1].name, "Red kite");
        assert!(g[0].p > g[1].p && (g.iter().map(|x| x.p).sum::<f64>() - 1.0).abs() < 1e-3);
        assert_eq!((g[0].family.as_str(), g[0].class.as_str()), ("Accipitridae", "Aves"));
        let g = rank(&[0.0, 0.0, 0.0, 0.5], 100.0, &rows, 1);
        assert_eq!((g[0].name.as_str(), g[0].scientific.as_str()), ("Ardea alba", "Ardea alba"), "no English name");
    }

    #[test]
    fn candidates_are_the_most_likely_taxa_in_order() {
        let p = softmax(&[0.30, 0.32, 0.31, 0.0], 100.0);
        assert!((p.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        let c = candidates(&p, 2);
        assert_eq!(c.iter().map(|c| c.0).collect::<Vec<_>>(), vec![1, 2]);
        assert!((f64::from(c[0].1) - p[1]).abs() < 1e-6);
        assert_eq!(candidates(&p, 10).len(), 4, "never more than there are taxa");
        assert_eq!(serde_json::to_string(&c[0]).unwrap().chars().next(), Some('['), "stored as [row, p]");
    }

    #[test]
    fn grouping_pairs_matches_rank() {
        let rows = vec![
            row("Aves", "Accipitridae", "Milvus", "migrans", "Black kite"),
            row("Aves", "Accipitridae", "Milvus", "aegyptius", "Black Kite"),
            row("Aves", "Accipitridae", "Milvus", "milvus", "Red kite"),
        ];
        let scores = [0.31, 0.32, 0.315];
        let by_pairs = group(softmax(&scores, 100.0).into_iter().enumerate(), &rows, 3);
        assert_eq!(by_pairs, rank(&scores, 100.0, &rows, 3));
    }

    #[test]
    fn a_burst_averages_its_frames() {
        let g = |name: &str, p: f64| Guess {
            name: name.into(),
            scientific: format!("X {name}"),
            family: "F".into(),
            order: "O".into(),
            class: "Aves".into(),
            p,
            names: None,
        };
        let a = vec![g("Black kite", 0.6), g("Red kite", 0.3)];
        let b = vec![g("Black kite", 0.8), g("Tawny eagle", 0.1)];
        let c: Vec<Guess> = vec![];
        let burst = burst_species(&[&a[..], &b[..], &c[..]]);
        assert_eq!(burst[0].name, "Black kite");
        assert!((burst[0].p - 0.7).abs() < 1e-9, "averaged over the two frames with guesses");
        assert!((burst[1].p - 0.15).abs() < 1e-9 && burst[1].name == "Red kite");
        assert!(burst.len() <= 3);
        assert!(burst_species(&[&c[..]]).is_empty());
    }

    #[test]
    fn the_two_largest_subjects_are_named_and_the_rest_only_on_a_disagreement() {
        use crate::subject::{Rule, Subject};
        let g = |name: &str| Guess {
            name: name.into(),
            scientific: format!("X {name}"),
            family: "F".into(),
            order: "O".into(),
            class: "Aves".into(),
            p: 0.9,
            names: None,
        };
        let frame = |area: Option<f64>| Facts {
            subject: area.map(|_| Subject { bbox: [0.1, 0.1, 0.5, 0.5], score: 0.9, class: "bird".into(), rule: Rule::Af }),
            subject_area: area,
            ..Facts::default()
        };
        // Areas 0.1, none (no subject), 0.3, 0.2, 0.05.
        let mut burst: Vec<Facts> = [Some(0.1), None, Some(0.3), Some(0.2), Some(0.05)].map(frame).into();
        fn refs(b: &[Facts]) -> Vec<Option<&Facts>> {
            b.iter().map(Some).collect()
        }
        assert_eq!(to_name(&refs(&burst), &[]), vec![2, 3], "the two largest subjects");
        assert_eq!(to_name(&refs(&burst), &[2]), vec![3, 0], "a frame it failed on is passed over");
        let mut part = refs(&burst);
        part[0] = None;
        assert_eq!(to_name(&part, &[]), vec![2, 3], "a frame without facts isn't named");
        for (i, name) in [(2, "Black kite"), (3, "black Kite")] {
            burst[i].species_model = Some(MODEL.into());
            burst[i].species = vec![g(name)];
        }
        assert!(to_name(&refs(&burst), &[]).is_empty(), "they agree, ignoring case");
        burst[3].species = vec![g("Red kite")];
        assert_eq!(to_name(&refs(&burst), &[]), vec![0, 4], "they disagree: every other subject");
        burst[2].species_model = None;
        burst[2].species.clear();
        assert_eq!(to_name(&refs(&burst), &[]), vec![2], "one named: one more");
        assert!(to_name(&[], &[]).is_empty());
    }

    #[test]
    fn a_guess_matches_a_label_at_its_rank() {
        let g = Guess {
            name: "Black kite".into(),
            scientific: "Milvus migrans".into(),
            family: "Accipitridae".into(),
            order: "Accipitriformes".into(),
            class: "Aves".into(),
            p: 0.9,
            names: None,
        };
        assert!(g.matches("species", "milvus migrans"));
        assert!(g.matches("genus", "Milvus") && !g.matches("genus", "Ardea"));
        assert!(g.matches("family", "Accipitridae") && g.matches("class", "aves"));
        assert!(!g.matches("tribe", "Milvini"));
    }

    #[test]
    fn names_are_never_stored_but_round_trip_when_given() {
        let mut g = Guess {
            name: "Black Kite".into(),
            scientific: "Milvus migrans".into(),
            family: "Accipitridae".into(),
            order: "Accipitriformes".into(),
            class: "Aves".into(),
            p: 0.9,
            names: None,
        };
        let json = serde_json::to_value(&g).unwrap();
        assert!(json.get("names").is_none(), "{json}");
        assert_eq!(serde_json::from_value::<Guess>(json).unwrap(), g, "facts without names still read");
        g.names = Some(crate::names::Names {
            fr: Some("Milan noir".into()),
            zh: Some("黑鸢".into()),
            pinyin: Some("hēi yuān".into()),
        });
        let json = serde_json::to_string(&g).unwrap();
        assert_eq!(serde_json::from_str::<Guess>(&json).unwrap(), g);
    }
}
