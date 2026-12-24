//! What differs between Windows and macOS: where Pickadee keeps its own files, and how it hands a
//! folder, a file, a link or photos to the system (Explorer, Finder, the default program).

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};

/// Pickadee's settings folder: `%APPDATA%\Pickadee` (Windows), `~/Library/Application Support/Pickadee
/// Desktop` (macOS), `$XDG_CONFIG_HOME/pickadee-desktop` (else). `var` reads the environment.
pub fn config_dir(var: impl Fn(&str) -> Option<String>) -> PathBuf {
    if cfg!(windows) {
        base(&var("APPDATA")).join("Pickadee")
    } else if cfg!(target_os = "macos") {
        base(&var("HOME")).join("Library").join("Application Support").join("Pickadee")
    } else {
        var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| base(&var("HOME")).join(".config"))
            .join("pickadee-desktop")
    }
}

/// A message in a window of its own, for what goes wrong before Pickadee has one. Returns once it is closed.
pub fn alert(message: &str) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        use windows::core::HSTRING;
        // SAFETY: both strings live until the call returns.
        unsafe { MessageBoxW(None, &HSTRING::from(message), &HSTRING::from("Pickadee"), MB_OK | MB_ICONERROR) };
    }
    #[cfg(not(windows))]
    eprintln!("{message}");
}

/// The data folder by default (catalog, caches): `%LOCALAPPDATA%\Pickadee Data` (Windows, it isn't
/// copied between computers as `%APPDATA%` can be), the settings folder on macOS, `$XDG_DATA_HOME/pickadee-desktop` else.
pub fn data_dir(var: impl Fn(&str) -> Option<String>) -> PathBuf {
    if cfg!(windows) {
        base(&var("LOCALAPPDATA")).join("Pickadee Data")
    } else if cfg!(target_os = "macos") {
        config_dir(var)
    } else {
        var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| base(&var("HOME")).join(".local").join("share"))
            .join("pickadee-desktop")
    }
}

/// An environment folder, or the folder Pickadee runs in when it is missing (it never is on a
/// desktop session).
fn base(v: &Option<String>) -> PathBuf {
    v.as_deref().filter(|s| !s.is_empty()).map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// Where Lightroom (cloud) keeps its libraries, each with its `Managed Catalog.wfindex`: known on
/// Windows only; elsewhere Settings names the file.
pub fn lightroom_data(var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if cfg!(windows) {
        Some(PathBuf::from(var("LOCALAPPDATA")?).join("Adobe").join("Lightroom CC").join("Data"))
    } else {
        None
    }
}

/// The calling thread gives way to the others: the background builder's (packs.rs).
pub fn below_normal() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        // SAFETY: the pseudo handle of this very thread. Refused, the thread only keeps its priority.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
}

/// `child` gives way to other programs from now on: the engine's worker (engine.rs).
pub fn below_normal_process(child: &std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, SetPriorityClass};
        // SAFETY: `child` owns the handle past the call. Refused, the process only keeps its priority.
        let _ = unsafe { SetPriorityClass(HANDLE(child.as_raw_handle()), BELOW_NORMAL_PRIORITY_CLASS) };
    }
    #[cfg(not(windows))]
    let _ = child;
}

/// Tells, at each call, whether the processor was full (under 5% idle) since the call before: what runs
/// below normal priority then gets next to nothing. Never full where that can't be read (macOS).
pub fn processor_full() -> impl FnMut() -> bool {
    let mut last = processor_times();
    move || {
        let now = processor_times();
        let (idle, all) = (now.0.saturating_sub(last.0), now.1.saturating_sub(last.1));
        last = now;
        idle * 20 < all
    }
}

/// The time every processor of the PC has been idle since it started, and all their time.
fn processor_times() -> (u64, u64) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::GetSystemTimes;
        let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
        // SAFETY: the three times outlive the call. Failed, they stay at zero, as on macOS.
        let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
        let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        // Windows counts the idle time in the kernel's.
        (ticks(idle), ticks(kernel) + ticks(user))
    }
    #[cfg(not(windows))]
    (0, 0)
}

/// Opens `target` (a folder, a file or a web link) as a double-click would: a folder in Explorer or
/// Finder, a file in its default program, a link in the browser.
pub fn open(target: &std::ffi::OsStr) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Quoted whole, so a comma in a name doesn't split the path.
        let mut quoted = std::ffi::OsString::from("\"");
        quoted.push(target);
        quoted.push("\"");
        std::process::Command::new("explorer.exe").raw_arg(quoted).spawn()?;
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("open").arg(target).spawn()?;
    #[cfg(not(any(windows, target_os = "macos")))]
    std::process::Command::new("xdg-open").arg(target).spawn()?;
    Ok(())
}

/// Shows `files`, all in `folder`, selected in Explorer or Finder.
#[cfg(windows)]
pub fn select_files(folder: &Path, files: &[PathBuf]) -> Result<()> {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};
    use windows::core::HSTRING;
    // SAFETY: COM is initialised on this (blocking-pool) thread for the call and, when that
    // succeeded (S_OK or S_FALSE), released after; every ITEMIDLIST made here is freed here.
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dir = ILCreateFromPathW(&HSTRING::from(folder.as_os_str()));
        let items: Vec<_> =
            files.iter().map(|f| ILCreateFromPathW(&HSTRING::from(f.as_os_str()))).filter(|p| !p.is_null()).collect();
        let r = if dir.is_null() {
            Err(anyhow!("Can't reach {}", folder.display()))
        } else {
            let ptrs: Vec<*const _> = items.iter().map(|p| *p as *const _).collect();
            let r = SHOpenFolderAndSelectItems(dir, Some(&ptrs), 0);
            ILFree(Some(dir as *const _));
            r.map_err(anyhow::Error::from)
        };
        for p in items {
            ILFree(Some(p as *const _));
        }
        if init.is_ok() {
            CoUninitialize();
        }
        r
    }
}

/// Shows `files`, all in `folder`, selected in Finder (`open -R`), or the folder elsewhere.
#[cfg(not(windows))]
pub fn select_files(folder: &Path, files: &[PathBuf]) -> Result<()> {
    if !folder.is_dir() {
        return Err(anyhow!("Can't reach {}", folder.display()));
    }
    if cfg!(target_os = "macos") && !files.is_empty() {
        std::process::Command::new("open").arg("-R").args(files).spawn()?;
        return Ok(());
    }
    open(folder.as_os_str())
}

/// Whether `path` is a program Pickadee can start: an executable file, or an application bundle
/// (`Name.app`, a folder) on macOS.
#[cfg(any(not(windows), test))]
pub fn is_program(path: &Path) -> bool {
    path.is_file() || (cfg!(target_os = "macos") && is_app_bundle(path))
}

#[cfg(any(not(windows), test))]
fn is_app_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")) && path.is_dir()
}

/// Starts `program` with `files`: an executable with their paths; an application bundle through
/// `open -a`, which hands it the files as Finder's "Open With" does.
#[cfg(not(windows))]
pub fn launch(program: &Path, files: &[PathBuf]) -> std::io::Result<std::process::Child> {
    if is_app_bundle(program) {
        return std::process::Command::new("open").arg("-a").arg(program).args(files).spawn();
    }
    std::process::Command::new(program).args(files).spawn()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }

    #[cfg(windows)]
    #[test]
    fn pickadees_folders_on_windows() {
        let var = env(&[(r"APPDATA", r"C:\Users\u\AppData\Roaming"), ("LOCALAPPDATA", r"C:\Users\u\AppData\Local")]);
        assert_eq!(config_dir(&var), PathBuf::from(r"C:\Users\u\AppData\Roaming\Pickadee"));
        assert_eq!(data_dir(&var), PathBuf::from(r"C:\Users\u\AppData\Local\Pickadee Data"));
        assert_eq!(lightroom_data(&var), Some(PathBuf::from(r"C:\Users\u\AppData\Local\Adobe\Lightroom CC\Data")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn pickadees_folders_on_macos() {
        let var = env(&[("HOME", "/Users/u")]);
        assert_eq!(config_dir(&var), PathBuf::from("/Users/u/Library/Application Support/Pickadee"));
        assert_eq!(data_dir(&var), config_dir(&var));
        assert_eq!(lightroom_data(&var), None);
    }

    /// The engine tells a starved worker from a hung one by this (`Worker::next_line`).
    #[cfg(windows)]
    #[test]
    fn the_processors_times_are_read() {
        let before = processor_times();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let after = processor_times();
        let (idle, all) = (after.0 - before.0, after.1 - before.1);
        assert!(before.0 > 0 && all > 0 && idle <= all, "{idle} of {all}");
    }

    #[test]
    fn a_missing_variable_falls_back_on_the_folder_pickadee_runs_in() {
        assert!(config_dir(env(&[])).starts_with("."));
    }

    #[test]
    fn a_program_is_a_file_or_an_app_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("tool");
        std::fs::write(&exe, b"").unwrap();
        let app = dir.path().join("Photos.app");
        std::fs::create_dir(&app).unwrap();
        assert!(is_program(&exe));
        assert_eq!(is_program(&app), cfg!(target_os = "macos"));
        assert!(!is_program(&dir.path().join("gone")));
    }
}
