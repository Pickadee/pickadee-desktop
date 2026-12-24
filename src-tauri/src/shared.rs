//! Hands decoded sensor data to the page through a WebView2 shared buffer (the stage 1 speed spike
//! measured ~50 ms here against ~650 ms for a custom-protocol body). The page receives a
//! "sharedbufferreceived" event whose additional data is the JSON below; it must take the buffer
//! inside the event handler and release it once uploaded.

//!
//! WebView2 is Windows' only: elsewhere (macOS' WebKit has no shared buffers) the raw view isn't
//! available yet and `post` says so; the camera's JPEG still shows.

use std::sync::Arc;

use anyhow::Result;
use tauri::{AppHandle, Runtime};

use crate::state::Decoded;

#[cfg(not(windows))]
pub fn post<R: Runtime>(
    _app: &AppHandle<R>,
    _label: &str,
    _id: i64,
    _orientation: u16,
    _decoded: Arc<Decoded>,
) -> Result<String> {
    anyhow::bail!("The raw view isn't available on this system yet: the camera's JPEG shows instead.")
}

/// Posts photo `id`'s sensor data to the window `label`; returns the copy time in ms as text.
#[cfg(windows)]
pub fn post<R: Runtime>(
    app: &AppHandle<R>,
    label: &str,
    id: i64,
    orientation: u16,
    decoded: Arc<Decoded>,
) -> Result<String> {
    use std::sync::mpsc;
    use std::time::Instant;

    use anyhow::Context;
    use tauri::Manager;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY, ICoreWebView2_17, ICoreWebView2Environment12,
    };
    use windows_core::{HSTRING, Interface};

    let img = &decoded.image;
    let meta = serde_json::json!({
        "id": id,
        "width": img.width,
        "height": img.height,
        "cfa": img.cfa,
        "black": img.black,
        "white": img.white,
        "wb": img.wb,
        "cam": decoded.cam,
        "exposure": decoded.exposure,
        "orientation": orientation,
        "histogram": {
            "bins": decoded.histogram.bins,
            "highlights": decoded.histogram.highlights,
            "shadows": decoded.histogram.shadows,
        },
        "readMs": decoded.read_ms,
        "decodeMs": decoded.decode_ms,
    })
    .to_string();
    let window = app.get_webview_window(label).context("no window to post to")?;
    let (tx, rx) = mpsc::channel();
    // WebView2 objects belong to the UI thread; with_webview runs the closure there.
    window.with_webview(move |webview| {
        let result = (|| -> Result<String> {
            let start = Instant::now();
            let data = &decoded.image.data;
            unsafe {
                let environment: ICoreWebView2Environment12 = webview.environment().cast()?;
                let len = data.len() * 2;
                let buffer = environment.CreateSharedBuffer(len as u64)?;
                let mut target: *mut u8 = std::ptr::null_mut();
                buffer.Buffer(&mut target)?;
                // x86-64 is little-endian: the u16 values are already in the order the page reads.
                std::ptr::copy_nonoverlapping(data.as_ptr().cast::<u8>(), target, len);
                let core: ICoreWebView2_17 = webview.controller().CoreWebView2()?.cast()?;
                core.PostSharedBufferToScript(
                    &buffer,
                    COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY,
                    &HSTRING::from(meta),
                )?;
            }
            Ok(crate::protocol::ms(start))
        })();
        let _ = tx.send(result);
    })?;
    rx.recv().context("the UI thread dropped the shared-buffer job")?
}
