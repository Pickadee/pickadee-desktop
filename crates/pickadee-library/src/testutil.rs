//! Helpers for unit tests.

use std::path::Path;

use chrono::NaiveDate;

use crate::library::Library;
use crate::model::*;

pub fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 5, 23).unwrap()
}

/// An in-memory catalog with one event whose folder is `folder`.
pub fn library_with_event(folder: &Path) -> (Library, EventId) {
    let lib = Library::open_in_memory().unwrap();
    let event = lib.create_event("Mangrove egrets", folder, day(), day()).unwrap();
    (lib, event)
}

/// Registers a photo named `2026-05-23_<original>` in `folder` (no file is created).
pub fn add(
    lib: &Library,
    event: EventId,
    folder: &Path,
    original: &str,
    captured_ms: Option<i64>,
    focal_mm: Option<f64>,
) -> PhotoId {
    let mut p = NewPhoto::new(event, folder.join(format!("2026-05-23_{original}")), original, 100, 0xabc);
    p.captured_ms = captured_ms;
    p.focal_mm = focal_mm;
    lib.add_photo(&p).unwrap()
}
