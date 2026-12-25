//! Mounted volumes worth scanning, and free space.

use std::io;
use std::path::{Path, PathBuf};

#[cfg(windows)]
mod win {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetLogicalDrives() -> u32;
        pub fn GetDriveTypeW(root: *const u16) -> u32;
        pub fn SetErrorMode(mode: u32) -> u32;
        pub fn GetDiskFreeSpaceExW(dir: *const u16, avail: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }

    pub fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain(Some(0)).collect()
    }

    pub const DRIVE_REMOVABLE: u32 = 2;
    pub const DRIVE_FIXED: u32 = 3;
}

/// Stop Windows from showing "There is no disk in the drive" dialogs when an empty reader slot is probed.
pub fn init() {
    #[cfg(windows)]
    // SAFETY: plain Win32 call with constant flags.
    unsafe {
        win::SetErrorMode(0x0001 | 0x8000);
    }
}

/// Removable and fixed drives except the system drive (Windows), or `/Volumes/*` except the boot volume (macOS).
pub fn mounted_volumes() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_ascii_uppercase();
        // SAFETY: no arguments.
        let mask = unsafe { win::GetLogicalDrives() };
        (0..26u8)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| format!("{}:", (b'A' + i) as char))
            .filter(|d| *d != system)
            .filter(|d| {
                let root = win::wide(std::ffi::OsStr::new(&format!("{d}\\")));
                // SAFETY: root is NUL-terminated.
                let t = unsafe { win::GetDriveTypeW(root.as_ptr()) };
                t == win::DRIVE_REMOVABLE || t == win::DRIVE_FIXED
            })
            .map(|d| PathBuf::from(format!("{d}\\")))
            .collect()
    }
    #[cfg(target_os = "macos")]
    {
        let Ok(rd) = std::fs::read_dir("/Volumes") else {
            return Vec::new();
        };
        rd.flatten()
            .map(|e| e.path())
            .filter(|p| p.canonicalize().map(|c| c != Path::new("/")).unwrap_or(false))
            .collect()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Vec::new()
    }
}

/// The drives a folder can be picked on: every one with a letter but a CD's, the system's and those that are
/// a share too (Windows), or the root (macOS). None is read.
pub fn drives() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        const NO_ROOT: u32 = 1;
        const CD: u32 = 5;
        // SAFETY: no arguments.
        let mask = unsafe { win::GetLogicalDrives() };
        (0..26u8)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| format!("{}:\\", (b'A' + i) as char))
            .filter(|d| {
                let root = win::wide(std::ffi::OsStr::new(d));
                // SAFETY: root is NUL-terminated.
                let kind = unsafe { win::GetDriveTypeW(root.as_ptr()) };
                kind > NO_ROOT && kind != CD
            })
            .map(PathBuf::from)
            .collect()
    }
    #[cfg(not(windows))]
    {
        vec![PathBuf::from("/")]
    }
}

fn normalized(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let s = s.trim_end_matches('/');
    if cfg!(any(windows, target_os = "macos")) { s.to_lowercase() } else { s.to_string() }
}

/// True when `path` is `vol` or inside it.
pub fn is_under(path: &Path, vol: &Path) -> bool {
    let (p, v) = (normalized(path), normalized(vol));
    p == v || p.starts_with(&format!("{v}/"))
}

/// `E:\` for a path that is exactly a drive letter's root, upper-cased; None for anything else (a
/// folder, `E:` alone, a network share).
#[cfg(windows)]
fn drive_root(path: &Path) -> Option<String> {
    use std::path::{Component, Prefix};
    let mut parts = path.components();
    let letter = match parts.next()? {
        Component::Prefix(p) => match p.kind() {
            Prefix::Disk(l) | Prefix::VerbatimDisk(l) => l.to_ascii_uppercase() as char,
            _ => return None,
        },
        _ => return None,
    };
    match (parts.next(), parts.next()) {
        (Some(Component::RootDir), None) => Some(format!("{letter}:\\")),
        _ => None,
    }
}

/// True only for the root of a removable drive (`E:\` of an SD card in its reader): what a card
/// clear may touch. A fixed drive, a folder or a share is not one, even holding a `DCIM`. False off
/// Windows.
pub fn is_removable_root(path: &Path) -> bool {
    #[cfg(windows)]
    {
        let Some(root) = drive_root(path) else { return false };
        let w = win::wide(std::ffi::OsStr::new(&root));
        // SAFETY: w is NUL-terminated.
        unsafe { win::GetDriveTypeW(w.as_ptr()) == win::DRIVE_REMOVABLE }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

/// How a card's reader is linked: a reader on a USB 2 port can't go faster than about 40 MB/s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbLink {
    Usb2,
    Usb3OrFaster,
    /// Not on USB: a built-in reader, a SATA or NVMe disk.
    NotUsb,
    /// It couldn't be told.
    Unknown,
}

// Windows asks the USB hub (below); macOS doesn't tell the link yet, so these go unused there.
/// `USB_NODE_CONNECTION_INFORMATION_EX_V2` flags: operating at SuperSpeed or higher, and capable of it.
#[cfg_attr(not(windows), allow(dead_code))]
const OPERATING_AT_SUPERSPEED: u32 = 0x1;
#[cfg_attr(not(windows), allow(dead_code))]
const SUPERSPEED_CAPABLE: u32 = 0x2;
/// `USB_DEVICE_SPEED`: UsbLowSpeed 0, UsbFullSpeed 1, UsbHighSpeed 2, UsbSuperSpeed 3.
#[cfg_attr(not(windows), allow(dead_code))]
const USB_HIGH_SPEED: u8 = 2;
#[cfg_attr(not(windows), allow(dead_code))]
const USB_SUPER_SPEED: u8 = 3;

/// The link of a USB device from what its hub says about its port: `speed` from
/// `IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX`, `v2_flags` from its `_V2` (None when the hub
/// doesn't answer it, as USB 2 hubs don't). A reader linked at USB 1 is slower still: also Usb2.
#[cfg_attr(not(windows), allow(dead_code))]
fn link_of(speed: Option<u8>, v2_flags: Option<u32>) -> UsbLink {
    if let Some(f) = v2_flags {
        if f & OPERATING_AT_SUPERSPEED != 0 {
            return UsbLink::Usb3OrFaster;
        }
        // A USB 3 reader that isn't operating at SuperSpeed is on a USB 2 port (or cable). A USB 3
        // reader on a USB 3 root hub can say UsbHighSpeed in `speed` while these flags say
        // SuperSpeed: the flags win (seen on a Realtek USB 3 reader, 2026-11-28).
        if f & SUPERSPEED_CAPABLE != 0 {
            return UsbLink::Usb2;
        }
    }
    match speed {
        Some(s) if s >= USB_SUPER_SPEED => UsbLink::Usb3OrFaster,
        Some(s) if s <= USB_HIGH_SPEED => UsbLink::Usb2,
        _ => UsbLink::Unknown,
    }
}

/// The strings of a REG_MULTI_SZ-style list (`a\0b\0\0`), as CfgMgr32 returns interface paths.
#[cfg_attr(not(windows), allow(dead_code))]
fn multi_sz(buf: &[u16]) -> Vec<String> {
    buf.split(|&c| c == 0).take_while(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

/// How the reader of the volume holding `card_root` (`E:\`) is linked. From the drive letter to its
/// disk (`IOCTL_STORAGE_GET_DEVICE_NUMBER`), its device instance (SetupAPI), up the device tree
/// (`CM_Get_Parent`) to the USB device on a hub's port, then the hub's word on that port's speed.
/// Anything that fails is Unknown, never a guess; a tree with no USB hub above the disk is NotUsb.
/// Unknown off Windows.
pub fn usb_link(card_root: &Path) -> UsbLink {
    #[cfg(windows)]
    {
        usb::link(card_root).unwrap_or(UsbLink::Unknown)
    }
    #[cfg(not(windows))]
    {
        let _ = card_root;
        UsbLink::Unknown
    }
}

#[cfg(windows)]
mod usb {
    use std::ffi::c_void;
    use std::path::{Component, Path, Prefix};

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_DRP_ADDRESS, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_DevNode_Registry_PropertyW, CM_Get_Device_IDW,
        CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL,
        CM_Locate_DevNodeW, CONFIGRET, CR_NO_SUCH_DEVNODE, CR_SUCCESS, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
        SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    };
    use windows_sys::Win32::Devices::Usb::{
        GUID_DEVINTERFACE_USB_HUB, IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX,
        IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX_V2, USB_NODE_CONNECTION_INFORMATION_EX,
        USB_NODE_CONNECTION_INFORMATION_EX_V2, USB_PIPE_INFO,
    };
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{
        GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_GET_DEVICE_NUMBER, STORAGE_DEVICE_NUMBER,
    };

    use super::{UsbLink, link_of, multi_sz};

    /// Up to this many levels between the disk and the USB device (disk, USBSTOR or SCSI, a
    /// composite interface, the device); more means something unexpected.
    const MAX_DEPTH: usize = 16;
    /// `USB_PROTOCOLS`: Usb110 | Usb200 | Usb300.
    const PROTOCOLS: u32 = 0x7;
    /// Pipes the EX answer has room for (a device has at most 30 endpoints besides endpoint 0).
    const MAX_PIPES: usize = 32;

    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: a handle this module opened and owns.
            unsafe { CloseHandle(self.0) };
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// Opens a device for IOCTLs only (no read or write access, so no admin rights are needed).
    fn open(path: &str) -> Option<Handle> {
        let w = wide(path);
        // SAFETY: w is NUL-terminated; the other pointers may be null.
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        (h != INVALID_HANDLE_VALUE).then_some(Handle(h))
    }

    /// `code` with no input and `T` out.
    fn ioctl_out<T: Default>(h: &Handle, code: u32) -> Option<T> {
        let mut out = T::default();
        let mut got = 0u32;
        // SAFETY: out is valid for size_of::<T>() bytes; no input; no overlapped I/O.
        let ok = unsafe {
            DeviceIoControl(
                h.0,
                code,
                std::ptr::null(),
                0,
                &mut out as *mut T as *mut c_void,
                size_of::<T>() as u32,
                &mut got,
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(out)
    }

    fn device_number(h: &Handle) -> Option<(u32, u32)> {
        let n: STORAGE_DEVICE_NUMBER = ioctl_out(h, IOCTL_STORAGE_GET_DEVICE_NUMBER)?;
        Some((n.DeviceType, n.DeviceNumber))
    }

    fn drive_letter(p: &Path) -> Option<char> {
        match p.components().next()? {
            Component::Prefix(x) => match x.kind() {
                Prefix::Disk(l) | Prefix::VerbatimDisk(l) => Some(l.to_ascii_uppercase() as char),
                _ => None,
            },
            _ => None,
        }
    }

    /// The device instance of the disk numbered `number`, among the present disk interfaces.
    fn disk_devinst(number: (u32, u32)) -> Option<u32> {
        // SAFETY: a valid GUID; null enumerator and window.
        let set = unsafe {
            SetupDiGetClassDevsW(
                &GUID_DEVINTERFACE_DISK,
                std::ptr::null(),
                std::ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
        };
        if set == -1 {
            return None;
        }
        let mut found = None;
        for i in 0.. {
            let mut iface =
                SP_DEVICE_INTERFACE_DATA { cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            // SAFETY: set is a valid device information set and iface sized as required.
            if unsafe { SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &GUID_DEVINTERFACE_DISK, i, &mut iface) }
                == 0
            {
                break;
            }
            let mut need = 0u32;
            // SAFETY: a size query: no detail buffer.
            unsafe {
                SetupDiGetDeviceInterfaceDetailW(set, &iface, std::ptr::null_mut(), 0, &mut need, std::ptr::null_mut())
            };
            if need == 0 {
                continue;
            }
            // u32-aligned buffer for SP_DEVICE_INTERFACE_DETAIL_DATA_W.
            let mut buf = vec![0u32; (need as usize).div_ceil(4)];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            // SAFETY: buf holds `need` bytes; cbSize is the struct's fixed size, as the API requires.
            unsafe { (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 };
            let mut info = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            // SAFETY: detail points at `need` bytes; info is sized as required.
            if unsafe { SetupDiGetDeviceInterfaceDetailW(set, &iface, detail, need, std::ptr::null_mut(), &mut info) }
                == 0
            {
                continue;
            }
            // The device path is NUL-terminated UTF-16 after cbSize.
            let words = &buf_u16(&buf)[2..];
            let path = String::from_utf16_lossy(&words[..words.iter().position(|&c| c == 0).unwrap_or(words.len())]);
            if open(&path).and_then(|h| device_number(&h)) == Some(number) {
                found = Some(info.DevInst);
                break;
            }
        }
        // SAFETY: set came from SetupDiGetClassDevsW.
        unsafe { SetupDiDestroyDeviceInfoList(set) };
        found
    }

    fn buf_u16(buf: &[u32]) -> &[u16] {
        // SAFETY: u16 has a lower alignment than u32 and the length is doubled.
        unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u16, buf.len() * 2) }
    }

    fn device_id(devinst: u32) -> Option<Vec<u16>> {
        let mut buf = vec![0u16; 512];
        // SAFETY: buf holds 512 UTF-16 units.
        (unsafe { CM_Get_Device_IDW(devinst, buf.as_mut_ptr(), buf.len() as u32, 0) } == CR_SUCCESS).then_some(buf)
    }

    /// The hub interface paths of the device `devinst`: empty when it isn't a hub.
    fn hub_paths(devinst: u32) -> Option<Vec<String>> {
        let id = device_id(devinst)?;
        let mut len = 0u32;
        // SAFETY: id is NUL-terminated; len is a valid out-pointer.
        if unsafe {
            CM_Get_Device_Interface_List_SizeW(
                &mut len,
                &GUID_DEVINTERFACE_USB_HUB,
                id.as_ptr(),
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            )
        } != CR_SUCCESS
        {
            return None;
        }
        let mut buf = vec![0u16; len.max(1) as usize];
        // SAFETY: buf holds len UTF-16 units.
        if unsafe {
            CM_Get_Device_Interface_ListW(
                &GUID_DEVINTERFACE_USB_HUB,
                id.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            )
        } != CR_SUCCESS
        {
            return None;
        }
        Some(multi_sz(&buf))
    }

    /// A device's parent, or what having none means.
    enum Up {
        Parent(u32),
        /// No parent, and that answer is final: the link it gives.
        Ends(UsbLink),
    }

    /// What a failed `CM_Get_Parent` (`cr`) means: the top of the tree, only when the node is the
    /// root and the answer is CR_NO_SUCH_DEVNODE, ends a walk that met no hub (NotUsb); any other
    /// failure can't be told (Unknown).
    pub(super) fn without_parent(cr: CONFIGRET, at_root: bool) -> UsbLink {
        if cr == CR_NO_SUCH_DEVNODE && at_root { UsbLink::NotUsb } else { UsbLink::Unknown }
    }

    fn root() -> Option<u32> {
        let mut r = 0u32;
        // SAFETY: r is a valid out-pointer; a null device ID locates the root.
        (unsafe { CM_Locate_DevNodeW(&mut r, std::ptr::null(), CM_LOCATE_DEVNODE_NORMAL) } == CR_SUCCESS).then_some(r)
    }

    fn parent(devinst: u32) -> Up {
        let mut p = 0u32;
        // SAFETY: p is a valid out-pointer.
        match unsafe { CM_Get_Parent(&mut p, devinst, 0) } {
            CR_SUCCESS => Up::Parent(p),
            cr => Up::Ends(without_parent(cr, root() == Some(devinst))),
        }
    }

    /// The hub port a USB device is on (its address, for a device on a hub).
    fn port(devinst: u32) -> Option<u32> {
        let mut v = 0u32;
        let mut len = size_of::<u32>() as u32;
        // SAFETY: v is a u32 buffer of len bytes.
        let r = unsafe {
            CM_Get_DevNode_Registry_PropertyW(
                devinst,
                CM_DRP_ADDRESS,
                std::ptr::null_mut(),
                &mut v as *mut u32 as *mut c_void,
                &mut len,
                0,
            )
        };
        (r == CR_SUCCESS && v > 0).then_some(v)
    }

    /// `code` with one buffer, `len` bytes at `buf`, for both its input and its output.
    ///
    /// # Safety
    /// `buf` must be valid for reads and writes of `len` bytes, and nothing else may use it meanwhile.
    unsafe fn ioctl_in_place(h: &Handle, code: u32, buf: *mut c_void, len: u32) -> bool {
        let mut got = 0u32;
        // SAFETY: the caller's buffer, as input and output; no overlapped I/O.
        unsafe { DeviceIoControl(h.0, code, buf, len, buf, len, &mut got, std::ptr::null_mut()) != 0 }
    }

    /// What the hub at `hub_path` says about its port `port`.
    fn port_link(hub_path: &str, port: u32) -> Option<UsbLink> {
        let hub = open(hub_path)?;
        // Room for the device's open pipes after the fixed part (one pipe is in it), u32-aligned.
        let bytes = size_of::<USB_NODE_CONNECTION_INFORMATION_EX>() + (MAX_PIPES - 1) * size_of::<USB_PIPE_INFO>();
        let mut ex = vec![0u32; bytes.div_ceil(4)];
        ex[0] = port; // ConnectionIndex, the struct's first field.
        let len = (ex.len() * 4) as u32;
        // SAFETY: ex is owned here and `len` bytes long.
        let speed =
            unsafe { ioctl_in_place(&hub, IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX, ex.as_mut_ptr().cast(), len) }
                .then(|| {
                    // SAFETY: ex holds at least the fixed struct; it is packed, so read it unaligned.
                    unsafe { std::ptr::read_unaligned(ex.as_ptr() as *const USB_NODE_CONNECTION_INFORMATION_EX) }.Speed
                });
        let mut v2 = USB_NODE_CONNECTION_INFORMATION_EX_V2 {
            ConnectionIndex: port,
            Length: size_of::<USB_NODE_CONNECTION_INFORMATION_EX_V2>() as u32,
            ..Default::default()
        };
        v2.SupportedUsbProtocols.ul = PROTOCOLS;
        let p = (&raw mut v2).cast::<c_void>();
        // SAFETY: p is v2, owned here, and nothing else touches v2 during the call.
        let ok = unsafe { ioctl_in_place(&hub, IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX_V2, p, v2.Length) };
        // SAFETY: reading the u32 view of the flags union.
        let flags = ok.then_some(unsafe { v2.Flags.ul });
        match link_of(speed, flags) {
            UsbLink::Unknown => None,
            l => Some(l),
        }
    }

    pub fn link(card_root: &Path) -> Option<UsbLink> {
        let letter = drive_letter(card_root)?;
        let volume = open(&format!(r"\\.\{letter}:"))?;
        let number = device_number(&volume)?;
        drop(volume);
        let mut node = disk_devinst(number)?;
        for _ in 0..MAX_DEPTH {
            let up = match parent(node) {
                Up::Parent(p) => p,
                // The top of the tree without a hub on the way: not a USB disk.
                Up::Ends(UsbLink::Unknown) => return None,
                Up::Ends(l) => return Some(l),
            };
            let hubs = hub_paths(up)?;
            if let Some(hub) = hubs.first() {
                // `node` is the USB device on one of the hub's ports.
                return port_link(hub, port(node)?);
            }
            node = up;
        }
        None
    }
}

/// Volumes with a camera folder at the root (`DCIM`, `PRIVATE` …), not holding a destination.
pub fn candidate_cards(markers: &[String], destinations: &[PathBuf]) -> Vec<PathBuf> {
    mounted_volumes()
        .into_iter()
        .filter(|v| !destinations.iter().any(|d| is_under(d, v)))
        .filter(|v| has_camera_folder(v, markers))
        .collect()
}

/// The volume has one of the camera folders `markers` at its root.
pub fn has_camera_folder(volume: &Path, markers: &[String]) -> bool {
    markers.iter().any(|m| volume.join(m).is_dir())
}

/// A disk's size and the part of it free for this user, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskSpace {
    pub free: u64,
    pub total: u64,
}

/// The disk holding `path`, a file or a folder (or its nearest existing parent); a network share gives
/// the size of the disk behind it. An error when the disk gives no size.
pub fn disk_space(path: &Path) -> io::Result<DiskSpace> {
    // Windows answers for a folder only: a file's path is an error there.
    let mut dir = path;
    while !dir.is_dir() {
        dir = dir.parent().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no existing parent"))?;
    }
    let space;
    #[cfg(windows)]
    {
        let w = win::wide(dir.as_os_str());
        let (mut free, mut total) = (0u64, 0u64);
        // SAFETY: w is NUL-terminated; the first two out-pointers are valid, the last may be null.
        let ok = unsafe { win::GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        space = DiskSpace { free, total };
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(dir.as_os_str().as_bytes())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        // SAFETY: c is a valid C string and st a valid out-pointer.
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let block = st.f_frsize as u64;
        space = DiskSpace { free: st.f_bavail as u64 * block, total: st.f_blocks as u64 * block };
    }
    if space.total == 0 {
        return Err(io::Error::other("the disk gives no size"));
    }
    Ok(space)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under() {
        assert!(is_under(Path::new(r"D:\Media\unload"), Path::new(r"D:\")));
        assert!(is_under(Path::new(r"d:\media"), Path::new(r"D:\")));
        assert!(!is_under(Path::new(r"E:\x"), Path::new(r"D:\")));
        assert!(!is_under(Path::new("/Volumes/SD2/x"), Path::new("/Volumes/SD")));
    }

    #[test]
    fn the_drives_have_the_systems_and_are_whole_paths() {
        let drives = drives();
        assert!(drives.iter().all(|d| d.is_absolute() && d.parent().is_none()), "{drives:?}");
        let here = std::env::temp_dir();
        assert!(drives.iter().any(|d| is_under(&here, d)), "{drives:?}");
    }

    #[cfg(windows)]
    #[test]
    fn only_a_drive_letter_root_is_a_volume_root() {
        assert_eq!(drive_root(Path::new(r"E:\")).as_deref(), Some(r"E:\"));
        assert_eq!(drive_root(Path::new(r"e:\")).as_deref(), Some(r"E:\"));
        assert_eq!(drive_root(Path::new(r"E:")), None, "relative to E:'s current folder");
        assert_eq!(drive_root(Path::new(r"E:\DCIM")), None);
        assert_eq!(drive_root(Path::new(r"E:\backups\card")), None);
        assert_eq!(drive_root(Path::new(r"\\nas\share")), None);
        assert_eq!(drive_root(Path::new(r"\\nas\share\")), None);
        assert_eq!(drive_root(Path::new("card")), None);
    }

    #[test]
    fn a_fixed_drive_or_a_folder_is_not_a_removable_root() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_removable_root(dir.path()));
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        assert!(!is_removable_root(Path::new(&format!("{system}\\"))), "the system drive is fixed");
        assert!(!is_removable_root(Path::new(&format!("{system}\\Windows"))));
    }

    #[test]
    fn link_from_the_hub_s_answers() {
        // The _V2 flags first: operating at SuperSpeed, or a USB 3 reader that isn't.
        assert_eq!(link_of(Some(2), Some(OPERATING_AT_SUPERSPEED | SUPERSPEED_CAPABLE)), UsbLink::Usb3OrFaster);
        assert_eq!(link_of(None, Some(OPERATING_AT_SUPERSPEED)), UsbLink::Usb3OrFaster);
        assert_eq!(link_of(Some(3), Some(SUPERSPEED_CAPABLE)), UsbLink::Usb2);
        assert_eq!(link_of(None, Some(SUPERSPEED_CAPABLE)), UsbLink::Usb2);
        // Flags that say neither (a USB 2 reader): the EX speed decides.
        assert_eq!(link_of(Some(2), Some(0)), UsbLink::Usb2);
        assert_eq!(link_of(Some(3), Some(0)), UsbLink::Usb3OrFaster);
        assert_eq!(link_of(Some(2), None), UsbLink::Usb2);
        assert_eq!(link_of(Some(1), None), UsbLink::Usb2, "full speed is slower still");
        assert_eq!(link_of(Some(0), None), UsbLink::Usb2);
        assert_eq!(link_of(Some(3), None), UsbLink::Usb3OrFaster);
        assert_eq!(link_of(Some(4), None), UsbLink::Usb3OrFaster);
        assert_eq!(link_of(None, None), UsbLink::Unknown);
        assert_eq!(link_of(None, Some(0)), UsbLink::Unknown);
        // As this computer's hub answered (2026-11-28): a Realtek USB 3 reader at SuperSpeed, and a
        // SuperSpeed+ capable SSD linked at High Speed.
        assert_eq!(link_of(Some(2), Some(0b0011)), UsbLink::Usb3OrFaster);
        assert_eq!(link_of(Some(2), Some(0b1010)), UsbLink::Usb2);
    }

    #[cfg(windows)]
    #[test]
    fn only_the_root_without_a_parent_is_not_usb() {
        use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{CR_FAILURE, CR_NO_SUCH_DEVNODE};
        assert_eq!(usb::without_parent(CR_NO_SUCH_DEVNODE, true), UsbLink::NotUsb);
        assert_eq!(usb::without_parent(CR_NO_SUCH_DEVNODE, false), UsbLink::Unknown, "a node that went away");
        assert_eq!(usb::without_parent(CR_FAILURE, true), UsbLink::Unknown);
        assert_eq!(usb::without_parent(CR_FAILURE, false), UsbLink::Unknown);
    }

    #[test]
    fn multi_sz_lists() {
        let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(multi_sz(&w("a\0bc\0\0")), ["a", "bc"]);
        assert_eq!(multi_sz(&w("\\\\?\\usb#hub\0\0")), ["\\\\?\\usb#hub"]);
        assert!(multi_sz(&w("\0")).is_empty());
        assert!(multi_sz(&[]).is_empty());
        assert_eq!(multi_sz(&w("a")), ["a"], "an unterminated last string");
    }

    #[test]
    fn a_folder_or_a_share_is_never_usb2() {
        let dir = tempfile::tempdir().unwrap();
        assert_ne!(usb_link(dir.path()), UsbLink::Usb2);
        assert_eq!(usb_link(Path::new(r"\\nas\share")), UsbLink::Unknown);
        assert_eq!(usb_link(Path::new("relative")), UsbLink::Unknown);
    }

    /// Smoke test of the Win32 walk: prints every mounted volume's link (`--ignored --nocapture`).
    #[test]
    #[ignore]
    fn print_usb_links() {
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let mut all = mounted_volumes();
        all.insert(0, PathBuf::from(format!("{system}\\")));
        for v in all {
            println!("{}: {:?}", v.display(), usb_link(&v));
        }
    }

    #[test]
    fn disk_space_of_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("catalog.sqlite");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(disk_space(&file).unwrap().total, disk_space(dir.path()).unwrap().total);
    }

    #[test]
    fn disk_space_of_missing_child() {
        let dir = tempfile::tempdir().unwrap();
        let d = disk_space(&dir.path().join("a/b/c")).unwrap();
        assert!(d.free > 0 && d.total >= d.free, "{d:?}");
    }
}
