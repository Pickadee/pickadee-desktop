//! Clearing a card after its import (spec §6.5). A card photo is removed only when two fresh, full
//! reads agree: the card's file and its copy in the library hash the same, past the OS cache, and
//! match the hash the catalog recorded when the import checked the copy. A raw and its companion
//! JPG go together or not at all, the JPG first, so a raw is never left looking like a new photo.
//! Only photos under the card's DCIM folder, and clips under its camera folders (`clear_clips`),
//! are removed: never the camera's database or clip list, a file Pickadee doesn't import, or a file the
//! camera protects. The card is never formatted. Every
//! removal is passed to `on_cleared`, which the app logs; a removal it can't log stops the clear. A
//! library copy on the card's own volume is never trusted. Nothing is kept between runs: what to
//! clear comes from the catalog and the files, so a clear that stopped is finished by the next one.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, anyhow, bail};
use pickadee_library::Library;

use crate::clips::ScannedClip;
use crate::copy::{CHUNK, hash_reader};
use crate::scan::ScannedPhoto;
use crate::volumes::is_under;

/// The card's camera folders: only files under them are removed.
const CAMERA_DIRS: [&str; 3] = ["PRIVATE", "M4ROOT", "DCIM"];

/// File access used by the clear; tests swap in a fault-injecting one.
pub(crate) trait ClearIo: Send + Sync {
    fn read_card(&self, p: &Path) -> io::Result<Box<dyn Read + Send>>;
    fn read_library(&self, p: &Path) -> io::Result<Box<dyn Read + Send>>;
    fn delete(&self, p: &Path) -> io::Result<()>;
    /// The card is still in the reader: one of its camera folders is there (a CFexpress card may
    /// have only `M4ROOT`).
    fn present(&self, card: &Path) -> bool {
        CAMERA_DIRS.iter().any(|d| card.join(d).is_dir())
    }
    /// Both files are on one volume: a library folder reached on the card through a junction, a
    /// mount point or a `subst` drive, which path comparisons don't see.
    fn same_volume(&self, card_file: &Path, library_file: &Path) -> io::Result<bool> {
        Ok(file_id(card_file)?.0 == file_id(library_file)?.0)
    }
}

/// The real thing: strict fresh reads (never the OS cache) and `remove_file`.
pub(crate) struct FsClearIo;

impl ClearIo for FsClearIo {
    fn read_card(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
        crate::copy::uncached::open_strict(p)
    }

    fn read_library(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
        crate::copy::uncached::open_strict(p)
    }

    fn delete(&self, p: &Path) -> io::Result<()> {
        std::fs::remove_file(p)
    }
}

/// A file removed from the card, and the library copy it matched.
#[derive(Clone, Debug, PartialEq)]
pub struct Cleared {
    pub card_file: PathBuf,
    pub library_file: PathBuf,
    pub bytes: u64,
    pub hash: u64,
    /// The card file has no library copy: a clip's thumbnail; `library_file` names its clip.
    pub no_copy: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClearReport {
    /// Photos (or clips) removed from the card; a raw and its companion count once, as does a
    /// clip with its thumbnail, sidecar and proxy.
    pub cleared: usize,
    /// Photos (or clips) left on the card, and why.
    pub kept: Vec<(PathBuf, String)>,
    /// Why the clear stopped early: the card was pulled, it was cancelled.
    pub stopped: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClearProgress {
    pub file: usize,
    pub files: usize,
    pub current: String,
}

/// Removes from `card` each of `scanned` (its scan, imported photos and skipped ones alike) whose
/// library copy, inside `library_root`, is another file with the same content. Refuses a card that
/// holds the library or lies inside it. A problem along the way stops the clear and is reported in
/// `stopped`; what was removed before it is still reported. Each removed file is passed to
/// `on_cleared` to be logged: if that fails, nothing more is removed.
pub fn clear_card(
    lib: &Mutex<Library>,
    card: &Path,
    library_root: &Path,
    scanned: &[ScannedPhoto],
    progress: &mut dyn FnMut(ClearProgress),
    on_cleared: &mut dyn FnMut(&Cleared) -> io::Result<()>,
    cancel: &AtomicBool,
) -> Result<ClearReport> {
    clear_card_with(lib, card, library_root, scanned, &FsClearIo, progress, on_cleared, cancel)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn clear_card_with(
    lib: &Mutex<Library>,
    card: &Path,
    library_root: &Path,
    scanned: &[ScannedPhoto],
    io: &dyn ClearIo,
    progress: &mut dyn FnMut(ClearProgress),
    on_cleared: &mut dyn FnMut(&Cleared) -> io::Result<()>,
    cancel: &AtomicBool,
) -> Result<ClearReport> {
    let mut report = begin(card, library_root)?;
    if report.stopped.is_some() {
        return Ok(report);
    }
    let dcim = card.join("DCIM");
    for (i, photo) in scanned.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            report.stopped = Some("cancelled".into());
            break;
        }
        progress(ClearProgress { file: i + 1, files: scanned.len(), current: photo.original_name.clone() });
        if let Some(f) = std::iter::once(&photo.path).chain(photo.companion.as_ref()).find(|f| !is_under(f, &dcim)) {
            report.stopped = Some(format!("{} is outside the card's DCIM folder", f.display()));
            break;
        }
        let verdict = match check(lib, card, library_root, photo, io) {
            Ok(v) => v,
            Err(e) => {
                report.stopped = Some(format!("{} could not be checked: {e:#}", photo.original_name));
                break;
            }
        };
        if settle(verdict, &photo.path, card, io, on_cleared, &mut report) {
            break;
        }
    }
    Ok(report)
}

/// What both clears check first: a card that holds the library, or lies inside it, is refused;
/// an unreachable library gives a report stopped before anything.
fn begin(card: &Path, library_root: &Path) -> Result<ClearReport> {
    if is_under(card, library_root) || is_under(library_root, card) {
        bail!("{} holds the library: it is never cleared", card.display());
    }
    let mut report = ClearReport::default();
    if !library_root.is_dir() {
        report.stopped = Some("the library can't be reached".into());
    }
    Ok(report)
}

/// Acts on one photo's or clip's verdict (`path`, its main card file): removes its checked files
/// in order, or records why it stays. True when the clear must stop.
fn settle(
    verdict: Verdict,
    path: &Path,
    card: &Path,
    io: &dyn ClearIo,
    on_cleared: &mut dyn FnMut(&Cleared) -> io::Result<()>,
    report: &mut ClearReport,
) -> bool {
    match verdict {
        Verdict::Clear(files) => {
            let mut removed = 0;
            for c in &files {
                if let Err(e) = io.delete(&c.card_file) {
                    report.kept.push((c.card_file.clone(), format!("could not be removed: {e}")));
                    break;
                }
                removed += 1;
                // No log, no clear: a removal that can't be logged is the last one.
                if let Err(e) = on_cleared(c) {
                    report.stopped = Some(format!("{} was removed but couldn't be logged: {e}", c.card_file.display()));
                    break;
                }
            }
            if removed == files.len() {
                report.cleared += 1;
            }
            report.stopped.is_some()
        }
        Verdict::Keep(why) => {
            report.kept.push((path.to_path_buf(), why));
            false
        }
        Verdict::CardUnreadable(e) => {
            if !io.present(card) {
                report.stopped = Some(format!("the card was removed: {e}"));
                return true;
            }
            report.kept.push((path.to_path_buf(), format!("could not be read on the card: {e}")));
            false
        }
    }
}

/// Removes from `card` each of `clips` whose original, proxy and sidecar are each another file in
/// the library with the same content (the original also matching the hash its import recorded),
/// with the clip's camera thumbnail, which has no library copy: Pickadee keeps its own in the cache.
/// A clip's files go together, the original last, or all stay (video import design, §6). The
/// rules of `clear_card` hold: only files under the card's `PRIVATE`, `M4ROOT` or `DCIM`, never a
/// volume holding the library, every removal passed to `on_cleared`.
pub fn clear_clips(
    lib: &Mutex<Library>,
    card: &Path,
    library_root: &Path,
    clips: &[ScannedClip],
    progress: &mut dyn FnMut(ClearProgress),
    on_cleared: &mut dyn FnMut(&Cleared) -> io::Result<()>,
    cancel: &AtomicBool,
) -> Result<ClearReport> {
    clear_clips_with(lib, card, library_root, clips, &FsClearIo, progress, on_cleared, cancel)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn clear_clips_with(
    lib: &Mutex<Library>,
    card: &Path,
    library_root: &Path,
    clips: &[ScannedClip],
    io: &dyn ClearIo,
    progress: &mut dyn FnMut(ClearProgress),
    on_cleared: &mut dyn FnMut(&Cleared) -> io::Result<()>,
    cancel: &AtomicBool,
) -> Result<ClearReport> {
    let mut report = begin(card, library_root)?;
    if report.stopped.is_some() {
        return Ok(report);
    }
    let roots = CAMERA_DIRS.map(|d| card.join(d));
    for (i, clip) in clips.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            report.stopped = Some("cancelled".into());
            break;
        }
        progress(ClearProgress { file: i + 1, files: clips.len(), current: clip.original_name.clone() });
        let mut card_files = std::iter::once(&clip.path)
            .chain(clip.proxy.as_ref().map(|p| &p.0))
            .chain(clip.sidecar.as_ref().map(|s| &s.0))
            .chain(clip.thumb.as_ref());
        if let Some(f) = card_files.find(|f| !roots.iter().any(|r| is_under(f, r))) {
            report.stopped = Some(format!("{} is outside the card's camera folders", f.display()));
            break;
        }
        let verdict = match check_clip(lib, card, library_root, clip, io) {
            Ok(v) => v,
            Err(e) => {
                report.stopped = Some(format!("{} could not be checked: {e:#}", clip.original_name));
                break;
            }
        };
        if settle(verdict, &clip.path, card, io, on_cleared, &mut report) {
            break;
        }
    }
    Ok(report)
}

/// One clip's verdict: its files in removal order (thumbnail, sidecar, proxy, original), each
/// checked against its library copy, or why it stays.
fn check_clip(
    lib: &Mutex<Library>,
    card: &Path,
    library_root: &Path,
    clip: &ScannedClip,
    io: &dyn ClearIo,
) -> Result<Verdict> {
    let found = {
        // A thread that panicked holding the catalog leaves it in doubt: stop, don't panic.
        let lib = lib.lock().map_err(|_| anyhow!("the catalog can't be read: another task failed while using it"))?;
        // A clip timed by its file (a clear that stopped may have removed its sidecar) is found by
        // name and size: the content checks below stay the proof.
        match lib.find_video(&clip.original_name, clip.size, clip.match_ms())? {
            Some(id) => Some(lib.video(id)?),
            None => None,
        }
    };
    let Some(v) = found else { return Ok(Verdict::Keep("not in the library".into())) };
    // Every library copy must be another file, inside the library.
    let copies = std::iter::once(("library copy", &v.path))
        .chain(v.sidecar.as_ref().map(|p| ("sidecar's library copy", p)))
        .chain(v.proxy.as_ref().map(|p| ("proxy's library copy", p)));
    for (what, copy) in copies {
        if is_under(copy, card) {
            return Ok(Verdict::Keep(format!("its {what} is on the card")));
        }
        if !is_under(copy, library_root) {
            return Ok(Verdict::Keep(format!("its {what} is outside the library")));
        }
    }
    let mut files = Vec::new();
    if let Some(thumb) = &clip.thumb {
        // A read that panics keeps the clip, as in `same`.
        let read = std::thread::scope(|s| s.spawn(|| hash_all(io.read_card(thumb))).join().ok());
        let Some(read) = read else { return Ok(Verdict::Keep("its thumbnail could not be checked".into())) };
        let (hash, bytes) = match read {
            Ok(v) => v,
            Err(e) => return Ok(Verdict::CardUnreadable(e)),
        };
        // The thumbnail has no library copy: it is logged against the clip's original.
        files.push(Cleared { card_file: thumb.clone(), library_file: v.path.clone(), bytes, hash, no_copy: true });
    }
    for (what, on_card, in_library) in [
        ("sidecar", clip.sidecar.as_ref().map(|s| &s.0), v.sidecar.as_ref()),
        ("proxy", clip.proxy.as_ref().map(|p| &p.0), v.proxy.as_ref()),
    ] {
        let Some(on_card) = on_card else { continue };
        let Some(in_library) = in_library else {
            return Ok(Verdict::Keep(format!("its {what} was not imported")));
        };
        match same(io, on_card, in_library, None) {
            Same::Yes(c) => files.push(c),
            Same::No(why) => return Ok(Verdict::Keep(format!("its {what} {why}"))),
            Same::CardUnreadable(e) => return Ok(Verdict::CardUnreadable(e)),
        }
    }
    // Clips the import copied always have a recorded hash; 0 would mean none, so the reads decide.
    let recorded = Some(v.xxh64).filter(|h| *h != 0);
    match same(io, &clip.path, &v.path, recorded) {
        Same::Yes(c) => files.push(c),
        Same::No(why) => return Ok(Verdict::Keep(why)),
        Same::CardUnreadable(e) => return Ok(Verdict::CardUnreadable(e)),
    }
    Ok(Verdict::Clear(files))
}

/// What to do with one scanned photo or clip.
enum Verdict {
    /// Its files in removal order (a photo's companion first, a clip's original last), each checked.
    Clear(Vec<Cleared>),
    Keep(String),
    CardUnreadable(io::Error),
}

enum Same {
    Yes(Cleared),
    No(String),
    CardUnreadable(io::Error),
}

fn check(
    lib: &Mutex<Library>,
    card: &Path,
    library_root: &Path,
    photo: &ScannedPhoto,
    io: &dyn ClearIo,
) -> Result<Verdict> {
    let found = {
        // A thread that panicked holding the catalog leaves it in doubt: stop, don't panic.
        let lib = lib.lock().map_err(|_| anyhow!("the catalog can't be read: another task failed while using it"))?;
        match lib.find_photo(&photo.original_name, photo.size, Some(photo.captured_ms()))? {
            Some(id) => Some(lib.photo(id)?),
            None => None,
        }
    };
    let Some(in_library) = found else { return Ok(Verdict::Keep("not in the library".into())) };
    // The copy must be another file, inside the library: a catalog row pointing at the card file
    // itself, or outside the library, proves nothing.
    if is_under(&in_library.path, card) {
        return Ok(Verdict::Keep("its library copy is on the card".into()));
    }
    if !is_under(&in_library.path, library_root) {
        return Ok(Verdict::Keep("its library copy is outside the library".into()));
    }
    let mut files = Vec::new();
    if let Some(jpg) = &photo.companion {
        let ext = jpg.extension().and_then(|e| e.to_str()).unwrap_or("JPG");
        match same(io, jpg, &in_library.path.with_extension(ext), None) {
            Same::Yes(c) => files.push(c),
            Same::No(why) => return Ok(Verdict::Keep(format!("its {} {why}", ext.to_uppercase()))),
            Same::CardUnreadable(e) => return Ok(Verdict::CardUnreadable(e)),
        }
    }
    // Photos found on the NAS have no recorded hash (0): the two reads must still agree.
    let recorded = Some(in_library.xxh64).filter(|h| *h != 0);
    match same(io, &photo.path, &in_library.path, recorded) {
        Same::Yes(c) => files.push(c),
        Same::No(why) => return Ok(Verdict::Keep(why)),
        Same::CardUnreadable(e) => return Ok(Verdict::CardUnreadable(e)),
    }
    Ok(Verdict::Clear(files))
}

/// Reads `card_file` and `library_file` in full, at the same time, and compares them.
fn same(io: &dyn ClearIo, card_file: &Path, library_file: &Path, recorded: Option<u64>) -> Same {
    let meta = match std::fs::metadata(card_file) {
        Ok(m) => m,
        Err(e) => return Same::CardUnreadable(e),
    };
    if meta.permissions().readonly() {
        return Same::No("is protected in the camera".into());
    }
    if !library_file.is_file() {
        return Same::No(format!("is missing from the library ({})", library_file.display()));
    }
    // Anything short of proof that these are two files keeps the photo.
    match same_file(card_file, library_file) {
        Ok(false) => {}
        Ok(true) => return Same::No("is the same file as its library copy".into()),
        Err(e) => return Same::No(format!("could not be told apart from its library copy: {e}")),
    }
    // A copy on the card's own volume isn't a second copy, whatever its path says.
    match io.same_volume(card_file, library_file) {
        Ok(false) => {}
        Ok(true) => return Same::No("is on the same drive as its library copy".into()),
        Err(e) => return Same::No(format!("could not be told apart from its library copy: {e}")),
    }
    // A read that panics, on either side, keeps the photo.
    let (on_card, in_library) = std::thread::scope(|s| {
        let card = s.spawn(|| hash_all(io.read_card(card_file)));
        let library = s.spawn(|| hash_all(io.read_library(library_file)));
        (card.join().ok(), library.join().ok())
    });
    let (Some(on_card), Some(in_library)) = (on_card, in_library) else {
        return Same::No("could not be checked".into());
    };
    let (card_hash, card_len) = match on_card {
        Ok(v) => v,
        Err(e) => return Same::CardUnreadable(e),
    };
    let (library_hash, library_len) = match in_library {
        Ok(v) => v,
        Err(e) => return Same::No(format!("could not be read in the library: {e}")),
    };
    if (card_hash, card_len) != (library_hash, library_len) {
        return Same::No("differs from its copy in the library".into());
    }
    if recorded.is_some_and(|h| h != library_hash) {
        return Same::No("differs from the copy the import checked".into());
    }
    Same::Yes(Cleared {
        card_file: card_file.to_path_buf(),
        library_file: library_file.to_path_buf(),
        bytes: card_len,
        hash: card_hash,
        no_copy: false,
    })
}

/// Whether two paths are the same file on disk (a link, or one path through another).
fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    Ok(file_id(a)? == file_id(b)?)
}

/// The file's volume, and its index on that volume.
#[cfg(windows)]
fn file_id(p: &Path) -> io::Result<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let f = std::fs::File::open(p)?;
    // SAFETY: a plain-data struct, filled in by the call below.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is valid while `f` lives, and `info` is a valid out pointer.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle() as _, &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((u64::from(info.dwVolumeSerialNumber), index))
}

#[cfg(unix)]
fn file_id(p: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(p)?;
    Ok((m.dev(), m.ino()))
}

#[cfg(not(any(windows, unix)))]
fn file_id(_: &Path) -> io::Result<(u64, u64)> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

fn hash_all(reader: io::Result<Box<dyn Read + Send>>) -> io::Result<(u64, u64)> {
    let mut buf = vec![0u8; CHUNK];
    hash_reader(&mut *reader?, &mut buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copy::FsIo;
    use crate::import::run_import;
    use crate::scan::scan_card;
    use crate::testkit;
    use pickadee_library::NewPhoto;
    use std::sync::atomic::AtomicUsize;

    struct Imported {
        _dir: tempfile::TempDir,
        card: PathBuf,
        root: PathBuf,
        lib: Mutex<Library>,
    }

    /// The A6700 test card, imported into an empty library.
    fn imported() -> Imported {
        let dir = tempfile::tempdir().unwrap();
        let card = dir.path().join("card");
        let root = dir.path().join("lib");
        std::fs::create_dir_all(&root).unwrap();
        testkit::sony_card(&card);
        let lib = Mutex::new(Library::open_in_memory().unwrap());
        let scanned = scan_card(&card).unwrap();
        let r = run_import(&lib, &root, &scanned, &[], &FsIo, &mut |_| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(r.imported, 7);
        Imported { _dir: dir, card, root, lib }
    }

    fn clear_with(t: &Imported, io: &dyn ClearIo) -> (Result<ClearReport>, Vec<Cleared>) {
        let scanned = scan_card(&t.card).unwrap();
        let mut log = Vec::new();
        let r = clear_card_with(
            &t.lib,
            &t.card,
            &t.root,
            &scanned,
            io,
            &mut |_| {},
            &mut |c| {
                log.push(c.clone());
                Ok(())
            },
            &AtomicBool::new(false),
        );
        (r, log)
    }

    /// The library copy of the card photo named `name`.
    fn library_copy(t: &Imported, name: &str) -> PathBuf {
        let card_file = t.card.join("DCIM/100MSDCF").join(name);
        let scanned = scan_card(&t.card).unwrap();
        let p = scanned.iter().find(|p| p.path == card_file).unwrap();
        let lib = t.lib.lock().unwrap();
        let id = lib.find_photo(&p.original_name, p.size, Some(p.captured_ms())).unwrap().unwrap();
        lib.photo(id).unwrap().path
    }

    fn on_card(t: &Imported, rel: &str) -> bool {
        t.card.join(rel).exists()
    }

    /// The real file access, except that the test card and library, both in one temp folder,
    /// count as different volumes, as a card and the NAS do.
    struct Fs;

    impl ClearIo for Fs {
        fn read_card(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            FsClearIo.read_card(p)
        }
        fn read_library(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            FsClearIo.read_library(p)
        }
        fn delete(&self, p: &Path) -> io::Result<()> {
            FsClearIo.delete(p)
        }
        fn same_volume(&self, _: &Path, _: &Path) -> io::Result<bool> {
            Ok(false)
        }
    }

    /// Files under `dir`, recursively.
    fn files_under(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| if e.path().is_dir() { files_under(&e.path()) } else { 1 })
            .sum()
    }

    #[test]
    fn a_failed_log_write_stops_the_clear() {
        let t = imported();
        let scanned = scan_card(&t.card).unwrap();
        let before = files_under(&t.card.join("DCIM"));
        let mut attempts = 0;
        let r = clear_card_with(
            &t.lib,
            &t.card,
            &t.root,
            &scanned,
            &Fs,
            &mut |_| {},
            &mut |_| {
                attempts += 1;
                Err(io::Error::other("disk full"))
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(attempts, 1, "nothing is removed after the first file that couldn't be logged");
        let stopped = r.stopped.unwrap();
        assert!(stopped.contains("was removed but couldn't be logged: disk full"), "{stopped}");
        assert_eq!(files_under(&t.card.join("DCIM")), before - 1, "exactly one file left the card");
    }

    #[test]
    fn a_poisoned_catalog_stops_the_clear() {
        let t = imported();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _held = t.lib.lock().unwrap();
            panic!("a thread dies holding the catalog");
        }));
        assert!(t.lib.is_poisoned());
        let (r, log) = clear_with(&t, &Fs);
        let r = r.unwrap();
        assert_eq!(r.cleared, 0);
        assert!(log.is_empty());
        assert!(r.stopped.as_deref().is_some_and(|s| s.contains("the catalog can't be read")), "{:?}", r.stopped);
        assert_eq!(scan_card(&t.card).unwrap().len(), 7, "nothing was touched");
    }

    /// Reads that panic, on the card or in the library.
    struct Panics {
        on_card: bool,
    }

    impl ClearIo for Panics {
        fn read_card(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            if self.on_card {
                panic!("card read panics");
            }
            FsClearIo.read_card(p)
        }
        fn read_library(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            if !self.on_card {
                panic!("library read panics");
            }
            FsClearIo.read_library(p)
        }
        fn delete(&self, p: &Path) -> io::Result<()> {
            FsClearIo.delete(p)
        }
        fn same_volume(&self, _: &Path, _: &Path) -> io::Result<bool> {
            Ok(false)
        }
    }

    #[test]
    fn a_read_that_panics_keeps_the_photo() {
        for on_card in [true, false] {
            let t = imported();
            let (r, log) = clear_with(&t, &Panics { on_card });
            let r = r.unwrap();
            assert_eq!((r.cleared, r.kept.len(), log.len()), (0, 7, 0), "panic on the card: {on_card}");
            assert_eq!(kept_reason(&r, "DSC03933.ARW"), "could not be checked");
            assert_eq!(scan_card(&t.card).unwrap().len(), 7);
        }
    }

    /// The library copies are on the card's own volume (a junction, a mount point, a subst drive).
    struct OneVolume;

    impl ClearIo for OneVolume {
        fn read_card(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            FsClearIo.read_card(p)
        }
        fn read_library(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            FsClearIo.read_library(p)
        }
        fn delete(&self, p: &Path) -> io::Result<()> {
            FsClearIo.delete(p)
        }
        fn same_volume(&self, _: &Path, _: &Path) -> io::Result<bool> {
            Ok(true)
        }
    }

    #[test]
    fn a_library_copy_on_the_cards_volume_keeps_the_photo() {
        let t = imported();
        let (r, log) = clear_with(&t, &OneVolume);
        let r = r.unwrap();
        assert_eq!((r.cleared, r.kept.len(), log.len()), (0, 7, 0));
        assert_eq!(kept_reason(&r, "DSC03933.ARW"), "is on the same drive as its library copy");
        assert_eq!(kept_reason(&r, "DSC03960.ARW"), "its JPG is on the same drive as its library copy");
        assert_eq!(scan_card(&t.card).unwrap().len(), 7);
    }

    #[test]
    fn the_real_check_sees_one_volume_in_one_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"y").unwrap();
        assert!(FsClearIo.same_volume(&a, &b).unwrap());
        assert!(FsClearIo.same_volume(&a, &dir.path().join("missing")).is_err());
    }

    #[test]
    fn clears_every_checked_photo_and_nothing_else() {
        let t = imported();
        let (r, log) = clear_with(&t, &Fs);
        let r = r.unwrap();
        assert_eq!((r.cleared, r.kept.len(), r.stopped.as_deref()), (7, 0, None));
        assert_eq!(log.len(), 8, "seven photos and one companion JPG");
        for name in ["DSC03933.ARW", "DSC03950.ARW", "DSC03960.ARW", "DSC03960.JPG", "DSC03961.JPG"] {
            assert!(!on_card(&t, &format!("DCIM/100MSDCF/{name}")), "{name} is cleared");
        }
        assert!(on_card(&t, "DCIM/100MSDCF/DSC03970.WAV"), "Pickadee doesn't import voice memos");
        assert!(on_card(&t, "PRIVATE/M4ROOT/CLIP/C0376.MP4"), "videos stay");
        assert!(on_card(&t, "PRIVATE/DATABASE/DATABASE.BIN"), "the camera's database stays");
        assert!(log.iter().all(|c| c.library_file.exists()), "every library copy is still there");
    }

    #[test]
    fn photos_an_import_skips_as_already_there_are_cleared_too() {
        let t = imported();
        let scanned = scan_card(&t.card).unwrap();
        let again = run_import(&t.lib, &t.root, &scanned, &[], &FsIo, &mut |_| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!((again.imported, again.skipped), (0, 7));
        let r = clear_with(&t, &Fs).0.unwrap();
        assert_eq!((r.cleared, r.kept.len()), (7, 0));
    }

    #[test]
    fn a_photo_outside_the_cards_dcim_folder_stays() {
        let t = imported();
        let raw = std::fs::read(t.card.join("DCIM/100MSDCF/DSC03933.ARW")).unwrap();
        testkit::write(&t.card, "BACKUP/DSC03933.ARW", &raw);
        assert_eq!(clear_with(&t, &Fs).0.unwrap().cleared, 7);
        assert!(on_card(&t, "BACKUP/DSC03933.ARW"));
    }

    #[test]
    fn a_library_copy_that_differs_keeps_the_photo() {
        let t = imported();
        let copy = library_copy(&t, "DSC03950.ARW");
        let mut bytes = std::fs::read(&copy).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        std::fs::write(&copy, &bytes).unwrap();
        let r = clear_with(&t, &Fs).0.unwrap();
        assert_eq!(r.cleared, 6);
        assert!(on_card(&t, "DCIM/100MSDCF/DSC03950.ARW"));
        assert_eq!(r.kept[0].1, "differs from its copy in the library");
    }

    #[test]
    fn a_missing_library_copy_keeps_the_photo() {
        let t = imported();
        let copy = library_copy(&t, "DSC03933.ARW");
        // Moved out of Pickadee's sight, as a user might in Explorer.
        std::fs::copy(&copy, copy.with_extension("moved")).unwrap();
        std::fs::remove_file(&copy).unwrap();
        let r = clear_with(&t, &Fs).0.unwrap();
        assert_eq!(r.cleared, 6);
        assert!(on_card(&t, "DCIM/100MSDCF/DSC03933.ARW"));
        assert!(r.kept[0].1.starts_with("is missing from the library"));
    }

    #[test]
    fn a_photo_shot_after_the_import_stays() {
        let t = imported();
        testkit::write(
            &t.card,
            "DCIM/100MSDCF/DSC03980.ARW",
            &testkit::synth_raw("2026:05:25 07:00:00", "000", 600, 3100),
        );
        let r = clear_with(&t, &Fs).0.unwrap();
        assert_eq!(r.cleared, 7);
        assert!(on_card(&t, "DCIM/100MSDCF/DSC03980.ARW"));
        assert_eq!(r.kept, vec![(t.card.join("DCIM/100MSDCF/DSC03980.ARW"), "not in the library".to_string())]);
    }

    #[test]
    fn a_card_file_that_changed_stays() {
        let t = imported();
        let file = t.card.join("DCIM/100MSDCF/DSC03934.ARW");
        let mut bytes = std::fs::read(&file).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        std::fs::write(&file, &bytes).unwrap();
        let r = clear_with(&t, &Fs).0.unwrap();
        assert_eq!(r.cleared, 6);
        assert!(file.exists());
        assert_eq!(r.kept[0].1, "differs from its copy in the library");
    }

    #[test]
    fn a_protected_photo_stays() {
        let t = imported();
        let file = t.card.join("DCIM/100MSDCF/DSC03935.ARW");
        let mut perms = std::fs::metadata(&file).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&file, perms.clone()).unwrap();
        let r = clear_with(&t, &Fs).0.unwrap();
        assert_eq!(r.cleared, 6);
        assert!(file.exists());
        assert_eq!(r.kept[0].1, "is protected in the camera");
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(&file, perms).unwrap();
    }

    #[test]
    fn a_companion_that_differs_keeps_the_raw_too() {
        let t = imported();
        let jpg = library_copy(&t, "DSC03960.ARW").with_extension("JPG");
        let mut bytes = std::fs::read(&jpg).unwrap();
        bytes[2] ^= 0xFF;
        std::fs::write(&jpg, &bytes).unwrap();
        let r = clear_with(&t, &Fs).0.unwrap();
        assert_eq!(r.cleared, 6);
        assert!(on_card(&t, "DCIM/100MSDCF/DSC03960.ARW"));
        assert!(on_card(&t, "DCIM/100MSDCF/DSC03960.JPG"));
        assert_eq!(r.kept[0].1, "its JPG differs from its copy in the library");
    }

    /// Reads go through until `fail_after` card reads, then the card is gone.
    struct Pulled {
        reads: AtomicUsize,
        fail_after: usize,
    }

    impl ClearIo for Pulled {
        fn read_card(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            if self.reads.fetch_add(1, Ordering::SeqCst) >= self.fail_after {
                return Err(io::Error::new(io::ErrorKind::NotFound, "device removed"));
            }
            FsClearIo.read_card(p)
        }
        fn read_library(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            FsClearIo.read_library(p)
        }
        fn delete(&self, p: &Path) -> io::Result<()> {
            FsClearIo.delete(p)
        }
        fn present(&self, _card: &Path) -> bool {
            self.reads.load(Ordering::SeqCst) <= self.fail_after
        }
        fn same_volume(&self, _: &Path, _: &Path) -> io::Result<bool> {
            Ok(false)
        }
    }

    #[test]
    fn a_card_pulled_mid_clear_stops_it() {
        let t = imported();
        let io = Pulled { reads: AtomicUsize::new(0), fail_after: 2 };
        let r = clear_with(&t, &io).0.unwrap();
        assert_eq!(r.cleared, 2);
        assert!(r.stopped.as_deref().is_some_and(|s| s.starts_with("the card was removed")));
        assert_eq!(scan_card(&t.card).unwrap().len(), 5, "the five photos not reached are still there");
    }

    #[test]
    fn a_volume_holding_the_library_is_refused() {
        let t = imported();
        let scanned = scan_card(&t.card).unwrap();
        let inside = clear_card_with(
            &t.lib,
            &t.card,
            &t.card.join("events"),
            &scanned,
            &Fs,
            &mut |_| {},
            &mut |_| Ok(()),
            &AtomicBool::new(false),
        );
        assert!(inside.is_err());
        assert_eq!(scan_card(&t.card).unwrap().len(), 7, "nothing was touched");
    }

    #[test]
    fn cancelling_stops_before_the_next_photo() {
        let t = imported();
        let scanned = scan_card(&t.card).unwrap();
        let cancel = AtomicBool::new(false);
        let mut seen = 0;
        let r = clear_card_with(
            &t.lib,
            &t.card,
            &t.root,
            &scanned,
            &Fs,
            &mut |p| {
                seen = p.file;
                if p.file == 3 {
                    cancel.store(true, Ordering::SeqCst);
                }
            },
            &mut |_| Ok(()),
            &cancel,
        )
        .unwrap();
        assert_eq!((r.cleared, r.stopped.as_deref(), seen), (3, Some("cancelled"), 3));
    }

    /// The test card with nothing imported: tests register their own catalog rows.
    fn lone() -> Imported {
        let dir = tempfile::tempdir().unwrap();
        let card = dir.path().join("card");
        let root = dir.path().join("lib");
        std::fs::create_dir_all(&root).unwrap();
        testkit::sony_card(&card);
        Imported { _dir: dir, card, root, lib: Mutex::new(Library::open_in_memory().unwrap()) }
    }

    /// Registers the card photo `name` in the catalog with `library_file` as its copy.
    fn register(t: &Imported, name: &str, library_file: &Path, xxh64: u64) {
        let card_file = t.card.join("DCIM/100MSDCF").join(name);
        let scanned = scan_card(&t.card).unwrap();
        let p = scanned.iter().find(|p| p.path == card_file).unwrap();
        let lib = t.lib.lock().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("test", &t.root, day, day).unwrap();
        let mut n = NewPhoto::new(event, library_file.to_path_buf(), &p.original_name, p.size, xxh64);
        n.captured_ms = Some(p.captured_ms());
        lib.add_photo(&n).unwrap();
    }

    fn kept_reason(r: &ClearReport, name: &str) -> String {
        r.kept.iter().find(|(p, _)| p.file_name().unwrap() == name).unwrap().1.clone()
    }

    #[test]
    fn a_catalog_row_pointing_at_the_card_file_stays() {
        let t = lone();
        let file = t.card.join("DCIM/100MSDCF/DSC03933.ARW");
        register(&t, "DSC03933.ARW", &file, 0);
        let r = clear_with(&t, &Fs).0.unwrap();
        assert_eq!(r.cleared, 0);
        assert!(file.exists());
        assert_eq!(kept_reason(&r, "DSC03933.ARW"), "its library copy is on the card");
    }

    #[test]
    fn a_hard_link_to_the_card_file_is_not_a_copy() {
        let t = lone();
        let file = t.card.join("DCIM/100MSDCF/DSC03933.ARW");
        let link = t.root.join("DSC03933.ARW");
        if std::fs::hard_link(&file, &link).is_err() {
            return; // a file system without hard links
        }
        register(&t, "DSC03933.ARW", &link, 0);
        let r = clear_with(&t, &Fs).0.unwrap();
        assert_eq!(r.cleared, 0);
        assert!(file.exists());
        assert_eq!(kept_reason(&r, "DSC03933.ARW"), "is the same file as its library copy");
    }

    #[test]
    fn same_file_tells_a_link_from_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (dir.path().join("a"), dir.path().join("b"), dir.path().join("c"));
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();
        assert!(same_file(&a, &a).unwrap());
        assert!(!same_file(&a, &b).unwrap());
        assert!(same_file(&a, &c).is_err());
        if std::fs::hard_link(&a, &c).is_ok() {
            assert!(same_file(&a, &c).unwrap());
        }
    }

    #[test]
    fn a_library_copy_outside_the_library_stays() {
        let t = imported();
        let other = t.card.parent().unwrap().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let scanned = scan_card(&t.card).unwrap();
        let r = clear_card_with(
            &t.lib,
            &t.card,
            &other,
            &scanned,
            &Fs,
            &mut |_| {},
            &mut |_| Ok(()),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((r.cleared, r.kept.len()), (0, 7));
        assert!(r.kept.iter().all(|(_, why)| why == "its library copy is outside the library"));
        assert_eq!(scan_card(&t.card).unwrap().len(), 7);
    }

    #[test]
    fn a_card_inside_the_library_is_refused() {
        let t = imported();
        let scanned = scan_card(&t.card).unwrap();
        let r = clear_card_with(
            &t.lib,
            &t.card,
            t.card.parent().unwrap(),
            &scanned,
            &Fs,
            &mut |_| {},
            &mut |_| Ok(()),
            &AtomicBool::new(false),
        );
        assert!(r.is_err());
        assert_eq!(scan_card(&t.card).unwrap().len(), 7, "nothing was touched");
    }

    #[test]
    fn an_unreachable_library_deletes_nothing() {
        let t = imported();
        let scanned = scan_card(&t.card).unwrap();
        let missing = t.card.parent().unwrap().join("not-mounted");
        let r = clear_card_with(
            &t.lib,
            &t.card,
            &missing,
            &scanned,
            &Fs,
            &mut |_| {},
            &mut |_| Ok(()),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((r.cleared, r.stopped.as_deref()), (0, Some("the library can't be reached")));
        assert_eq!(scan_card(&t.card).unwrap().len(), 7);
    }

    #[test]
    fn a_hash_the_import_did_not_record_keeps_the_photo() {
        let t = lone();
        let file = t.card.join("DCIM/100MSDCF/DSC03933.ARW");
        let copy = t.root.join("DSC03933.ARW");
        std::fs::copy(&file, &copy).unwrap();
        register(&t, "DSC03933.ARW", &copy, 1);
        let r = clear_with(&t, &Fs).0.unwrap();
        assert_eq!(r.cleared, 0);
        assert!(file.exists());
        assert_eq!(kept_reason(&r, "DSC03933.ARW"), "differs from the copy the import checked");
    }

    /// Deletes everything, except that one file name fails.
    struct FailsOn(&'static str);

    impl ClearIo for FailsOn {
        fn read_card(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            FsClearIo.read_card(p)
        }
        fn read_library(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            FsClearIo.read_library(p)
        }
        fn delete(&self, p: &Path) -> io::Result<()> {
            if p.file_name().is_some_and(|n| n == self.0) {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "refused"));
            }
            FsClearIo.delete(p)
        }
        fn same_volume(&self, _: &Path, _: &Path) -> io::Result<bool> {
            Ok(false)
        }
    }

    #[test]
    fn a_raw_that_cannot_be_removed_stays_after_its_jpg_went() {
        let t = imported();
        let (r, log) = clear_with(&t, &FailsOn("DSC03960.ARW"));
        let r = r.unwrap();
        assert_eq!(r.cleared, 6);
        assert!(on_card(&t, "DCIM/100MSDCF/DSC03960.ARW"));
        assert!(!on_card(&t, "DCIM/100MSDCF/DSC03960.JPG"));
        assert!(log.iter().any(|c| c.card_file.ends_with("DSC03960.JPG")));
        assert!(!log.iter().any(|c| c.card_file.ends_with("DSC03960.ARW")));
        assert!(kept_reason(&r, "DSC03960.ARW").starts_with("could not be removed"));
    }

    #[test]
    fn a_jpg_that_cannot_be_removed_leaves_the_raw_alone() {
        let t = imported();
        let (r, log) = clear_with(&t, &FailsOn("DSC03960.JPG"));
        let r = r.unwrap();
        assert_eq!(r.cleared, 6);
        assert!(on_card(&t, "DCIM/100MSDCF/DSC03960.ARW"));
        assert!(on_card(&t, "DCIM/100MSDCF/DSC03960.JPG"));
        assert!(!log.iter().any(|c| c.card_file.to_string_lossy().contains("DSC03960")));
        assert!(kept_reason(&r, "DSC03960.JPG").starts_with("could not be removed"));
    }

    /// The A6700 test card with its clips, imported (photos and clips) into an empty library.
    fn imported_with_clips() -> Imported {
        let dir = tempfile::tempdir().unwrap();
        let card = dir.path().join("card");
        let root = dir.path().join("lib");
        std::fs::create_dir_all(&root).unwrap();
        testkit::sony_card_with_clips(&card);
        let lib = Mutex::new(Library::open_in_memory().unwrap());
        let contents = crate::import::CardContents {
            photos: scan_card(&card).unwrap(),
            clips: crate::clips::scan_clips(&card).unwrap(),
            device: crate::device::Device::Camera,
        };
        let r = crate::import::run_card_import(
            &lib,
            &root,
            &contents,
            &[],
            &FsIo,
            &mut |_| {},
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(r.videos_imported, 4);
        Imported { _dir: dir, card, root, lib }
    }

    fn clear_clips_on(t: &Imported, io: &dyn ClearIo) -> (ClearReport, Vec<Cleared>) {
        let clips = crate::clips::scan_clips(&t.card).unwrap();
        let mut log = Vec::new();
        let r = clear_clips_with(
            &t.lib,
            &t.card,
            &t.root,
            &clips,
            io,
            &mut |_| {},
            &mut |c| {
                log.push(c.clone());
                Ok(())
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        (r, log)
    }

    fn clear_clips_now(t: &Imported) -> (ClearReport, Vec<Cleared>) {
        clear_clips_on(t, &Fs)
    }

    /// The catalog's row of the clip named `name`, in any event.
    fn video_named(t: &Imported, name: &str) -> pickadee_library::Video {
        let lib = t.lib.lock().unwrap();
        lib.events().unwrap().iter().flat_map(|e| lib.videos(e.id).unwrap()).find(|v| v.original_name == name).unwrap()
    }

    const C0397_ON_CARD: [&str; 4] = ["CLIP/C0397.MP4", "CLIP/C0397M01.XML", "SUB/C0397S03.MP4", "THMBNL/C0397T01.JPG"];

    fn c0397_all_on_card(t: &Imported) -> bool {
        C0397_ON_CARD.iter().all(|f| on_card(t, &format!("PRIVATE/M4ROOT/{f}")))
    }

    #[test]
    fn a_checked_clip_leaves_with_its_files_the_original_last() {
        let t = imported_with_clips();
        let (r, log) = clear_clips_now(&t);
        assert_eq!(r.cleared, 4, "{r:?}");
        assert!(r.kept.is_empty() && r.stopped.is_none(), "{r:?}");
        for gone in C0397_ON_CARD.iter().chain(&[
            "CLIP/C0398.MP4",
            "CLIP/C0398M01.XML",
            "THMBNL/C0398T01.JPG",
            "CLIP/C0376.MP4",
        ]) {
            assert!(!on_card(&t, &format!("PRIVATE/M4ROOT/{gone}")), "{gone} is cleared");
        }
        assert!(!on_card(&t, "DCIM/100MSDCF/MAH00012.MOV"));
        assert!(on_card(&t, "PRIVATE/M4ROOT/MEDIAPRO.XML"), "the camera's clip list stays");
        assert!(
            on_card(&t, "DCIM/100MSDCF/GL010001.LRV") && on_card(&t, "DCIM/100MSDCF/GX010001.THM"),
            "not clips: they stay"
        );
        assert!(on_card(&t, "PRIVATE/DATABASE/DATABASE.BIN"));
        assert_eq!(scan_card(&t.card).unwrap().len(), 7, "the photos are not this clear's");
        let order: Vec<String> = log
            .iter()
            .filter(|c| c.card_file.to_string_lossy().contains("C0397"))
            .map(|c| c.card_file.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(order, ["C0397T01.JPG", "C0397M01.XML", "C0397S03.MP4", "C0397.MP4"]);
        assert_eq!(log.len(), 4 + 3 + 1 + 1, "C0397's four files, C0398's three, C0376 and MAH00012");
        assert!(log.iter().all(|c| c.library_file.exists()), "every library copy is still there");
        assert!(
            log.iter().all(|c| c.no_copy == c.card_file.to_string_lossy().contains("THMBNL")),
            "only a thumbnail has no library copy"
        );
    }

    /// Clears the clips with C0397's proxy failing to go: its thumbnail and sidecar are gone, its
    /// proxy and original stay, and the other clips are cleared.
    fn cleared_but_c0397s_proxy(t: &Imported) {
        let (r, _) = clear_clips_on(t, &FailsOn("C0397S03.MP4"));
        assert_eq!(r.cleared, 3);
        assert!(kept_reason(&r, "C0397S03.MP4").starts_with("could not be removed"));
        let m4 = |f: &str| on_card(t, &format!("PRIVATE/M4ROOT/{f}"));
        assert!(!m4("THMBNL/C0397T01.JPG") && !m4("CLIP/C0397M01.XML"));
        assert!(m4("SUB/C0397S03.MP4") && m4("CLIP/C0397.MP4"));
    }

    #[test]
    fn a_clip_whose_sidecar_went_in_a_stopped_clear_is_cleared_next_time() {
        let t = imported_with_clips();
        cleared_but_c0397s_proxy(&t);
        let clips = crate::clips::scan_clips(&t.card).unwrap();
        assert!(clips.len() == 1 && clips[0].time_from_file, "C0397 is now timed by its file");
        let (r, log) = clear_clips_now(&t);
        assert_eq!((r.cleared, r.kept.len(), r.stopped.as_deref()), (1, 0, None), "{r:?}");
        assert_eq!(log.len(), 2, "its proxy, then its original");
        assert!(!on_card(&t, "PRIVATE/M4ROOT/SUB/C0397S03.MP4") && !on_card(&t, "PRIVATE/M4ROOT/CLIP/C0397.MP4"));
    }

    #[test]
    fn a_clip_whose_sidecar_went_in_a_stopped_clear_is_not_imported_again() {
        let t = imported_with_clips();
        cleared_but_c0397s_proxy(&t);
        let contents = crate::import::CardContents {
            photos: scan_card(&t.card).unwrap(),
            clips: crate::clips::scan_clips(&t.card).unwrap(),
            device: crate::device::Device::Camera,
        };
        let r = crate::import::run_card_import(
            &t.lib,
            &t.root,
            &contents,
            &[],
            &FsIo,
            &mut |_| {},
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((r.videos_imported, r.videos_skipped), (0, 1));
        let lib = t.lib.lock().unwrap();
        let rows: usize = lib.events().unwrap().iter().map(|e| lib.videos(e.id).unwrap().len()).sum();
        assert_eq!(rows, 4, "no second row for C0397");
    }

    #[test]
    fn cancelling_stops_before_the_next_clip() {
        let t = imported_with_clips();
        let clips = crate::clips::scan_clips(&t.card).unwrap();
        let cancel = AtomicBool::new(false);
        let r = clear_clips_with(
            &t.lib,
            &t.card,
            &t.root,
            &clips,
            &Fs,
            &mut |p| {
                if p.file == 1 {
                    cancel.store(true, Ordering::SeqCst);
                }
            },
            &mut |_| Ok(()),
            &cancel,
        )
        .unwrap();
        assert_eq!((r.cleared, r.stopped.as_deref()), (1, Some("cancelled")));
        assert_eq!(crate::clips::scan_clips(&t.card).unwrap().len(), 3, "the clips not reached stay");
    }

    #[test]
    fn a_card_is_present_while_any_camera_folder_is() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!Fs.present(dir.path()), "an empty volume");
        for folder in ["DCIM", "PRIVATE", "M4ROOT"] {
            let card = dir.path().join(folder.to_lowercase());
            std::fs::create_dir_all(card.join(folder)).unwrap();
            assert!(Fs.present(&card), "a card with only {folder}");
        }
    }

    #[test]
    fn a_clip_that_no_longer_matches_the_hash_its_import_recorded_stays() {
        let t = imported_with_clips();
        // Both files change alike, so only the recorded hash can tell.
        for file in [t.card.join("PRIVATE/M4ROOT/CLIP/C0397.MP4"), video_named(&t, "C0397.MP4").path] {
            let mut bytes = std::fs::read(&file).unwrap();
            *bytes.last_mut().unwrap() ^= 0xFF;
            std::fs::write(&file, &bytes).unwrap();
        }
        let (r, _) = clear_clips_now(&t);
        assert_eq!(r.cleared, 3);
        assert!(c0397_all_on_card(&t));
        assert_eq!(kept_reason(&r, "C0397.MP4"), "differs from the copy the import checked");
    }

    #[test]
    fn a_proxy_that_differs_keeps_the_whole_clip() {
        let t = imported_with_clips();
        let v = video_named(&t, "C0397.MP4");
        std::fs::write(v.proxy.as_ref().unwrap(), vec![1u8; 400]).unwrap();
        let (r, log) = clear_clips_now(&t);
        assert_eq!(r.cleared, 3);
        let (_, why) = r.kept.iter().find(|(p, _)| p.ends_with("C0397.MP4")).unwrap();
        assert_eq!(why, "its proxy differs from its copy in the library");
        assert!(c0397_all_on_card(&t), "every file of C0397 stays");
        assert!(!log.iter().any(|c| c.card_file.to_string_lossy().contains("C0397")));
    }

    #[test]
    fn a_sidecar_missing_from_the_library_keeps_the_whole_clip() {
        let t = imported_with_clips();
        let v = video_named(&t, "C0397.MP4");
        std::fs::remove_file(v.sidecar.as_ref().unwrap()).unwrap();
        let (r, _) = clear_clips_now(&t);
        assert_eq!(r.cleared, 3);
        let (_, why) = r.kept.iter().find(|(p, _)| p.ends_with("C0397.MP4")).unwrap();
        assert!(why.starts_with("its sidecar is missing from the library"), "{why}");
        assert!(c0397_all_on_card(&t));
    }

    #[test]
    fn an_original_that_differs_keeps_its_thumbnail_sidecar_and_proxy() {
        let t = imported_with_clips();
        let v = video_named(&t, "C0397.MP4");
        std::fs::write(&v.path, vec![6u8; 4000]).unwrap();
        let (r, _) = clear_clips_now(&t);
        assert_eq!(r.cleared, 3);
        let (_, why) = r.kept.iter().find(|(p, _)| p.ends_with("C0397.MP4")).unwrap();
        assert_eq!(why, "differs from its copy in the library");
        assert!(c0397_all_on_card(&t));
    }

    #[test]
    fn a_protected_clip_stays() {
        let t = imported_with_clips();
        let file = t.card.join("PRIVATE/M4ROOT/CLIP/C0397.MP4");
        let mut perms = std::fs::metadata(&file).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&file, perms.clone()).unwrap();
        let (r, _) = clear_clips_now(&t);
        assert_eq!(r.cleared, 3);
        let (_, why) = r.kept.iter().find(|(p, _)| p.ends_with("C0397.MP4")).unwrap();
        assert_eq!(why, "is protected in the camera");
        assert!(c0397_all_on_card(&t));
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(&file, perms).unwrap();
    }

    #[test]
    fn a_thumbnail_that_cannot_be_removed_leaves_the_rest_of_the_clip() {
        let t = imported_with_clips();
        let (r, log) = clear_clips_on(&t, &FailsOn("C0397T01.JPG"));
        assert_eq!(r.cleared, 3);
        assert!(kept_reason(&r, "C0397T01.JPG").starts_with("could not be removed"));
        assert!(c0397_all_on_card(&t));
        assert!(!log.iter().any(|c| c.card_file.to_string_lossy().contains("C0397")));
    }

    #[test]
    fn a_library_copy_on_the_cards_volume_keeps_the_clips() {
        let t = imported_with_clips();
        let (r, log) = clear_clips_on(&t, &OneVolume);
        assert_eq!((r.cleared, r.kept.len(), log.len()), (0, 4, 0));
        assert!(c0397_all_on_card(&t));
    }

    #[test]
    fn a_clip_the_library_doesnt_have_stays() {
        let t = imported();
        let (r, log) = clear_clips_now(&t);
        assert_eq!(r.cleared, 0);
        assert!(log.is_empty());
        assert!(r.kept.iter().any(|(p, why)| p.ends_with("C0376.MP4") && why == "not in the library"));
        assert!(on_card(&t, "PRIVATE/M4ROOT/CLIP/C0376.MP4"));
    }

    #[test]
    fn clips_on_a_volume_holding_the_library_are_refused() {
        let t = imported_with_clips();
        let clips = crate::clips::scan_clips(&t.card).unwrap();
        let r = clear_clips_with(
            &t.lib,
            &t.card,
            &t.card.join("events"),
            &clips,
            &Fs,
            &mut |_| {},
            &mut |_| Ok(()),
            &AtomicBool::new(false),
        );
        assert!(r.is_err());
        assert!(c0397_all_on_card(&t), "nothing was touched");
    }

    #[test]
    fn a_failed_log_write_stops_the_clip_clear() {
        let t = imported_with_clips();
        let clips = crate::clips::scan_clips(&t.card).unwrap();
        let mut attempts = 0;
        let r = clear_clips_with(
            &t.lib,
            &t.card,
            &t.root,
            &clips,
            &Fs,
            &mut |_| {},
            &mut |_| {
                attempts += 1;
                Err(io::Error::other("disk full"))
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(attempts, 1, "nothing is removed after the first file that couldn't be logged");
        assert!(r.stopped.unwrap().contains("was removed but couldn't be logged: disk full"));
        assert_eq!(crate::clips::scan_clips(&t.card).unwrap().len(), 4, "every clip's original is still there");
    }
}
