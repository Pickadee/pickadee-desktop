//! Removing an event from Pickadee (spec §10.1, the user's choice of 2026-11-19: hide it). A removed
//! event leaves every list (Home's cards and Continue, the sidebar and its count, the
//! search, the life list, a card's day matching) and isn't read or analysed; its photos, decisions,
//! analysis and checkpoint stay in the catalog and its files on the NAS, untouched. Settings
//! (Library and NAS, Removed events) brings it back as it was. Only the catalog changes, so it works
//! with the NAS away.

use pickadee_library::{Event, EventId, Library};
use serde::Serialize;
use tauri::State;

use crate::state::AppState;

/// A removed event, as Settings lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovedEvent {
    pub id: i64,
    pub name: String,
    pub first_day: String,
    pub last_day: String,
    pub folder: String,
    /// Its photos in the catalog (missing ones left out).
    pub photos: usize,
    /// "found": a folder of the NAS's own.
    pub origin: String,
    /// When it was removed (RFC 3339).
    pub hidden_at: String,
}

fn removed(lib: &Library, e: &Event) -> anyhow::Result<RemovedEvent> {
    Ok(RemovedEvent {
        id: e.id.0,
        name: e.name.clone(),
        first_day: e.first_day.to_string(),
        last_day: e.last_day.to_string(),
        folder: e.folder.display().to_string(),
        photos: lib.photos(e.id)?.len(),
        origin: e.origin.as_str().to_string(),
        hidden_at: e.hidden_at.clone().unwrap_or_default(),
    })
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// "Remove from Pickadee" (the event header, a Home card).
#[tauri::command]
pub fn remove_event(state: State<'_, AppState>, event: i64) -> Result<(), String> {
    state.library.lock().unwrap().hide_event(EventId(event)).map_err(err)
}

/// Settings' "Bring back".
#[tauri::command]
pub fn bring_back_event(state: State<'_, AppState>, event: i64) -> Result<(), String> {
    state.library.lock().unwrap().show_event(EventId(event)).map_err(err)
}

/// Settings' Removed events, the latest removed first.
#[tauri::command]
pub async fn removed_events(app: tauri::AppHandle) -> Result<Vec<RemovedEvent>, String> {
    crate::commands::read_catalog(app, |_, lib| lib.hidden_events()?.iter().map(|e| removed(lib, e)).collect()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use pickadee_ingest::testkit::{synth_raw, write};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// Every file under `root` with its bytes and time: the NAS before and after.
    fn files(root: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
        fn walk(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>, std::time::SystemTime)>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    let modified = entry.metadata().unwrap().modified().unwrap();
                    out.push((path.clone(), std::fs::read(&path).unwrap(), modified));
                }
            }
        }
        let mut out = Vec::new();
        walk(root, &mut out);
        out.sort();
        out
    }

    #[test]
    fn a_removed_found_event_stays_out_of_every_look_and_its_files_stay_as_they_are() {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        write(r, "2025-04_RajaAmpat/DSC00001.ARW", &synth_raw("2025:04:05 07:10:00", "000", 600, 200));
        write(r, "2025-04_RajaAmpat/_Rejects/DSC00002.ARW", &synth_raw("2025:04:05 07:10:01", "000", 600, 200));
        write(r, "2024_Pyrenees/DSC00009.ARW", &synth_raw("2024:06:01 09:00:00", "000", 600, 200));
        let library = Mutex::new(Library::open_in_memory().unwrap());
        crate::nas::find(&library, r, &|| true).unwrap();
        let raja = library.lock().unwrap().events().unwrap().into_iter().find(|e| e.name == "RajaAmpat").unwrap().id;
        crate::nas::read_event(&library, raja, &mut |_, _| {}, &|| true).unwrap();
        let before = files(r);

        library.lock().unwrap().hide_event(raja).unwrap();
        // The next looks keep it known (not found again as a new event) and don't read it.
        for _ in 0..2 {
            let present = crate::nas::find(&library, r, &|| true).unwrap().present;
            assert!(!present.contains(&raja), "{present:?}");
        }
        let lib = library.lock().unwrap();
        assert_eq!(lib.events().unwrap().len(), 2, "no second RajaAmpat");
        assert_eq!(lib.shown_events().unwrap().len(), 1);
        let listed = lib.hidden_events().unwrap().iter().map(|e| removed(&lib, e).unwrap()).collect::<Vec<_>>();
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].name.as_str(), listed[0].photos, listed[0].origin.as_str()), ("RajaAmpat", 2, "found"));
        assert!(!listed[0].hidden_at.is_empty());
        drop(lib);
        assert_eq!(files(r), before, "nothing in the library changed");

        // Brought back: read in the rounds again, with its photos.
        library.lock().unwrap().show_event(raja).unwrap();
        assert!(crate::nas::find(&library, r, &|| true).unwrap().present.contains(&raja));
        assert_eq!(library.lock().unwrap().photos(raja).unwrap().len(), 2);
        assert_eq!(files(r), before);
    }

    #[test]
    fn a_card_of_a_removed_events_day_makes_an_event_of_its_own() {
        let lib = Library::open_in_memory().unwrap();
        let d = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let mine = lib.create_event("Mangrove egrets", Path::new(r"D:\lib\a"), d, d).unwrap();
        lib.hide_event(mine).unwrap();
        let card = tempfile::tempdir().unwrap();
        pickadee_ingest::testkit::sony_card(card.path());
        let s =
            crate::cards::summarize(&lib, card.path(), &crate::cards::read_card(card.path(), false).unwrap()).unwrap();
        assert_eq!((s.days[0].event, s.days[0].other_camera.as_ref()), (None, None));
    }
}
