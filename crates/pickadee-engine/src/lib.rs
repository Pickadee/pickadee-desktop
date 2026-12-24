//! The Pickadee engine (spec §11): facts measured on each photo, compared within its burst.
//! This crate holds the green plane, sharpness measures, facts, statistics, sample labels and the
//! eval run, plus the runtime (ONNX Runtime on the GPU or the CPU), the models (`detect` finds the
//! animal, `eye` its head and eye, `species` names it), the `pipeline` that runs one photo
//! through them, and the worker process. `region` favours the species of the event's countries
//! when naming, and `places` guesses those countries from the event's name (plan 2g). `names`
//! gives each species name in French and Chinese, with pinyin, for display (plan 2h). `lifelist`
//! sets the species the user has photographed against those lists, like a field guide (plan
//! life-list), and `guide` says how to tell each one from its look-alikes there (plan
//! species-guide). `species_packs` names the families collected together there. `scene` embeds a few frames per burst so a sentence can find them (scene
//! search).

pub mod cells;
pub mod detect;
pub mod eval;
pub mod eye;
pub mod facts;
pub mod gpu;
pub mod green;
pub mod guide;
pub mod labels;
pub mod learned_eye;
pub mod lifelist;
pub mod measures;
pub mod models;
pub mod names;
pub mod pack;
pub mod pipeline;
pub mod places;
pub mod preview;
pub mod region;
pub mod runtime;
pub mod scene;
pub mod species;
pub mod species_packs;
pub mod stats;
pub mod subject;
pub mod suggest;
pub mod worker;

/// The engine version stored with each result. Bump it when results change meaning: every photo
/// is then analysed again.
pub const ENGINE: &str = "facts-9";

/// The detector the worker loads from `models\detect` (chosen by `pickadee-cli eval`, plan 2c).
pub const DETECTOR: &str = "yolo11s-640";
