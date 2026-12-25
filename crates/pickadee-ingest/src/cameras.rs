//! Cameras plugged in by USB in a mode Pickadee can't read. In MTP or PTP mode a camera gets
//! no drive letter, so it never shows as a card: Windows lists it as a portable device (the WPD
//! class) on the USB bus instead. One whose USB vendor makes cameras, and that Windows doesn't type
//! as something else (a Walkman is Sony's too), is reported by the name Windows gives it
//! ("ILCE-1M2"), so the page can say what to do. Phones and other portable devices are left out by
//! their vendor; a webcam, or a camera streaming as one (USB Streaming), is in the camera class,
//! never looked at here; a card in Mass Storage mode is a drive, read as a card.
//! Only the device list and its registry entries are read: the camera itself is never opened.

/// USB vendor IDs of camera makers (from the IDs their devices report), and whether the maker's
/// cameras have a USB mode that makes them a drive (Sony's Mass Storage, Fujifilm's USB card
/// reader, Panasonic's PC(Storage), OM System's Storage, Ricoh's MSC). Canon's, Nikon's, Leica's
/// and GoPro's don't: theirs are read in a card reader.
pub const CAMERA_MAKERS: &[(u16, &str, bool)] = &[
    (0x054C, "Sony", true),
    (0x04A9, "Canon", false),
    (0x04B0, "Nikon", false),
    (0x04CB, "Fujifilm", true),
    (0x04DA, "Panasonic", true),
    (0x07B4, "Olympus", true),
    (0x1A98, "Leica", false),
    (0x25FB, "Ricoh Imaging", true),
    (0x2672, "GoPro", false),
];

/// A camera plugged in by USB in a mode with no drive letter.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UsbCamera {
    /// As Windows names it: the camera's model ("ILCE-1M2").
    pub name: String,
    /// Its device instance ID, which also tells one camera from another of the same model.
    pub id: String,
    /// Its maker's cameras can be switched to a mode that makes them a drive (Mass Storage).
    pub mass_storage: bool,
}

/// The USB vendor ID in a device instance ID (`USB\VID_054C&PID_0EEB\A1B2C3D4E5F6`).
pub fn usb_vendor(instance_id: &str) -> Option<u16> {
    let upper = instance_id.to_ascii_uppercase();
    let at = upper.find("VID_")? + 4;
    let hex = upper.get(at..at + 4)?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(hex, 16).ok()
}

/// Whether the device type Windows keeps for a portable device (`PortableDeviceType`, the
/// WPD_DEVICE_TYPES value) can be a camera: a camera (1), a video camera (4), generic (0), or none
/// kept. A media player (2), a phone (3), an organiser (5) or an audio recorder (6) is not.
pub fn may_be_camera(device_type: Option<u32>) -> bool {
    matches!(device_type, None | Some(0) | Some(1) | Some(4))
}

/// A portable device seen on the USB bus is a camera Pickadee can't read when its vendor makes
/// cameras and Windows doesn't type it as something else. `name` is what Windows calls it; a blank
/// one reads "Camera".
pub fn camera_of(instance_id: &str, name: &str, device_type: Option<u32>) -> Option<UsbCamera> {
    if !instance_id.get(..4)?.eq_ignore_ascii_case("USB\\") || !may_be_camera(device_type) {
        return None;
    }
    let vendor = usb_vendor(instance_id)?;
    let (_, _, mass_storage) = CAMERA_MAKERS.iter().find(|(v, _, _)| *v == vendor)?;
    let name = name.trim();
    Some(UsbCamera {
        name: if name.is_empty() { "Camera".to_string() } else { name.to_string() },
        id: instance_id.to_string(),
        mass_storage: *mass_storage,
    })
}

/// The cameras plugged in by USB in MTP or PTP mode now, sorted. Empty off Windows.
pub fn unreadable_cameras() -> Vec<UsbCamera> {
    #[cfg(windows)]
    {
        let mut out: Vec<UsbCamera> = win::present_usb_portable_devices()
            .iter()
            .filter_map(|d| camera_of(&d.id, &d.name, d.device_type))
            .collect();
        out.sort();
        out.dedup_by(|a, b| a.id == b.id);
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DICS_FLAG_GLOBAL, DIGCF_PRESENT, DIREG_DEV, GUID_DEVCLASS_WPD, SP_DEVINFO_DATA, SPDRP_DEVICEDESC,
        SPDRP_FRIENDLYNAME, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
        SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceRegistryPropertyW, SetupDiOpenDevRegKey,
    };
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Registry::{KEY_READ, REG_DWORD, RegCloseKey, RegQueryValueExW};

    /// A portable device present now.
    pub struct PortableDevice {
        /// Its device instance ID.
        pub id: String,
        /// Its friendly name, else its description.
        pub name: String,
        /// `PortableDeviceType` from its hardware key ("Device Parameters"), when Windows keeps one.
        pub device_type: Option<u32>,
    }

    fn text(buf: &[u16]) -> String {
        String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
    }

    /// A string property of the device, or None.
    fn property(set: isize, info: &SP_DEVINFO_DATA, prop: u32) -> Option<String> {
        let mut buf = vec![0u16; 256];
        let mut need = 0u32;
        // SAFETY: buf is valid for its length in bytes; info came from SetupDiEnumDeviceInfo on set.
        let ok = unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                set,
                info,
                prop,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                (buf.len() * 2) as u32,
                &mut need,
            )
        };
        (ok != 0).then(|| text(&buf)).filter(|s| !s.trim().is_empty())
    }

    /// The device's `PortableDeviceType`, read from its hardware key, or None.
    fn device_type(set: isize, info: &SP_DEVINFO_DATA) -> Option<u32> {
        // SAFETY: info came from SetupDiEnumDeviceInfo on set; the key is only read, then closed.
        let key = unsafe { SetupDiOpenDevRegKey(set, info, DICS_FLAG_GLOBAL, 0, DIREG_DEV, KEY_READ) };
        if key.is_null() || key == INVALID_HANDLE_VALUE {
            return None;
        }
        let name: Vec<u16> = "PortableDeviceType".encode_utf16().chain(Some(0)).collect();
        let mut kind = 0u32;
        let mut value = 0u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: value is a u32 and size says so; name is NUL-terminated.
        let found = unsafe {
            RegQueryValueExW(
                key,
                name.as_ptr(),
                std::ptr::null(),
                &mut kind,
                (&mut value as *mut u32).cast(),
                &mut size,
            )
        };
        // SAFETY: key came from SetupDiOpenDevRegKey above.
        unsafe { RegCloseKey(key) };
        (found == 0 && kind == REG_DWORD).then_some(value)
    }

    /// The present portable devices enumerated by the USB bus. A drive's portable-device entry is
    /// enumerated by software (`SWD\WPDBUSENUM\…`), so it isn't one.
    pub fn present_usb_portable_devices() -> Vec<PortableDevice> {
        present_portable_devices(Some("USB"))
    }

    /// The present portable devices, of one enumerator or of all.
    pub fn present_portable_devices(enumerator: Option<&str>) -> Vec<PortableDevice> {
        let wide: Option<Vec<u16>> = enumerator.map(|e| e.encode_utf16().chain(Some(0)).collect());
        let enumerator = wide.as_ref().map_or(std::ptr::null(), |w| w.as_ptr());
        // SAFETY: a valid class GUID and a NUL-terminated enumerator (or none); no window.
        let set = unsafe { SetupDiGetClassDevsW(&GUID_DEVCLASS_WPD, enumerator, std::ptr::null_mut(), DIGCF_PRESENT) };
        if set == -1 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for i in 0.. {
            let mut info = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            // SAFETY: set is a valid device information set; info is sized as required.
            if unsafe { SetupDiEnumDeviceInfo(set, i, &mut info) } == 0 {
                break;
            }
            let mut id = vec![0u16; 512];
            let mut need = 0u32;
            // SAFETY: id holds 512 UTF-16 units.
            if unsafe { SetupDiGetDeviceInstanceIdW(set, &info, id.as_mut_ptr(), id.len() as u32, &mut need) } == 0 {
                continue;
            }
            let name = property(set, &info, SPDRP_FRIENDLYNAME)
                .or_else(|| property(set, &info, SPDRP_DEVICEDESC))
                .unwrap_or_default();
            out.push(PortableDevice { id: text(&id), name, device_type: device_type(set, &info) });
        }
        // SAFETY: set came from SetupDiGetClassDevsW.
        unsafe { SetupDiDestroyDeviceInfoList(set) };
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A1: &str = r"USB\VID_054C&PID_0EEB\A1B2C3D4E5F6";

    #[test]
    fn the_vendor_is_read_from_the_instance_id() {
        assert_eq!(usb_vendor(A1), Some(0x054C));
        assert_eq!(usb_vendor(r"usb\vid_04a9&pid_32b4\0123"), Some(0x04A9), "any case");
        assert_eq!(usb_vendor(r"USB\VID_054C&PID_0EEC&MI_02\6&20D42E8D&0&0002"), Some(0x054C));
        assert_eq!(usb_vendor(r"SWD\WPDBUSENUM\_??_USBSTOR#DISK&VEN_SONY&PROD_DSC"), None, "no VID");
        assert_eq!(usb_vendor(r"USB\VID_05"), None, "cut short");
        assert_eq!(usb_vendor(r"USB\VID_ZZZZ&PID_0001\1"), None, "not hex");
    }

    #[test]
    fn a_camera_maker_s_portable_device_on_usb_is_a_camera() {
        // The A1 II in MTP mode, as this computer listed it on 2026-12-06 (PortableDeviceType 1).
        let a1 = camera_of(A1, "ILCE-1M2", Some(1)).unwrap();
        assert_eq!(a1, UsbCamera { name: "ILCE-1M2".into(), id: A1.into(), mass_storage: true });
        assert_eq!(camera_of(r"USB\VID_04B0&PID_0450\1", " Z 8 ", Some(1)).unwrap().name, "Z 8", "trimmed");
        assert_eq!(camera_of(r"USB\VID_2672&PID_0059\1", "", None).unwrap().name, "Camera", "no name");
        assert!(camera_of(A1, "ILCE-1M2", None).is_some(), "no type kept");
        assert!(camera_of(A1, "FDR-AX700", Some(4)).is_some(), "a video camera");
        assert!(camera_of(A1, "ILCE-1M2", Some(0)).is_some(), "generic");
    }

    #[test]
    fn a_camera_says_whether_its_maker_has_a_mass_storage_mode() {
        assert!(camera_of(A1, "ILCE-1M2", Some(1)).unwrap().mass_storage, "Sony");
        assert!(camera_of(r"USB\VID_04CB&PID_02E3\1", "X-T5", Some(1)).unwrap().mass_storage, "Fujifilm");
        assert!(!camera_of(r"USB\VID_04A9&PID_32F5\1", "Canon EOS R5", Some(1)).unwrap().mass_storage, "Canon");
        assert!(!camera_of(r"USB\VID_04B0&PID_0450\1", "Z 8", Some(1)).unwrap().mass_storage, "Nikon");
    }

    #[test]
    fn phones_players_and_drives_are_not_cameras() {
        assert_eq!(camera_of(r"USB\VID_05AC&PID_12A8\abc", "Apple iPhone", Some(1)), None, "an iPhone is typed a camera");
        assert_eq!(camera_of(r"USB\VID_04E8&PID_6860\R58M", "Galaxy S24", Some(3)), None);
        assert_eq!(camera_of(r"USB\VID_18D1&PID_4EE1\9A1", "Pixel 9", Some(1)), None, "a phone in PTP mode");
        assert_eq!(camera_of(r"USB\VID_0FCE&PID_01F4\CB5", "Xperia 1 VI", Some(3)), None, "Sony phones have their own vendor ID");
        // Sony's Walkman shares the cameras' vendor ID; Windows types it a media player.
        assert_eq!(camera_of(r"USB\VID_054C&PID_0E6E\104", "NW-A306", Some(2)), None);
        assert_eq!(camera_of(r"USB\VID_054C&PID_0E6E\104", "ICD-UX570", Some(6)), None, "an audio recorder");
        // A card in Mass Storage mode also has a portable-device entry, made by software for its drive.
        assert_eq!(
            camera_of(r"SWD\WPDBUSENUM\_??_USBSTOR#DISK&VEN_SONY&PROD_DSC&REV_1.00#A1B2C3D4E5F6&0#{53F56307}", "E:\\", None),
            None
        );
        assert_eq!(camera_of("", "x", None), None);
    }

    /// What this computer has plugged in now (`--ignored --nocapture`): every portable device (a camera's
    /// drives too, whose entries software makes), those on the USB bus, and the cameras among them.
    /// The A1 II in MTP mode prints as a camera.
    #[test]
    #[ignore]
    fn print_unreadable_cameras() {
        #[cfg(windows)]
        {
            for d in win::present_portable_devices(None) {
                println!("portable device: {} | {} | type {:?}", d.name, d.id, d.device_type);
            }
            for d in win::present_usb_portable_devices() {
                println!("on USB: {} | {} | type {:?}", d.name, d.id, d.device_type);
            }
        }
        println!("cameras: {:?}", unreadable_cameras());
    }
}
