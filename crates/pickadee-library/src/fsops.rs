//! The only code in Pickadee that changes where files are or what they hold, besides
//! ingest's verified copy. Nothing here deletes a file. `move_no_replace` refuses to replace an
//! existing file and refuses to copy across volumes; `write_replacing` replaces a file, and is
//! used only for XMP sidecars.

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

/// Renames `from` to `to`. Fails, changing nothing, when `to` exists or lies on another volume.
pub fn move_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
        let (from, to) = (wide(from), wide(to));
        // Only the write-through flag: no replacing, and no copy-then-delete across volumes.
        // SAFETY: `wide` ends both names with a zero, and they live until the call returns.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (from, to);
        Err(io::Error::new(io::ErrorKind::Unsupported, "moves are implemented for Windows only"))
    }
}

/// Writes `contents` to a temporary file next to `path`, then swaps it into place.
/// For XMP sidecars only: a photo is never replaced.
pub fn write_replacing(path: &Path, contents: &str) -> io::Result<()> {
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let tmp = path.with_file_name(format!("{}.pickadee-tmp", name.to_string_lossy()));
    {
        let mut file = File::create(&tmp)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW};
        let (from, to) = (wide(&tmp), wide(path));
        // SAFETY: as in `move_no_replace`.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err(io::Error::new(io::ErrorKind::Unsupported, "sidecar writes are implemented for Windows only"))
    }
}

/// `stem`, or `stem-2`, `stem-3`, … : the first for which no `<stem>.<ext>` exists in `dir`.
pub fn free_stem(dir: &Path, stem: &str, extensions: &[String]) -> String {
    (1..)
        .map(|n| if n == 1 { stem.to_string() } else { format!("{stem}-{n}") })
        .find(|candidate| extensions.iter().all(|ext| !dir.join(format!("{candidate}.{ext}")).exists()))
        .expect("an unbounded range always finds a free name")
}

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// Whether two paths name the same place: Windows paths differ in case only.
pub fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

/// `stem`, or `stem-2`, `stem-3`, ... : the first for which no `<dir>\<candidate><rest>` exists for
/// any `(dir, rest, source)`, so files that go to several folders (a clip, its sidecar, its proxy)
/// keep one shared name. `rest` is what follows the stem: `.MP4`, `M01.XML`. A file already there
/// does not count when it is `source`, the file being moved: it is not in anyone's way.
pub fn free_stem_across(stem: &str, targets: &[(&Path, String, Option<&Path>)]) -> String {
    (1..)
        .map(|n| if n == 1 { stem.to_string() } else { format!("{stem}-{n}") })
        .find(|c| {
            targets.iter().all(|(dir, rest, source)| {
                let target = dir.join(format!("{c}{rest}"));
                !target.exists() || source.is_some_and(|s| same_path(s, &target))
            })
        })
        .expect("an unbounded range always finds a free name")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("a.ARW"), dir.path().join("b.ARW"));
        std::fs::write(&from, b"photo").unwrap();
        move_no_replace(&from, &to).unwrap();
        assert!(!from.exists());
        assert_eq!(std::fs::read(&to).unwrap(), b"photo");
    }

    #[test]
    fn never_replaces_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("a.ARW"), dir.path().join("b.ARW"));
        std::fs::write(&from, b"mine").unwrap();
        std::fs::write(&to, b"theirs").unwrap();
        assert!(move_no_replace(&from, &to).is_err());
        assert_eq!(std::fs::read(&from).unwrap(), b"mine");
        assert_eq!(std::fs::read(&to).unwrap(), b"theirs");
    }

    #[test]
    fn writes_and_replaces_a_sidecar_without_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let sidecar = dir.path().join("a.xmp");
        write_replacing(&sidecar, "one").unwrap();
        write_replacing(&sidecar, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&sidecar).unwrap(), "two");
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["a.xmp"]);
    }

    #[test]
    fn finds_a_free_stem_for_every_extension() {
        let dir = tempfile::tempdir().unwrap();
        let exts = vec!["ARW".to_string(), "xmp".to_string()];
        assert_eq!(free_stem(dir.path(), "DSC1", &exts), "DSC1");
        std::fs::write(dir.path().join("DSC1.xmp"), b"").unwrap();
        assert_eq!(free_stem(dir.path(), "DSC1", &exts), "DSC1-2");
        std::fs::write(dir.path().join("DSC1-2.ARW"), b"").unwrap();
        assert_eq!(free_stem(dir.path(), "DSC1", &exts), "DSC1-3");
    }
}
