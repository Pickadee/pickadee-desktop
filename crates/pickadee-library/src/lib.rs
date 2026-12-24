//! The Pickadee catalog: events, photos, bursts, decisions and their log, checkpoints,
//! XMP sidecars and the journal of file moves. Photos are never deleted (spec Â§2).

pub mod bursts;
pub mod copies;
pub mod decisions;
pub mod engine;
pub mod fsops;
pub mod handoff;
pub mod last_decided;
pub mod layout;
pub mod library;
pub mod lightroom;
pub mod lists;
pub mod model;
pub mod moves;
pub mod names;
pub mod relink;
pub mod rename;
pub mod root;
pub mod scene;
pub mod schema;
pub mod sizes;
pub mod video_decisions;
pub mod video_moves;
pub mod videos;
pub mod xmp;

pub use decisions::{Change, apply};
pub use engine::{EngineJob, EngineResult, EngineStamp};
pub use handoff::{Keeper, Stage, dng_of, needs_dxo, stage};
pub use layout::{
    DEVICE_DIRS, PROXY_DIR, VIDEO_DIR, is_device_dir, numbered_device_dir, rejects_dir_for, video_restore_dir,
};
pub use library::{CullStats, EventCounts, Library};
pub use lists::CardFacts;
pub use model::*;
pub use moves::{MoveReport, OTHER_FILE, PhotoRestore, REJECTS_DIR, STOPPED, is_rejects_dir, restore_dir};
pub use relink::{EventFile, FileKey, FileKind, Fit, KnownPhoto, Relink, best_folder, copy_catalog};
pub use root::RootMoved;
pub use sizes::{EventSize, LibrarySizes};
pub use video_decisions::{VideoChange, apply_video};
pub use video_moves::{VideoMoveReport, VideoRestore};
pub use xmp::{Fields, SyncReport, read_fields, sidecar_path, starting_decision, write_sidecar_file};

#[cfg(test)]
mod testutil;
