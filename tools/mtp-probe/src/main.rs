//! Read-only look at cameras and other portable devices through Windows Portable Devices, the API
//! behind MTP. Each device is opened for reading only, so nothing on it can change.
//!
//! Usage: mtp-probe [--device <part of its name>] [--heads N] [--full N] [--chunk <KB>]
//!
//! Lists every portable device. For each MTP one (or the one named): whether it takes the delete
//! command, its storages, its folders with their files per extension, whether its files say they
//! can be deleted, how long listing took, how long reading the first 512 KB of N raws takes (what
//! a card scan reads), and the MB/s of reading N whole raws.

use std::collections::BTreeMap;
use std::time::Instant;

use windows::Win32::Devices::PortableDevices::*;
use windows::Win32::Foundation::{E_FAIL, GENERIC_READ, PROPERTYKEY};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IStream,
};
use windows_core::{GUID, HSTRING, PCWSTR, PWSTR, Result, w};

/// What a card scan reads of each photo.
const HEAD: usize = 512 * 1024;
/// `STGM_READ`.
const STGM_READ: u32 = 0;
/// `--chunk <KB>`, when given.
static CHUNK_KB: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
static OPTIMAL_SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct Item {
    id: String,
    path: String,
    size: u64,
    can_delete: Option<bool>,
    created: Option<String>,
}

/// A string WPD allocated, as a Rust string; frees it.
fn take(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: a NUL-terminated string WPD allocated with CoTaskMemAlloc, freed once here.
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const core::ffi::c_void)) };
    s
}

/// A manager call that fills a caller's buffer: asked once for the length, then for the text.
fn manager_string(f: impl Fn(PWSTR, *mut u32) -> Result<()>) -> String {
    let mut len = 0u32;
    let _ = f(PWSTR::null(), &mut len);
    if len == 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize];
    if f(PWSTR(buf.as_mut_ptr()), &mut len).is_err() {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
}

fn s(v: &IPortableDeviceValues, k: &PROPERTYKEY) -> Option<String> {
    unsafe { v.GetStringValue(k) }.ok().map(take)
}

fn u64v(v: &IPortableDeviceValues, k: &PROPERTYKEY) -> Option<u64> {
    unsafe { v.GetUnsignedLargeIntegerValue(k) }.ok()
}

fn u32v(v: &IPortableDeviceValues, k: &PROPERTYKEY) -> Option<u32> {
    unsafe { v.GetUnsignedIntegerValue(k) }.ok()
}

fn b(v: &IPortableDeviceValues, k: &PROPERTYKEY) -> Option<bool> {
    unsafe { v.GetBoolValue(k) }.ok().map(|b| b.as_bool())
}

fn g(v: &IPortableDeviceValues, k: &PROPERTYKEY) -> Option<GUID> {
    unsafe { v.GetGuidValue(k) }.ok()
}

/// Any value as text (dates included).
fn text(v: &IPortableDeviceValues, k: &PROPERTYKEY) -> Option<String> {
    let pv = unsafe { v.GetValue(k) }.ok()?;
    unsafe { PropVariantToStringAlloc(&pv) }.ok().map(take)
}

fn gb(v: Option<u64>) -> f64 {
    v.unwrap_or(0) as f64 / 1e9
}

fn devices(mgr: &IPortableDeviceManager) -> Result<Vec<String>> {
    let mut n = 0u32;
    unsafe { mgr.GetDevices(std::ptr::null_mut(), &mut n)? };
    let mut ids = vec![PWSTR::null(); n as usize];
    unsafe { mgr.GetDevices(ids.as_mut_ptr(), &mut n)? };
    Ok(ids.into_iter().take(n as usize).map(take).collect())
}

/// Opens a device for reading only: nothing on it can be changed through this handle.
fn open(id: &str) -> Result<IPortableDevice> {
    unsafe {
        let info: IPortableDeviceValues = CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)?;
        info.SetStringValue(&WPD_CLIENT_NAME, w!("Pickadee MTP probe"))?;
        info.SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 1)?;
        info.SetUnsignedIntegerValue(&WPD_CLIENT_MINOR_VERSION, 0)?;
        info.SetUnsignedIntegerValue(&WPD_CLIENT_REVISION, 0)?;
        info.SetUnsignedIntegerValue(&WPD_CLIENT_DESIRED_ACCESS, GENERIC_READ.0)?;
        let dev: IPortableDevice = CoCreateInstance(&PortableDeviceFTM, None, CLSCTX_INPROC_SERVER)?;
        let h = HSTRING::from(id);
        dev.Open(PCWSTR(h.as_ptr()), &info)?;
        Ok(dev)
    }
}

fn keys(list: &[PROPERTYKEY]) -> Result<IPortableDeviceKeyCollection> {
    let k: IPortableDeviceKeyCollection =
        unsafe { CoCreateInstance(&PortableDeviceKeyCollection, None, CLSCTX_INPROC_SERVER)? };
    for key in list {
        unsafe { k.Add(key)? };
    }
    Ok(k)
}

fn values(props: &IPortableDeviceProperties, id: &str, k: &IPortableDeviceKeyCollection) -> Result<IPortableDeviceValues> {
    let h = HSTRING::from(id);
    unsafe { props.GetValues(PCWSTR(h.as_ptr()), k) }
}

fn children(content: &IPortableDeviceContent, parent: &str) -> Result<Vec<String>> {
    let h = HSTRING::from(parent);
    let e = unsafe { content.EnumObjects(0, PCWSTR(h.as_ptr()), None::<&IPortableDeviceValues>)? };
    let mut out = Vec::new();
    loop {
        let mut batch = [PWSTR::null(); 64];
        let mut got = 0u32;
        let hr = unsafe { e.Next(&mut batch, &mut got) };
        out.extend(batch[..got as usize].iter().map(|p| take(*p)));
        hr.ok()?;
        // S_FALSE: fewer than asked for, the end.
        if hr.0 != 0 || got == 0 {
            break;
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn walk(
    content: &IPortableDeviceContent,
    props: &IPortableDeviceProperties,
    keys: &IPortableDeviceKeyCollection,
    parent: &str,
    path: &str,
    depth: usize,
    files: &mut Vec<Item>,
    folders: &mut BTreeMap<String, BTreeMap<String, usize>>,
) -> Result<()> {
    for id in children(content, parent)? {
        let v = values(props, &id, keys)?;
        let name = s(&v, &WPD_OBJECT_ORIGINAL_FILE_NAME).or_else(|| s(&v, &WPD_OBJECT_NAME)).unwrap_or_else(|| id.clone());
        let kind = g(&v, &WPD_OBJECT_CONTENT_TYPE);
        let here = format!("{path}/{name}");
        if kind == Some(WPD_CONTENT_TYPE_FOLDER) || kind == Some(WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT) {
            folders.entry(here.clone()).or_default();
            if depth < 8 {
                walk(content, props, keys, &id, &here, depth + 1, files, folders)?;
            }
        } else {
            let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_uppercase()).unwrap_or_default();
            *folders.entry(path.to_string()).or_default().entry(ext).or_default() += 1;
            files.push(Item {
                id,
                path: here,
                size: u64v(&v, &WPD_OBJECT_SIZE).unwrap_or(0),
                can_delete: b(&v, &WPD_OBJECT_CAN_DELETE),
                created: text(&v, &WPD_OBJECT_DATE_CREATED),
            });
        }
    }
    Ok(())
}

/// Reads up to `limit` bytes of an object's default resource, then lets the stream go. Returns the
/// bytes read.
fn read(res: &IPortableDeviceResources, id: &str, limit: usize) -> Result<usize> {
    let h = HSTRING::from(id);
    let mut optimal = 0u32;
    let mut stream: Option<IStream> = None;
    unsafe { res.GetStream(PCWSTR(h.as_ptr()), &WPD_RESOURCE_DEFAULT, STGM_READ, &mut optimal, &mut stream)? };
    let stream = stream.ok_or_else(|| windows_core::Error::from(E_FAIL))?;
    // `--chunk <KB>` overrides the size the driver says suits it.
    let chunk = match CHUNK_KB.get().copied().flatten() {
        Some(kb) => kb * 1024,
        None => (optimal as usize).clamp(64 * 1024, 4 * 1024 * 1024),
    };
    if !OPTIMAL_SHOWN.swap(true, std::sync::atomic::Ordering::Relaxed) {
        println!("   the driver's optimal buffer: {} KB; reading {} KB at a time", optimal / 1024, chunk / 1024);
    }
    let mut buf = vec![0u8; chunk];
    let mut total = 0usize;
    while total < limit {
        let want = chunk.min(limit - total) as u32;
        let mut got = 0u32;
        unsafe { stream.Read(buf.as_mut_ptr().cast(), want, Some(&mut got)) }.ok()?;
        if got == 0 {
            break;
        }
        total += got as usize;
    }
    Ok(total)
}

fn probe(
    dev: &IPortableDevice,
    content: &IPortableDeviceContent,
    props: &IPortableDeviceProperties,
    heads: usize,
    full: usize,
) -> Result<()> {
    let cmds = unsafe { dev.Capabilities()?.GetSupportedCommands()? };
    let mut n = 0u32;
    unsafe { cmds.GetCount(&mut n as *mut u32 as *const u32)? };
    let mut delete_cmd = false;
    for i in 0..n {
        let mut k = PROPERTYKEY::default();
        unsafe { cmds.GetAt(i, &mut k as *mut PROPERTYKEY as *const PROPERTYKEY)? };
        let d = WPD_COMMAND_OBJECT_MANAGEMENT_DELETE_OBJECTS;
        if k.fmtid == d.fmtid && k.pid == d.pid {
            delete_cmd = true;
        }
    }
    println!("   takes the delete command: {delete_cmd} ({n} commands)");

    let sk = keys(&[
        WPD_OBJECT_NAME,
        WPD_STORAGE_DESCRIPTION,
        WPD_STORAGE_CAPACITY,
        WPD_STORAGE_FREE_SPACE_IN_BYTES,
        WPD_STORAGE_ACCESS_CAPABILITY,
    ])?;
    let fk = keys(&[
        WPD_OBJECT_NAME,
        WPD_OBJECT_ORIGINAL_FILE_NAME,
        WPD_OBJECT_CONTENT_TYPE,
        WPD_OBJECT_SIZE,
        WPD_OBJECT_CAN_DELETE,
        WPD_OBJECT_DATE_CREATED,
    ])?;
    let t = Instant::now();
    let mut files = Vec::new();
    let mut folders = BTreeMap::new();
    for sid in children(content, "DEVICE")? {
        let v = values(props, &sid, &sk)?;
        let name = s(&v, &WPD_OBJECT_NAME).unwrap_or_else(|| sid.clone());
        // WPD_STORAGE_ACCESS_CAPABILITY: 0 read-write, 1 read-only without delete, 2 read-only with delete.
        println!(
            "   storage {name} ({sid}): {} | {:.1} GB, {:.1} GB free | access {:?}",
            s(&v, &WPD_STORAGE_DESCRIPTION).unwrap_or_default(),
            gb(u64v(&v, &WPD_STORAGE_CAPACITY)),
            gb(u64v(&v, &WPD_STORAGE_FREE_SPACE_IN_BYTES)),
            u32v(&v, &WPD_STORAGE_ACCESS_CAPABILITY),
        );
        walk(content, props, &fk, &sid, &name, 0, &mut files, &mut folders)?;
    }
    let listed = t.elapsed().as_secs_f64();
    let bytes: u64 = files.iter().map(|f| f.size).sum();
    println!("   listed {} files ({:.1} GB) in {listed:.1} s", files.len(), bytes as f64 / 1e9);
    for (folder, exts) in &folders {
        let what = exts.iter().map(|(e, n)| format!("{n} {e}")).collect::<Vec<_>>().join(", ");
        println!("     {folder}{}", if what.is_empty() { "/".to_string() } else { format!(": {what}") });
    }
    let said = |want: Option<bool>| files.iter().filter(|f| f.can_delete == want).count();
    println!(
        "   files that say they can be deleted: {} yes, {} no, {} not said",
        said(Some(true)),
        said(Some(false)),
        said(None)
    );
    for f in files.iter().take(3) {
        println!("     e.g. {} | {} bytes | created {}", f.path, f.size, f.created.as_deref().unwrap_or("-"));
    }

    let res = unsafe { content.Transfer()? };
    let raws: Vec<&Item> = files.iter().filter(|f| f.path.to_ascii_uppercase().ends_with(".ARW")).collect();
    if raws.is_empty() {
        println!("   no ARW to read");
        return Ok(());
    }
    if heads > 0 {
        let step = (raws.len() / heads).max(1);
        let mut ms = Vec::new();
        for f in raws.iter().step_by(step).take(heads) {
            let t = Instant::now();
            let got = read(&res, &f.id, HEAD)?;
            ms.push(t.elapsed().as_secs_f64() * 1000.0);
            if got < HEAD.min(f.size as usize) {
                println!("     short read of {}: {got} bytes", f.path);
            }
        }
        let avg = ms.iter().sum::<f64>() / ms.len() as f64;
        let (lo, hi) = ms.iter().fold((f64::MAX, 0f64), |(lo, hi), &m| (lo.min(m), hi.max(m)));
        println!(
            "   first 512 KB of {} raws: {avg:.0} ms each on average ({lo:.0} to {hi:.0} ms); all {} raws would take about {:.0} s",
            ms.len(),
            raws.len(),
            avg * raws.len() as f64 / 1000.0
        );
    }
    // Whole raws from the middle of the card, away from the ones whose heads were read.
    let (mut all_bytes, mut all_s) = (0usize, 0f64);
    for f in raws.iter().skip(raws.len() / 2 + 7).take(full) {
        let t = Instant::now();
        let got = read(&res, &f.id, usize::MAX)?;
        let secs = t.elapsed().as_secs_f64();
        println!("     {}: {:.1} MB in {secs:.2} s = {:.1} MB/s", f.path, got as f64 / 1e6, got as f64 / 1e6 / secs);
        all_bytes += got;
        all_s += secs;
    }
    if all_s > 0.0 {
        let mbs = all_bytes as f64 / 1e6 / all_s;
        println!("   whole raws: {mbs:.1} MB/s; the card's {:.1} GB would take {:.0} min", bytes as f64 / 1e9, bytes as f64 / 1e6 / mbs / 60.0);
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let heads: usize = flag("--heads").and_then(|v| v.parse().ok()).unwrap_or(20);
    let full: usize = flag("--full").and_then(|v| v.parse().ok()).unwrap_or(3);
    let want = flag("--device").map(|s| s.to_lowercase());
    let _ = CHUNK_KB.set(flag("--chunk").and_then(|v| v.parse().ok()));

    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let mgr: IPortableDeviceManager = unsafe { CoCreateInstance(&PortableDeviceManager, None, CLSCTX_INPROC_SERVER)? };
    let ids = devices(&mgr)?;
    println!("{} portable devices", ids.len());
    for id in &ids {
        let h = HSTRING::from(id.as_str());
        let p = PCWSTR(h.as_ptr());
        let name = manager_string(|b, n| unsafe { mgr.GetDeviceFriendlyName(p, b, n) });
        let maker = manager_string(|b, n| unsafe { mgr.GetDeviceManufacturer(p, b, n) });
        let desc = manager_string(|b, n| unsafe { mgr.GetDeviceDescription(p, b, n) });
        println!("\n== {name} | {maker} | {desc}\n   {id}");
        let dev = match open(id) {
            Ok(d) => d,
            Err(e) => {
                println!("   can't open: {e}");
                continue;
            }
        };
        let content = unsafe { dev.Content()? };
        let props = unsafe { content.Properties()? };
        let dk = keys(&[WPD_DEVICE_PROTOCOL, WPD_DEVICE_MODEL, WPD_DEVICE_FIRMWARE_VERSION, WPD_DEVICE_TYPE])?;
        let dv = unsafe { props.GetValues(WPD_DEVICE_OBJECT_ID, &dk)? };
        let protocol = s(&dv, &WPD_DEVICE_PROTOCOL).unwrap_or_default();
        // WPD_DEVICE_TYPE: 0 generic, 1 camera, 2 media player, 3 phone, 4 video, 5 PIM, 6 audio recorder.
        println!(
            "   protocol {protocol} | model {} | firmware {} | type {:?}",
            s(&dv, &WPD_DEVICE_MODEL).unwrap_or_default(),
            s(&dv, &WPD_DEVICE_FIRMWARE_VERSION).unwrap_or_default(),
            u32v(&dv, &WPD_DEVICE_TYPE)
        );
        let named = want.as_ref().is_some_and(|w| name.to_lowercase().contains(w) || id.to_lowercase().contains(w));
        let mtp = protocol.to_ascii_uppercase().starts_with("MTP");
        if !(named || (want.is_none() && mtp)) {
            println!("   (not looked into: not MTP; --device <name> looks anyway)");
            continue;
        }
        if let Err(e) = probe(&dev, &content, &props, heads, full) {
            println!("   stopped: {e}");
        }
    }
    Ok(())
}
