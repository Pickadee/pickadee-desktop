//! The engine's models and one photo's pass through them (spec §11.3 steps 2–3, §11.5): the
//! animals on the preview, the subject (Pickadee's locator rules), its head and its species. `facts`
//! then measures the raw, and `with_look` adds what the models saw. The worker and the eval both
//! run photos through here.

use std::path::Path;
use std::time::Instant;

use image::RgbImage;
use pickadee_raw::CfaImage;

use crate::detect::{Detection, Detector};
use crate::eye::{EyeFinder, Head};
use crate::facts::{Facts, facts};
use crate::runtime::Runtime;
use crate::scene::{Embedded, SceneImage};
use crate::species::{Candidate, Guess, SpeciesModel};
use crate::subject::locate;
use crate::{models, preview};

/// The models that loaded, on one runtime.
pub struct Models {
    pub detector: Option<Detector>,
    /// Why there is no detector.
    pub detector_error: Option<String>,
    pub eyes: EyeFinder,
    pub species: Option<SpeciesModel>,
    /// Why there is no species model.
    pub species_error: Option<String>,
    /// The scene search image tower.
    pub scene: Option<SceneImage>,
    /// Why there is no scene model.
    pub scene_error: Option<String>,
    /// Some of them run on the graphics card.
    pub on_gpu: bool,
    /// A model failed on the graphics card, in ONNX Runtime's words (the card is gone, or out of
    /// memory): what it was asked is not known, and the next photo would fare no better.
    pub gpu_error: Option<String>,
}

/// What the models saw in one photo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// The detector's name and its animals; None when no detection ran.
    pub found: Option<(String, Vec<Detection>)>,
    pub head: Option<Head>,
    /// The eye model that looked at the subject; None when none took it.
    pub eye_model: Option<String>,
    /// Letterbox and run.
    pub detect_ms: Option<f64>,
    /// Crop and run; None when no eye model took the subject.
    pub eye_ms: Option<f64>,
    /// The species model that named the subject; None when none did.
    pub species_model: Option<String>,
    /// Its five most likely names, most likely first.
    pub species: Vec<Guess>,
    /// Its most likely taxa (`species::CANDIDATES`), for the region filter.
    pub species_taxa: Vec<Candidate>,
    /// Crop, run and ranking; None when no species model looked.
    pub species_ms: Option<f64>,
}

fn ms_since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

impl Models {
    /// No models: plain facts only.
    pub fn none() -> Models {
        Models {
            detector: None,
            detector_error: None,
            eyes: EyeFinder::default(),
            species: None,
            species_error: None,
            scene: None,
            scene_error: None,
            on_gpu: false,
            gpu_error: None,
        }
    }

    /// Loads `detector` from `models\detect`, the eye model (`EyeFinder::load`) and the species
    /// model from `models\species`. What doesn't load is left out, with the reason.
    pub fn load(rt: &mut Runtime, detector: &str) -> Models {
        let Some(root) = models::dir() else {
            let why = "no models folder".to_string();
            return Models {
                detector_error: Some(why.clone()),
                eyes: EyeFinder { errors: vec![why.clone()], ..EyeFinder::default() },
                species_error: Some(why.clone()),
                scene_error: Some(why),
                ..Models::none()
            };
        };
        let (detector, detector_error) = match Detector::load(rt, &root.join("detect"), detector) {
            Ok(d) => (Some(d), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        let eyes = EyeFinder::load(rt, &root);
        let (species, species_error) = match SpeciesModel::load(rt, &root.join("species")) {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        let (scene, scene_error) = match SceneImage::load(rt, &root.join("scene")) {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        let on_gpu = rt.on_gpu();
        Models { detector, detector_error, eyes, species, species_error, scene, scene_error, on_gpu, gpu_error: None }
    }

    /// Notes a model's failure on the graphics card. A picture that can't be read is not one.
    fn note<T>(&mut self, r: anyhow::Result<T>) -> anyhow::Result<T> {
        if let Err(e) = &r {
            if self.on_gpu && e.is::<ort::Error>() {
                self.gpu_error.get_or_insert_with(|| format!("{e:#}"));
            }
        }
        r
    }

    /// Detects the animals in `pic` (the preview, cropped to the raw), picks the subject with the
    /// AF point `af` in a frame `aspect` = width / height, finds its head (the camera was held as the EXIF
    /// `orientation` says) and, with `species`, names its species (the app and the eval name them per burst
    /// instead, `species::to_name`). A failed model leaves its part out.
    pub fn look(&mut self, pic: &RgbImage, af: Option<(f64, f64)>, aspect: f64, orientation: u16, species: bool) -> Look {
        let mut look = Look::default();
        let Some(d) = self.detector.as_mut() else { return look };
        let start = Instant::now();
        let (name, dets) = (d.name().to_string(), d.detect(pic));
        let Ok(dets) = self.note(dets) else { return look };
        look.detect_ms = Some(ms_since(start));
        if let Some(subject) = locate(&dets, af, aspect) {
            if self.eyes.takes(&subject.class) {
                look.eye_model = self.eyes.model_for(&subject.class).map(str::to_string);
                let start = Instant::now();
                let head = self.eyes.find(pic, &subject, orientation);
                look.head = self.note(head).ok().flatten();
                look.eye_ms = Some(ms_since(start));
            }
            if let Some(s) = self.species.as_mut().filter(|_| species) {
                let start = Instant::now();
                let (model, named) = (s.name().to_string(), s.guess(pic, subject.bbox));
                if let Ok((guesses, taxa)) = self.note(named) {
                    look.species_model = Some(model);
                    look.species = guesses;
                    look.species_taxa = taxa;
                }
                look.species_ms = Some(ms_since(start));
            }
        }
        look.found = Some((name, dets));
        look
    }

    /// Names the species of the subject in box `bbox` (fractions) of the photo at `path`, whose
    /// raw is `aspect` = width / height: the species model alone, on the detector's picture.
    pub fn name(&mut self, path: &Path, bbox: [f64; 4], aspect: f64) -> anyhow::Result<Named> {
        let s = self.species.as_mut().ok_or_else(|| anyhow::anyhow!("no species model"))?;
        let pic = preview::detection_image_at(path, aspect)?;
        let start = Instant::now();
        let (model, named) = (s.name().to_string(), s.guess(&pic, bbox));
        let (species, taxa) = self.note(named)?;
        Ok(Named { model, species, taxa, ms: ms_since(start) })
    }

    /// Embeds the photo at `path` (raw `aspect` = width / height) for scene search: the whole
    /// detector's picture and, with `bbox`, the subject's square (`scene`).
    pub fn embed(&mut self, path: &Path, bbox: Option<[f64; 4]>, aspect: f64) -> anyhow::Result<Embedded> {
        let s = self.scene.as_mut().ok_or_else(|| anyhow::anyhow!("no scene model"))?;
        let pic = preview::detection_image_at(path, aspect)?;
        let embedded = s.embed(&pic, bbox);
        self.note(embedded)
    }
}

/// The species model's answer for one subject (`Models::name`).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Named {
    pub model: String,
    pub species: Vec<Guess>,
    pub taxa: Vec<Candidate>,
    /// Crop, run and ranking.
    pub ms: f64,
}

impl Named {
    /// `f` with these names.
    pub fn into_facts(self, f: &mut Facts) {
        f.species_model = Some(self.model);
        f.species = self.species;
        f.species_taxa = self.taxa;
    }
}

/// `f` with what the models saw that `facts` doesn't measure: the species and its taxa.
pub fn with_look(mut f: Facts, look: &Look) -> Facts {
    f.species_model = look.species_model.clone();
    f.species = look.species.clone();
    f.species_taxa = look.species_taxa.clone();
    f
}

/// One decoded photo through the engine: with a detector, the preview in `raw` (the file's bytes,
/// already read) is looked at first. A missing preview or a failed model leaves those facts out.
/// `mark` is the user's eye mark, if any: the eye is measured there. With `species`, the species
/// is named too (see `Models::look`). None when the raw is not a Bayer image.
pub fn analyse(
    models: &mut Models,
    path: &Path,
    raw: &[u8],
    img: &CfaImage,
    af: Option<(f64, f64)>,
    mark: Option<(f64, f64)>,
    species: bool,
) -> Option<(Facts, Look)> {
    let aspect = img.width as f64 / img.height as f64;
    let look = if models.detector.is_some() {
        preview::detection_image_in(raw, aspect, path)
            .map(|pic| models.look(&pic, af, aspect, img.orientation, species))
            .unwrap_or_default()
    } else {
        Look::default()
    };
    let found = look.found.as_ref().map(|(n, d)| (n.as_str(), d.as_slice()));
    let f = facts(img, af, found, look.eye_model.as_deref().map(|m| (m, look.head.as_ref())), mark)?;
    let iso = pickadee_raw::read_metadata_any(raw).ok().and_then(|m| m.iso);
    Some((Facts { aspect: Some(aspect), iso, ..with_look(f, &look) }, look))
}
