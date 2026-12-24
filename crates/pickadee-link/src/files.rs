//! The files the two programs share in the data folder (spec 4.6). Each is written whole to a second
//! file and renamed over the first, so neither program ever reads half of one.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Desktop's model file (src-tauri/src/ranker.rs MODEL_FILE).
pub const MODEL_FILE: &str = "ranker.json";
/// The checks' lines (`pickadee_engine::suggest::Thresholds`), which Desktop uses in place of its
/// built-in ones when they fit (src-tauri/src/follow.rs).
pub const LINES_FILE: &str = "thresholds.json";
/// The eye model Training learns, in its folder (`pickadee_engine::learned_eye`): Desktop finds birds' eyes
/// with it in place of its built-in one (src-tauri/src/engine.rs).
pub const EYE_FILE: &str = "eye.json";
/// Training's own folder in the data folder.
pub const TRAINING_DIR: &str = "training";
pub const HISTORY_FILE: &str = "history.jsonl";
pub const INSTALLED_FILE: &str = "installed.json";
/// Desktop's note of where it is (`desktop`), beside its catalog: Desktop writes it.
pub const DESKTOP_FILE: &str = "desktop.json";

pub fn training_dir(data: &Path) -> PathBuf {
    data.join(TRAINING_DIR)
}

/// Writes `bytes` to `path` whole: to `path` + ".new", then renamed over `path`.
pub fn write_whole(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".new");
    let tmp = PathBuf::from(tmp);
    // On the disk before the rename: a power cut must not leave the new name on an empty file.
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    written.with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_replaced_whole_and_no_temporary_file_stays() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(MODEL_FILE);
        write_whole(&path, b"first").unwrap();
        write_whole(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from(MODEL_FILE)]);
    }

    #[test]
    fn the_training_folder_is_made_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = training_dir(dir.path()).join(HISTORY_FILE);
        write_whole(&path, b"x").unwrap();
        assert!(path.exists());
    }
}
