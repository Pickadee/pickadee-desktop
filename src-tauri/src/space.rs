//! The library's space for the page: the disk read again now (`library_disk`), and what the events,
//! their rejects and the rest of the library take on it (`library_sizes`, from the catalog: the
//! figures stand while the library folder is away). How full the disk is comes with the storage
//! status (storage.rs), read every few seconds.

use std::path::PathBuf;

use pickadee_library::{Event, LibrarySizes};
use serde::Serialize;

use crate::commands::off_main;
use crate::state::AppState;
use crate::storage::StorageStatus;

/// "Shot in the last 30 days": how fast the disk fills.
const RECENT_DAYS: i64 = 30;
const DAY_MS: i64 = 24 * 3600 * 1000;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventSizeDto {
    pub event: i64,
    pub name: String,
    pub first_day: String,
    pub last_day: String,
    pub bytes: u64,
    /// Of those, what its rejects take.
    pub rejects: u64,
}

/// See `pickadee_library::LibrarySizes`: photos and videos without their rejects.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySizesDto {
    pub events: Vec<EventSizeDto>,
    pub photos: u64,
    pub videos: u64,
    pub rejects: u64,
    pub recent: u64,
}

/// The sizes with their events' names.
fn named(s: LibrarySizes, events: &[Event]) -> LibrarySizesDto {
    let events = events
        .iter()
        .map(|e| {
            let z = s.events.get(&e.id).copied().unwrap_or_default();
            EventSizeDto {
                event: e.id.0,
                name: e.name.clone(),
                first_day: e.first_day.to_string(),
                last_day: e.last_day.to_string(),
                bytes: z.bytes,
                rejects: z.rejects,
            }
        })
        .collect();
    LibrarySizesDto { events, photos: s.photos, videos: s.videos, rejects: s.rejects, recent: s.recent }
}

/// Every event's size and its rejects', and the library's totals.
#[tauri::command]
pub async fn library_sizes(app: tauri::AppHandle) -> Result<LibrarySizesDto, String> {
    off_main(app, |state| {
        measure_dngs(state)?;
        // A day past now: a camera set to another time zone's clock.
        let now = chrono::Utc::now().timestamp_millis();
        let lib = state.reader.lock().unwrap();
        Ok(named(lib.sizes(now - RECENT_DAYS * DAY_MS, now + DAY_MS)?, &lib.shown_events()?))
    })
    .await
}

/// Reads the size of the DNGs found since the last time, with no catalog lock held meanwhile. One
/// that can't be read waits for the next time; while the folder is away none is tried.
fn measure_dngs(state: &AppState) -> anyhow::Result<()> {
    if state.storage.offline() {
        return Ok(());
    }
    let todo = state.reader.lock().unwrap().unmeasured_dngs()?;
    let read: Vec<(PathBuf, u64)> =
        todo.into_iter().filter_map(|p| std::fs::metadata(&p).ok().map(|m| (p, m.len()))).collect();
    if !read.is_empty() {
        state.library.lock().unwrap().set_dng_sizes(&read)?;
    }
    Ok(())
}

/// The library folder and its disk as they are now: looked at again (4 s at most), then answered.
/// The import's drawer asks as it opens and when Import is pressed.
#[tauri::command]
pub async fn library_disk(app: tauri::AppHandle) -> Result<StorageStatus, String> {
    let handle = app.clone();
    off_main(app, move |state| {
        crate::storage::recheck(&handle);
        Ok(state.storage.status.lock().unwrap().clone())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use pickadee_library::{EventSize, Library};
    use std::path::Path;

    #[test]
    fn the_sizes_go_to_the_page_with_their_events_names() {
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let a = lib.create_event("Egrets", Path::new(r"D:\a"), day, day).unwrap();
        lib.create_event("", Path::new(r"D:\b"), day, day).unwrap();
        let sizes = LibrarySizes {
            events: [(a, EventSize { bytes: 900, rejects: 100 })].into(),
            photos: 700,
            videos: 100,
            rejects: 100,
            recent: 50,
        };
        let json = serde_json::to_value(named(sizes, &lib.shown_events().unwrap())).unwrap();
        let events = json["events"].as_array().unwrap();
        assert_eq!(events.len(), 2, "an event with nothing on disk is there, at 0");
        let egrets = events.iter().find(|e| e["event"] == a.0).unwrap();
        assert_eq!((&egrets["name"], &egrets["firstDay"]), (&"Egrets".into(), &"2026-05-23".into()));
        assert_eq!((&egrets["bytes"], &egrets["rejects"]), (&900.into(), &100.into()));
        assert_eq!((&json["rejects"], &json["recent"]), (&100.into(), &50.into()));
    }
}
