//! Renaming an event from its header. The folder the app made is renamed with it, and its paths in
//! the catalog follow at once, so a look at the library never sees it as moved. A found event, and one whose
//! folder the user renamed, keep their folder: only the name in the catalog changes. Nothing changes while an
//! import runs, while the folder can't be reached, or while a file in it stays open.

use std::time::Duration;

use pickadee_ingest::found::parse_folder;
use pickadee_ingest::naming::{has_app_folder, renamed_event_folder};
use pickadee_library::{EventId, Origin};
use tauri::Manager;

use crate::commands::{EventCard, event_card, with_regions};
use crate::relink::{IMPORTING, mark_away};
use crate::state::AppState;

/// The longest name an event takes, in characters: it is most of its folder's name.
const NAME_MAX: usize = 80;
/// A folder in use is tried again this often: the engine or the viewer may be reading a photo of it.
const TRIES: u32 = 15;
const BETWEEN_TRIES: Duration = Duration::from_millis(200);
const IN_USE: &str = "A file in the event's folder is open: close it and try again.";

pub fn rename(state: &AppState, id: EventId, name: &str) -> Result<(), String> {
    let mut name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().count() > NAME_MAX {
        return Err(format!("An event's name has {NAME_MAX} characters at most."));
    }
    let err = |e: anyhow::Error| format!("{e:#}");
    let _one = state.relink.one.lock().unwrap();
    let events = state.library.lock().unwrap().events().map_err(err)?;
    let e = events.iter().find(|e| e.id == id).ok_or("This event isn't in Pickadee any more.")?;
    if name == e.name {
        return Ok(());
    }
    let (lines, geo) = (state.lines(), state.geo());
    if !has_app_folder(e) {
        let by_hand = e.origin == Origin::Found && !name.is_empty();
        // No name: a found event has its folder's again.
        if e.origin == Origin::Found
            && !by_hand
            && let Some(folder) = e.folder.file_name().and_then(|n| n.to_str())
        {
            name = parse_folder(folder, e.first_day).0;
        }
        let lib = state.library.lock().unwrap();
        return with_regions(&lib, &lines, &geo, || lib.name_event(id, &name, by_hand)).map(|_| ()).map_err(err);
    }
    if crate::storage::away(state, &e.folder) {
        return Err(crate::storage::away_message(&state.storage.status.lock().unwrap()));
    }
    // A read of it, or of an event inside it, lists the folder it had: it stops, and is done again after.
    let inside = events.iter().filter(|o| o.id == id || crate::nas::under(&o.folder, &e.folder));
    let _reads: Vec<_> = inside.map(|o| state.nas.take(o.id)).collect();
    for attempt in 0..TRIES {
        if attempt > 0 {
            std::thread::sleep(BETWEEN_TRIES);
        }
        let lib = state.library.lock().unwrap();
        // Under the catalog's lock: an import that begins now takes the event's folder from it after.
        if state.cards.importing() {
            return Err(IMPORTING.into());
        }
        let to = renamed_event_folder(&lib, &lib.event(id).map_err(err)?, &name).map_err(err)?;
        if with_regions(&lib, &lines, &geo, || lib.rename_event(id, &name, &to)).map_err(err)?.0 {
            return Ok(());
        }
    }
    Err(IN_USE.into())
}

/// Renames the event; its card as it is then.
#[tauri::command]
pub async fn rename_event(app: tauri::AppHandle, event: i64, name: String) -> Result<EventCard, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        rename(&state, EventId(event), &name)?;
        let mut card =
            event_card(&state.library.lock().unwrap(), EventId(event), &state.geo()).map_err(|e| format!("{e:#}"))?;
        mark_away(&state.nas, std::slice::from_mut(&mut card));
        Ok(card)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use pickadee_library::fsops::move_no_replace;
    use pickadee_library::{Event, NewPhoto};
    use std::path::Path;

    /// Pickadee on a library folder with an event of its own, "Egrets", and a found one, "Bay".
    fn pickadee() -> (tempfile::TempDir, AppState, EventId, EventId) {
        let dir = tempfile::tempdir().unwrap();
        let state = crate::state::tests::open_in(&dir.path().join("data"));
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let add = |folder: &str, own: bool| {
            let folder = dir.path().join("library").join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("DSC1.ARW"), b"a photo").unwrap();
            let lib = state.library.lock().unwrap();
            let event = if own {
                lib.create_event("Egrets", &folder, day, day).unwrap()
            } else {
                lib.create_found_event(&folder, "Bay", day, day).unwrap()
            };
            lib.add_photo(&NewPhoto::new(event, folder.join("DSC1.ARW"), "DSC1.ARW", 7, 1)).unwrap();
            event
        };
        let (own, found) = (add("2026-05-23_Egrets", true), add("Bay", false));
        (dir, state, own, found)
    }

    fn event(state: &AppState, id: EventId) -> Event {
        state.library.lock().unwrap().event(id).unwrap()
    }

    /// A look at the library as it is, which follows what moved; how many events there are after.
    fn looked(state: &AppState, root: &Path) -> usize {
        crate::nas::find(&state.library, root, &|| true).unwrap();
        crate::nas::find(&state.library, root, &|| true).unwrap();
        state.library.lock().unwrap().events().unwrap().len()
    }

    #[test]
    fn an_event_takes_its_folder_along_and_is_not_relinked() {
        let (dir, state, own, found) = pickadee();
        let root = dir.path().join("library");
        rename(&state, own, "  Bay   terns ").unwrap();
        let e = event(&state, own);
        assert_eq!((e.name.as_str(), e.folder.clone()), ("Bay terns", root.join("2026-05-23_Bay terns")));
        assert!(e.folder.join("DSC1.ARW").exists() && !root.join("2026-05-23_Egrets").exists());
        // A found event keeps its folder, and the look its name.
        rename(&state, found, "Low tide").unwrap();
        assert_eq!(looked(&state, &root), 2);
        let f = event(&state, found);
        assert_eq!((f.name.as_str(), f.folder), ("Low tide", root.join("Bay")));
        assert_eq!((event(&state, own), event(&state, own).missing_at), (e, None));
        assert!(state.library.lock().unwrap().relink_offers().unwrap().is_empty());
        assert!(state.library.lock().unwrap().relinks_followed(0).unwrap().is_empty());
        rename(&state, found, "").unwrap();
        assert_eq!(event(&state, found).name, "Bay");
        // A folder the user renamed is theirs.
        let theirs = root.join("Terns of mine");
        move_no_replace(&root.join("2026-05-23_Bay terns"), &theirs).unwrap();
        state.library.lock().unwrap().relink_event(own, &theirs, false, 1, 1).unwrap();
        rename(&state, own, "Gulls").unwrap();
        assert_eq!((event(&state, own).name.as_str(), event(&state, own).folder), ("Gulls", theirs));
    }

    #[test]
    fn a_rename_that_cannot_be_done_changes_nothing() {
        let (dir, state, own, _) = pickadee();
        let before = event(&state, own);
        assert!(rename(&state, own, &"x".repeat(81)).unwrap_err().contains("80 characters"));
        let open = std::fs::File::open(before.folder.join("DSC1.ARW")).unwrap();
        assert_eq!(rename(&state, own, "Terns").unwrap_err(), IN_USE);
        drop(open);
        let away = dir.path().join("away");
        move_no_replace(&dir.path().join("library"), &away).unwrap();
        assert!(rename(&state, own, "Terns").is_err());
        move_no_replace(&away, &dir.path().join("library")).unwrap();
        state.cards.set_importing();
        assert_eq!(rename(&state, own, "Terns").unwrap_err(), IMPORTING);
        assert_eq!(event(&state, own), before);
        assert!(before.folder.join("DSC1.ARW").exists());
    }
}
