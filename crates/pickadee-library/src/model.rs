//! Identifiers and the values stored in the catalog.

use std::path::PathBuf;

use chrono::{NaiveDate, NaiveDateTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EventId(pub i64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PhotoId(pub i64);

/// One action in the decision log; undo and redo work on whole actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActionId(pub i64);

/// An enum stored as text, with its variants in a fixed order.
macro_rules! text_enum {
    ($name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }

            pub fn parse(text: &str) -> Option<Self> {
                match text { $($text => Some($name::$variant),)+ _ => None }
            }
        }
    };
}

text_enum!(Verdict { Undecided = "undecided", Keep = "keep", Reject = "reject" });

text_enum!(Reason {
    Soft = "soft",
    MissedFocus = "missed-focus",
    SoftEye = "soft-eye",
    EyeHidden = "eye-hidden",
    EyeClosed = "eye-closed",
    CutOff = "cut-off",
    NoSubject = "no-subject",
    Obstructed = "obstructed",
    Overexposed = "overexposed",
    Underexposed = "underexposed",
    NotPicked = "not-picked",
});

text_enum!(DxoChoice { Auto = "auto", On = "on", Off = "off" });

text_enum!(Location { Event = "event", Rejects = "rejects" });

// DxO and Lightroom were steps until hand-off became live lists (spec 2026-11-18): old rows naming
// them are ignored.
text_enum!(Step {
    Import = "import",
    Analyse = "analyse",
    Cull = "cull",
    Rejects = "rejects",
});

text_enum!(Zoom { Fit = "fit", Eye = "eye" });

// `Engine`: the engine wrote it by itself (a confident species keyword). `Found`: the starting
// decision of a photo found on the NAS, read from the sidecar already beside it (plan nas-events).
// `Folder`: the photo's file was moved by the user into a rejects folder or out of one (a renamed
// subfolder, seen by a rescan), and its decision followed.
text_enum!(Source {
    User = "user",
    AcceptedSuggestion = "accepted-suggestion",
    AcceptedBurst = "accepted-burst",
    Undo = "undo",
    Redo = "redo",
    Engine = "engine",
    Found = "found",
    Folder = "folder",
});

impl Source {
    /// The user's own hand: a key, an accepted suggestion, Enter on a burst, an undo or a redo.
    /// The engine, a sidecar already there and a folder move are not.
    pub fn by_hand(self) -> bool {
        matches!(self, Source::User | Source::AcceptedSuggestion | Source::AcceptedBurst | Source::Undo | Source::Redo)
    }
}

// Who made an event's folder: Pickadee (an import), or the user before Pickadee (found on the
// NAS, plan nas-events).
text_enum!(Origin { Imported = "imported", Found = "found" });

// What became of an event's relink to another folder: suggested to the user, made, taken
// back, or turned down.
text_enum!(RelinkStatus { Offered = "offered", Done = "done", Undone = "undone", Refused = "refused" });

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub id: EventId,
    pub name: String,
    pub folder: PathBuf,
    pub first_day: NaiveDate,
    pub last_day: NaiveDate,
    /// The countries the user set for the species region filter (ISO 3166 alpha-2); None when
    /// never set (the app guesses them from the name), Some(empty) for none.
    pub region: Option<Vec<String>>,
    pub origin: Origin,
    /// Pickadee may write into the folder: sidecars and moves into `_Rejects`. Off for a found event
    /// until the user switches it on.
    pub writes: bool,
    /// The engine analyses its photos. Off for a found event until it is opened.
    pub analyse: bool,
    /// When a found event's photos were last read (RFC 3339); None before the first read.
    pub read_at: Option<String>,
    /// When a found event's folder was seen gone from the NAS (RFC 3339); None while it is there.
    pub missing_at: Option<String>,
    /// When the user removed the event from Pickadee (RFC 3339); None while it shows. A hidden event
    /// keeps its photos, decisions and analysis in the catalog and its files on the NAS; it leaves
    /// every list, and Settings brings it back.
    pub hidden_at: Option<String>,
}

/// A photo to register, as ingest knows it after the verified copy.
#[derive(Clone, Debug, PartialEq)]
pub struct NewPhoto {
    pub event: EventId,
    pub path: PathBuf,
    /// The camera's file name, e.g. `DSC03743.ARW`.
    pub original_name: String,
    pub captured: Option<NaiveDateTime>,
    pub captured_ms: Option<i64>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub focal_mm: Option<f64>,
    pub iso: Option<u32>,
    /// Exposure time as text, e.g. "1/2500".
    pub exposure: Option<String>,
    pub f_number: Option<f64>,
    pub size: u64,
    pub xxh64: u64,
    /// AF point as fractions of the sensor, unrotated.
    pub af: Option<(f64, f64)>,
    /// EXIF orientation, 1 to 8.
    pub orientation: u16,
}

impl NewPhoto {
    pub fn new(event: EventId, path: PathBuf, original_name: &str, size: u64, xxh64: u64) -> Self {
        Self {
            event,
            path,
            original_name: original_name.to_string(),
            captured: None,
            captured_ms: None,
            camera: None,
            lens: None,
            focal_mm: None,
            iso: None,
            exposure: None,
            f_number: None,
            size,
            xxh64,
            af: None,
            orientation: 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    pub id: PhotoId,
    pub event: EventId,
    pub path: PathBuf,
    pub original_name: String,
    pub captured: Option<NaiveDateTime>,
    pub captured_ms: Option<i64>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub exposure: Option<String>,
    pub f_number: Option<f64>,
    pub focal_mm: Option<f64>,
    pub iso: Option<u32>,
    pub size: u64,
    pub xxh64: u64,
    pub af: Option<(f64, f64)>,
    /// EXIF orientation, 1 to 8.
    pub orientation: u16,
    pub location: Location,
    pub burst: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub verdict: Verdict,
    pub stars: u8,
    pub reasons: Vec<Reason>,
    pub dxo: DxoChoice,
    /// Eye position as fractions of the sensor, unrotated.
    pub eye: Option<(f64, f64)>,
    /// The species keyword: the English name.
    pub species: Option<String>,
}

impl Default for Decision {
    fn default() -> Self {
        Self {
            verdict: Verdict::Undecided,
            stars: 0,
            reasons: Vec::new(),
            dxo: DxoChoice::Auto,
            eye: None,
            species: None,
        }
    }
}

/// A photo with a species keyword, for the life list (plan life-list).
#[derive(Clone, Debug, PartialEq)]
pub struct SpeciesPhoto {
    pub photo: PhotoId,
    pub event: EventId,
    /// The keyword as stored.
    pub species: String,
    pub verdict: Verdict,
    pub stars: u8,
    /// In the event's `_Rejects` folder.
    pub in_rejects: bool,
    /// YYYY-MM-DD: the capture day, else the event's first day.
    pub day: String,
    /// The species was set or accepted by the user at some point (`species_set_by_hand`).
    pub by_hand: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Burst {
    pub id: i64,
    pub position: usize,
    pub photos: Vec<PhotoId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Checkpoint {
    pub event: EventId,
    pub step: Step,
    pub photo: Option<PhotoId>,
    pub filter: String,
    pub zoom: Zoom,
    pub compare_pin: Option<PhotoId>,
}

/// The app's open event tabs, left to right, and the one on screen (None: the home screen).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenTabs {
    pub events: Vec<EventId>,
    pub active: Option<EventId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VideoId(pub i64);

/// A logged change of clips' decisions, undone and redone as a whole. Its own numbers, apart from
/// photo actions (`ActionId`): a Ctrl+Z in the Videos view never takes back a photo's decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VideoActionId(pub i64);

/// A clip's verdict and stars (video review design, §4): in the catalog only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoDecision {
    pub verdict: Verdict,
    pub stars: u8,
}

impl Default for VideoDecision {
    fn default() -> Self {
        VideoDecision { verdict: Verdict::Undecided, stars: 0 }
    }
}

/// A clip to register, as ingest knows it once its files are verified in the library.
#[derive(Clone, Debug, PartialEq)]
pub struct NewVideo {
    pub event: EventId,
    /// The original, in a device folder's `Video` folder.
    pub path: PathBuf,
    /// The camera's file name, e.g. `C0397.MP4`.
    pub original_name: String,
    /// The clip's start in the camera's local time.
    pub captured: Option<NaiveDateTime>,
    pub captured_ms: Option<i64>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub duration_ms: Option<i64>,
    pub size: u64,
    /// The original's hash, from its verified copy.
    pub xxh64: u64,
    pub proxy: Option<PathBuf>,
    pub sidecar: Option<PathBuf>,
}

/// A clip in the catalog.
#[derive(Clone, Debug, PartialEq)]
pub struct Video {
    pub id: VideoId,
    pub event: EventId,
    pub path: PathBuf,
    pub original_name: String,
    /// The start as the camera's local wall time (`captured_ms` is a UTC instant for a clip whose
    /// sidecar gives an offset).
    pub captured: Option<NaiveDateTime>,
    pub captured_ms: Option<i64>,
    pub camera: Option<String>,
    pub duration_ms: Option<i64>,
    pub size: u64,
    pub xxh64: u64,
    pub proxy: Option<PathBuf>,
    pub sidecar: Option<PathBuf>,
    pub lens: Option<String>,
    /// Imported by Pickadee, or found in the event folder.
    pub origin: Origin,
    /// Its file was gone at the last read of the folder.
    pub missing: bool,
    /// The camera's thumbnail beside a found clip (`THMBNL\...T01.JPG`).
    pub thumb: Option<PathBuf>,
    /// In the event's folders, or moved into `_Rejects\Video`.
    pub location: Location,
}
