//! An event from a folder the user picks (spec §5.1): Home's "Add a folder" browses the library's
//! folders and makes one of them an event, without a card. The event is a
//! found event (read only until its writing is switched on, analysed once opened) and its folder is
//! only read: nothing is created, moved or renamed on the NAS.
//!
//! Which folders can be one: any folder inside the library that isn't an event already, doesn't
//! hold one, isn't a rejects, video or system folder, and isn't inside an event Pickadee made. A folder
//! inside a found event (a trip inside a year folder) can: the found event's photos in it become
//! the new event's in the catalog (same ids, decisions and analysis), and that event's reads leave
//! the subfolder out from then on (`nas::read_event`).

use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Local, NaiveDate};
use pickadee_ingest::found;
use pickadee_library::{Event, EventId, Library, Origin};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::nas::{NasState, norm, under};
use crate::state::AppState;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventRef {
    pub id: i64,
    pub name: String,
    /// "2026-05-23", for a title when it has no name.
    pub first_day: String,
    /// Removed from Pickadee (Settings brings it back).
    pub hidden: bool,
}

impl EventRef {
    pub(crate) fn of(e: &Event) -> Self {
        EventRef { id: e.id.0, name: e.name.clone(), first_day: e.first_day.to_string(), hidden: e.hidden_at.is_some() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Crumb {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub name: String,
    pub path: String,
    /// The event this folder is already.
    pub event: Option<EventRef>,
}

/// What making a folder an event gives, or why it can't be one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pick {
    /// The event's name and first day, from the folder's name (as found events are named).
    pub name: String,
    pub day: String,
    /// The day comes from the folder's name; else it is the folder's own day until its photos are
    /// read and give the shoot days.
    pub dated: bool,
    /// The folder is this event already (the dialog offers to open it).
    pub event: Option<EventRef>,
    /// The found event whose photos in this folder become the new event's.
    pub splits: Option<EventRef>,
    /// Why it can't be an event; None when it can.
    pub refusal: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderListing {
    /// The library.
    pub root: String,
    pub path: String,
    /// From the library down to this folder, the library first.
    pub trail: Vec<Crumb>,
    /// Its subfolders, newest-looking names first (the library's names start with their date).
    pub folders: Vec<FolderEntry>,
    /// This folder as an event; None at the library itself.
    pub here: Option<Pick>,
}

pub const NOT_IN_LIBRARY: &str = "Only a folder inside the library can be an event.";
pub const THE_LIBRARY: &str = "Pick a folder inside the library: the library itself isn't an event.";

/// `folder` as given, checked to be the library or inside it, with no `.` or `..` in it.
pub(crate) fn inside_library(root: &Path, folder: &Path) -> Result<()> {
    let plain = folder.components().all(|c| !matches!(c, Component::ParentDir | Component::CurDir));
    if !plain || !(norm(folder) == norm(root) || under(folder, root)) {
        bail!(NOT_IN_LIBRARY);
    }
    Ok(())
}

/// The day a folder's name gives, or the day it was last changed.
fn modified_day(folder: &Path) -> NaiveDate {
    std::fs::metadata(folder)
        .and_then(|m| m.modified())
        .map(|t| DateTime::<Local>::from(t).date_naive())
        .unwrap_or_else(|_| Local::now().date_naive())
}

pub(crate) fn title(e: &Event) -> String {
    if e.name.trim().is_empty() { e.first_day.to_string() } else { format!("“{}”", e.name) }
}

/// What `folder` (inside the library, not the library) would be as an event, from the catalog
/// alone: `modified` is the folder's own day, asked of the NAS before.
pub fn pick(lib: &Library, root: &Path, folder: &Path, modified: NaiveDate) -> Result<Pick> {
    let file_name = folder.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let (name, day) = found::parse_folder(file_name, modified);
    let dated = found::parse_folder(file_name, NaiveDate::MIN).1 != NaiveDate::MIN;
    let mut p = Pick { name, day: day.to_string(), dated, event: None, splits: None, refusal: None };
    let events = lib.events()?;
    // Below the library, each folder's name on the way: a rejects, video or system folder anywhere.
    let rel = folder.strip_prefix(root).ok().map(Path::to_path_buf).unwrap_or_else(|| {
        // Another spelling of the library (case, `/`): the names below it, counted from the end.
        let depth = folder.components().count().saturating_sub(root.components().count());
        folder.components().skip(folder.components().count() - depth).collect::<PathBuf>()
    });
    let names: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    if let Some(e) = events.iter().find(|e| norm(&e.folder) == norm(folder) && e.hidden_at.is_some()) {
        p.refusal = Some(format!(
            "This folder is the event {}, removed from Pickadee: Settings › Library › Removed events brings it back.",
            title(e)
        ));
    } else if let Some(e) = events.iter().find(|e| norm(&e.folder) == norm(folder)) {
        p.event = Some(EventRef::of(e));
        p.refusal = Some(format!("This folder is the event {} already.", title(e)));
    } else if names.iter().any(|n| pickadee_library::is_rejects_dir(n)) {
        p.refusal = Some("This is a rejects folder: its photos are an event's rejects.".into());
    } else if names.iter().any(|n| found::is_skipped_dir(n)) {
        p.refusal = Some("This is a video or system folder: it holds no photos to cull.".into());
    } else if let Some(e) = events.iter().find(|e| under(&e.folder, folder)) {
        p.refusal = Some(format!("It holds the event {}: an event can't be inside another.", title(e)));
    } else if let Some(e) = events.iter().find(|e| under(folder, &e.folder)) {
        if e.origin == Origin::Found {
            p.splits = Some(EventRef::of(e));
        } else {
            p.refusal = Some(format!("It is inside {}, an event Pickadee made: its photos are that event's.", title(e)));
        }
    }
    Ok(p)
}

/// The names and paths of the folders in `dir` that can be browsed: not a rejects, video or system one.
pub(crate) fn subfolders(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))? {
        let entry = entry.with_context(|| format!("listing {}", dir.display()))?;
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
        if found::is_skipped_dir(&name) || pickadee_library::is_rejects_dir(&name) {
            continue;
        }
        folders.push((name, entry.path()));
    }
    Ok(folders)
}

/// From the library down to `dir`, which is in it.
pub(crate) fn trail(root: &Path, dir: &Path) -> Vec<Crumb> {
    let mut trail = vec![Crumb {
        name: root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string()),
        path: root.display().to_string(),
    }];
    let mut at = root.to_path_buf();
    for c in dir.components().skip(root.components().count()) {
        at.push(c.as_os_str());
        trail.push(Crumb { name: c.as_os_str().to_string_lossy().into_owned(), path: at.display().to_string() });
    }
    trail
}

/// Lists `dir` (the library when None) for the dialog: its subfolders, and what it would be as an
/// event. The NAS is asked without the catalog's lock.
pub fn list(library: &Mutex<Library>, root: &Path, dir: Option<&Path>) -> Result<FolderListing> {
    let dir = dir.unwrap_or(root);
    inside_library(root, dir)?;
    let mut folders = subfolders(dir)?;
    folders.sort_by_key(|(n, _)| std::cmp::Reverse(n.to_lowercase()));
    let at_root = norm(dir) == norm(root);
    let modified = (!at_root).then(|| modified_day(dir));

    let lib = library.lock().unwrap();
    let events = lib.events()?;
    let event_of = |p: &Path| events.iter().find(|e| norm(&e.folder) == norm(p)).map(EventRef::of);
    Ok(FolderListing {
        root: root.display().to_string(),
        path: dir.display().to_string(),
        trail: trail(root, dir),
        folders: folders
            .into_iter()
            .map(|(name, path)| FolderEntry { event: event_of(&path), name, path: path.display().to_string() })
            .collect(),
        here: match modified {
            Some(day) => Some(pick(&lib, root, dir, day)?),
            None => None,
        },
    })
}

/// Makes `folder` an event: a found event named and dated from its name, read only; a found
/// event's photos in it become the new event's. Refused with the reason `pick` gives. Nothing on
/// the NAS changes.
///
/// A background read of that found event stops, and is done again after: it listed the folder as its own,
/// and would add its photos after those it has went. Nothing is held while it waits, neither the catalog nor
/// another event's read, so whoever reads can always end: the background thread calls this during a look,
/// when it reads nothing itself.
pub fn add(library: &Mutex<Library>, nas: &NasState, root: &Path, folder: &Path) -> Result<EventId> {
    inside_library(root, folder)?;
    if norm(folder) == norm(root) {
        bail!(THE_LIBRARY);
    }
    if !folder.is_dir() {
        bail!("{} can't be reached (is its drive connected?).", folder.display());
    }
    let modified = modified_day(folder);
    let picked = |lib: &Library| -> Result<(Pick, Option<EventId>)> {
        let p = pick(lib, root, folder, modified)?;
        if let Some(why) = p.refusal {
            bail!(why);
        }
        let from = p.splits.as_ref().map(|e| EventId(e.id));
        Ok((p, from))
    };
    loop {
        let from = picked(&library.lock().unwrap())?.1;
        let _reading = from.map(|e| nas.take(e));
        let lib = library.lock().unwrap();
        let (p, now) = picked(&lib)?;
        // Another event has the folder by now: that one's read is to be waited for.
        if now == from {
            return lib.in_one(|| split_off(&lib, folder, &p, from));
        }
    }
}

/// The event `add` makes, with what `from` has in its folder; in a transaction of the caller's.
fn split_off(lib: &Library, folder: &Path, p: &Pick, from: Option<EventId>) -> Result<EventId> {
    let day: NaiveDate = p.day.parse()?;
    let event = lib.create_found_event(folder, &p.name, day, day)?;
    if let Some(from) = from {
        let inside: Vec<_> =
            lib.found_photo_paths(from)?.into_iter().filter(|(path, _)| under(path, folder)).map(|(_, (id, _))| id).collect();
        if !inside.is_empty() {
            lib.move_photos(&inside, event)?;
            for e in [from, event] {
                lib.regroup_bursts(e)?;
                lib.update_event_days(e)?;
            }
        }
        // Its clips go with it: a path is registered once.
        lib.move_videos(from, event, folder)?;
    }
    Ok(event)
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// The "Add a folder" dialog's listing of `path` (the library when None), off the main thread.
#[tauri::command]
pub async fn library_folders(app: AppHandle, path: Option<String>) -> Result<FolderListing, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let root = state.config.lock().unwrap().library.clone();
        if crate::storage::away(&state, &root) {
            return Err(crate::storage::away_message(&state.storage.status.lock().unwrap()));
        }
        list(&state.library, &root, path.as_deref().map(Path::new)).map_err(err)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// "Make this folder an event": the new event's id; it is read first in the background.
#[tauri::command]
pub async fn add_folder_event(app: AppHandle, path: String) -> Result<i64, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let root = state.config.lock().unwrap().library.clone();
        if crate::storage::away(&state, &root) {
            return Err(crate::storage::away_message(&state.storage.status.lock().unwrap()));
        }
        let event = add(&state.library, &state.nas, &root, Path::new(&path)).map_err(err)?;
        state.nas.read_first(event);
        Ok(event.0)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use pickadee_ingest::testkit::{synth_raw, write};

    fn raw(at: &str) -> Vec<u8> {
        synth_raw(at, "000", 600, 200)
    }

    /// A library: a year folder holding two trips (found at the top as one event, "2019"), a
    /// Pickadee event, and a hidden folder.
    fn library() -> (tempfile::TempDir, Mutex<Library>) {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        write(r, "2019/2019-04_Ecuador/DSC00001.ARW", &raw("2019:04:08 07:00:00"));
        write(r, "2019/2019-04_Ecuador/DSC00002.ARW", &raw("2019:04:09 07:00:00"));
        write(r, "2019/2019-04_Ecuador/_Rejects/DSC00003.ARW", &raw("2019:04:09 08:00:00"));
        write(r, "2019/2019-09_Alaska bears/DSC00010.ARW", &raw("2019:09:02 07:00:00"));
        write(r, "2019/notes/readme.txt", b"text");
        write(r, "2026-05-23_Mangrove egrets/2026-05-23_094305_DSC03933.ARW", &raw("2026:05:23 09:43:05"));
        write(r, "_friends/DSC1.ARW", &raw("2024:06:01 09:00:00"));
        write(r, "2019/@eaDir/x.jpg", b"thumb");
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        lib.create_event("Mangrove egrets", &r.join("2026-05-23_Mangrove egrets"), d, d).unwrap();
        let library = Mutex::new(lib);
        crate::nas::find(&library, r, &|| true).unwrap();
        (root, library)
    }

    /// `add` while no read runs.
    fn made(library: &Mutex<Library>, root: &Path, folder: &Path) -> Result<EventId> {
        add(library, &NasState::default(), root, folder)
    }

    fn named(lib: &Mutex<Library>, name: &str) -> Event {
        lib.lock().unwrap().events().unwrap().into_iter().find(|e| e.name == name).unwrap()
    }

    /// Every file under `root` with its bytes: the NAS before and after.
    fn files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    out.push((path.clone(), std::fs::read(&path).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(root, &mut out);
        out.sort();
        out
    }

    #[test]
    fn lists_the_library_and_says_what_a_folder_would_be() {
        let (root, library) = library();
        let r = root.path();
        let top = list(&library, r, None).unwrap();
        assert_eq!(top.here, None);
        assert_eq!(top.trail.len(), 1);
        let names: Vec<&str> = top.folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["_friends", "2026-05-23_Mangrove egrets", "2019"], "newest-looking first");
        assert_eq!(top.folders[1].event.as_ref().map(|e| e.name.as_str()), Some("Mangrove egrets"));
        assert_eq!(top.folders[2].event.as_ref().map(|e| e.name.as_str()), Some(""), "2019 was found as an event");

        let year = list(&library, r, Some(&r.join("2019"))).unwrap();
        let names: Vec<&str> = year.folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["notes", "2019-09_Alaska bears", "2019-04_Ecuador"], "no @eaDir");
        assert!(year.here.as_ref().unwrap().refusal.as_deref().unwrap().contains("already"));

        let ecuador = list(&library, r, Some(&r.join("2019").join("2019-04_Ecuador"))).unwrap();
        assert_eq!(ecuador.trail.iter().map(|c| c.name.as_str()).collect::<Vec<_>>()[1..], ["2019", "2019-04_Ecuador"]);
        assert!(ecuador.folders.is_empty(), "_Rejects isn't listed");
        let here = ecuador.here.unwrap();
        assert_eq!((here.name.as_str(), here.day.as_str(), here.refusal.as_deref()), ("Ecuador", "2019-04-01", None));
        assert!(here.dated);
        assert!(!list(&library, r, Some(&r.join("_friends"))).unwrap().here.unwrap().dated, "no date in its name");
        assert_eq!(here.splits.map(|s| s.first_day.is_empty()), Some(false), "it splits the 2019 event");

        let refused = |rel: &str| {
            let p = pick(&library.lock().unwrap(), r, &r.join(rel), NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap();
            p.refusal.unwrap_or_default()
        };
        assert!(refused("2019/2019-04_Ecuador/_Rejects").contains("rejects"));
        assert!(refused("2019/@eaDir").contains("system"));
        assert!(refused("2026-05-23_Mangrove egrets").contains("already"));
        assert!(list(&library, r, Some(&r.join("2019").join(".."))).is_err(), "no way out of the library");
        assert!(list(&library, r, Some(Path::new(r"C:\Windows"))).is_err());
    }

    #[test]
    fn a_trip_inside_a_found_year_folder_becomes_its_own_event_and_nothing_moves() {
        let (root, library) = library();
        let r = root.path();
        let year = named(&library, "").id;
        crate::nas::read_event(&library, year, &mut |_, _| {}, &|| true).unwrap();
        assert_eq!(library.lock().unwrap().photos(year).unwrap().len(), 4);
        // A decision made on an Ecuador photo while it was the year's.
        let first = library.lock().unwrap().photos(year).unwrap()[0].id;
        library.lock().unwrap().decide(first, pickadee_library::Change::Stars(4), pickadee_library::Source::User).unwrap();
        let before = files(r);

        let ecuador = made(&library, r, &r.join("2019").join("2019-04_Ecuador")).unwrap();
        let lib = library.lock().unwrap();
        let e = lib.event(ecuador).unwrap();
        assert_eq!((e.origin, e.writes, e.analyse, e.name.as_str()), (Origin::Found, false, false, "Ecuador"));
        let photos = lib.photos(ecuador).unwrap();
        assert_eq!(photos.len(), 3, "its two photos and its reject, same ids");
        assert_eq!(photos[0].id, first);
        assert_eq!(lib.decision(first).unwrap().stars, 4, "the decision stays");
        assert_eq!((e.first_day.to_string(), e.last_day.to_string()), ("2019-04-08".into(), "2019-04-09".into()));
        assert_eq!(lib.photos(year).unwrap().len(), 1, "Alaska stays the year's");
        drop(lib);
        assert_eq!(files(r), before, "nothing in the library changed");

        // The year's next read leaves Ecuador out: nothing added back, nothing missing.
        let report = crate::nas::read_event(&library, year, &mut |_, _| {}, &|| true).unwrap();
        assert_eq!((report.added, report.missing), (0, 0), "{report:?}");
        // Ecuador's own read finds its photos where they are.
        let report = crate::nas::read_event(&library, ecuador, &mut |_, _| {}, &|| true).unwrap();
        assert_eq!((report.added, report.missing), (0, 0), "{report:?}");
        // A look at the library keeps it, and reads it in its round.
        assert!(crate::nas::find(&library, r, &|| true).unwrap().present.contains(&ecuador));
        assert_eq!(library.lock().unwrap().event(ecuador).unwrap().missing_at, None);
        // Twice is refused.
        let twice = made(&library, r, &r.join("2019").join("2019-04_Ecuador")).unwrap_err();
        assert!(twice.to_string().contains("already"));
    }

    #[test]
    fn a_trip_waits_for_the_read_of_the_year_it_leaves() {
        let (root, library) = library();
        let r = root.path();
        write(r, "2019/2019-04_Ecuador/CLIP/C0001.MP4", b"clip");
        let year = named(&library, "").id;
        let nas = NasState::default();
        let ecuador = std::thread::scope(|s| {
            let mut adding = None;
            let reading = nas.begin_read(year);
            // The year's folder is listed, Ecuador's photos in it, when the user makes Ecuador an event.
            let mut progress = |_, _| {
                if adding.is_none() {
                    adding = Some(s.spawn(|| add(&library, &nas, r, &r.join("2019").join("2019-04_Ecuador"))));
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    let lib = library.try_lock().expect("it waits with the catalog free");
                    assert_eq!(lib.events().unwrap().len(), 2, "not made yet");
                }
            };
            let got = crate::nas::read_event(&library, year, &mut progress, &|| true).unwrap();
            assert_eq!((got.added, got.videos_added), (4, 1));
            drop(reading);
            adding.unwrap().join().unwrap().unwrap()
        });
        let lib = library.lock().unwrap();
        assert_eq!((lib.photos(ecuador).unwrap().len(), lib.photos(year).unwrap().len()), (3, 1));
        assert_eq!((lib.video_count(ecuador).unwrap(), lib.video_count(year).unwrap()), (1, 0));
        drop(lib);
        for event in [ecuador, year] {
            let r = crate::nas::read_event(&library, event, &mut |_, _| {}, &|| true).unwrap();
            assert_eq!(r, crate::nas::ReadReport::default());
        }
    }

    #[test]
    fn a_trips_clips_go_with_it_when_it_becomes_its_own_event() {
        let (root, library) = library();
        let r = root.path();
        write(r, "2019/2019-04_Ecuador/CLIP/C0001.MP4", b"clip");
        write(r, "2019/2019-09_Alaska bears/CLIP/C0002.MP4", b"clip");
        let year = named(&library, "").id;
        let report = crate::nas::read_event(&library, year, &mut |_, _| {}, &|| true).unwrap();
        assert_eq!(report.videos_added, 2);

        let ecuador = made(&library, r, &r.join("2019").join("2019-04_Ecuador")).unwrap();
        {
            let lib = library.lock().unwrap();
            assert_eq!((lib.video_count(ecuador).unwrap(), lib.video_count(year).unwrap()), (1, 1));
        }
        let report = crate::nas::read_event(&library, year, &mut |_, _| {}, &|| true).unwrap();
        assert_eq!((report.videos_added, report.videos_missing), (0, 0), "{report:?}");
        let report = crate::nas::read_event(&library, ecuador, &mut |_, _| {}, &|| true).unwrap();
        assert_eq!((report.videos_added, report.videos_missing), (0, 0), "{report:?}");
    }

    #[test]
    fn a_hidden_top_folder_can_be_picked_and_its_photos_are_read() {
        let (root, library) = library();
        let r = root.path();
        let friends = made(&library, r, &r.join("_friends")).unwrap();
        let report = crate::nas::read_event(&library, friends, &mut |_, _| {}, &|| true).unwrap();
        assert_eq!(report.added, 1);
        // The look at the library's top level doesn't take it for gone.
        assert!(crate::nas::find(&library, r, &|| true).unwrap().present.contains(&friends));
        assert_eq!(library.lock().unwrap().event(friends).unwrap().missing_at, None);
        // Renamed away by the user: missing, and back when it is back.
        pickadee_library::fsops::move_no_replace(&r.join("_friends"), &r.join("_elsewhere")).unwrap();
        crate::nas::find(&library, r, &|| true).unwrap();
        assert!(library.lock().unwrap().event(friends).unwrap().missing_at.is_some());
        pickadee_library::fsops::move_no_replace(&r.join("_elsewhere"), &r.join("_friends")).unwrap();
        crate::nas::find(&library, r, &|| true).unwrap();
        assert_eq!(library.lock().unwrap().event(friends).unwrap().missing_at, None);
    }

    #[test]
    fn refuses_the_library_folders_outside_it_and_inside_pickadees_events() {
        let (root, library) = library();
        let r = root.path();
        let msg = |p: &Path| made(&library, r, p).unwrap_err().to_string();
        assert_eq!(msg(r), THE_LIBRARY);
        assert_eq!(msg(Path::new(r"C:\Users")), NOT_IN_LIBRARY);
        let pickadees = r.join("2026-05-23_Mangrove egrets");
        std::fs::create_dir_all(pickadees.join("birds")).unwrap();
        let inside = msg(&pickadees.join("birds"));
        assert!(inside.contains("an event Pickadee made"), "{inside}");
        assert!(msg(&r.join("2019").join("gone")).contains("can't be reached"));
        assert!(msg(&r.join("2019")).contains("already"), "the year folder is a found event");
        assert_eq!(library.lock().unwrap().events().unwrap().len(), 2, "nothing was made");
        // Once Ecuador is an event, a folder holding it can't be one (here a hidden folder around
        // a trip, so the year's event doesn't come first).
        write(r, "_old/2018-07_Faroe/DSC1.ARW", &raw("2018:07:11 07:00:00"));
        made(&library, r, &r.join("_old").join("2018-07_Faroe")).unwrap();
        assert!(msg(&r.join("_old")).contains("holds the event"));
    }
}
