//! The personal ranker in the app (spec §15). Desktop no longer trains it: Pickadee Training
//! learns it from the catalog's decisions and writes `ranker.json` in the data folder (training
//! spec 5). Desktop loads the model that fits at start and again when the file changes (follow.rs),
//! and asks Training to train when there is none or it is older than the last hand decision
//! (training.rs). It never writes the file.
//!
//! While the model's gate is closed (`Model::active`) the suggestions keep the fixed rule;
//! `commands::assess_photos` asks `pickadee_rank::ranking` for every burst's order, which it gives only
//! from then on.

use std::path::Path;
use std::sync::{Arc, RwLock};

use pickadee_engine::ENGINE;
use pickadee_rank::Model;

pub const MODEL_FILE: &str = "ranker.json";

#[derive(Default)]
pub struct RankerState {
    model: RwLock<Option<Arc<Model>>>,
}

impl RankerState {
    /// The model in use, if any (its gate may be closed).
    pub fn model(&self) -> Option<Arc<Model>> {
        self.model.read().unwrap().clone()
    }

    /// Puts `model` in use (a file that fits, read at start or after Training wrote it).
    pub fn set_model(&self, model: Model) {
        *self.model.write().unwrap() = Some(Arc::new(model));
    }
}

/// The model in `data`, if it fits this build (its format, its features, this engine version).
pub fn load(data: &Path) -> Option<Model> {
    let bytes = std::fs::read(data.join(MODEL_FILE)).ok()?;
    serde_json::from_slice::<Model>(&bytes).ok().filter(|m| m.fits(ENGINE))
}

#[cfg(test)]
pub mod tests {
    use std::path::Path;

    use pickadee_engine::facts::Facts;
    use pickadee_engine::subject::{Rule, Subject};
    use pickadee_library::{Change, EngineResult, EventId, Library, NewPhoto, PhotoId, Source};
    use pickadee_rank::features::keys;
    use pickadee_rank::model::VERSION;
    use pickadee_rank::{Counts, Eval, FEATURES, Gate, Holdout};

    use super::*;

    /// A bird with a subject `area` of the frame and nothing else of note.
    pub fn facts(area: f64, lap_subject: f64) -> Facts {
        let side = area.sqrt();
        Facts {
            af_used: true,
            lap_af: 1.0,
            lap_af_smooth: 1.0,
            ten_af: 1.0,
            lap_full: 1.0,
            detector: Some("det".into()),
            animals: 1,
            subject: Some(Subject {
                bbox: [0.5 - side / 2.0, 0.5 - side / 2.0, 0.5 + side / 2.0, 0.5 + side / 2.0],
                score: 0.9,
                class: "bird".into(),
                rule: Rule::Af,
            }),
            lap_subject: Some(lap_subject),
            lap_background: Some(1.0),
            subject_area: Some(area),
            clipped_subject: Some(0.0),
            level_subject: Some(0.2),
            ..Facts::default()
        }
    }

    /// `events` events of `each` three-frame bursts, every frame measured. In each burst the user
    /// kept the frame with the largest subject (the middle one, which is the softest) and
    /// rejected the other two. Returns the events and, per burst, its three photos.
    pub fn culled(lib: &Library, events: usize, each: usize) -> (Vec<EventId>, Vec<[PhotoId; 3]>) {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 1).unwrap();
        let (mut ids, mut bursts) = (Vec::new(), Vec::new());
        for e in 0..events {
            let folder = format!(r"D:\lib\event{e}");
            let event = lib.create_event(&format!("Event {e}"), Path::new(&folder), day, day).unwrap();
            ids.push(event);
            for b in 0..each {
                let mut photos = Vec::new();
                for k in 0..3 {
                    let number = e * 1000 + b * 10 + k;
                    let name = format!("DSC{number:05}.ARW");
                    let mut p = NewPhoto::new(event, format!(r"{folder}\{name}").into(), &name, 1, number as u64);
                    p.captured_ms = Some((e * 1_000_000 + b * 10_000 + k * 100) as i64);
                    p.focal_mm = Some(600.0);
                    let id = lib.add_photo(&p).unwrap();
                    let f = if k == 1 { facts(0.2, 4.0) } else { facts(0.04 + 0.01 * k as f64, 8.0 + k as f64) };
                    let json = serde_json::to_string(&f).unwrap();
                    lib.save_engine_result(id, ENGINE, &EngineResult::Done(json), None).unwrap();
                    photos.push(id);
                }
                bursts.push([photos[0], photos[1], photos[2]]);
            }
            lib.regroup_bursts(event).unwrap();
        }
        for b in &bursts {
            lib.decide(b[1], Change::Verdict(pickadee_library::Verdict::Keep), Source::User).unwrap();
            for p in [b[0], b[2]] {
                lib.decide(p, Change::Verdict(pickadee_library::Verdict::Reject), Source::User).unwrap();
            }
        }
        (ids, bursts)
    }

    /// A model as Training writes one for a user who keeps the largest subject, its gate open.
    pub fn trained() -> Model {
        let of = |key: &str, yes: f64, no: f64| -> Vec<f64> {
            FEATURES.iter().map(|f| if f.key == key { yes } else { no }).collect()
        };
        Model {
            version: VERSION,
            engine: ENGINE.into(),
            trained_at: "2026-11-11T10:00:00+08:00".into(),
            features: keys(),
            weights: of("subject_size", 1.5, 0.0),
            scale: of("subject_size", 1.2, 1.0),
            counts: Counts { events: 4, catalog_bursts: 24, sample_bursts: 0, frames: 72, pairs: 48 },
            eval: Eval {
                holdout: Holdout::Events,
                groups: 4,
                bursts: 24,
                ranker: 24,
                eye: 0,
                rule: 0,
                chance: 8.0,
                top_pick: 0,
                five_star: None,
                gate: Gate { passed: true, why: "test".into() },
            },
        }
    }

    #[test]
    fn the_model_that_fits_is_loaded_and_no_other() {
        let m = trained();
        assert!(m.active(), "{}", m.eval.gate.why);

        let dir = tempfile::tempdir().unwrap();
        let write = |model: &serde_json::Value| {
            std::fs::write(dir.path().join(MODEL_FILE), serde_json::to_vec(model).unwrap()).unwrap()
        };
        assert_eq!(load(dir.path()), None, "no file yet");
        write(&serde_json::to_value(&m).unwrap());
        assert_eq!(load(dir.path()), Some(m.clone()));
        // A file from another engine version, and one that isn't a model, don't load.
        let mut old = m.clone();
        old.engine = "facts-0".into();
        write(&serde_json::to_value(&old).unwrap());
        assert_eq!(load(dir.path()), None);
        std::fs::write(dir.path().join(MODEL_FILE), b"not json").unwrap();
        assert_eq!(load(dir.path()), None);
        // A file from before the fixed rule went by the eye scored the sharpest subject instead.
        let mut json = serde_json::to_value(&m).unwrap();
        let eval = json["eval"].as_object_mut().unwrap();
        let rule = eval.remove("rule").unwrap();
        eval.insert("subject".into(), rule);
        write(&json);
        assert_eq!(load(dir.path()), None);
    }

    #[test]
    fn the_model_in_use_is_the_last_one_set() {
        let state = RankerState::default();
        assert!(state.model().is_none(), "none until a file fits");
        let m = trained();
        state.set_model(m.clone());
        assert_eq!(state.model().as_deref(), Some(&m));
    }
}
