//! Which device a card is from, for its folder in the event (video import design, §2.1): an action
//! camera's card has its `DCIM` folders named after it (`100GOPRO`); every other card is a camera's.

use std::path::Path;

use pickadee_library::DEVICE_DIRS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Camera,
    GoPro,
}

impl Device {
    /// The device's folder in an event.
    pub fn dir(self) -> &'static str {
        match self {
            Device::Camera => DEVICE_DIRS[0],
            Device::GoPro => DEVICE_DIRS[1],
        }
    }
}

/// The device of the card at `root`, from the names of its `DCIM` folders.
pub fn card_device(root: &Path) -> Device {
    let Ok(entries) = std::fs::read_dir(root.join("DCIM")) else { return Device::Camera };
    let gopro = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .any(|e| e.file_name().to_string_lossy().to_ascii_uppercase().ends_with("GOPRO"));
    if gopro { Device::GoPro } else { Device::Camera }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{gopro_card, sony_card};

    #[test]
    fn a_gopro_card_is_told_by_its_dcim_folders() {
        let sony = tempfile::tempdir().unwrap();
        sony_card(sony.path());
        assert_eq!(card_device(sony.path()), Device::Camera);
        let gopro = tempfile::tempdir().unwrap();
        gopro_card(gopro.path());
        assert_eq!(card_device(gopro.path()), Device::GoPro);
        assert_eq!(card_device(&gopro.path().join("nothing")), Device::Camera, "no DCIM");
        let odd = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(odd.path().join("DCIM/GOPRO_SHOTS")).unwrap();
        assert_eq!(card_device(odd.path()), Device::Camera, "only a DCF folder ending in GOPRO counts");
        assert_eq!((Device::Camera.dir(), Device::GoPro.dir()), ("camera", "gopro"));
    }
}
