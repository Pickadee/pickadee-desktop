//! The Videos view's commands (video review design, §3–5): the event's clips with their decisions,
//! keep, reject and stars, undo and redo of clips' decisions, moving rejected clips and bringing
//! them back, and opening a clip elsewhere.

use std::sync::Mutex;

use pickadee_library::{EventId, Library, Location, Source, Verdict, Video, VideoActionId, VideoChange, VideoId};
use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

use crate::state::{AppState, History};

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoSummary {
    pub id: i64,
    /// The file's name as it is in the library.
    pub name: String,
    /// The camera's own name (`C0412.MP4`).
    pub original: String,
    /// The camera's local start, "2026-11-28T08:48:42"; null when unknown.
    pub captured: Option<String>,
    pub captured_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    pub size: u64,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub has_proxy: bool,
    /// "imported" (imported) or "found" (in a hand-made folder: marked only).
    pub origin: String,
    /// "event" or "rejects".
    pub location: String,
    pub verdict: String,
    pub stars: u8,
}

pub fn summarize(lib: &Library, v: &Video) -> anyhow::Result<VideoSummary> {
    let d = lib.video_decision(v.id)?;
    Ok(VideoSummary {
        id: v.id.0,
        name: v.path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string(),
        original: v.original_name.clone(),
        captured: v.captured.map(|t| t.format("%Y-%m-%dT%H:%M:%S").to_string()),
        captured_ms: v.captured_ms,
        duration_ms: v.duration_ms,
        size: v.size,
        camera: v.camera.clone(),
        lens: v.lens.clone(),
        has_proxy: v.proxy.is_some(),
        origin: v.origin.as_str().into(),
        location: v.location.as_str().into(),
        verdict: d.verdict.as_str().into(),
        stars: d.stars,
    })
}

/// A decision from the page: `{ "kind": "verdict", "verdict": "keep" }`, `{ "kind": "stars",
/// "stars": 3 }`, `{ "kind": "clear" }`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PageVideoChange {
    Verdict { verdict: String },
    Stars { stars: u8 },
    Clear,
}

impl PageVideoChange {
    pub fn into_change(self) -> Result<VideoChange, String> {
        Ok(match self {
            PageVideoChange::Verdict { verdict } => VideoChange::Verdict(Verdict::parse(&verdict).ok_or("unknown verdict")?),
            PageVideoChange::Stars { stars } => VideoChange::Stars(stars),
            PageVideoChange::Clear => VideoChange::Clear,
        })
    }
}

#[tauri::command]
pub fn event_videos(state: State<'_, AppState>, event: i64) -> Result<Vec<VideoSummary>, String> {
    let lib = state.reader.lock().unwrap();
    lib.shown_videos(EventId(event)).map_err(err)?.iter().map(|v| summarize(&lib, v).map_err(err)).collect()
}

#[tauri::command]
pub fn decide_video(state: State<'_, AppState>, video: i64, change: PageVideoChange) -> Result<VideoSummary, String> {
    let change = change.into_change()?;
    let lib = state.library.lock().unwrap();
    let v = lib.video(VideoId(video)).map_err(err)?;
    if let Some(a) = lib.decide_video(v.id, change, Source::User).map_err(err)? {
        state.history.lock().unwrap().remember_video(v.event, a);
    }
    summarize(&lib, &lib.video(v.id).map_err(err)?).map_err(err)
}

#[tauri::command]
pub fn undo_video(state: State<'_, AppState>, event: i64) -> Result<Vec<VideoSummary>, String> {
    replay(&state.history, &state.library, EventId(event), true).map_err(err)
}

#[tauri::command]
pub fn redo_video(state: State<'_, AppState>, event: i64) -> Result<Vec<VideoSummary>, String> {
    replay(&state.history, &state.library, EventId(event), false).map_err(err)
}

/// Undoes (or redoes) the event's last clip action; every clip it changed, after.
fn replay(history: &Mutex<History>, library: &Mutex<Library>, event: EventId, undo: bool) -> anyhow::Result<Vec<VideoSummary>> {
    let action: Option<VideoActionId> = {
        let mut h = history.lock().unwrap();
        let from = if undo { &mut h.video_undo } else { &mut h.video_redo };
        from.get_mut(&event).and_then(Vec::pop)
    };
    let Some(action) = action else { return Ok(vec![]) };
    let lib = library.lock().unwrap();
    if undo { lib.undo_video(action)? } else { lib.redo_video(action)? };
    {
        let mut h = history.lock().unwrap();
        let to = if undo { &mut h.video_redo } else { &mut h.video_undo };
        to.entry(event).or_default().push(action);
    }
    lib.video_action_videos(action)?.into_iter().map(|id| summarize(&lib, &lib.video(id)?)).collect()
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoMoveResult {
    pub moved: usize,
    pub marked_only: usize,
    pub failed: Vec<String>,
}

/// "Move N to _Rejects": off the main thread, refused while the library doesn't answer.
#[tauri::command]
pub async fn confirm_video_rejects(app: tauri::AppHandle, event: i64) -> Result<VideoMoveResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        crate::storage::ensure_online(&state)?;
        let lib = state.library.lock().unwrap();
        let go_on = |last_failed: bool| !state.storage.offline() && (!last_failed || crate::storage::answers_now(&state));
        let r = lib.confirm_video_rejects_while(EventId(event), go_on).map_err(err)?;
        Ok(VideoMoveResult {
            moved: r.moved.len(),
            marked_only: r.marked_only.len(),
            failed: r.failed.iter().map(|(v, why)| format!("clip {}: {why}", v.0)).collect(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Restore: out of `_Rejects\Video` if it was moved, with `verdict` (keep or undecided). Undoable.
/// When the clip is back but its sidecar or proxy stayed behind, the verdict is given and kept for
/// the undo all the same, and the error says what stayed (the page loads the clips again after one).
#[tauri::command]
pub fn restore_video(state: State<'_, AppState>, video: i64, verdict: String) -> Result<VideoSummary, String> {
    let verdict = Verdict::parse(&verdict).ok_or("unknown verdict")?;
    let lib = state.library.lock().unwrap();
    let v = lib.video(VideoId(video)).map_err(err)?;
    let (action, left_behind) = if v.location == Location::Rejects {
        if crate::storage::away(&state, &v.path) {
            return Err(crate::storage::away_message(&state.storage.status.lock().unwrap()));
        }
        let r = lib.restore_video(v.id, verdict).map_err(err)?;
        (r.action, r.left_behind)
    } else {
        (lib.decide_video(v.id, VideoChange::Verdict(verdict), Source::User).map_err(err)?, Vec::new())
    };
    if let Some(a) = action {
        state.history.lock().unwrap().remember_video(v.event, a);
    }
    if !left_behind.is_empty() {
        return Err(format!("the clip is back, but these stayed behind: {}", left_behind.join(", ")));
    }
    summarize(&lib, &lib.video(v.id).map_err(err)?).map_err(err)
}

/// The clip's file selected in Explorer or Finder.
#[tauri::command]
pub fn show_video_in_folder(state: State<'_, AppState>, video: i64) -> Result<(), String> {
    let path = state.reader.lock().unwrap().video(VideoId(video)).map_err(err)?.path;
    if crate::storage::away(&state, &path) {
        crate::storage::ensure_online(&state)?;
    }
    let folder = path.parent().unwrap_or(&path);
    crate::platform::select_files(folder, std::slice::from_ref(&path)).map_err(|e| format!("{e:#}"))
}

/// The clip in the system's default player for its type.
#[tauri::command]
pub fn open_video_in_player(state: State<'_, AppState>, video: i64) -> Result<(), String> {
    let path = state.reader.lock().unwrap().video(VideoId(video)).map_err(err)?.path;
    crate::platform::open(path.as_os_str()).map_err(|e| format!("{e:#}"))
}

/// The clip's format from its sidecar ("3840×2160 · 50p"); null without one. Read once per
/// selection, off the catalog's lock.
#[tauri::command]
pub async fn video_format(app: tauri::AppHandle, video: i64) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let sidecar = state.reader.lock().unwrap().video(VideoId(video)).map_err(err)?.sidecar;
        let Some(s) = sidecar else { return Ok(None) };
        if crate::storage::away(&state, &s) {
            return Ok(None);
        }
        Ok(std::fs::read_to_string(&s).ok().and_then(|x| pickadee_ingest::clips::read_sidecar(&x).format))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn the_pages_changes() {
        let c = |j: &str| serde_json::from_str::<PageVideoChange>(j).unwrap().into_change();
        assert_eq!(c(r#"{"kind":"verdict","verdict":"reject"}"#), Ok(VideoChange::Verdict(Verdict::Reject)));
        assert_eq!(c(r#"{"kind":"stars","stars":3}"#), Ok(VideoChange::Stars(3)));
        assert_eq!(c(r#"{"kind":"clear"}"#), Ok(VideoChange::Clear));
        assert!(c(r#"{"kind":"verdict","verdict":"maybe"}"#).is_err());
    }

    #[test]
    fn undo_and_redo_stay_within_their_event_and_never_touch_photos() {
        let library = Mutex::new(Library::open_in_memory().unwrap());
        let history = Mutex::new(History::default());
        let (a, b, clip) = {
            let lib = library.lock().unwrap();
            let d = chrono::NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
            let a = lib.create_event("A", Path::new(r"D:\a"), d, d).unwrap();
            let b = lib.create_event("B", Path::new(r"D:\b"), d, d).unwrap();
            let clip = lib
                .add_video(&pickadee_library::NewVideo {
                    event: a,
                    path: Path::new(r"D:\a\camera\Video\C1.MP4").into(),
                    original_name: "C1.MP4".into(),
                    captured: Some(d.and_hms_opt(8, 48, 42).unwrap()),
                    captured_ms: Some(1_764_316_122_000),
                    camera: None,
                    lens: None,
                    duration_ms: Some(9_000),
                    size: 1,
                    xxh64: 1,
                    proxy: None,
                    sidecar: None,
                })
                .unwrap();
            let act = lib.decide_video(clip, VideoChange::Stars(2), Source::User).unwrap().unwrap();
            history.lock().unwrap().remember_video(a, act);
            (a, b, clip)
        };
        assert!(replay(&history, &library, b, true).unwrap().is_empty(), "another event has nothing to undo");
        assert!(history.lock().unwrap().undo.is_empty(), "the photo stacks are untouched");
        let undone = replay(&history, &library, a, true).unwrap();
        assert_eq!((undone[0].id, undone[0].verdict.as_str(), undone[0].stars), (clip.0, "undecided", 0));
        let redone = replay(&history, &library, a, false).unwrap();
        assert_eq!((redone[0].verdict.as_str(), redone[0].stars), ("keep", 2));
        assert_eq!(redone[0].captured.as_deref(), Some("2026-11-24T08:48:42"), "the camera's own wall time");
        assert_eq!(redone[0].origin, pickadee_library::Origin::Imported.as_str());
    }
}
