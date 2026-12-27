//! Export to: photos go to a program the user picks, Pickadee naming none itself. The list is
//! the programs on this computer that say they open the photos' file type (the ones Windows recommends
//! under "Open with", without the viewers and Paint that come with it), then the ones the user chose
//! by hand, whatever they are. Exporting keeps the photos.
//!
//! A photo with a denoised version (the DNG the hand-off found for it) sends that one, unless the
//! user said Original for the program: the choice is remembered per program, with how often it was
//! exported to (the two used most are the page's quick actions), in `export.json` in the data
//! folder. A program on Pickadee's list of denoisers that would get denoised versions is asked about
//! first, once.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use pickadee_library::PhotoId;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::commands::PhotoSummary;
use crate::state::AppState;

/// Which file of a photo goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Version {
    Denoised,
    Original,
}

/// What Pickadee remembers about a program.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remembered {
    /// How many times photos were exported to it.
    pub uses: u32,
    /// The version the user chose for it; None until they choose (denoised goes then).
    pub version: Option<Version>,
}

/// `export.json`: the programs chosen by hand, and what is remembered of each program by its id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    pub chosen: Vec<PathBuf>,
    pub programs: BTreeMap<String, Remembered>,
}

impl Memory {
    pub fn file(data: &Path) -> PathBuf {
        data.join("export.json")
    }

    /// What was saved; nothing remembered when there is no file yet or it can't be read.
    pub fn load(file: &Path) -> Memory {
        std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> Result<()> {
        pickadee_link::files::write_whole(file, serde_json::to_string_pretty(self)?.as_bytes())
    }

    /// One export to `id` done, with the version the user chose just now, if they did.
    pub fn exported(&mut self, id: &str, chose: Option<Version>) {
        let r = self.programs.entry(id.to_string()).or_default();
        r.uses += 1;
        if chose.is_some() {
            r.version = chose;
        }
    }
}

/// A program photos can go to: its name as Windows gives it, and its executable; None for a store
/// app, which has none and is started through its handler.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub exe: Option<PathBuf>,
}

impl Found {
    /// A program chosen by hand: named by its file.
    pub fn chosen(exe: &Path) -> Found {
        let name = exe.file_stem().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        Found { name, exe: Some(exe.to_path_buf()) }
    }

    /// What it is remembered by: its executable's path, else its name.
    pub fn id(&self) -> String {
        match &self.exe {
            Some(exe) => exe.to_string_lossy().to_lowercase(),
            None => format!("app:{}", self.name.to_lowercase()),
        }
    }
}

/// The denoisers Pickadee knows, as they show in a program's name or its file's (lower case, no
/// spaces): DxO PureRAW, Topaz Photo AI and DeNoise AI, ON1 NoNoise AI, Nik Dfine, Neat Image,
/// Aiarty Image Enhancer, Franzis DENOISE projects. Editors that also denoise aren't on it.
const DENOISERS: &[&str] =
    &["pureraw", "topazphotoai", "topazdenoise", "denoiseai", "nonoise", "dfine", "neatimage", "aiarty", "denoiseprojects"];

/// Whether the program is on Pickadee's list of denoisers.
pub fn is_denoiser(f: &Found) -> bool {
    let squash = |s: &str| s.to_lowercase().replace([' ', '-', '_'], "");
    let stem = f.exe.as_deref().and_then(|e| e.file_stem()).and_then(|n| n.to_str()).unwrap_or_default();
    let (name, stem) = (squash(&f.name), squash(stem));
    DENOISERS.iter().any(|d| name.contains(d) || stem.contains(d))
}

/// A program as the page lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    pub id: String,
    pub name: String,
    /// Chosen by hand, not found by Windows.
    pub chosen: bool,
    pub denoiser: bool,
    /// The user said Original for it.
    pub original: bool,
    /// The user chose a version for it (so it isn't asked about).
    pub decided: bool,
    pub uses: u32,
}

/// The list: the programs Windows found, then the ones chosen by hand that it didn't find, by name,
/// each with what is remembered of it. A chosen program that is no longer there is left out.
pub fn programs(found: &[Found], memory: &Memory, there: impl Fn(&Path) -> bool) -> Vec<(Found, Program)> {
    let mut all: Vec<(Found, bool)> = Vec::new();
    for f in found {
        if !all.iter().any(|(x, _)| x.id() == f.id()) {
            all.push((f.clone(), false));
        }
    }
    for exe in memory.chosen.iter().filter(|e| there(e)) {
        let f = Found::chosen(exe);
        if !all.iter().any(|(x, _)| x.id() == f.id()) {
            all.push((f, true));
        }
    }
    all.sort_by_key(|(f, _)| f.name.to_lowercase());
    all.into_iter()
        .map(|(f, chosen)| {
            let r = memory.programs.get(&f.id()).cloned().unwrap_or_default();
            let p = Program {
                id: f.id(),
                name: f.name.clone(),
                chosen,
                denoiser: is_denoiser(&f),
                original: r.version == Some(Version::Original),
                decided: r.version.is_some(),
                uses: r.uses,
            };
            (f, p)
        })
        .collect()
}

/// The version that goes: the one chosen just now, else the one remembered, else the denoised.
pub fn version_for(chose: Option<Version>, remembered: Option<Version>) -> Version {
    chose.or(remembered).unwrap_or(Version::Denoised)
}

/// Whether to ask before sending: a denoiser would get `denoised` already denoised photos, and the
/// user never chose a version for it.
pub fn must_ask(denoiser: bool, chose: Option<Version>, remembered: Option<Version>, denoised: usize) -> bool {
    denoiser && chose.is_none() && remembered.is_none() && denoised > 0
}

/// Each photo's file for `version`: its denoised version when that is asked for and it has one,
/// else its own file. Second, how many are denoised versions.
pub fn files(photos: &[(PhotoId, PathBuf)], denoised: &HashMap<PhotoId, PathBuf>, version: Version) -> (Vec<PathBuf>, usize) {
    let mut n = 0;
    let files = photos
        .iter()
        .map(|(id, raw)| match denoised.get(id).filter(|_| version == Version::Denoised) {
            Some(d) => {
                n += 1;
                d.clone()
            }
            None => raw.clone(),
        })
        .collect();
    (files, n)
}

/// How many of `files`, from the first, one launch of the program takes: a program started with
/// the paths gets what fits on a command line (a second launch isn't counted on: some programs
/// ignore it); one started through its handler takes them all.
pub fn fits(files: &[PathBuf], exe: Option<&Path>) -> usize {
    match exe {
        Some(exe) => crate::handoff::chunks(files, exe.as_os_str().len()).first().map_or(0, Vec::len),
        None => files.len(),
    }
}

/// The file types of `paths`, each once, lower case with its dot (".arw").
pub fn extensions(paths: &[PathBuf]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in paths.iter().filter_map(|p| p.extension()).filter_map(|e| e.to_str()) {
        let e = format!(".{}", e.to_lowercase());
        if !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

/// What `export_programs` gives the page.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub programs: Vec<Program>,
    /// How many of the photos asked about have a denoised version.
    pub denoised: usize,
}

/// What `export_to` did.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    /// Nothing was sent: the page asks which version goes (`must_ask`), then exports again with it.
    pub asked: bool,
    pub sent: usize,
    /// Of those sent (or, when asked, of the photos), how many as their denoised version.
    pub denoised: usize,
    /// Photos one launch didn't take: export them next.
    pub left: usize,
    /// The photos sent, kept now.
    pub photos: Vec<PhotoSummary>,
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// The photos' own files, in the order given; refused when one is in `_Rejects`.
fn raws(lib: &pickadee_library::Library, photos: &[PhotoId]) -> Result<Vec<(PhotoId, PathBuf)>> {
    let mut out = Vec::new();
    for p in photos {
        let photo = lib.photo(*p)?;
        if photo.location != pickadee_library::Location::Event {
            bail!("{} is in _Rejects: put it back first.", photo.original_name);
        }
        out.push((*p, photo.path));
    }
    Ok(out)
}

/// The programs for these photos, found and chosen, with what is remembered.
fn listed(state: &AppState, paths: &[PathBuf]) -> (Vec<(Found, Program)>, Memory) {
    let memory = Memory::load(&Memory::file(&state.config.lock().unwrap().data));
    let found: Vec<Found> = extensions(paths).iter().flat_map(|e| shell::handlers(e)).collect();
    (programs(&found, &memory, |e| e.is_file()), memory)
}

/// The Export to list for `photos`: the programs, and how many of the photos have a denoised version.
#[tauri::command]
pub async fn export_programs(app: AppHandle, photos: Vec<i64>) -> Result<Listing, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let ids: Vec<PhotoId> = photos.into_iter().map(PhotoId).collect();
        let (paths, denoised) = {
            let lib = state.library.lock().unwrap();
            let mut paths = Vec::new();
            for p in &ids {
                paths.push(lib.photo(*p).map_err(err)?.path);
            }
            let dngs = lib.dngs().map_err(err)?;
            (paths, ids.iter().filter(|p| dngs.contains_key(p)).count())
        };
        let (list, _) = listed(&state, &paths);
        Ok(Listing { programs: list.into_iter().map(|(_, p)| p).collect(), denoised })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Exports `photos` to the program `program` (an id from `export_programs`): starts it with their
/// files (`files`, `fits`), keeps the photos sent as one undoable action, and remembers the export.
/// `version` is the user's choice just now (the list's switch, the warning's answer), remembered
/// for the program; None follows what is remembered. Nothing is sent when the page must ask first
/// (`Sent::asked`), when a file is on a library that is away, or when the program doesn't start.
#[tauri::command]
pub async fn export_to(app: AppHandle, program: String, photos: Vec<i64>, version: Option<Version>) -> Result<Sent, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let ids: Vec<PhotoId> = photos.into_iter().map(PhotoId).collect();
        let (targets, dngs) = {
            let lib = state.library.lock().unwrap();
            crate::commands::one_event(&lib, ids.iter().copied()).map_err(err)?;
            let dngs: HashMap<PhotoId, PathBuf> =
                lib.dngs().map_err(err)?.into_iter().filter(|(p, _)| ids.contains(p)).map(|(p, d)| (p, d.0)).collect();
            (raws(&lib, &ids).map_err(err)?, dngs)
        };
        if targets.is_empty() {
            return Ok(Sent { asked: false, sent: 0, denoised: 0, left: 0, photos: Vec::new() });
        }
        let paths: Vec<PathBuf> = targets.iter().map(|(_, p)| p.clone()).collect();
        let (list, mut memory) = listed(&state, &paths);
        let Some((found, listed)) = list.into_iter().find(|(_, p)| p.id == program) else {
            return Err("That program isn't on this computer any more.".into());
        };
        let remembered = memory.programs.get(&program).and_then(|r| r.version);
        let (all, denoised) = files(&targets, &dngs, version_for(version, remembered));
        if must_ask(listed.denoiser, version, remembered, denoised) {
            return Ok(Sent { asked: true, sent: 0, denoised, left: 0, photos: Vec::new() });
        }
        crate::handoff::ensure_reachable(&state, &all)?;
        let n = fits(&all, found.exe.as_deref());
        shell::start(&found, &all[..n]).map_err(err)?;
        let sent: Vec<PhotoId> = targets[..n].iter().map(|(p, _)| *p).collect();
        let lib = state.library.lock().unwrap();
        let kept: Vec<(PhotoId, Option<pickadee_library::DxoChoice>)> = sent.iter().map(|p| (*p, None)).collect();
        let event = lib.photo(sent[0]).map_err(err)?.event;
        let done = lib.send(&kept).map_err(err)?.map(|action| (event, action));
        crate::commands::remember_on(&state.history, done);
        // Only now, with the program started: a launch that failed returned above and recorded nothing.
        lib.record_exported(&sent, &listed.name).map_err(err)?;
        memory.exported(&program, version);
        // The photos are with the program already: a memory that can't be written loses a count only.
        let _ = memory.save(&Memory::file(&state.config.lock().unwrap().data));
        let (_, denoised) = files(&targets[..n], &dngs, version_for(version, remembered));
        Ok(Sent {
            asked: false,
            sent: n,
            denoised,
            left: all.len() - n,
            photos: crate::commands::summaries(&lib, sent.iter().copied()).map_err(err)?,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(crate) use shell::pick_folder;

/// "Choose a program…": Windows' file dialog for an executable, which then stays in the list.
/// None when the dialog is cancelled.
#[tauri::command]
pub async fn export_choose(app: AppHandle) -> Result<Option<Program>, String> {
    #[cfg(windows)]
    let owner = app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map(|h| h.0 as isize);
    #[cfg(not(windows))]
    let owner: Option<isize> = None;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(exe) = shell::pick_program(owner).map_err(err)? else { return Ok(None) };
        let state = app.state::<AppState>();
        let file = Memory::file(&state.config.lock().unwrap().data);
        let mut memory = Memory::load(&file);
        if !memory.chosen.contains(&exe) {
            memory.chosen.push(exe.clone());
            memory.save(&file).map_err(err)?;
        }
        let id = Found::chosen(&exe).id();
        // Found by Windows too, or chosen: either way it is in the list under this id.
        let found = [Found::chosen(&exe)];
        Ok(programs(&found, &memory, |e| e.is_file()).into_iter().map(|(_, p)| p).find(|p| p.id == id))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// `bytes` in `folder` as `stem.ext`, or `stem-2.ext` and so on: always a new file.
pub(crate) fn write_free(folder: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf> {
    if !folder.is_dir() {
        bail!("{} is not a folder.", folder.display());
    }
    for n in 1..10_000 {
        let name = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem}-{n}.{ext}") };
        let path = folder.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(bytes).with_context(|| format!("writing {}", path.display()))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e).with_context(|| format!("writing {}", path.display())),
        }
    }
    bail!("No free name for {stem}.{ext} in {}", folder.display())
}

/// The folder dialog for what Pickadee writes out itself. None when cancelled.
#[tauri::command]
pub async fn export_folder(app: AppHandle) -> Result<Option<String>, String> {
    #[cfg(windows)]
    let owner = app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map(|h| h.0 as isize);
    #[cfg(not(windows))]
    let owner: Option<isize> = {
        let _ = app;
        None
    };
    tauri::async_runtime::spawn_blocking(move || {
        Ok(shell::pick_folder(owner).map_err(err)?.map(|f| f.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// "Show in folder" on the menu: the photos' files selected in Explorer, one window per folder.
#[tauri::command]
pub async fn show_in_folder(app: AppHandle, photos: Vec<i64>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut by_folder: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
        {
            let lib = state.library.lock().unwrap();
            for p in photos {
                let path = lib.photo(PhotoId(p)).map_err(err)?.path;
                let Some(dir) = path.parent().map(Path::to_path_buf) else { continue };
                match by_folder.iter_mut().find(|(d, _)| *d == dir) {
                    Some((_, files)) => files.push(path),
                    None => by_folder.push((dir, vec![path])),
                }
            }
        }
        let all: Vec<PathBuf> = by_folder.iter().flat_map(|(_, f)| f.iter().cloned()).collect();
        crate::handoff::ensure_reachable(&state, &all)?;
        for (dir, files) in by_folder {
            crate::platform::select_files(&dir, &files).map_err(err)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Windows' side: the programs it recommends for a file type, starting one, and its file dialog.
#[cfg(windows)]
mod shell {
    use std::path::{Path, PathBuf};

    use anyhow::{Result, anyhow};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
        IDataObject,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        ASSOC_FILTER_RECOMMENDED, BHID_DataObject, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
        FileOpenDialog, IAssocHandler, IFileOpenDialog, ILCreateFromPathW, ILFree, SHAssocEnumHandlers, SHCreateShellItemArrayFromIDLists,
        SIGDN_FILESYSPATH,
    };
    use windows::core::{HSTRING, PWSTR, w};

    use super::Found;

    /// COM on this (blocking-pool) thread for as long as it lives.
    struct Com(bool);
    impl Com {
        fn new() -> Com {
            // SAFETY: balanced by CoUninitialize in drop when it succeeded (S_OK or S_FALSE).
            Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: pairs with the CoInitializeEx that succeeded on this thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    /// A string Windows allocated, read and freed.
    fn take(s: PWSTR) -> String {
        if s.is_null() {
            return String::new();
        }
        // SAFETY: `s` is a NUL-terminated string from the shell, ours to free with CoTaskMemFree.
        unsafe {
            let text = s.to_string().unwrap_or_default();
            CoTaskMemFree(Some(s.as_ptr() as *const _));
            text
        }
    }

    /// Photos, Photos Legacy, Paint and Paint 3D, by their package: their names are translated, and
    /// Photos goes by "Photo Viewer" too.
    const WITH_WINDOWS: &[&str] = &["Microsoft.Windows.Photos", "Microsoft.PhotosLegacy", "Microsoft.Paint", "Microsoft.MSPaint"];

    /// Whether a handler is one of Windows' own viewers or Paint, no place to send keepers. `icon` is
    /// where its icon is, which names a store app's package ("@{Microsoft.Paint_11.2…?ms-resource…}");
    /// `path` is its file, for the ones that were programs before they were store apps.
    pub(super) fn comes_with_windows(icon: &str, path: &Path) -> bool {
        let package = icon.strip_prefix("@{").and_then(|i| i.split('_').next()).unwrap_or_default();
        let file = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        WITH_WINDOWS.iter().any(|p| p.eq_ignore_ascii_case(package))
            || ["mspaint.exe", "PhotoViewer.dll"].iter().any(|f| f.eq_ignore_ascii_case(file))
    }

    /// The handlers Windows recommends for `ext` (".arw"), in its order, without its own viewers.
    fn recommended(ext: &str) -> Vec<(IAssocHandler, Found)> {
        let mut out = Vec::new();
        // SAFETY: plain shell calls; every string they return is freed by `take`.
        unsafe {
            let Ok(all) = SHAssocEnumHandlers(&HSTRING::from(ext), ASSOC_FILTER_RECOMMENDED) else { return out };
            loop {
                let mut one = [None];
                let mut n = 0u32;
                if all.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                    break;
                }
                let Some(h) = one[0].take() else { break };
                let name = h.GetUIName().map(take).unwrap_or_default();
                // The handler's own name is its executable's path, or just a name for a store app.
                let path = PathBuf::from(h.GetName().map(take).unwrap_or_default());
                let (mut icon, mut index) = (PWSTR::null(), 0);
                let icon = h.GetIconLocation(&mut icon, &mut index).map(|()| take(icon)).unwrap_or_default();
                if name.is_empty() || comes_with_windows(&icon, &path) {
                    continue;
                }
                // A store app's executable (under WindowsApps) can't be started by its path: its
                // handler starts it, as for one with no path at all.
                let store = path.components().any(|c| c.as_os_str().eq_ignore_ascii_case("WindowsApps"));
                let exe = (path.is_absolute() && path.is_file() && !store).then_some(path);
                out.push((h, Found { name, exe }));
            }
        }
        out
    }

    pub fn handlers(ext: &str) -> Vec<Found> {
        let _com = Com::new();
        recommended(ext).into_iter().map(|(_, f)| f).collect()
    }

    /// Starts `program` with `files`: its executable with their paths, as Windows' "Open with"
    /// does, all in one launch; a store app through its handler.
    pub fn start(program: &Found, files: &[PathBuf]) -> Result<()> {
        if let Some(exe) = &program.exe {
            std::process::Command::new(exe).args(files).spawn().map_err(|e| anyhow!("{} didn't start: {e}", program.name))?;
            return Ok(());
        }
        let _com = Com::new();
        let ext = super::extensions(files).into_iter().next().unwrap_or_default();
        let Some((handler, _)) = recommended(&ext).into_iter().find(|(_, f)| f.id() == program.id()) else {
            return Err(anyhow!("{} doesn't open these files any more.", program.name));
        };
        // SAFETY: every ITEMIDLIST made here is freed here; the array and the data object are COM
        // objects released when dropped.
        unsafe {
            let ids: Vec<_> =
                files.iter().map(|f| ILCreateFromPathW(&HSTRING::from(f.as_os_str()))).filter(|p| !p.is_null()).collect();
            let ptrs: Vec<*const _> = ids.iter().map(|p| *p as *const _).collect();
            let r = SHCreateShellItemArrayFromIDLists(&ptrs)
                .and_then(|items| items.BindToHandler::<_, IDataObject>(None, &BHID_DataObject))
                .and_then(|data| handler.Invoke(&data));
            for p in ids {
                ILFree(Some(p as *const _));
            }
            r.map_err(|e| anyhow!("{} didn't start: {e}", program.name))
        }
    }

    /// Windows' Open dialog for a program (an .exe), over Pickadee's window. None when cancelled.
    pub fn pick_program(owner: Option<isize>) -> Result<Option<PathBuf>> {
        let _com = Com::new();
        // SAFETY: a modal dialog on this thread; the path it returns is freed by `take`.
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Programs"), pszSpec: w!("*.exe") }])?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)?;
            dialog.SetTitle(w!("Choose a program"))?;
            if dialog.Show(owner.map(|h| HWND(h as *mut core::ffi::c_void))).is_err() {
                return Ok(None);
            }
            let path = take(dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?);
            Ok((!path.is_empty()).then(|| Path::new(&path).to_path_buf()))
        }
    }

    /// Windows' dialog for a folder, over Pickadee's window. None when cancelled.
    pub fn pick_folder(owner: Option<isize>) -> Result<Option<PathBuf>> {
        let _com = Com::new();
        // SAFETY: as `pick_program`.
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
            dialog.SetTitle(w!("Choose a folder"))?;
            if dialog.Show(owner.map(|h| HWND(h as *mut core::ffi::c_void))).is_err() {
                return Ok(None);
            }
            let path = take(dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?);
            Ok((!path.is_empty()).then(|| Path::new(&path).to_path_buf()))
        }
    }
}

/// macOS' side: the applications that say they open a file type (their `Info.plist`'s document
/// types, as Finder's "Open With" lists them), started with `open -a`, and one chosen in Finder's
/// "Choose Application" dialog.
#[cfg(target_os = "macos")]
mod shell {
    use std::path::{Path, PathBuf};

    use anyhow::{Result, anyhow};

    use super::Found;

    /// The type identifiers a raw or a JPEG goes by; an application that opens any of these (or
    /// the extension itself) is listed. Catch-alls (`public.data`, `public.item`) are left out: they
    /// would list every text editor and file manager.
    fn identifiers(ext: &str) -> &'static [&'static str] {
        match ext {
            ".jpg" | ".jpeg" => &["public.jpeg", "public.image"],
            ".hif" | ".heic" | ".heif" => &["public.heic", "public.heif", "public.image"],
            _ => &["public.camera-raw-image", "public.image"],
        }
    }

    /// The applications in the usual folders, one level deep (`/Applications/Adobe Lightroom/…app` too).
    fn applications() -> Vec<PathBuf> {
        let mut roots = vec![PathBuf::from("/Applications"), PathBuf::from("/System/Applications")];
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(Path::new(&home).join("Applications"));
        }
        let mut out = Vec::new();
        for root in roots {
            let Ok(entries) = std::fs::read_dir(&root) else { continue };
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "app") {
                    out.push(p);
                } else if p.is_dir() {
                    let Ok(inner) = std::fs::read_dir(&p) else { continue };
                    out.extend(inner.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "app")));
                }
            }
        }
        out
    }

    /// Its name (`CFBundleDisplayName`, `CFBundleName`, else the bundle's) when a document type it
    /// declares takes `ext` or one of `ids`, with a rank other than "None" (which only says it can
    /// show the type's icon).
    fn opens(app: &Path, ext: &str, ids: &[&str]) -> Option<String> {
        let info = plist::Value::from_file(app.join("Contents").join("Info.plist")).ok()?;
        let info = info.as_dictionary()?;
        let name = ["CFBundleDisplayName", "CFBundleName"]
            .iter()
            .find_map(|k| info.get(k).and_then(|v| v.as_string()).filter(|s| !s.is_empty()).map(str::to_string))
            .or_else(|| app.file_stem().map(|s| s.to_string_lossy().into_owned()))?;
        let bare = ext.trim_start_matches('.');
        let types = info.get("CFBundleDocumentTypes")?.as_array()?;
        let takes = types.iter().filter_map(|t| t.as_dictionary()).any(|t| {
            let list = |k: &str| -> Vec<String> {
                t.get(k)
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_string()).map(str::to_lowercase).collect())
                    .unwrap_or_default()
            };
            let rank = t.get("LSHandlerRank").and_then(|v| v.as_string()).unwrap_or("Default");
            rank != "None"
                && (list("CFBundleTypeExtensions").iter().any(|e| e == bare)
                    || list("LSItemContentTypes").iter().any(|id| ids.contains(&id.as_str())))
        });
        takes.then_some(name)
    }

    pub fn handlers(ext: &str) -> Vec<Found> {
        let ids = identifiers(ext);
        applications()
            .into_iter()
            // Finder itself and the like declare everything; they aren't photo programs.
            .filter(|a| !a.starts_with("/System/Library"))
            .filter_map(|a| opens(&a, ext, ids).map(|name| Found { name, exe: Some(a) }))
            .collect()
    }

    /// Starts `program` with `files`, as Finder's "Open With" does.
    pub fn start(program: &Found, files: &[PathBuf]) -> Result<()> {
        let app = program.exe.as_deref().ok_or_else(|| anyhow!("{} can't be started.", program.name))?;
        crate::platform::launch(app, files).map_err(|e| anyhow!("{} didn't start: {e}", program.name))?;
        Ok(())
    }

    /// Finder's "Choose Application" dialog. None when cancelled.
    pub fn pick_program(_owner: Option<isize>) -> Result<Option<PathBuf>> {
        let out = std::process::Command::new("osascript")
            .args(["-e", r#"POSIX path of (choose application with prompt "Choose a program" as alias)"#])
            .output()?;
        if !out.status.success() {
            // Cancel is error -128; anything else is a real failure.
            let why = String::from_utf8_lossy(&out.stderr);
            return if why.contains("-128") { Ok(None) } else { Err(anyhow!("The dialog failed: {}", why.trim())) };
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().trim_end_matches('/').to_string();
        Ok((!path.is_empty()).then(|| PathBuf::from(path)))
    }

    /// Finder's "Choose Folder" dialog. None when cancelled.
    pub fn pick_folder(_owner: Option<isize>) -> Result<Option<PathBuf>> {
        let out = std::process::Command::new("osascript")
            .args(["-e", r#"POSIX path of (choose folder with prompt "Choose a folder")"#])
            .output()?;
        if !out.status.success() {
            let why = String::from_utf8_lossy(&out.stderr);
            return if why.contains("-128") { Ok(None) } else { Err(anyhow!("The dialog failed: {}", why.trim())) };
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok((!path.is_empty()).then(|| PathBuf::from(path)))
    }
}

/// Elsewhere: no list of programs; one chosen by its path still works.
#[cfg(not(any(windows, target_os = "macos")))]
mod shell {
    use std::path::PathBuf;

    use anyhow::{Result, anyhow};

    use super::Found;

    pub fn handlers(_ext: &str) -> Vec<Found> {
        Vec::new()
    }

    pub fn start(program: &Found, files: &[PathBuf]) -> Result<()> {
        let exe = program.exe.as_deref().ok_or_else(|| anyhow!("{} can't be started.", program.name))?;
        crate::platform::launch(exe, files).map_err(|e| anyhow!("{} didn't start: {e}", program.name))?;
        Ok(())
    }

    pub fn pick_program(_owner: Option<isize>) -> Result<Option<PathBuf>> {
        Err(anyhow!("Choosing a program isn't available on this system."))
    }

    pub fn pick_folder(_owner: Option<isize>) -> Result<Option<PathBuf>> {
        Err(anyhow!("Choosing a folder isn't available on this system."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_in_use_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.jpg"), b"mine").unwrap();
        let second = write_free(dir.path(), "a", "jpg", b"two").unwrap();
        let third = write_free(dir.path(), "a", "jpg", b"three").unwrap();
        assert_eq!((second.file_name().unwrap(), third.file_name().unwrap()), ("a-2.jpg".as_ref(), "a-3.jpg".as_ref()));
        assert_eq!(std::fs::read(dir.path().join("a.jpg")).unwrap(), b"mine");
        assert!(write_free(&dir.path().join("none"), "a", "jpg", b"x").is_err());
    }

    fn found(name: &str, exe: Option<&str>) -> Found {
        Found { name: name.to_string(), exe: exe.map(PathBuf::from) }
    }

    #[test]
    fn the_denoisers_pickadee_knows_by_name_or_by_file() {
        for (name, exe) in [
            ("DxO PureRAW 6", Some(r"C:\Program Files\DxO\DxO PureRAW 6\PureRAWv6.exe")),
            ("PureRAWv6", Some(r"C:\Program Files\DxO\DxO PureRAW 6\PureRAWv6.exe")),
            ("Topaz Photo AI", Some(r"C:\Program Files\Topaz Labs LLC\Topaz Photo AI\Topaz Photo AI.exe")),
            ("Topaz DeNoise AI", None),
            ("ON1 NoNoise AI 2024", None),
            ("Dfine 2", None),
            ("Neat Image", Some(r"C:\Program Files\Neat Image\NeatImage.exe")),
            ("Aiarty Image Enhancer", None),
            ("DENOISE projects 4", None),
        ] {
            assert!(is_denoiser(&found(name, exe)), "{name}");
        }
        for (name, exe) in [
            ("Adobe Lightroom", Some(r"C:\Program Files\Adobe\Adobe Lightroom CC\lightroom.exe")),
            ("DxO PhotoLab 9", Some(r"C:\Program Files\DxO\DxO PhotoLab 9\DxO.PhotoLab.exe")),
            ("Photos", None),
            ("Fast RAW Viewer", Some(r"C:\Program Files\LibRaw\FastRawViewer\FastRawViewer.exe")),
            ("Capture One", None),
        ] {
            assert!(!is_denoiser(&found(name, exe)), "{name}");
        }
    }

    #[test]
    fn the_list_is_found_then_chosen_by_name_with_what_is_remembered() {
        let lr = found("Adobe Lightroom", Some(r"C:\Program Files\Adobe\Adobe Lightroom CC\lightroom.exe"));
        let pr = found("DxO PureRAW 6", Some(r"C:\Program Files\DxO\DxO PureRAW 6\PureRAWv6.exe"));
        let photos = found("Photos", None);
        let mut memory = Memory::default();
        memory.chosen = vec![
            PathBuf::from(r"D:\Apps\RawTherapee\rawtherapee.exe"),
            // Chosen by hand, but Windows finds it too: listed once, as found.
            PathBuf::from(r"C:\Program Files\DxO\DxO PureRAW 6\PureRAWv6.exe"),
            // Gone since: left out.
            PathBuf::from(r"D:\Apps\Gone\gone.exe"),
        ];
        memory.exported(&pr.id(), Some(Version::Original));
        memory.exported(&pr.id(), None);
        memory.exported(&photos.id(), None);
        // Found for two file types: once.
        let list = programs(&[pr.clone(), lr.clone(), photos.clone(), lr.clone()], &memory, |e| !e.ends_with("gone.exe"));
        let names: Vec<&str> = list.iter().map(|(_, p)| p.name.as_str()).collect();
        assert_eq!(names, ["Adobe Lightroom", "DxO PureRAW 6", "Photos", "rawtherapee"]);
        let by = |n: &str| list.iter().find(|(_, p)| p.name == n).unwrap().1.clone();
        assert_eq!((by("DxO PureRAW 6").uses, by("DxO PureRAW 6").original, by("DxO PureRAW 6").decided), (2, true, true));
        assert!(by("DxO PureRAW 6").denoiser && !by("DxO PureRAW 6").chosen, "found wins over chosen");
        assert_eq!((by("Photos").uses, by("Photos").decided, by("Photos").id.as_str()), (1, false, "app:photos"));
        assert!(by("rawtherapee").chosen && !by("rawtherapee").denoiser);
        assert_eq!(by("Adobe Lightroom").id, r"c:\program files\adobe\adobe lightroom cc\lightroom.exe");
    }

    #[cfg(windows)]
    #[test]
    fn the_viewers_that_come_with_windows_are_known_in_any_language() {
        for (icon, path) in [
            ("@{Microsoft.Windows.Photos_2608.1401.21.0_x64__8wekyb3d8bbwe?ms-resource://Microsoft.Windows.Photos/a.png}", "Photo Viewer"),
            ("@{Microsoft.PhotosLegacy_2024.11090.26001.0_x64__8wekyb3d8bbwe?ms-resource://a.png}", "Photos (ancienne version)"),
            ("@{Microsoft.Paint_11.2609.441.0_x64__8wekyb3d8bbwe?ms-resource://a.png}", "Paint"),
            (r"C:\Windows\System32\mspaint.exe", r"C:\Windows\System32\mspaint.exe"),
            ("", r"C:\Program Files\Windows Photo Viewer\PhotoViewer.dll"),
        ] {
            assert!(shell::comes_with_windows(icon, Path::new(path)), "{path}");
        }
        for (icon, path) in [
            (r"C:\Program Files\Adobe\Adobe Lightroom CC\lightroom.exe", r"C:\Program Files\Adobe\Adobe Lightroom CC\lightroom.exe"),
            // Another maker's store app, and one whose package only starts like Windows' own.
            ("@{SerifEuropeLtd.AffinityPhoto2_2.5.0.0_x64__844sdzfcmm7k0?ms-resource://a.png}", "Photos"),
            ("@{Microsoft.PaintStudio_1.0.0.0_x64__8wekyb3d8bbwe?ms-resource://a.png}", "Paint Studio"),
            ("", ""),
        ] {
            assert!(!shell::comes_with_windows(icon, Path::new(path)), "{path}");
        }
    }

    #[test]
    fn a_program_chosen_by_hand_is_listed_even_when_it_comes_with_windows() {
        let paint = PathBuf::from(r"C:\Windows\System32\mspaint.exe");
        let memory = Memory { chosen: vec![paint.clone()], ..Memory::default() };
        let list = programs(&[found("Capture One", None)], &memory, |_| true);
        let (f, _) = list.iter().find(|(_, p)| p.chosen).expect("the chosen one");
        assert_eq!((list.len(), f.exe.as_ref()), (2, Some(&paint)));
    }

    #[test]
    fn a_photo_sends_its_denoised_version_unless_original_is_asked() {
        let photos = [
            (PhotoId(1), PathBuf::from(r"\\nas\e\DSC00001.ARW")),
            (PhotoId(2), PathBuf::from(r"\\nas\e\DSC00002.ARW")),
            (PhotoId(3), PathBuf::from(r"\\nas\e\DSC00003.ARW")),
        ];
        let dng = PathBuf::from(r"\\nas\e\DSC00002-DxO_DeepPRIME XD3.dng");
        let dngs = HashMap::from([(PhotoId(2), dng.clone()), (PhotoId(9), PathBuf::from(r"\\nas\e\other.dng"))]);
        let (f, n) = files(&photos, &dngs, Version::Denoised);
        assert_eq!((f, n), (vec![photos[0].1.clone(), dng, photos[2].1.clone()], 1));
        let (f, n) = files(&photos, &dngs, Version::Original);
        assert_eq!((f, n), (photos.iter().map(|p| p.1.clone()).collect(), 0));
    }

    #[test]
    fn the_version_is_the_one_chosen_else_remembered_else_denoised() {
        use Version::*;
        assert_eq!(version_for(None, None), Denoised);
        assert_eq!(version_for(None, Some(Original)), Original);
        assert_eq!(version_for(Some(Denoised), Some(Original)), Denoised, "chosen just now wins");
    }

    #[test]
    fn pickadee_asks_once_before_a_denoiser_gets_denoised_photos() {
        use Version::*;
        assert!(must_ask(true, None, None, 2));
        assert!(!must_ask(true, None, None, 0), "nothing denoised among them");
        assert!(!must_ask(false, None, None, 2), "not a denoiser");
        assert!(!must_ask(true, Some(Denoised), None, 2), "the user answered just now");
        assert!(!must_ask(true, None, Some(Denoised), 2), "the user answered before");
        assert!(!must_ask(true, None, Some(Original), 0));
    }

    #[test]
    fn one_launch_takes_what_fits_on_a_command_line() {
        let files: Vec<PathBuf> = (0..400)
            .map(|i| PathBuf::from(format!(r"\\192.0.2.127\media\events\2026-05-23 Kenting\2026-05-23_090000_DSC{i:05}.ARW")))
            .collect();
        let exe = Path::new(r"C:\Program Files\Adobe\Adobe Lightroom CC\lightroom.exe");
        let n = fits(&files, Some(exe));
        assert!(n > 100 && n < 400, "{n}");
        assert_eq!(fits(&files[..3], Some(exe)), 3);
        assert_eq!(fits(&files, None), 400, "a store app takes them through its handler");
        assert_eq!(fits(&[], Some(exe)), 0);
    }

    #[test]
    fn file_types_are_listed_once_lower_case() {
        let paths = [r"\\nas\e\A.ARW", r"\\nas\e\b.arw", r"\\nas\e\c.NEF", r"\\nas\e\noext"].map(PathBuf::from);
        assert_eq!(extensions(&paths), [".arw", ".nef"]);
    }

    /// What Windows recommends on this computer, printed: `cargo test -p pickadee-app export::tests::this_pc
    /// -- --ignored --nocapture`. With `PICKADEE_EXPORT_TRY` set to a program's name as listed and
    /// `PICKADEE_EXPORT_FILES` to files (`;` between them), it also starts that program with them.
    #[test]
    #[ignore = "reads this computer's programs, and starts one when asked"]
    fn this_pc() {
        for ext in [".arw", ".dng", ".nef", ".jpg"] {
            for f in shell::handlers(ext) {
                println!("{ext}  {}  [{}]  denoiser: {}  exe: {:?}", f.name, f.id(), is_denoiser(&f), f.exe);
            }
        }
        let (Ok(name), Ok(list)) = (std::env::var("PICKADEE_EXPORT_TRY"), std::env::var("PICKADEE_EXPORT_FILES")) else { return };
        let files: Vec<PathBuf> = list.split(';').map(PathBuf::from).collect();
        let ext = extensions(&files).into_iter().next().unwrap();
        let program = shell::handlers(&ext).into_iter().find(|f| f.name == name).expect("no such program for this file type");
        let n = fits(&files, program.exe.as_deref());
        println!("starting {} with {n} of {} files", program.name, files.len());
        shell::start(&program, &files[..n]).unwrap();
    }

    #[test]
    fn the_memory_is_kept_in_the_data_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = Memory::file(dir.path());
        assert_eq!(file, dir.path().join("export.json"));
        assert_eq!(Memory::load(&file), Memory::default(), "no file yet: nothing remembered");
        let mut m = Memory::default();
        m.chosen.push(PathBuf::from(r"D:\Apps\RawTherapee\rawtherapee.exe"));
        m.exported("app:photos", None);
        m.exported("app:photos", Some(Version::Original));
        // A later export without a choice keeps the one made.
        m.exported("app:photos", None);
        m.save(&file).unwrap();
        let back = Memory::load(&file);
        assert_eq!(back, m);
        assert_eq!(back.programs["app:photos"], Remembered { uses: 3, version: Some(Version::Original) });
        std::fs::write(&file, b"not json").unwrap();
        assert_eq!(Memory::load(&file), Memory::default(), "a file that can't be read: nothing remembered");
    }
}
