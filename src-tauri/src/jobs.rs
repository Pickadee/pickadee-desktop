//! Background jobs: write changed XMP sidecars about once a second (spec §7.3). A failure (the NAS
//! is offline) leaves them pending; the next round tries again. While the NAS doesn't answer
//! (storage.rs) its sidecars aren't tried at all: they wait in the catalog, and are written once it
//! is back. Settings' "Write sidecars" off, nothing is written: the changes wait in the catalog
//! and go out once it is on again.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;
use pickadee_library::{Fields, Library, PhotoId};
use tauri::{AppHandle, Manager, Runtime};

use crate::state::AppState;

pub fn sidecars<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let state = app.state::<AppState>();
            if !state.settings().write_sidecars {
                continue;
            }
            let Ok(pending) = state.library.lock().unwrap().pending_sidecars() else { continue };
            for (photo, path, fields) in pending {
                if crate::storage::away(&state, &path) {
                    continue;
                }
                // One that can't be looked at or written: the NAS is looked at again.
                if write_one(&state.library, photo, &path, &fields).is_err() {
                    state.storage.check_soon();
                }
            }
        }
    });
}

/// Writes the photo's sidecar beside its file; false when it waits. The file is written without holding the
/// catalog: a slow NAS doesn't stall the screens. A photo that has just moved (into _Rejects, say) is written
/// at its new path next round, and one whose path holds another photo's file now (`nas::replaced`) once a
/// read of its event has found its own: a sidecar never goes beside another photo.
fn write_one(library: &Mutex<Library>, photo: PhotoId, path: &Path, fields: &Fields) -> Result<bool> {
    let known = library.lock().unwrap().known_photo(photo)?;
    let Some(known) = known.filter(|p| p.path == path && !p.missing) else { return Ok(false) };
    if !path.try_exists()? || crate::nas::replaced(&known)? {
        return Ok(false);
    }
    pickadee_library::write_sidecar_file(path, fields)?;
    library.lock().unwrap().sidecar_written(photo, fields)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nas::tests::{GO, id_of, own, read, rename, shelf, shot, work_on};
    use pickadee_ingest::testkit::write;

    #[test]
    fn a_sidecar_is_never_written_beside_another_photos_file() {
        let (root, library) = shelf();
        let r = root.path();
        let e = own(r, &library, "Bay");
        write(r, "Bay/camera/DSC00050.ARW", &shot(1, 300));
        write(r, "Bay/camera-2/DSC00050.ARW", &shot(2, 400));
        read(r, &library, e);
        let ids = ["camera", "camera-2"].map(|dir| id_of(&library, e, &format!("{dir}/DSC00050.ARW")));
        work_on(&library, ids[0]);
        let round = || -> Vec<(PhotoId, bool)> {
            let pending = library.lock().unwrap().pending_sidecars().unwrap();
            pending.into_iter().map(|(p, path, f)| (p, write_one(&library, p, &path, &f).unwrap())).collect()
        };
        let sidecars = || -> Vec<String> {
            let mut out = Vec::new();
            for dir in std::fs::read_dir(r.join("Bay")).unwrap().map(|d| d.unwrap()) {
                for f in std::fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().file_name()) {
                    let (dir, f) = (dir.file_name().into_string().unwrap(), f.into_string().unwrap());
                    out.extend(f.ends_with(".xmp").then(|| format!("{dir}/{f}")));
                }
            }
            out
        };
        // The subfolders are renamed before the decision's sidecar is written, and before any read.
        rename(r, "Bay/camera", "Bay/body1");
        rename(r, "Bay/camera-2", "Bay/camera");
        let before = library.lock().unwrap().pending_sidecars().unwrap();
        assert_eq!((round(), sidecars()), (vec![(ids[0], false)], vec![]));
        crate::nas::read_event(&library, e, &mut |_, _| {}, GO).unwrap();
        // One taken from the queue before the read has the old path.
        let (photo, path, fields) = &before[0];
        assert!(!write_one(&library, *photo, path, fields).unwrap());
        assert_eq!((round(), sidecars()), (vec![(ids[0], true)], vec!["body1/DSC00050.xmp".to_string()]));
        assert_eq!(round(), []);
        // Missing: it waits.
        work_on(&library, ids[1]);
        rename(r, "Bay/camera", "_away");
        assert_eq!(round(), [(ids[1], false)], "not there");
        read(r, &library, e);
        assert_eq!(round(), []);
        // The photo's own file, longer than it was: written.
        rename(r, "_away", "Bay/camera");
        std::fs::write(r.join("Bay/camera/DSC00050.ARW"), shot(2, 900)).unwrap();
        read(r, &library, e);
        std::fs::write(r.join("Bay/camera/DSC00050.ARW"), shot(2, 950)).unwrap();
        assert_eq!(round(), [(ids[1], true)]);
    }
}
