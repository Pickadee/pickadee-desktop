//! 320 px thumbnails, made once from a photo's small embedded JPEG (or the JPG itself), turned
//! upright, and kept in the data folder's cache.

use std::path::Path;

use anyhow::{Context, Result};
pub use pickadee_engine::pack::THUMB;
pub(crate) use pickadee_engine::pack::upright;

/// What keeps a picture just made, at its place in the cache (`packs.rs`, if there is room).
pub type Keep<'a> = &'a dyn Fn(&Path, &[u8]);

/// Photo `id`'s thumbnail if the cache in `dir` has it: no catalog, no original.
pub fn cached(dir: &Path, id: i64) -> Option<Vec<u8>> {
    std::fs::read(dir.join(format!("{id}.jpg"))).ok()
}

/// The thumbnail of photo `id` at `photo`, from the cache in `dir` or made now and given to `keep`.
pub fn thumbnail(dir: &Path, id: i64, photo: &Path, orientation: u16, keep: Keep) -> Result<Vec<u8>> {
    if let Some(bytes) = cached(dir, id) {
        return Ok(bytes);
    }
    let out = made(photo, orientation)?;
    keep(&dir.join(format!("{id}.jpg")), &out);
    Ok(out)
}

/// The thumbnail of the photo at `photo`, made now and kept nowhere.
pub fn made(photo: &Path, orientation: u16) -> Result<Vec<u8>> {
    let is_jpeg = photo.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"));
    let jpeg = if is_jpeg { crate::unreadable::read_jpeg(photo)? } else {
        pickadee_raw::read_small_jpeg(photo, THUMB).map_err(|e| crate::unreadable::raw_file(photo, e))?
    };
    pickadee_engine::pack::thumb(&jpeg, orientation).with_context(|| format!("decoding a preview of {}", photo.display()))
}

/// Keeps a clip's camera thumbnail (`THMBNL\…T01.JPG`, read at import) as `videos\<id>.jpg` in the
/// thumbnail cache, for the Videos view. One that can't be copied is left out, and said
/// on stderr: the import goes on. True when it was kept.
pub fn keep_video_thumb(dir: &Path, video: i64, thumb: &Path) -> bool {
    let to = dir.join("videos");
    match std::fs::create_dir_all(&to).and_then(|_| std::fs::copy(thumb, to.join(format!("{video}.jpg")))) {
        Ok(_) => true,
        Err(e) => {
            eprintln!("the thumbnail of clip {video} ({}) wasn't kept: {e}", thumb.display());
            false
        }
    }
}

/// In a thumbnail cache made since the catalog never gives an id twice.
const UNIQUE_IDS: &str = "ids-never-reused";

/// Sets aside the thumbnail cache `dir` (thumbnails, eye crops, portraits, clip thumbnails, all
/// under an id) when it was made while the catalog could give an id twice: a picture in it may be
/// another photo's, so each is made again when asked for. The camera thumbnails of the clips Pickadee
/// imported (`imported_clips`) exist only here and stay: the import wrote each over whatever its id
/// had. The old cache is removed on another thread; one left by a stopped start is sorted, then
/// removed. A new cache folder is made and marked.
pub fn forget_reused_ids(dir: &Path, imported_clips: &[i64]) -> Result<()> {
    let old = dir.with_file_name(format!("{}-before-unique-ids", dir.file_name().and_then(|n| n.to_str()).unwrap_or("thumbs")));
    if !dir.join(UNIQUE_IDS).exists() {
        if dir.exists() && !old.exists() {
            std::fs::rename(dir, &old).with_context(|| format!("setting {} aside", dir.display()))?;
        }
        let videos = dir.join("videos");
        std::fs::create_dir_all(&videos)?;
        for id in imported_clips {
            let (from, to) = (old.join("videos").join(format!("{id}.jpg")), videos.join(format!("{id}.jpg")));
            if from.exists() && !to.exists() {
                std::fs::rename(&from, &to).with_context(|| format!("keeping {}", from.display()))?;
            }
        }
        std::fs::write(dir.join(UNIQUE_IDS), b"")?;
    }
    if old.exists() {
        std::thread::spawn(move || {
            if let Err(e) = std::fs::remove_dir_all(&old) {
                eprintln!("{} wasn't removed: {e}", old.display());
            }
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_and_reuses_a_thumbnail() {
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples/best__DSC03743.ARW");
        if !sample.exists() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let keep = |path: &Path, jpeg: &[u8]| std::fs::write(path, jpeg).unwrap();
        let first = thumbnail(dir.path(), 42, &sample, 1, &keep).unwrap();
        let img = image::load_from_memory(&first).unwrap();
        assert!(
            img.width() <= THUMB && img.height() <= THUMB && img.width() == THUMB,
            "{}x{}",
            img.width(),
            img.height()
        );
        assert!(dir.path().join("42.jpg").exists());
        assert_eq!(thumbnail(dir.path(), 42, &sample, 1, &keep).unwrap(), first);
        let upright = image::load_from_memory(&thumbnail(dir.path(), 43, &sample, 6, &keep).unwrap()).unwrap();
        assert!(upright.height() > upright.width(), "orientation 6 turns it portrait");
    }

    /// 66913.jpg was made for a photo of a dropped event; the photo given its id later
    /// showed it. The cache from before ids were unique is set aside and every picture made again.
    #[test]
    fn a_cache_from_before_unique_ids_is_made_again() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("cache").join("thumbs");
        let write = |path: &Path| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"another photo").unwrap();
        };
        write(&dir.join("66913.jpg"));
        write(&dir.join("eyes").join("66913_0.5000_0.2500.jpg"));
        write(&dir.join("portraits").join("66913.jpg"));
        write(&dir.join("videos").join("7.jpg"));
        write(&dir.join("videos").join("3070.jpg"));

        forget_reused_ids(&dir, &[3070]).unwrap();
        assert_eq!(cached(&dir, 66913), None, "made again from the photo");
        assert!(!dir.join("eyes").exists() && !dir.join("portraits").exists());
        assert!(!dir.join("videos").join("7.jpg").exists(), "a found clip's is copied again from the camera's");
        assert_eq!(std::fs::read(dir.join("videos").join("3070.jpg")).unwrap(), b"another photo", "an imported clip's stays");

        // Made since: kept from then on.
        std::fs::write(dir.join("66913.jpg"), b"DSC00284").unwrap();
        forget_reused_ids(&dir, &[3070]).unwrap();
        assert_eq!(cached(&dir, 66913).as_deref(), Some(&b"DSC00284"[..]));
        let old = data.path().join("cache").join("thumbs-before-unique-ids");
        let start = std::time::Instant::now();
        while old.exists() && start.elapsed() < std::time::Duration::from_secs(5) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!old.exists(), "the old cache is removed");
    }

    #[test]
    fn a_new_cache_is_marked_at_once() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("thumbs");
        forget_reused_ids(&dir, &[]).unwrap();
        assert!(dir.join(UNIQUE_IDS).exists());
        assert!(!data.path().join("thumbs-before-unique-ids").exists(), "nothing to set aside");
    }

    #[test]
    fn a_clips_thumbnail_is_kept_by_its_id() {
        let dir = tempfile::tempdir().unwrap();
        let thumb = dir.path().join("C0397T01.JPG");
        std::fs::write(&thumb, b"jpeg").unwrap();
        assert!(keep_video_thumb(&dir.path().join("thumbs"), 12, &thumb));
        assert_eq!(std::fs::read(dir.path().join("thumbs").join("videos").join("12.jpg")).unwrap(), b"jpeg");
        // A thumbnail gone from the card is left out; nothing fails.
        assert!(!keep_video_thumb(&dir.path().join("thumbs"), 13, &dir.path().join("gone.JPG")));
        assert!(!dir.path().join("thumbs").join("videos").join("13.jpg").exists());
    }
}
