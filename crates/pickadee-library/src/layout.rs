//! The folders Pickadee makes inside an event folder (video import design, §2): one per device
//! (`camera`, `gopro`) holding that device's photos, its `_Rejects` and its `Video` folder, whose
//! camera proxies sit in `Video\Proxy`. Files keep their camera's names, so a second, different file
//! of one name goes to the device's next folder (`camera-2`). Events laid out the old way hold photos
//! directly.

use std::path::{Path, PathBuf};

use crate::moves::{REJECTS_DIR, is_rejects_dir};

/// A device's folder in an event: a camera's card, an action camera's card.
pub const DEVICE_DIRS: &[&str] = &["camera", "gopro"];
/// A device's videos, beside its photos.
pub const VIDEO_DIR: &str = "Video";
/// The camera proxies of a `Video` folder, under the originals' names.
pub const PROXY_DIR: &str = "Proxy";

/// A device's `n`th folder in an event: `camera`, then `camera-2`, `camera-3` ….
pub fn numbered_device_dir(device: &str, n: u32) -> String {
    if n <= 1 { device.to_string() } else { format!("{device}-{n}") }
}

/// Whether `name` is one of the device folders (`camera`, `gopro`, `camera-2`), in any case.
pub fn is_device_dir(name: &str) -> bool {
    let device = match name.rsplit_once('-') {
        Some((device, n)) if n.parse::<u32>().is_ok_and(|v| v >= 2 && v.to_string() == n) => device,
        _ => name,
    };
    DEVICE_DIRS.iter().any(|d| device.eq_ignore_ascii_case(d))
}

/// Where a photo of the event at `event_folder` goes when rejected: the `_Rejects` of the device
/// folder that holds it (`<event>\camera\_Rejects`), else the event's own `_Rejects`.
pub fn rejects_dir_for(photo: &Path, event_folder: &Path) -> PathBuf {
    match photo.parent() {
        Some(dir)
            if dir.parent() == Some(event_folder)
                && dir.file_name().and_then(|n| n.to_str()).is_some_and(is_device_dir) =>
        {
            dir.join(REJECTS_DIR)
        }
        _ => event_folder.join(REJECTS_DIR),
    }
}

/// Where a clip of a device's `Video` folder goes when its reject is confirmed:
/// `<device>\_Rejects\Video`. None for a clip in no `Video` folder (a found clip), or in one
/// that is already in a rejects folder.
pub fn video_rejects_dir(clip: &Path) -> Option<PathBuf> {
    let video = clip.parent()?;
    let named = video.file_name()?.to_str()?.eq_ignore_ascii_case(VIDEO_DIR);
    let device = video.parent()?;
    (named && !device.file_name()?.to_str().is_some_and(is_rejects_dir)).then(|| device.join(REJECTS_DIR).join(VIDEO_DIR))
}

/// Where a clip in `<device>\_Rejects\Video` goes back to: `<device>\Video`.
pub fn video_restore_dir(clip: &Path) -> Option<PathBuf> {
    let video = clip.parent()?;
    let rejects = video.parent()?;
    let ok = video.file_name()?.to_str()?.eq_ignore_ascii_case(VIDEO_DIR)
        && rejects.file_name()?.to_str()?.eq_ignore_ascii_case(REJECTS_DIR);
    ok.then(|| rejects.parent().map(|device| device.join(VIDEO_DIR))).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photo_in_a_device_folder_is_rejected_into_that_folder() {
        let ev = Path::new(r"\\nas\events\2026-11-26_Bay");
        assert_eq!(rejects_dir_for(&ev.join(r"camera\a.ARW"), ev), ev.join(r"camera\_Rejects"));
        assert_eq!(rejects_dir_for(&ev.join(r"Camera\a.ARW"), ev), ev.join(r"Camera\_Rejects"), "any case");
        assert_eq!(rejects_dir_for(&ev.join(r"gopro\a.JPG"), ev), ev.join(r"gopro\_Rejects"));
        assert_eq!(rejects_dir_for(&ev.join(r"camera-2\a.ARW"), ev), ev.join(r"camera-2\_Rejects"), "its next folder");
    }

    #[test]
    fn a_devices_next_folders_are_device_folders() {
        assert_eq!([1, 2, 3].map(|n| numbered_device_dir("camera", n)), ["camera", "camera-2", "camera-3"]);
        for name in ["camera", "camera-2", "GoPro-12"] {
            assert!(is_device_dir(name), "{name}");
        }
        for name in ["camera-1", "camera-02", "camera-", "camera-b", "camera2", "cameras", "others-2"] {
            assert!(!is_device_dir(name), "{name}");
        }
    }

    #[test]
    fn other_photos_are_rejected_into_the_events_rejects() {
        let ev = Path::new(r"\\nas\events\2026-11-26_Bay");
        assert_eq!(rejects_dir_for(&ev.join("a.ARW"), ev), ev.join("_Rejects"), "the old layout");
        assert_eq!(rejects_dir_for(&ev.join(r"others\a.ARW"), ev), ev.join("_Rejects"), "a folder of the user's");
        assert_eq!(rejects_dir_for(&ev.join(r"x\camera\a.ARW"), ev), ev.join("_Rejects"), "not directly in the event");
    }

    #[test]
    fn a_clip_goes_to_its_devices_rejects_video_and_back() {
        let cam = Path::new(r"\\nas\events\2026-11-26_Bay\camera");
        let clip = cam.join(r"Video\2026-11-26_090731_C0398.MP4");
        assert_eq!(video_rejects_dir(&clip), Some(cam.join(r"_Rejects\Video")));
        let rejected = cam.join(r"_Rejects\Video\2026-11-26_090731_C0398.MP4");
        assert_eq!(video_restore_dir(&rejected), Some(cam.join("Video")));
        assert_eq!(video_rejects_dir(&cam.join(r"CLIP\C0398.MP4")), None, "a found clip has no place there");
        assert_eq!(video_restore_dir(&clip), None, "not in _Rejects");
        assert_eq!(video_rejects_dir(&rejected), None, "already rejected");
    }
}
