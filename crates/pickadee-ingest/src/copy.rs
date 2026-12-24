//! Verified copy (spec §6.4), ported from Bursty: stream into `<final>.part` hashing as we go, fsync,
//! read back past the cache, compare, then move into place without ever replacing a file. One retry on
//! mismatch. The only files this module removes are its own `.part` files.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use xxhash_rust::xxh64::Xxh64;

use crate::speed::Timing;

pub const CHUNK: usize = 8 << 20;

pub trait WriteSync: Write + Send {
    fn sync(&mut self) -> io::Result<()>;
}

impl WriteSync for File {
    fn sync(&mut self) -> io::Result<()> {
        self.sync_all()
    }
}

/// File access used by the copier; tests swap in a fault-injecting one.
pub trait CopyIo: Send + Sync {
    fn open_src(&self, p: &Path) -> io::Result<Box<dyn Read + Send>>;
    fn create_part(&self, p: &Path) -> io::Result<Box<dyn WriteSync>>;
    fn read_back(&self, p: &Path) -> io::Result<Box<dyn Read + Send>>;
}

pub struct FsIo;

impl CopyIo for FsIo {
    fn open_src(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
        Ok(Box::new(File::open(p)?))
    }

    fn create_part(&self, p: &Path) -> io::Result<Box<dyn WriteSync>> {
        Ok(Box::new(OpenOptions::new().write(true).create(true).truncate(true).open(p)?))
    }

    fn read_back(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
        uncached::open(p)
    }
}

pub struct CopyRequest<'a> {
    pub src: &'a Path,
    pub dest: &'a Path,
    /// Known hash of the source (NAS sync from the local copy): a mismatch means the source changed.
    pub expect_src_hash: Option<u64>,
    pub mtime: Option<SystemTime>,
    /// Where to go when a different file holds the path given: the next path to try, or None to
    /// fail with `CopyError::Taken`. The file's name is the camera's, so it is another folder.
    pub next: &'a dyn Fn(&Path) -> Option<PathBuf>,
}

/// A `CopyRequest::next` with nowhere else to go.
pub fn nowhere_else(_: &Path) -> Option<PathBuf> {
    None
}

#[derive(Debug, Clone, PartialEq)]
pub struct Copied {
    pub hash: u64,
    pub final_path: PathBuf,
    pub bytes: u64,
    /// The destination already held identical content.
    pub deduped: bool,
}

#[derive(Debug)]
pub enum CopyError {
    /// The source couldn't be read: card pulled, or unreadable.
    SourceGone(io::Error),
    DiskFull,
    /// The written copy didn't match the source, twice.
    Mismatch,
    /// The source's hash differs from the expected one.
    SourceChanged,
    Cancelled,
    /// A different file holds the destination, and there is nowhere else to go.
    Taken,
    Dest(io::Error),
}

impl std::fmt::Display for CopyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CopyError::SourceGone(e) => write!(f, "source unreadable: {e}"),
            CopyError::DiskFull => f.write_str("destination disk is full"),
            CopyError::Mismatch => f.write_str("copy didn't match the source after a retry"),
            CopyError::SourceChanged => f.write_str("source changed since it was first copied"),
            CopyError::Cancelled => f.write_str("cancelled"),
            CopyError::Taken => f.write_str("a different file has its name in the library"),
            CopyError::Dest(e) => write!(f, "destination error: {e}"),
        }
    }
}

impl std::error::Error for CopyError {}

pub fn is_disk_full(e: &io::Error) -> bool {
    if e.kind() == io::ErrorKind::StorageFull {
        return true;
    }
    match e.raw_os_error() {
        // ERROR_HANDLE_DISK_FULL, ERROR_DISK_FULL
        Some(39 | 112) if cfg!(windows) => true,
        // ENOSPC
        Some(28) if cfg!(unix) => true,
        _ => false,
    }
}

fn dest_err(e: io::Error) -> CopyError {
    if is_disk_full(&e) { CopyError::DiskFull } else { CopyError::Dest(e) }
}

pub fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

pub fn hash_reader(r: &mut dyn Read, buf: &mut [u8]) -> io::Result<(u64, u64)> {
    let mut h = Xxh64::new(0);
    let mut total = 0u64;
    loop {
        let n = match r.read(buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        h.update(&buf[..n]);
        total += n as u64;
    }
    Ok((h.digest(), total))
}

/// Library time for bytes already counted: the fsync, the read-back.
fn library_time(d: Duration) -> Timing {
    Timing { library: d, ..Timing::default() }
}

/// One pass over the source. `first_pass`: its first read is the card's real speed (`Timing::cold`);
/// a retry reads what the first pass left in RAM.
#[allow(clippy::too_many_arguments)]
fn copy_once(
    io: &dyn CopyIo,
    src: &Path,
    part: &Path,
    buf: &mut [u8],
    progress: &mut dyn FnMut(u64),
    timing: &mut dyn FnMut(Timing),
    cancel: &AtomicBool,
    first_pass: bool,
) -> Result<(u64, u64), CopyError> {
    let mut cold = first_pass;
    let t = Instant::now();
    let mut src = io.open_src(src).map_err(CopyError::SourceGone)?;
    let mut card = t.elapsed();
    let t = Instant::now();
    let mut out = io.create_part(part).map_err(dest_err)?;
    let mut library = t.elapsed();
    let mut h = Xxh64::new(0);
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CopyError::Cancelled);
        }
        let t = Instant::now();
        let n = match src.read(buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(CopyError::SourceGone(e)),
        };
        card += t.elapsed();
        h.update(&buf[..n]);
        let t = Instant::now();
        out.write_all(&buf[..n]).map_err(dest_err)?;
        library += t.elapsed();
        total += n as u64;
        timing(Timing {
            bytes: n as u64,
            card: std::mem::take(&mut card),
            library: std::mem::take(&mut library),
            cold: std::mem::take(&mut cold),
        });
        progress(n as u64);
    }
    let t = Instant::now();
    out.flush().map_err(dest_err)?;
    out.sync().map_err(dest_err)?;
    drop(out);
    timing(Timing { bytes: 0, card, library: library + t.elapsed(), cold: false });
    Ok((h.digest(), total))
}

/// A reader whose reads count as library time (the read-back).
struct LibraryReads<'a> {
    inner: Box<dyn Read + Send>,
    timing: &'a mut dyn FnMut(Timing),
}

impl Read for LibraryReads<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let t = Instant::now();
        let r = self.inner.read(buf);
        (self.timing)(library_time(t.elapsed()));
        r
    }
}

/// Move the verified `.part` into place: same content already there → keep it; different → the next
/// path `req` gives.
fn place(part: &Path, req: &CopyRequest, hash: u64, buf: &mut [u8]) -> Result<(PathBuf, bool), CopyError> {
    let mut candidate = req.dest.to_path_buf();
    loop {
        if !candidate.exists() {
            if let Some(dir) = candidate.parent() {
                fs::create_dir_all(dir).map_err(dest_err)?;
            }
            match pickadee_library::fsops::move_no_replace(part, &candidate) {
                Ok(()) => return Ok((candidate, false)),
                // Someone created the name since we looked: try the next one.
                Err(_) if candidate.exists() => {}
                Err(e) => return Err(dest_err(e)),
            }
        } else {
            let same = File::open(&candidate).and_then(|mut f| hash_reader(&mut f, buf)).is_ok_and(|(h, _)| h == hash);
            if same {
                let _ = fs::remove_file(part);
                return Ok((candidate, true));
            }
        }
        candidate = (req.next)(&candidate).ok_or(CopyError::Taken)?;
    }
}

/// Copy `req.src` to `req.dest` with verification. `on_part` is told when a `.part` exists (`Some`) and when
/// it is gone (`None`), so a crash can be cleaned up from the ledger.
pub fn copy_verified(
    io: &dyn CopyIo,
    req: &CopyRequest,
    on_part: &mut dyn FnMut(Option<&Path>),
    progress: &mut dyn FnMut(u64),
    cancel: &AtomicBool,
) -> Result<Copied, CopyError> {
    copy_verified_timed(io, req, on_part, progress, &mut |_| {}, cancel)
}

/// `copy_verified`, telling `timing` the time spent on each side as it goes: per chunk the card's
/// read and the library's write, then the fsync and each read of the read-back as library time.
pub fn copy_verified_timed(
    io: &dyn CopyIo,
    req: &CopyRequest,
    on_part: &mut dyn FnMut(Option<&Path>),
    progress: &mut dyn FnMut(u64),
    timing: &mut dyn FnMut(Timing),
    cancel: &AtomicBool,
) -> Result<Copied, CopyError> {
    let part = part_path(req.dest);
    on_part(Some(&part));
    let r = write_part(io, req.src, &part, progress, timing, cancel)
        .and_then(|w| check_part(io, w, req, progress, timing, cancel));
    on_part(None);
    r
}

/// A `.part` written from its source and synced, not yet read back: the first half of a verified
/// copy, which `check_part` finishes.
#[derive(Debug)]
pub struct Written {
    pub part: PathBuf,
    /// The source's hash, taken as it was read.
    pub hash: u64,
    pub bytes: u64,
}

/// Removes a `.part` this module wrote that won't be checked (its raw failed, or its check
/// panicked). Only a `.part` is ever removed.
pub fn discard_part(part: &Path) {
    if part.extension().is_some_and(|e| e == "part") {
        let _ = fs::remove_file(part);
    }
}

/// The first half of a verified copy: `src` into `part` (its folder made if needed), hashed as it
/// is read, then synced. On an error the `.part` is gone.
pub fn write_part(
    io: &dyn CopyIo,
    src: &Path,
    part: &Path,
    progress: &mut dyn FnMut(u64),
    timing: &mut dyn FnMut(Timing),
    cancel: &AtomicBool,
) -> Result<Written, CopyError> {
    if let Some(parent) = part.parent() {
        fs::create_dir_all(parent).map_err(dest_err)?;
    }
    let mut buf = vec![0u8; CHUNK];
    match copy_once(io, src, part, &mut buf, progress, timing, cancel, true) {
        Ok((hash, bytes)) => Ok(Written { part: part.to_path_buf(), hash, bytes }),
        Err(e) => {
            let _ = fs::remove_file(part);
            Err(e)
        }
    }
}

/// The second half of a verified copy: read `w.part` back past the cache and compare it with the
/// source's hash; on a mismatch copy once more from `req.src` and compare again; then move it to
/// `req.dest` (or the next path `req.next` gives when a different file is there) without replacing
/// anything, dated `req.mtime`. `w.part` need not be `req.dest`'s own `.part`: a companion JPG is written
/// before its raw's final name is known. On an error the `.part` is gone.
pub fn check_part(
    io: &dyn CopyIo,
    w: Written,
    req: &CopyRequest,
    progress: &mut dyn FnMut(u64),
    timing: &mut dyn FnMut(Timing),
    cancel: &AtomicBool,
) -> Result<Copied, CopyError> {
    let part = w.part;
    let mut buf = vec![0u8; CHUNK];
    let fail = |e: CopyError| {
        let _ = fs::remove_file(&part);
        Err(e)
    };
    let (mut src_hash, mut bytes) = (w.hash, w.bytes);
    for attempt in 0..2 {
        if attempt == 1 {
            let _ = fs::remove_file(&part);
            // A retry reads what the first pass left in RAM: nothing cold.
            match copy_once(io, req.src, &part, &mut buf, progress, timing, cancel, false) {
                Ok(v) => (src_hash, bytes) = v,
                Err(e) => return fail(e),
            }
        }
        if req.expect_src_hash.is_some_and(|h| h != src_hash) {
            return fail(CopyError::SourceChanged);
        }
        let t = Instant::now();
        let back = io.read_back(&part).and_then(|inner| {
            timing(library_time(t.elapsed()));
            hash_reader(&mut LibraryReads { inner, timing: &mut *timing }, &mut buf)
        });
        match back {
            Ok((h, n)) if h == src_hash && n == bytes => {
                let (final_path, deduped) = match place(&part, req, src_hash, &mut buf) {
                    Ok(v) => v,
                    Err(e) => return fail(e),
                };
                if let (Some(t), false) = (req.mtime, deduped) {
                    let _ = File::options().write(true).open(&final_path).and_then(|f| f.set_modified(t));
                }
                return Ok(Copied { hash: src_hash, final_path, bytes, deduped });
            }
            Ok(_) if attempt == 0 => {}
            Ok(_) => return fail(CopyError::Mismatch),
            Err(e) => return fail(dest_err(e)),
        }
    }
    unreachable!("the loop returns on its second attempt")
}

pub(crate) mod uncached {
    //! Read-back that bypasses the OS cache where possible, so verification sees what reached the disk.

    use std::fs::File;
    use std::io::{self, Read};
    use std::path::Path;

    #[cfg(windows)]
    pub fn open(p: &Path) -> io::Result<Box<dyn Read + Send>> {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
        const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
        let len = std::fs::metadata(p)?.len();
        match std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN)
            .open(p)
        {
            Ok(f) => Ok(Box::new(Unbuffered::new(f, p, len, false))),
            Err(_) => Ok(Box::new(File::open(p)?)),
        }
    }

    /// Like `open`, but never falls back to the cache: the unbuffered open, every unbuffered read
    /// and every read up to the end of the file must succeed, or the read fails. For checks that
    /// guard a deletion.
    #[cfg(windows)]
    pub fn open_strict(p: &Path) -> io::Result<Box<dyn Read + Send>> {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
        const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
        let len = std::fs::metadata(p)?.len();
        let f = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN)
            .open(p)?;
        Ok(Box::new(Unbuffered::new(f, p, len, true)))
    }

    #[cfg(not(windows))]
    pub fn open_strict(p: &Path) -> io::Result<Box<dyn Read + Send>> {
        open(p)
    }

    #[cfg(target_os = "macos")]
    pub fn open(p: &Path) -> io::Result<Box<dyn Read + Send>> {
        use std::os::fd::AsRawFd;
        let f = File::open(p)?;
        // SAFETY: fcntl on a valid, owned descriptor.
        unsafe {
            libc::fcntl(f.as_raw_fd(), libc::F_NOCACHE, 1);
        }
        Ok(Box::new(f))
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    pub fn open(p: &Path) -> io::Result<Box<dyn Read + Send>> {
        Ok(Box::new(File::open(p)?))
    }

    /// Sector-aligned reads for `FILE_FLAG_NO_BUFFERING`. Falls back to a normal handle if the
    /// unbuffered one refuses a read (some network filesystems do).
    #[cfg(windows)]
    struct Unbuffered {
        f: File,
        path: std::path::PathBuf,
        buf: Aligned,
        pos: usize,
        len: usize,
        read_total: u64,
        file_len: u64,
        fallback: Option<File>,
        /// Never fall back to a normal handle: errors and early short reads are returned.
        strict: bool,
    }

    #[cfg(windows)]
    struct Aligned {
        ptr: *mut u8,
        layout: std::alloc::Layout,
    }

    // SAFETY: the buffer is uniquely owned by its reader.
    #[cfg(windows)]
    unsafe impl Send for Aligned {}

    #[cfg(windows)]
    impl Aligned {
        fn new(size: usize) -> Aligned {
            let layout = std::alloc::Layout::from_size_align(size, 4096).unwrap();
            // SAFETY: non-zero size.
            let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
            if ptr.is_null() {
                std::alloc::handle_alloc_error(layout);
            }
            Aligned { ptr, layout }
        }

        fn as_mut(&mut self) -> &mut [u8] {
            // SAFETY: ptr is valid for layout.size() bytes for the lifetime of self.
            unsafe { std::slice::from_raw_parts_mut(self.ptr, self.layout.size()) }
        }
    }

    #[cfg(windows)]
    impl Drop for Aligned {
        fn drop(&mut self) {
            // SAFETY: allocated with this layout in `new`.
            unsafe { std::alloc::dealloc(self.ptr, self.layout) }
        }
    }

    #[cfg(windows)]
    impl Unbuffered {
        fn new(f: File, path: &Path, file_len: u64, strict: bool) -> Unbuffered {
            Unbuffered {
                f,
                path: path.to_path_buf(),
                buf: Aligned::new(super::CHUNK),
                pos: 0,
                len: 0,
                read_total: 0,
                file_len,
                fallback: None,
                strict,
            }
        }

        fn fill(&mut self) -> io::Result<usize> {
            if let Some(fb) = self.fallback.as_mut() {
                return fb.read(self.buf.as_mut());
            }
            if self.strict {
                return self.f.read(self.buf.as_mut());
            }
            match self.f.read(self.buf.as_mut()) {
                Ok(n) => Ok(n),
                Err(_) => {
                    use std::io::{Seek, SeekFrom};
                    let mut fb = File::open(&self.path)?;
                    fb.seek(SeekFrom::Start(self.read_total))?;
                    let n = fb.read(self.buf.as_mut())?;
                    self.fallback = Some(fb);
                    Ok(n)
                }
            }
        }
    }

    #[cfg(windows)]
    impl Read for Unbuffered {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if self.pos == self.len {
                if self.read_total >= self.file_len && self.fallback.is_none() {
                    return Ok(0);
                }
                let n = self.fill()?;
                if self.strict {
                    // Only the last read may be short, and none may end before the file does.
                    let end = self.read_total + n as u64;
                    if n == 0 || end > self.file_len || (n % 4096 != 0 && end != self.file_len) {
                        return Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "an unbuffered read ended before the end of the file",
                        ));
                    }
                } else if n == 0 {
                    return Ok(0);
                }
                self.read_total += n as u64;
                self.pos = 0;
                self.len = n;
                if !self.strict && n % 4096 != 0 && self.fallback.is_none() {
                    // A short unbuffered read leaves an unaligned offset: continue on a normal handle.
                    use std::io::{Seek, SeekFrom};
                    let mut fb = File::open(&self.path)?;
                    fb.seek(SeekFrom::Start(self.read_total))?;
                    self.fallback = Some(fb);
                }
            }
            let n = out.len().min(self.len - self.pos);
            out[..n].copy_from_slice(&self.buf.as_mut()[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8).collect()
    }

    fn copy(io: &dyn CopyIo, src: &Path, dest: &Path, expect: Option<u64>) -> (Result<Copied, CopyError>, Vec<bool>) {
        let mut parts = Vec::new();
        let r = copy_verified(
            io,
            &CopyRequest {
                src,
                dest,
                expect_src_hash: expect,
                mtime: Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000)),
                next: &next_folder,
            },
            &mut |p| parts.push(p.is_some()),
            &mut |_| {},
            &AtomicBool::new(false),
        );
        (r, parts)
    }

    /// `lib/2026/x.MP4` → `lib/2026-2/x.MP4`, then nowhere.
    fn next_folder(taken: &Path) -> Option<PathBuf> {
        let dir = taken.parent()?;
        let name = dir.file_name()?.to_str()?;
        (!name.ends_with("-2")).then(|| dir.with_file_name(format!("{name}-2")).join(taken.file_name().unwrap()))
    }

    fn setup(len: usize) -> (tempfile::TempDir, PathBuf, PathBuf, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("card/GX012799.MP4");
        fs::create_dir_all(src.parent().unwrap()).unwrap();
        let bytes = data(len);
        fs::write(&src, &bytes).unwrap();
        let dest = dir.path().join("lib/2026/x.MP4");
        (dir, src, dest, bytes)
    }

    fn no_parts(dir: &Path) -> bool {
        walkdir::WalkDir::new(dir).into_iter().flatten().all(|e| !e.path().to_string_lossy().ends_with(".part"))
    }

    #[test]
    fn normal_copy_is_exact_and_dated() {
        let (dir, src, dest, bytes) = setup(CHUNK + 12345);
        let (r, parts) = copy(&FsIo, &src, &dest, None);
        let c = r.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        assert_eq!(c.hash, xxhash_rust::xxh64::xxh64(&bytes, 0));
        assert_eq!((c.bytes, c.deduped), (bytes.len() as u64, false));
        assert_eq!(parts, [true, false]);
        assert!(no_parts(dir.path()));
        let mtime = fs::metadata(&dest).unwrap().modified().unwrap();
        assert_eq!(mtime, SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000));
    }

    #[test]
    fn existing_destination_same_or_different() {
        let (dir, src, dest, _) = setup(5000);
        copy(&FsIo, &src, &dest, None).0.unwrap();
        let again = copy(&FsIo, &src, &dest, None).0.unwrap();
        assert!(again.deduped);
        assert_eq!(again.final_path, dest);
        fs::write(&dest, b"something else").unwrap();
        let third = copy(&FsIo, &src, &dest, None).0.unwrap();
        let second = dir.path().join("lib/2026-2/x.MP4");
        assert_eq!(third.final_path, second, "another folder, the same name");
        assert_eq!(fs::read(&dest).unwrap(), b"something else");
        // Nowhere left to go: refused, and nothing replaced or left behind.
        fs::write(&second, b"another").unwrap();
        assert!(matches!(copy(&FsIo, &src, &dest, None).0, Err(CopyError::Taken)));
        assert_eq!(fs::read(&dest).unwrap(), b"something else");
        assert_eq!(fs::read(&second).unwrap(), b"another");
        assert!(no_parts(dir.path()));
    }

    #[test]
    fn unaligned_sizes_read_back_correctly() {
        for len in [0, 1, 4095, 4096, 4097, 3 * CHUNK / 2] {
            let (_dir, src, dest, bytes) = setup(len);
            copy(&FsIo, &src, &dest, None).0.unwrap();
            assert_eq!(fs::read(&dest).unwrap(), bytes, "len {len}");
        }
    }

    #[test]
    fn strict_reads_of_unaligned_sizes_succeed() {
        for len in [0, 1, 4095, 4096, 4097, CHUNK, 3 * CHUNK / 2, 2 * CHUNK + 5] {
            let (_dir, src, _dest, bytes) = setup(len);
            let mut got = Vec::new();
            uncached::open_strict(&src).unwrap().read_to_end(&mut got).unwrap();
            assert_eq!(got, bytes, "len {len}");
        }
    }

    #[test]
    fn a_strict_read_of_a_missing_file_fails() {
        let (_dir, src, _dest, _) = setup(10);
        assert!(uncached::open_strict(&src.with_extension("nope")).is_err());
    }

    /// Fault injection: corrupt read-backs, pull the card, fill the disk.
    #[derive(Default)]
    struct Faulty {
        corrupt_readbacks: AtomicUsize,
        src_fails_after: Option<usize>,
        disk_full_after: Option<usize>,
        readbacks: Mutex<usize>,
    }

    struct FailingReader {
        inner: File,
        left: usize,
    }

    impl Read for FailingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.left == 0 {
                return Err(io::Error::new(io::ErrorKind::NotFound, "device removed"));
            }
            let n = buf.len().min(self.left);
            let got = self.inner.read(&mut buf[..n])?;
            self.left -= got;
            Ok(got)
        }
    }

    struct FullDisk {
        inner: File,
        left: usize,
    }

    impl Write for FullDisk {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if buf.len() > self.left {
                return Err(io::Error::from(io::ErrorKind::StorageFull));
            }
            self.left -= buf.len();
            self.inner.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.inner.flush()
        }
    }

    impl WriteSync for FullDisk {
        fn sync(&mut self) -> io::Result<()> {
            self.inner.sync_all()
        }
    }

    impl CopyIo for Faulty {
        fn open_src(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            match self.src_fails_after {
                Some(n) => Ok(Box::new(FailingReader { inner: File::open(p)?, left: n })),
                None => FsIo.open_src(p),
            }
        }
        fn create_part(&self, p: &Path) -> io::Result<Box<dyn WriteSync>> {
            match self.disk_full_after {
                Some(n) => Ok(Box::new(FullDisk { inner: File::create(p)?, left: n })),
                None => FsIo.create_part(p),
            }
        }
        fn read_back(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            *self.readbacks.lock().unwrap() += 1;
            let mut bytes = fs::read(p)?;
            if self.corrupt_readbacks.load(Ordering::SeqCst) > 0 {
                self.corrupt_readbacks.fetch_sub(1, Ordering::SeqCst);
                if let Some(b) = bytes.first_mut() {
                    *b ^= 0xFF;
                }
            }
            Ok(Box::new(io::Cursor::new(bytes)))
        }
    }

    #[test]
    fn corrupted_once_retries_then_succeeds() {
        let (dir, src, dest, bytes) = setup(10_000);
        let io = Faulty { corrupt_readbacks: AtomicUsize::new(1), ..Default::default() };
        let (r, _) = copy(&io, &src, &dest, None);
        r.unwrap();
        assert_eq!(*io.readbacks.lock().unwrap(), 2);
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        assert!(no_parts(dir.path()));
    }

    #[test]
    fn corrupted_always_fails_without_leftovers() {
        let (dir, src, dest, _) = setup(10_000);
        let io = Faulty { corrupt_readbacks: AtomicUsize::new(99), ..Default::default() };
        let (r, parts) = copy(&io, &src, &dest, None);
        assert!(matches!(r, Err(CopyError::Mismatch)));
        assert_eq!(parts.last(), Some(&false));
        assert!(!dest.exists());
        assert!(no_parts(dir.path()));
    }

    #[test]
    fn pulled_card_and_full_disk() {
        let (dir, src, dest, _) = setup(3 << 20);
        let pulled = Faulty { src_fails_after: Some(1 << 20), ..Default::default() };
        assert!(matches!(copy(&pulled, &src, &dest, None).0, Err(CopyError::SourceGone(_))));
        assert!(no_parts(dir.path()));
        let full = Faulty { disk_full_after: Some(1 << 20), ..Default::default() };
        assert!(matches!(copy(&full, &src, &dest, None).0, Err(CopyError::DiskFull)));
        assert!(no_parts(dir.path()));
        assert!(!dest.exists());
    }

    /// A card that takes 30 ms per read.
    struct SlowCard;

    struct SlowReader(File);

    impl Read for SlowReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            std::thread::sleep(std::time::Duration::from_millis(30));
            self.0.read(buf)
        }
    }

    impl CopyIo for SlowCard {
        fn open_src(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            Ok(Box::new(SlowReader(File::open(p)?)))
        }
        fn create_part(&self, p: &Path) -> io::Result<Box<dyn WriteSync>> {
            FsIo.create_part(p)
        }
        fn read_back(&self, p: &Path) -> io::Result<Box<dyn Read + Send>> {
            FsIo.read_back(p)
        }
    }

    #[test]
    fn each_side_is_timed() {
        let (_dir, src, dest, bytes) = setup(2 * CHUNK + 7);
        let mut seen = Vec::new();
        let req = CopyRequest { src: &src, dest: &dest, expect_src_hash: None, mtime: None, next: &nowhere_else };
        copy_verified_timed(&SlowCard, &req, &mut |_| {}, &mut |_| {}, &mut |t| seen.push(t), &AtomicBool::new(false))
            .unwrap();
        // Every byte copied is counted once; the fsync and read-back add library time only.
        assert_eq!(seen.iter().map(|t| t.bytes).sum::<u64>(), bytes.len() as u64);
        let chunks: Vec<_> = seen.iter().filter(|t| t.bytes > 0).collect();
        assert_eq!(chunks.len(), 3);
        // Three reads with data, each 30 ms or more on the card side (the last, empty read isn't counted).
        let card: std::time::Duration = seen.iter().map(|t| t.card).sum();
        assert!(card >= std::time::Duration::from_millis(90), "{card:?}");
        assert!(seen.iter().filter(|t| t.bytes == 0).all(|t| t.card < std::time::Duration::from_millis(30)));
        assert!(seen.iter().filter(|t| t.bytes == 0).count() >= 2, "the fsync and the read-back");
        assert!(seen.iter().map(|t| t.library).sum::<std::time::Duration>() > std::time::Duration::ZERO);
        // Only the first read is cold: the later ones may come from what the OS read ahead.
        assert_eq!(seen.iter().map(|t| t.cold).collect::<Vec<_>>().iter().filter(|c| **c).count(), 1);
        assert!(seen[0].cold && seen[0].bytes > 0, "{:?}", seen[0]);
    }

    #[test]
    fn a_retry_reads_nothing_cold() {
        // The second pass reads what the first left in RAM: it says nothing of the card's speed.
        let (_dir, src, dest, _) = setup(10_000);
        let io = Faulty { corrupt_readbacks: AtomicUsize::new(1), ..Default::default() };
        let mut seen = Vec::new();
        let req = CopyRequest { src: &src, dest: &dest, expect_src_hash: None, mtime: None, next: &nowhere_else };
        copy_verified_timed(&io, &req, &mut |_| {}, &mut |_| {}, &mut |t| seen.push(t), &AtomicBool::new(false)).unwrap();
        let reads: Vec<_> = seen.iter().filter(|t| t.bytes > 0).map(|t| t.cold).collect();
        assert_eq!(reads, [true, false]);
    }

    #[test]
    fn changed_source_is_detected() {
        let (dir, src, dest, _) = setup(1000);
        assert!(matches!(copy(&FsIo, &src, &dest, Some(42)).0, Err(CopyError::SourceChanged)));
        assert!(no_parts(dir.path()));
    }
}
