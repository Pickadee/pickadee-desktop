//! Updates: the installed Pickadee looks for a newer version at start and every few hours,
//! downloads it in the background, and offers "Restart to update". The update is the next NSIS
//! installer, signed with the release key (its public half is in tauri.conf.json); one whose
//! signature doesn't match is refused by the updater plugin. Installing runs it passively and the
//! installer opens Pickadee again; settings and the catalog live in the data folder and stay.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use tauri_plugin_updater::{Update, UpdaterExt};

/// The first look waits until Pickadee has settled; then it looks again this often.
const FIRST_LOOK: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// Where the update is, as the page sees it (`update-status` event, `update_status`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum UpdateStatus {
    /// Nothing newer (or not looked yet).
    #[default]
    Current,
    Checking,
    /// A newer version is coming down; `done` and `total` in bytes (`total` 0 when unknown).
    Downloading { version: String, done: u64, total: u64 },
    /// Downloaded and checked: "Restart to update".
    Ready { version: String, notes: String },
    /// The last look or download failed; Pickadee looks again later.
    Failed { error: String },
}

/// What the page reads: the status, when Pickadee last finished a look, and whether it looks at all.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateReport {
    #[serde(flatten)]
    pub status: UpdateStatus,
    /// When the last look ended, ms since the epoch; None before the first.
    pub looked_ms: Option<u64>,
    /// False in a developer run: Settings › About shows no Updates row then.
    pub enabled: bool,
}

#[derive(Default)]
pub struct UpdateState {
    /// Off in a developer run, unless `PICKADEE_UPDATE_URL` points somewhere to test.
    pub enabled: bool,
    /// `PICKADEE_UPDATE_URL`: another latest.json than the configured one.
    pub endpoint: Option<String>,
    status: Mutex<UpdateStatus>,
    looked_ms: Mutex<Option<u64>>,
    /// The downloaded installer and the update it belongs to, once Ready.
    ready: Mutex<Option<(Update, Vec<u8>)>>,
    /// One look at a time.
    busy: AtomicBool,
}

impl UpdateState {
    pub fn new(enabled: bool, endpoint: Option<String>) -> Self {
        UpdateState { enabled: enabled || endpoint.is_some(), endpoint, ..Default::default() }
    }

    fn report(&self) -> UpdateReport {
        UpdateReport { status: self.status.lock().unwrap().clone(), looked_ms: *self.looked_ms.lock().unwrap(), enabled: self.enabled }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn set<R: Runtime>(app: &AppHandle<R>, status: UpdateStatus) {
    let state = app.state::<UpdateState>();
    // A developer run says where each look ends (tools/update-rig).
    #[cfg(debug_assertions)]
    if !matches!(status, UpdateStatus::Downloading { .. }) {
        eprintln!("update: {status:?}");
    }
    if matches!(status, UpdateStatus::Current | UpdateStatus::Ready { .. } | UpdateStatus::Failed { .. }) {
        *state.looked_ms.lock().unwrap() = Some(now_ms());
    }
    *state.status.lock().unwrap() = status;
    let _ = app.emit("update-status", state.report());
}

/// Looks for a newer version and, if there is one, downloads it; ends Ready, Current or Failed.
async fn look<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<UpdateState>();
    if !state.enabled {
        return;
    }
    if state.ready.lock().unwrap().is_some() || state.busy.swap(true, Ordering::SeqCst) {
        return;
    }
    set(app, UpdateStatus::Checking);
    let result = fetch(app, state.endpoint.clone()).await;
    state.busy.store(false, Ordering::SeqCst);
    match result {
        Ok(Some((update, bytes))) => {
            let ready = UpdateStatus::Ready { version: update.version.clone(), notes: update.body.clone().unwrap_or_default() };
            *state.ready.lock().unwrap() = Some((update, bytes));
            set(app, ready);
        }
        Ok(None) => set(app, UpdateStatus::Current),
        Err(e) => set(app, UpdateStatus::Failed { error: e.to_string() }),
    }
}

async fn fetch<R: Runtime>(app: &AppHandle<R>, endpoint: Option<String>) -> anyhow::Result<Option<(Update, Vec<u8>)>> {
    let quitting = app.clone();
    // The engine worker is this exe, which the installer replaces: stopped once the installer is written,
    // just before it starts, so that a failure before that leaves Pickadee as it was.
    let mut builder = app.updater_builder().on_before_exit(move || {
        crate::engine::stop(&quitting);
        quitting.cleanup_before_exit();
    });
    if let Some(url) = endpoint {
        builder = builder.endpoints(vec![url.parse()?])?;
    }
    let Some(update) = builder.build()?.check().await? else { return Ok(None) };
    let version = update.version.clone();
    let mut done = 0u64;
    let handle = app.clone();
    let bytes = update
        .download(
            move |chunk, total| {
                done += chunk as u64;
                set(&handle, UpdateStatus::Downloading { version: version.clone(), done, total: total.unwrap_or(0) });
            },
            || {},
        )
        .await?;
    Ok(Some((update, bytes)))
}

/// Starts the looks: shortly after start, then every few hours.
pub fn run<R: Runtime>(app: AppHandle<R>) {
    if !app.state::<UpdateState>().enabled {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(FIRST_LOOK);
        loop {
            tauri::async_runtime::block_on(look(&app));
            std::thread::sleep(EVERY);
        }
    });
}

#[tauri::command]
pub fn update_status(state: State<'_, UpdateState>) -> UpdateReport {
    state.report()
}

/// Settings › About: look now.
#[tauri::command]
pub async fn check_for_update<R: Runtime>(app: AppHandle<R>) -> Result<UpdateReport, String> {
    look(&app).await;
    Ok(app.state::<UpdateState>().report())
}

/// "Restart to update": runs the installer, which closes Pickadee and opens the new one. When it can't
/// be started the update stays ready, to try again.
#[tauri::command]
pub fn restart_to_update<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let state = app.state::<UpdateState>();
    let ready = state.ready.lock().unwrap();
    let Some((update, bytes)) = ready.as_ref() else {
        return Err("no update is ready".into());
    };
    update.install(bytes).map_err(|e| e.to_string())?;
    // Windows exits inside install; elsewhere, start the new version.
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_reads_each_state_by_its_tag() {
        let ready = UpdateStatus::Ready { version: "0.23.0".into(), notes: "Faster import".into() };
        assert_eq!(
            serde_json::to_value(ready).unwrap(),
            serde_json::json!({"state": "ready", "version": "0.23.0", "notes": "Faster import"})
        );
        let down = UpdateStatus::Downloading { version: "0.23.0".into(), done: 5, total: 10 };
        assert_eq!(
            serde_json::to_value(down).unwrap(),
            serde_json::json!({"state": "downloading", "version": "0.23.0", "done": 5, "total": 10})
        );
        assert_eq!(serde_json::to_value(UpdateStatus::Current).unwrap(), serde_json::json!({"state": "current"}));
    }

    #[test]
    fn the_report_carries_the_status_flat_with_when_pickadee_looked() {
        let report = UpdateReport { status: UpdateStatus::Current, looked_ms: Some(5), enabled: true };
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            serde_json::json!({"state": "current", "lookedMs": 5, "enabled": true})
        );
    }

    #[test]
    fn a_developer_run_looks_only_when_pointed_somewhere() {
        assert!(!UpdateState::new(false, None).enabled);
        assert!(UpdateState::new(false, Some("http://127.0.0.1:8770/latest.json".into())).enabled);
        assert!(UpdateState::new(true, None).enabled);
    }
}
