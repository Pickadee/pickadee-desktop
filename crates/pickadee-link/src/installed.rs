//! `training\installed.json` (spec 5.3): where Training is installed and which versions it
//! speaks. Training writes it at each start; Desktop reads it to find Training, and asks only a
//! Training of its own engine version and file formats.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::files::{INSTALLED_FILE, training_dir, write_whole};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub exe: PathBuf,
    /// The release, as in tauri.conf.json.
    pub version: String,
    pub engine: String,
    pub ranker_format: u32,
    pub schema: usize,
}

pub fn write(data: &Path, exe: &Path, version: &str) -> Result<()> {
    let note = Installed {
        exe: exe.to_path_buf(),
        version: version.to_string(),
        engine: pickadee_engine::ENGINE.to_string(),
        ranker_format: pickadee_rank::model::VERSION,
        schema: pickadee_library::schema::schema_version(),
    };
    write_whole(&training_dir(data).join(INSTALLED_FILE), &serde_json::to_vec_pretty(&note)?)
}

pub fn read(data: &Path) -> Option<Installed> {
    serde_json::from_slice(&std::fs::read(training_dir(data).join(INSTALLED_FILE)).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_note_says_where_and_which_versions() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            std::path::Path::new(r"C:\Program Files\Pickadee Training\pickadee-training.exe"),
            "0.27.0",
        )
        .unwrap();
        let n = read(dir.path()).unwrap();
        assert_eq!(n.version, "0.27.0");
        assert_eq!(n.engine, pickadee_engine::ENGINE);
        assert_eq!(n.ranker_format, pickadee_rank::model::VERSION);
        assert_eq!(n.schema, pickadee_library::schema::schema_version());
        assert!(n.exe.ends_with("pickadee-training.exe"));
    }
}
