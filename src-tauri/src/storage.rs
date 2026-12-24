//! Whether the photos' storage answers: the library folder, the events folder on the NAS. A thread
//! of its own looks at it every few seconds (more often while it is away) and says so through the
//! `storage-status` event, which the title bar's chip follows. The look itself runs on another
//! thread with a time limit: Windows can take 20 s or more to give up on a share that doesn't
//! answer, and nothing in Pickadee waits for that. While one look is still stuck no other starts, and
//! the folder counts as not answering.
//!
//! What reads or writes photos asks `StorageState::offline` first, and anything that fails on a
//! photo's file asks for a look at once (`check_soon`): Pickadee then says the NAS is away instead of
//! taking the failure for the photo's.
//!
//! A look that finds the folder also reads how full its disk is, on the same thread and
//! within the same time. The last figure stays while the folder is away, and is kept in the catalog
//! (`library_disk`), so a start without the folder shows it too.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pickadee_ingest::volumes::{DiskSpace, disk_space};
use pickadee_library::Library;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::state::AppState;

/// Longest a look may take before the folder counts as not answering.
pub const LOOK_TIMEOUT: Duration = Duration::from_secs(4);
/// How often the folder is looked at while it answers, and while it is away.
const EVERY_ONLINE: Duration = Duration::from_secs(15);
const EVERY_OFFLINE: Duration = Duration::from_secs(5);
/// The watcher sends a new free space once it moved this much: an import moves it at every look,
/// and the page shows no less than a tenth of a GB.
const DISK_STEP: u64 = 100_000_000;
/// The catalog's note with the last free space read, as JSON (`KnownDisk`).
const DISK_NOTE: &str = "library_disk";

/// How full the library's disk is, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub free: u64,
    pub total: u64,
}

impl From<DiskSpace> for Disk {
    fn from(d: DiskSpace) -> Self {
        Disk { free: d.free, total: d.total }
    }
}

/// The disk as the catalog remembers it: of which library folder, so another folder's isn't shown.
#[derive(Serialize, Deserialize)]
struct KnownDisk {
    root: String,
    #[serde(flatten)]
    disk: Disk,
}

/// What the title bar shows (camelCase for the UI).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageStatus {
    /// "checking" until the first look has answered, then "online" or "offline".
    pub state: String,
    /// The library folder looked at.
    pub root: String,
    /// Why it is offline, in a few words; None while it answers.
    pub reason: Option<String>,
    /// When it last went offline or came back, in ms since the epoch; None before the first look.
    pub since_ms: Option<i64>,
    /// The disk the folder is on, as the last look that found the folder read it; None when it was
    /// never read, or gives no size.
    pub disk: Option<Disk>,
}

/// What a look changed in the status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Changed {
    Nothing,
    /// Only how full the disk is.
    Disk,
    /// Whether the folder answers, why not, or which folder it is.
    State,
}

#[derive(Default)]
pub struct StorageState {
    pub status: Mutex<StorageStatus>,
    /// The last look said the folder doesn't answer. False until a look says so: nothing is
    /// refused while the first look runs.
    offline: Arc<AtomicBool>,
    /// A look is stuck on the share: no other starts until it ends.
    looking: Arc<AtomicBool>,
    /// Set by `check_soon`; the watcher looks again at once.
    wake: (Mutex<bool>, Condvar),
}

impl StorageState {
    /// The library folder didn't answer at the last look.
    pub fn offline(&self) -> bool {
        self.offline.load(Ordering::SeqCst)
    }

    /// The same, for a loader made before the app's state (state.rs).
    pub fn offline_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.offline)
    }

    /// The state a look would find, for tests.
    #[cfg(test)]
    pub fn set_offline(&self, offline: bool) {
        self.offline.store(offline, Ordering::SeqCst);
    }

    /// Something failed on a photo's file: the folder is looked at again now, not at the next tick.
    pub fn check_soon(&self) {
        let (lock, cvar) = &self.wake;
        *lock.lock().unwrap() = true;
        cvar.notify_one();
    }

    /// Waits `for_` or until `check_soon`, whichever is first.
    fn sleep(&self, for_: Duration) {
        let (lock, cvar) = &self.wake;
        let woken = lock.lock().unwrap();
        let (mut woken, _) = cvar.wait_timeout_while(woken, for_, |w| !*w).unwrap();
        *woken = false;
    }

    /// The status after a look at `root`, and what changed in it (to be sent). A free space less
    /// than `step` away from the one sent last changes nothing.
    fn record(&self, root: &Path, look: &Look, now_ms: i64, step: u64) -> Changed {
        let mut s = self.status.lock().unwrap();
        let before = s.clone();
        let disk = match look {
            Ok(Some(d)) if before.disk.is_some_and(|b| b.total == d.total && b.free.abs_diff(d.free) < step) => {
                before.disk
            }
            Ok(d) => *d,
            // Away: the last known, unless it is another folder's.
            Err(_) if s.root == root.display().to_string() => before.disk,
            Err(_) => None,
        };
        let state = if look.is_ok() { "online" } else { "offline" };
        if s.state != state {
            s.since_ms = Some(now_ms);
        }
        s.state = state.into();
        s.root = root.display().to_string();
        s.reason = look.as_ref().err().cloned();
        s.disk = disk;
        self.offline.store(look.is_err(), Ordering::SeqCst);
        if (&s.state, &s.root, &s.reason) != (&before.state, &before.root, &before.reason) {
            Changed::State
        } else if s.disk != before.disk {
            Changed::Disk
        } else {
            Changed::Nothing
        }
    }

    /// The disk as the catalog remembers it, for a start while the folder is away.
    fn remember(&self, lib: &Library, root: &Path) {
        let known = lib.notes(DISK_NOTE).ok().and_then(|n| serde_json::from_str::<KnownDisk>(n.get(DISK_NOTE)?).ok());
        if let Some(k) = known.filter(|k| k.root == root.display().to_string()) {
            let mut s = self.status.lock().unwrap();
            if s.disk.is_none() && s.state.is_empty() {
                (s.state, s.root, s.disk) = ("checking".into(), k.root, Some(k.disk));
            }
        }
    }

    /// Keeps the disk just read in the catalog.
    fn keep_disk(&self, lib: &Library) {
        let s = self.status.lock().unwrap().clone();
        let Some(disk) = s.disk else { return };
        if let Ok(text) = serde_json::to_string(&KnownDisk { root: s.root, disk }) {
            // Not kept: only a start without the folder would show an older figure.
            let _ = lib.set_note(DISK_NOTE, &text);
        }
    }
}

/// How long what waits for the NAS sleeps before it asks again.
pub const AWAY_WAIT: Duration = Duration::from_secs(5);

/// Whether `path` lives where `root` does: on the same network host for a share (`\\host\…`),
/// else `root` or under it; letters' case aside, as Windows has it.
pub fn on_root(root: &Path, path: &Path) -> bool {
    let root = root.to_string_lossy().to_lowercase().replace('/', "\\");
    let path = path.to_string_lossy().to_lowercase().replace('/', "\\");
    let base = match root.strip_prefix("\\\\").and_then(|rest| rest.split('\\').next()) {
        Some(host) if !host.is_empty() => format!("\\\\{host}\\"),
        _ => format!("{}\\", root.trim_end_matches('\\')),
    };
    format!("{path}\\").starts_with(&base)
}

/// `path` is on the library's storage, and that doesn't answer.
pub fn away(state: &AppState, path: &Path) -> bool {
    state.storage.offline() && on_root(&state.config.lock().unwrap().library, path)
}

/// Looks at the library folder now (a read just failed on it, or its free space is wanted as it is
/// now), says what changed, and returns whether it answers. Waits at most LOOK_TIMEOUT.
pub fn recheck<R: Runtime>(app: &AppHandle<R>) -> bool {
    look_and_tell(app, 1).is_ok()
}

/// One look at the library folder, recorded, and sent when it changed something.
fn look_and_tell<R: Runtime>(app: &AppHandle<R>, step: u64) -> Look {
    let state = app.state::<AppState>();
    let root = state.config.lock().unwrap().library.clone();
    let result = look(&root, LOOK_TIMEOUT, &state.storage.looking);
    match state.storage.record(&root, &result, now_ms(), step) {
        Changed::State => changed(app, result.is_ok()),
        Changed::Disk => {
            let _ = app.emit("storage-status", state.storage.status.lock().unwrap().clone());
            state.storage.keep_disk(&state.library.lock().unwrap());
        }
        Changed::Nothing => {}
    }
    result
}

/// The free bytes of the library's disk now, waiting at most LOOK_TIMEOUT; None when they can't be
/// read (the folder is away, the disk gives no size).
pub fn free_now(state: &AppState) -> Option<u64> {
    let root = state.config.lock().unwrap().library.clone();
    look(&root, LOOK_TIMEOUT, &state.storage.looking).ok().flatten().map(|d| d.free)
}

/// Whether the library folder answers now, for a caller that holds the catalog: nothing is
/// recorded here (that could settle moves, which takes the catalog), the watcher is woken to do it.
pub fn answers_now(state: &AppState) -> bool {
    let root = state.config.lock().unwrap().library.clone();
    let ok = look(&root, LOOK_TIMEOUT, &state.storage.looking).is_ok();
    if ok == state.storage.offline() {
        state.storage.check_soon();
    }
    ok
}

/// The message a command gives when it won't touch the NAS while it is away.
pub fn away_message(status: &StorageStatus) -> String {
    format!("The library folder ({}) doesn't answer: try again once it is back.", status.root)
}

/// Refuses with `away_message` while the library folder doesn't answer.
pub fn ensure_online(state: &AppState) -> Result<(), String> {
    if state.storage.offline() {
        return Err(away_message(&state.storage.status.lock().unwrap()));
    }
    Ok(())
}

/// What a look gives: the folder's disk (None when the disk gives no size), or why the folder
/// doesn't answer.
pub type Look = Result<Option<Disk>, String>;

/// Whether `root` answers within `timeout`: its listing starts; then how full its disk is. The look
/// runs on a thread of its own; while an earlier one is still stuck, none starts and the folder
/// doesn't answer.
pub fn look(root: &Path, timeout: Duration, looking: &Arc<AtomicBool>) -> Look {
    look_with(root, timeout, looking, |p| {
        std::fs::read_dir(p).map(|mut d| drop(d.next()))?;
        Ok(disk_space(p).ok().map(Disk::from))
    })
}

fn look_with(
    root: &Path,
    timeout: Duration,
    looking: &Arc<AtomicBool>,
    read: impl FnOnce(&Path) -> std::io::Result<Option<Disk>> + Send + 'static,
) -> Look {
    if looking.swap(true, Ordering::SeqCst) {
        return Err(NOT_ANSWERING.into());
    }
    let (tx, rx) = channel();
    let path: PathBuf = root.to_path_buf();
    let flag = Arc::clone(looking);
    std::thread::spawn(move || {
        let r = read(&path).map_err(|e| why(&e));
        flag.store(false, Ordering::SeqCst);
        let _ = tx.send(r);
    });
    rx.recv_timeout(timeout).unwrap_or_else(|_| Err(NOT_ANSWERING.into()))
}

const NOT_ANSWERING: &str = "it doesn't answer";

/// A failed look in a few words.
fn why(e: &std::io::Error) -> String {
    // ERROR_BAD_NETPATH, ERROR_NETNAME_DELETED, ERROR_BAD_NET_NAME, ERROR_NO_NET_OR_BAD_PATH,
    // ERROR_NETWORK_UNREACHABLE, ERROR_HOST_UNREACHABLE.
    const NETWORK: [i32; 6] = [53, 64, 67, 1222, 1231, 1232];
    match e.raw_os_error() {
        Some(code) if NETWORK.contains(&code) => "the network path can't be reached".into(),
        _ => match e.kind() {
            std::io::ErrorKind::NotFound => "the folder isn't there".into(),
            std::io::ErrorKind::PermissionDenied => "Pickadee may not read it".into(),
            _ => e.to_string(),
        },
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The watcher: looks at the library folder (Settings may change it) until Pickadee quits, and sends
/// `storage-status` on every change.
pub fn run<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let root = state.config.lock().unwrap().library.clone();
        state.storage.remember(&state.library.lock().unwrap(), &root);
        loop {
            let result = look_and_tell(&app, DISK_STEP);
            state.storage.sleep(if result.is_ok() { EVERY_ONLINE } else { EVERY_OFFLINE });
        }
    });
}

/// The NAS came back (or answered for the first time) or went away: the chip hears it, and so do
/// Home's NAS lines. Back, the moves a crash left half way are settled, and the NAS's events are
/// looked for again; away, Home says so at once rather than at the next look for events.
fn changed<R: Runtime>(app: &AppHandle<R>, online: bool) {
    let state = app.state::<AppState>();
    let _ = app.emit("storage-status", state.storage.status.lock().unwrap().clone());
    if online {
        {
            let lib = state.library.lock().unwrap();
            let _ = lib.recover_moves();
            state.storage.keep_disk(&lib);
        }
        crate::nas::storage_back(app);
    } else {
        crate::nas::storage_away(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn a_folder_that_answers_is_online() {
        let dir = tempfile::tempdir().unwrap();
        let looking = Arc::new(AtomicBool::new(false));
        let disk = look(dir.path(), LOOK_TIMEOUT, &looking).unwrap().expect("a local disk gives its size");
        assert!(disk.free > 0 && disk.total > disk.free, "{disk:?}");
        assert_eq!(look(&dir.path().join("gone"), LOOK_TIMEOUT, &looking), Err("the folder isn't there".into()));
    }

    #[test]
    fn a_share_that_hangs_is_offline_in_time_and_blocks_no_second_look() {
        let looking = Arc::new(AtomicBool::new(false));
        let start = Instant::now();
        let stuck = |_: &Path| {
            std::thread::sleep(Duration::from_millis(600));
            Ok(None)
        };
        let r = look_with(Path::new(r"\\nas\events"), Duration::from_millis(100), &looking, stuck);
        assert_eq!(r, Err(NOT_ANSWERING.into()));
        assert!(start.elapsed() < Duration::from_millis(400), "the caller doesn't wait for the share");
        // The first look is still stuck: a second doesn't start, and doesn't answer either.
        let r = look_with(Path::new(r"\\nas\events"), Duration::from_secs(5), &looking, |_| Ok(None));
        assert_eq!(r, Err(NOT_ANSWERING.into()));
        std::thread::sleep(Duration::from_millis(700));
        let r = look_with(Path::new(r"\\nas\events"), Duration::from_secs(5), &looking, |_| Ok(None));
        assert_eq!(r, Ok(None), "once the stuck look ends, looks run again");
    }

    #[test]
    fn the_status_changes_and_says_since_when() {
        let s = StorageState::default();
        assert!(!s.offline(), "nothing is refused before the first look");
        let root = Path::new(r"\\nas\events");
        assert_eq!(s.record(root, &Ok(None), 1_000, 1), Changed::State);
        assert_eq!(
            s.status.lock().unwrap().clone(),
            StorageStatus {
                state: "online".into(),
                root: root.display().to_string(),
                reason: None,
                since_ms: Some(1_000),
                disk: None,
            }
        );
        assert_eq!(s.record(root, &Ok(None), 2_000, 1), Changed::Nothing, "the same: nothing to send");
        assert_eq!(s.record(root, &Err("it doesn't answer".into()), 3_000, 1), Changed::State);
        assert!(s.offline());
        let st = s.status.lock().unwrap().clone();
        assert_eq!(
            (st.state.as_str(), st.reason.as_deref(), st.since_ms),
            ("offline", Some("it doesn't answer"), Some(3_000))
        );
        assert_eq!(s.record(root, &Ok(None), 4_000, 1), Changed::State);
        assert!(!s.offline());
        assert_eq!(s.status.lock().unwrap().since_ms, Some(4_000), "back since then");
    }

    #[test]
    fn the_disk_is_sent_when_it_moves_and_stays_known_while_away() {
        let s = StorageState::default();
        let root = Path::new(r"\\nas\events");
        let disk = |free| Disk { free, total: 1_000 };
        let known = || s.status.lock().unwrap().disk;
        assert_eq!(s.record(root, &Ok(Some(disk(500))), 1, 100), Changed::State);
        assert_eq!(known(), Some(disk(500)));
        // Small steps add up against the figure sent last, not the one looked at last.
        assert_eq!(s.record(root, &Ok(Some(disk(450))), 2, 100), Changed::Nothing);
        assert_eq!(s.record(root, &Ok(Some(disk(400))), 3, 100), Changed::Disk);
        assert_eq!(known(), Some(disk(400)));
        assert_eq!(s.record(root, &Ok(Some(disk(399))), 4, 1), Changed::Disk, "asked for exactly");
        assert_eq!(s.record(root, &Ok(Some(Disk { free: 399, total: 2_000 })), 5, 100), Changed::Disk, "a larger disk");
        assert_eq!(s.record(root, &Ok(Some(disk(399))), 6, 100), Changed::Disk);
        // Away: the last known stays. Back with no size: none is made up.
        assert_eq!(s.record(root, &Err("it doesn't answer".into()), 7, 100), Changed::State);
        assert_eq!(known(), Some(disk(399)));
        assert_eq!(s.record(root, &Ok(None), 8, 100), Changed::State);
        assert_eq!(known(), None);
        // Another library folder that doesn't answer doesn't show the first one's disk.
        s.record(root, &Ok(Some(disk(399))), 9, 100);
        assert_eq!(s.record(Path::new(r"E:\Photos"), &Err("the folder isn't there".into()), 10, 100), Changed::State);
        assert_eq!(known(), None);
    }

    #[test]
    fn a_start_without_the_folder_knows_the_disk_from_last_time() {
        let lib = Library::open_in_memory().unwrap();
        let root = Path::new(r"\\nas\events");
        let disk = Disk { free: 1_050, total: 9_000 };
        let before = StorageState::default();
        before.record(root, &Ok(Some(disk)), 1, 1);
        before.keep_disk(&lib);
        let s = StorageState::default();
        s.remember(&lib, root);
        assert_eq!(s.status.lock().unwrap().disk, Some(disk));
        assert_eq!(s.record(root, &Err("it doesn't answer".into()), 2, 1), Changed::State);
        let st = s.status.lock().unwrap().clone();
        assert_eq!((st.state.as_str(), st.disk), ("offline", Some(disk)));
        // Settings chose another folder since: its disk isn't known.
        let s = StorageState::default();
        s.remember(&lib, Path::new(r"E:\Photos"));
        assert_eq!(s.status.lock().unwrap().disk, None);
        let json = serde_json::to_value(&st).unwrap();
        assert_eq!((json["disk"]["free"].as_u64(), json["disk"]["total"].as_u64()), (Some(1_050), Some(9_000)));
    }

    #[test]
    fn a_check_soon_wakes_the_watcher() {
        let s = Arc::new(StorageState::default());
        let waker = Arc::clone(&s);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            waker.check_soon();
        });
        let start = Instant::now();
        s.sleep(Duration::from_secs(10));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_photo_on_the_nas_host_is_on_its_root() {
        let nas = Path::new(r"\\192.0.2.127\media\events");
        assert!(on_root(nas, Path::new(r"\\192.0.2.127\media\events\2026_Egrets\DSC01.ARW")));
        assert!(on_root(nas, Path::new(r"\\192.0.2.127\MEDIA\Other\DSC01.ARW")), "another share of the same NAS");
        assert!(!on_root(nas, Path::new(r"D:\Photos\DSC01.ARW")));
        assert!(!on_root(nas, Path::new(r"\\192.0.2.12\media\DSC01.ARW")), "another host");
        let drive = Path::new(r"E:\Photos");
        assert!(on_root(drive, Path::new(r"e:\photos\2026\DSC01.ARW")));
        assert!(!on_root(drive, Path::new(r"E:\PhotosOld\DSC01.ARW")), "a folder that only starts the same");
        assert!(on_root(drive, drive) && on_root(Path::new(r"E:\"), Path::new(r"E:\")), "the library folder itself");
    }

    #[test]
    fn network_failures_read_plainly() {
        assert_eq!(why(&std::io::Error::from_raw_os_error(53)), "the network path can't be reached");
        assert_eq!(why(&std::io::Error::from(std::io::ErrorKind::PermissionDenied)), "Pickadee may not read it");
    }
}
