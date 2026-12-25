//! HEIF photos: a camera's `.HIF`, a phone's `.HEIC`, and one saved as `.jpg`. Windows' own
//! decoder makes JPEGs of one, upright, and `io` gives them as it gives a raw's embedded JPEGs: a small
//! one from the preview inside the file (a camera's is 1616 px wide), and the full-size one. No HEVC
//! decoder comes with Pickadee: on a computer without Microsoft's, and elsewhere than on Windows, a HEIF photo
//! can't be read, and `NoDecoder` tells that from a damaged file.

use std::path::Path;

/// The extensions of HEIF photos, upper case.
pub const HEIF_EXTENSIONS: &[&str] = &["HIF", "HEIC", "HEIF"];

/// Whether a file starting with `head` is a HEIF photo of HEVC pictures (AVIF isn't).
pub fn is_heif(head: &[u8]) -> bool {
    head.len() >= 12
        && &head[4..8] == b"ftyp"
        && matches!(&head[8..12], b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"mif1" | b"msf1")
}

/// Whether the file at `path` is named as a HEIF photo.
pub fn named_heif(path: &Path) -> bool {
    path.extension().is_some_and(|ext| HEIF_EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// This computer has nothing that decodes a HEIF photo.
#[derive(Debug)]
pub struct NoDecoder;

impl std::fmt::Display for NoDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no HEIF decoder on this computer")
    }
}

impl std::error::Error for NoDecoder {}

/// The HEIF photo `heif` (all its bytes) as a JPEG, turned upright as its container says: from the preview
/// inside it when that is at least `small` px on its longer side, else at full size.
#[cfg(not(windows))]
pub fn heif_jpeg(_heif: &[u8], _small: Option<u32>) -> anyhow::Result<Vec<u8>> {
    Err(NoDecoder.into())
}

#[cfg(windows)]
pub use wic::heif_jpeg;

#[cfg(windows)]
mod wic {
    use std::sync::Mutex;

    use anyhow::{Context, Result};
    use windows::Win32::Foundation::{WINCODEC_ERR_COMPONENTINITIALIZEFAILURE, WINCODEC_ERR_COMPONENTNOTFOUND};
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::StructuredStorage::{IPropertyBag2, PROPBAG2};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IStream,
        STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
    };
    use windows::Win32::UI::Shell::SHCreateMemStream;
    use windows::core::{HRESULT, Interface, PWSTR, w};

    use super::NoDecoder;

    const QUALITY: f32 = 0.92;

    /// Full-size pictures are made one at a time: one takes 200 MB at 66 MP, and two at once take as long as
    /// one after the other, the decoder using every core.
    static FULL_SIZE: Mutex<()> = Mutex::new(());

    /// COM on this thread for as long as it lives. A thread that has it in another mode keeps that one.
    struct Com(bool);

    impl Com {
        fn on() -> Com {
            // SAFETY: undone in `drop`, on this same thread (`Com` never leaves `heif_jpeg`).
            Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: pairs with the successful CoInitializeEx in `on`.
                unsafe { CoUninitialize() };
            }
        }
    }

    /// The HEIF photo `heif` (all its bytes) as a JPEG, turned upright as its container says: from the
    /// preview inside it when that is at least `small` px on its longer side, else at full size.
    pub fn heif_jpeg(heif: &[u8], small: Option<u32>) -> Result<Vec<u8>> {
        let _com = Com::on();
        // SAFETY: plain COM calls; every object made in `convert` is gone before `_com`.
        unsafe { convert(heif, small) }.map_err(|e| {
            // Without the HEIF extension no decoder takes the file; without the HEVC one its picture has none.
            let missing = [WINCODEC_ERR_COMPONENTNOTFOUND, WINCODEC_ERR_COMPONENTINITIALIZEFAILURE, CODEC_NOT_FOUND];
            match e.downcast_ref::<windows::core::Error>() {
                Some(w) if missing.contains(&w.code()) => e.context(NoDecoder),
                _ => e.context("Windows could not decode the HEIF photo"),
            }
        })
    }

    /// Media Foundation's MF_E_TOPO_CODEC_NOT_FOUND.
    const CODEC_NOT_FOUND: HRESULT = HRESULT(0xC00D_5212_u32 as i32);

    /// # Safety
    /// COM must be initialised on this thread.
    unsafe fn convert(heif: &[u8], small: Option<u32>) -> Result<Vec<u8>> {
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let input = SHCreateMemStream(Some(heif)).context("no memory for the photo")?;
            let frame =
                wic.CreateDecoderFromStream(&input, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
            let size = |of: &IWICBitmapSource| -> windows::core::Result<(u32, u32)> {
                let (mut width, mut height) = (0, 0);
                of.GetSize(&mut width, &mut height)?;
                Ok((width, height))
            };
            let preview = small.and_then(|least| {
                let preview = frame.GetThumbnail().ok()?;
                let (width, height) = size(&preview).ok()?;
                (width.max(height) >= least).then_some(preview)
            });
            let whole = preview.is_none();
            let picture = match preview {
                Some(preview) => preview,
                None => frame.cast()?,
            };
            let _one = whole.then(|| FULL_SIZE.lock().unwrap_or_else(|e| e.into_inner()));
            let (width, height) = size(&picture)?;

            let out = SHCreateMemStream(None).context("no memory for the JPEG")?;
            let encoder = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
            encoder.Initialize(&out, WICBitmapEncoderNoCache)?;
            let (mut target, mut options) = (None, None);
            encoder.CreateNewFrame(&mut target, &mut options)?;
            let (target, options): (IWICBitmapFrameEncode, IPropertyBag2) =
                (target.context("no JPEG frame")?, options.context("no JPEG options")?);
            let quality = PROPBAG2 { pstrName: PWSTR(w!("ImageQuality").as_ptr().cast_mut()), ..Default::default() };
            options.Write(1, &quality, &QUALITY.into())?;
            target.Initialize(&options)?;
            target.SetSize(width, height)?;
            // The colour profile goes along, as in a camera's own JPEG.
            let mut profile = [Some(wic.CreateColorContext()?)];
            let mut profiles = 0;
            if frame.GetColorContexts(&mut profile, &mut profiles).is_ok() && profiles > 0 {
                let _ = target.SetColorContexts(&profile);
            }
            target.WriteSource(&WICConvertBitmapSource(&GUID_WICPixelFormat24bppBGR, &picture)?, std::ptr::null())?;
            target.Commit()?;
            encoder.Commit()?;
            read_all(&out)
        }
    }

    /// # Safety
    /// As `convert`: it reads the stream made there.
    unsafe fn read_all(stream: &IStream) -> Result<Vec<u8>> {
        unsafe {
            let mut stat = STATSTG::default();
            stream.Stat(&mut stat, STATFLAG_NONAME)?;
            stream.Seek(0, STREAM_SEEK_SET, None)?;
            let mut bytes = vec![0u8; stat.cbSize as usize];
            let mut read = 0;
            stream.Read(bytes.as_mut_ptr().cast(), bytes.len() as u32, Some(&mut read)).ok()?;
            anyhow::ensure!(read as usize == bytes.len(), "the JPEG came back short");
            Ok(bytes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heif_is_known_by_its_start_and_by_its_name() {
        assert!(is_heif(b"\0\0\0\x18ftypheic\0\0") && is_heif(b"\0\0\0\x28ftypheix\0\0"));
        assert!(!is_heif(b"\0\0\0\x1cftypavif\0\0") && !is_heif(b"\0\0\0\x1cftypqt  ") && !is_heif(b"\0\0"));
        assert!(named_heif(Path::new("a/DSC1.HIF")) && named_heif(Path::new("IMG.heic")) && !named_heif(Path::new("a.jpg")));
        let broken = heif_jpeg(b"\0\0\0\x18ftypheic\0\0\0\0mif1heic", None);
        assert!(broken.is_err());
    }

    /// With real HEIF photos in the folder `PICKADEE_TEST_HEIF`: each has its full-size JPEG and a small
    /// one, both of the same shape and turned the same way.
    #[test]
    fn a_real_heif_gives_its_jpegs() {
        let Some(dir) = std::env::var_os("PICKADEE_TEST_HEIF") else {
            eprintln!("PICKADEE_TEST_HEIF not set, skipping");
            return;
        };
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if !named_heif(&path) {
                continue;
            }
            let size = |jpeg: &[u8]| crate::jpeg_size(jpeg).unwrap();
            let full = size(&crate::read_embedded_jpeg(&path).unwrap());
            let small = size(&crate::read_small_jpeg(&path, 320).unwrap());
            assert!(small.0.max(small.1) >= 320 && full.0 >= small.0, "{path:?} {full:?} {small:?}");
            let shape = |(w, h): (u32, u32)| f64::from(w) / f64::from(h);
            assert!((shape(full) / shape(small) - 1.0).abs() < 0.01, "{path:?} {full:?} {small:?}");
            let m = crate::read_metadata_any(&crate::read_head(&path).unwrap()).unwrap();
            assert!(m.capture.is_some() && m.model.is_some() && m.orientation == Some(1), "{m:?}");
        }
    }
}
