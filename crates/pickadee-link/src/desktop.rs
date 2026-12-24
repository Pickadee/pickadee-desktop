//! `desktop.json` (spec 4.8): Desktop's note of where it is, written by Desktop at each start
//! beside its catalog. Training only reads it, to open a photo in Pickadee.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::files::{DESKTOP_FILE, write_whole};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Desktop {
    pub exe: PathBuf,
    /// The release, as in tauri.conf.json.
    pub version: String,
    /// The catalog schema it writes.
    pub schema: usize,
}

/// Desktop's side: the note of where it is, written whole in the data folder.
pub fn write(data: &Path, exe: &Path, version: &str) -> Result<()> {
    let note = Desktop {
        exe: exe.to_path_buf(),
        version: version.to_string(),
        schema: pickadee_library::schema::schema_version(),
    };
    write_whole(&data.join(DESKTOP_FILE), &serde_json::to_vec_pretty(&note)?)
}

pub fn read(data: &Path) -> Option<Desktop> {
    serde_json::from_slice(&std::fs::read(data.join(DESKTOP_FILE)).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_note_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("pickadee.exe");
        write(dir.path(), &exe, "0.29.0").unwrap();
        let d = read(dir.path()).unwrap();
        assert_eq!(d, Desktop { exe, version: "0.29.0".into(), schema: pickadee_library::schema::schema_version() });
        assert!(dir.path().join("desktop.json").exists(), "beside the catalog, not in training");
    }
}
