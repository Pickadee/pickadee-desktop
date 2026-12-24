//! Windows' change notices for the library folder (spec 2026-12-14 §10): a folder made, renamed or
//! gone anywhere in it has the library looked at (`NasState::glance`) after some quiet. They are only a
//! hint: one that never comes, as from some shares, costs a wait until the next look.
//!
//! The folder is watched from a thread of its own, so a share that hangs holds up nothing else, closing
//! Pickadee included. Only that something changed is told, not what: the look finds that out.

use tauri::{AppHandle, Runtime};

/// Watches the library folder until Pickadee quits.
#[cfg(windows)]
pub fn run<R: Runtime>(app: AppHandle<R>) {
    use pickadee_ingest::volumes::{UsbLink, usb_link};
    use std::sync::atomic::Ordering;
    use tauri::Manager;

    use crate::state::AppState;
    use crate::storage::AWAY_WAIT;

    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        // Since the last watch ended nothing was told.
        let mut missed = false;
        loop {
            let root = state.config.lock().unwrap().library.clone();
            let go = || !state.storage.offline() && state.config.lock().unwrap().library == root;
            if state.first_run.load(Ordering::SeqCst) || !go() {
                // Nothing to watch yet.
            } else if matches!(usb_link(&root), UsbLink::Usb2 | UsbLink::Usb3OrFaster) {
                // A watched folder is held open, and Windows wouldn't eject its drive.
                while go() {
                    std::thread::sleep(AWAY_WAIT);
                }
            } else {
                match watch::folders(&root, watch::QUIET, missed, &go, &|| state.nas.glance()) {
                    // Another library folder, or it is away: looked at again anyway once it is back.
                    Ok(()) => missed = false,
                    Err(_) => missed = true,
                }
            }
            std::thread::sleep(AWAY_WAIT);
        }
    });
}

#[cfg(not(windows))]
pub fn run<R: Runtime>(_app: AppHandle<R>) {}

#[cfg(windows)]
mod watch {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::Storage::FileSystem::{
        FILE_NOTIFY_CHANGE_DIR_NAME, FindCloseChangeNotification, FindFirstChangeNotificationW,
        FindNextChangeNotification,
    };
    use windows::Win32::System::Threading::WaitForSingleObject;
    use windows::core::{PCWSTR, Result};

    /// A change is told once none came for this long: a copy makes many folders.
    pub const QUIET: Duration = Duration::from_secs(5);
    /// How often `go` is asked while nothing changes, in ms.
    const TICK: u32 = 1000;

    struct Notices(HANDLE);

    impl Drop for Notices {
        fn drop(&mut self) {
            // SAFETY: the handle is one FindFirstChangeNotificationW gave, closed once.
            let _ = unsafe { FindCloseChangeNotification(self.0) };
        }
    }

    /// Calls `ring` once no folder under `root` was made, renamed or gone for `quiet` after one was; at first
    /// too when some may have been `missed`. Ends when `go` says no; an error when the folder can't be
    /// watched any more.
    pub fn folders(root: &Path, quiet: Duration, missed: bool, go: &dyn Fn() -> bool, ring: &dyn Fn()) -> Result<()> {
        let wide: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide` ends with a NUL and outlives the call.
        let notices =
            Notices(unsafe { FindFirstChangeNotificationW(PCWSTR(wide.as_ptr()), true, FILE_NOTIFY_CHANGE_DIR_NAME)? });
        let mut changed = missed.then(Instant::now);
        while go() {
            let left = changed.map(|t| quiet.saturating_sub(t.elapsed()).as_millis() as u32);
            // SAFETY: the handle is open until `notices` is dropped.
            match unsafe { WaitForSingleObject(notices.0, left.unwrap_or(TICK).min(TICK)) } {
                WAIT_OBJECT_0 => {
                    changed = Some(Instant::now());
                    // SAFETY: as above.
                    unsafe { FindNextChangeNotification(notices.0)? };
                }
                WAIT_TIMEOUT if changed.is_some_and(|t| t.elapsed() >= quiet) => {
                    changed = None;
                    ring();
                }
                WAIT_TIMEOUT => {}
                _ => return Err(windows::core::Error::from_thread()),
            }
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    use std::time::{Duration, Instant};

    /// Waits until `rung` is `n`, 10 s at most.
    fn wait_for(rung: &AtomicUsize, n: usize) {
        let until = Instant::now() + Duration::from_secs(10);
        while rung.load(SeqCst) < n && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(rung.load(SeqCst), n);
    }

    #[test]
    fn a_folder_renamed_in_the_library_rings_once_and_a_file_doesnt() {
        let dir = tempfile::tempdir().unwrap();
        let at = |rel: &str| dir.path().join(rel);
        std::fs::create_dir_all(at("2026/Bay/camera")).unwrap();
        let (rung, on) = (AtomicUsize::new(0), AtomicBool::new(true));
        let quiet = Duration::from_millis(300);
        std::thread::scope(|s| {
            let watching = s.spawn(|| {
                watch::folders(dir.path(), quiet, true, &|| on.load(SeqCst), &|| {
                    rung.fetch_add(1, SeqCst);
                })
            });
            // What may have been missed is told, and the folder is watched by then.
            wait_for(&rung, 1);
            std::fs::write(at("2026/Bay/camera/DSC1.ARW"), b"x").unwrap();
            std::thread::sleep(quiet * 3);
            assert_eq!(rung.load(SeqCst), 1, "a file isn't a folder");
            crate::nas::tests::rename(dir.path(), "2026/Bay", "2026/The bay");
            crate::nas::tests::rename(dir.path(), "2026", "Year 2026");
            wait_for(&rung, 2);
            std::thread::sleep(quiet * 3);
            assert_eq!(rung.load(SeqCst), 2, "once for both");
            on.store(false, SeqCst);
            watching.join().unwrap().unwrap();
        });
        assert!(watch::folders(&at("gone"), quiet, false, &|| true, &|| {}).is_err());
    }
}
