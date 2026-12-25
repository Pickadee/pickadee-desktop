//! Where the engine's models are: the folder the app names (`use_dir`, it always does), else
//! `PICKADEE_MODELS` if set, and nowhere else then, else a `models` folder next to the exe or
//! up to four folders above it (in development that finds the repository's git-ignored `models\`
//! from `target\<profile>\`).

use std::path::{Path, PathBuf};
use std::sync::RwLock;

static NAMED: RwLock<Option<PathBuf>> = RwLock::new(None);

/// The models are in `folder` from now on, which may not be there yet.
pub fn use_dir(folder: PathBuf) {
    *NAMED.write().unwrap() = Some(folder);
}

/// The models folder, if there is one.
pub fn dir() -> Option<PathBuf> {
    let named = NAMED.read().unwrap().clone();
    if let Some(d) = named.or_else(|| std::env::var_os("PICKADEE_MODELS").map(PathBuf::from)) {
        return Some(d).filter(|d| d.is_dir());
    }
    find_from(&std::env::current_exe().ok()?)
}

/// The user's own eye model, when there is one: the app names the file Pickadee Training writes in
/// `PICKADEE_EYE_MODEL`.
pub fn own_eye() -> Option<PathBuf> {
    std::env::var_os("PICKADEE_EYE_MODEL").map(PathBuf::from).filter(|f| f.is_file())
}

/// A `models` folder in the exe's folder or up to four folders above it.
fn find_from(exe: &Path) -> Option<PathBuf> {
    exe.ancestors().skip(1).take(5).map(|d| d.join("models")).find(|d| d.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_repositorys_models_folder_from_a_build_folder() {
        // A temporary folder that cleans itself up (the source scan forbids delete calls here).
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let exe_dir = root.join("target").join("release");
        std::fs::create_dir_all(&exe_dir).unwrap();
        assert_eq!(find_from(&exe_dir.join("pickadee-cli.exe")), None);
        std::fs::create_dir_all(root.join("models")).unwrap();
        assert_eq!(find_from(&exe_dir.join("pickadee-cli.exe")), Some(root.join("models")));
    }
}
