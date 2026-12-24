//! Photos as JPEGs cropped around their animal, to post where an ID can be asked for:
//! the camera's full-size JPEG, turned upright, with the capture time and GPS in its EXIF. Written
//! into a folder the user picks, never over a file there.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use image::codecs::jpeg::JpegEncoder;
use pickadee_library::{DxoChoice, PhotoId};
use pickadee_raw::Capture;
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::commands::PhotoSummary;
use crate::export::write_free;
use crate::state::AppState;

const QUALITY: u8 = 92;
/// Room left around the animal on each side, as a share of its longer side.
const MARGIN: f64 = 0.25;

/// The crop (x, y, width, height) in pixels for a subject box in fractions: the box with the
/// margin around it, centred on it. Near an edge the margin shrinks on both sides.
fn around(b: [f64; 4], width: u32, height: u32) -> (u32, u32, u32, u32) {
    let (w, h) = (f64::from(width), f64::from(height));
    let (x0, y0, x1, y1) = (b[0] * w, b[1] * h, b[2] * w, b[3] * h);
    let margin = MARGIN * (x1 - x0).max(y1 - y0);
    let dx = margin.min(x0).min(w - x1).max(0.0);
    let dy = margin.min(y0).min(h - y1).max(0.0);
    let x = ((x0 - dx).round().max(0.0) as u32).min(width - 1);
    let y = ((y0 - dy).round().max(0.0) as u32).min(height - 1);
    let cw = ((x1 - x0 + 2.0 * dx).round() as u32).clamp(1, width - x);
    let ch = ((y1 - y0 + 2.0 * dy).round() as u32).clamp(1, height - y);
    (x, y, cw, ch)
}

/// A TIFF field: its tag, type, count and value bytes.
type Field = (u16, u16, u32, Vec<u8>);

/// An IFD written at `at` in a little-endian TIFF, values longer than 4 bytes after it.
fn ifd(fields: &[Field], at: usize) -> Vec<u8> {
    let mut data_at = at + 2 + 12 * fields.len() + 4;
    let mut head = (fields.len() as u16).to_le_bytes().to_vec();
    let mut data = Vec::new();
    for (tag, kind, count, value) in fields {
        head.extend(tag.to_le_bytes());
        head.extend(kind.to_le_bytes());
        head.extend(count.to_le_bytes());
        if value.len() <= 4 {
            let mut inline = value.clone();
            inline.resize(4, 0);
            head.extend(inline);
        } else {
            head.extend((data_at as u32).to_le_bytes());
            data.extend_from_slice(value);
            if value.len() % 2 == 1 {
                data.push(0);
            }
            data_at += value.len() + value.len() % 2;
        }
    }
    head.extend([0; 4]); // no next IFD
    head.extend(data);
    head
}

fn ascii(tag: u16, text: &str) -> Field {
    let mut v = text.as_bytes().to_vec();
    v.push(0);
    (tag, 2, v.len() as u32, v)
}

fn long(tag: u16, v: u32) -> Field {
    (tag, 4, 1, v.to_le_bytes().to_vec())
}

/// Degrees as degrees, minutes and seconds (to a ten-thousandth of a second), three rationals.
fn dms(tag: u16, degrees: f64) -> Field {
    let total = (degrees.abs() * 36_000_000.0).round() as u64;
    let parts = [(total / 36_000_000, 1), (total / 600_000 % 60, 1), (total % 600_000, 10_000u64)];
    let v = parts.iter().flat_map(|&(n, d)| [(n as u32).to_le_bytes(), (d as u32).to_le_bytes()]).flatten().collect();
    (tag, 5, 3, v)
}

/// The EXIF block of an upright JPEG: when it was taken and where.
fn exif(capture: Option<&Capture>, gps: Option<(f64, f64)>) -> Vec<u8> {
    let mut taken = Vec::new();
    let mut first: Vec<Field> = vec![(0x0112, 3, 1, 1u16.to_le_bytes().to_vec())];
    if let Some(c) = capture {
        let when = c.local.format("%Y:%m:%d %H:%M:%S").to_string();
        first.push(ascii(0x0132, &when));
        taken.push(ascii(0x9003, &when));
        if let Some(m) = c.offset_minutes {
            let sign = if m < 0 { '-' } else { '+' };
            taken.push(ascii(0x9011, &format!("{sign}{:02}:{:02}", m.abs() / 60, m.abs() % 60)));
        }
        taken.push(ascii(0x9291, &c.local.format("%3f").to_string()));
    }
    let place: Vec<Field> = gps.map_or_else(Vec::new, |(lat, lon)| {
        vec![
            (0x0000, 1, 4, vec![2, 3, 0, 0]),
            ascii(0x0001, if lat < 0.0 { "S" } else { "N" }),
            dms(0x0002, lat),
            ascii(0x0003, if lon < 0.0 { "W" } else { "E" }),
            dms(0x0004, lon),
        ]
    });
    // IFD0's length doesn't depend on where its pointers point: measured first, then placed.
    let pointers = |exif_at: u32, gps_at: u32| {
        let mut all = first.clone();
        all.push(long(0x8769, exif_at));
        if !place.is_empty() {
            all.push(long(0x8825, gps_at));
        }
        all
    };
    let exif_at = 8 + ifd(&pointers(0, 0), 8).len();
    let gps_at = exif_at + ifd(&taken, exif_at).len();
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    out.extend(ifd(&pointers(exif_at as u32, gps_at as u32), 8));
    out.extend(ifd(&taken, exif_at));
    if !place.is_empty() {
        out.extend(ifd(&place, gps_at));
    }
    out
}

/// The cropped JPEG of `jpeg` (a photo's full-size picture as stored) around `bbox`.
fn crop(jpeg: &[u8], orientation: u16, bbox: [f64; 4], exif: &[u8]) -> Result<Vec<u8>> {
    let img = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).context("decoding the JPEG")?;
    let (x, y, w, h) = around(bbox, img.width(), img.height());
    let upright = crate::thumbs::upright(img.crop_imm(x, y, w, h), orientation);
    let mut plain = Vec::new();
    JpegEncoder::new_with_quality(&mut plain, QUALITY).encode_image(&upright.to_rgb8())?;
    // The EXIF segment goes straight after the start of image.
    let mut out = plain[..2].to_vec();
    out.extend([0xFF, 0xE1]);
    out.extend(u16::try_from(exif.len() + 8)?.to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(exif);
    out.extend_from_slice(&plain[2..]);
    Ok(out)
}

/// One photo's crop, written into `folder` as `<its name>-crop.jpg`.
fn one(photo: &Path, orientation: u16, bbox: [f64; 4], folder: &Path) -> Result<PathBuf> {
    let head = pickadee_raw::read_head(photo).with_context(|| format!("reading {}", photo.display()))?;
    let capture = pickadee_raw::read_metadata_any(&head).ok().and_then(|m| m.capture);
    let jpeg = crate::state::load_full_jpeg(photo)?;
    let out = crop(&jpeg, orientation, bbox, &exif(capture.as_ref(), pickadee_raw::read_gps(&head)))?;
    let stem = photo.file_stem().context("a photo with no name")?.to_string_lossy();
    write_free(folder, &format!("{stem}-crop"), "jpg", &out)
}

/// What `export_crops` did.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cropped {
    pub written: usize,
    /// Photos left out: no animal was found in them.
    pub no_animal: usize,
    /// Why a photo couldn't be written, one line each.
    pub failed: Vec<String>,
    /// The photos exported, kept now.
    pub photos: Vec<PhotoSummary>,
}

/// Writes `photos` (of one event) as cropped JPEGs into `folder`, and keeps those written, as one
/// undoable action: exporting keeps.
#[tauri::command]
pub async fn export_crops(app: AppHandle, photos: Vec<i64>, folder: String) -> Result<Cropped, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let ids: Vec<PhotoId> = photos.into_iter().map(PhotoId).collect();
        let targets = {
            let lib = state.library.lock().unwrap();
            crate::commands::one_event(&lib, ids.iter().copied())?;
            let mut out = Vec::new();
            for &id in &ids {
                out.push((lib.photo(id)?, crate::lifelist::subject_box(&lib, id)?));
            }
            out
        };
        let paths: Vec<PathBuf> = targets.iter().map(|(p, _)| p.path.clone()).collect();
        crate::handoff::ensure_reachable(&state, &paths).map_err(anyhow::Error::msg)?;
        let folder = PathBuf::from(folder);
        if !folder.is_dir() {
            bail!("{} is not a folder.", folder.display());
        }
        let (mut written, mut no_animal, mut failed) = (Vec::new(), 0, Vec::new());
        for (photo, bbox) in targets {
            let Some(bbox) = bbox else {
                no_animal += 1;
                continue;
            };
            match one(&photo.path, photo.orientation, bbox, &folder) {
                Ok(_) => written.push(photo),
                Err(e) => failed.push(format!("{}: {e:#}", photo.original_name)),
            }
        }
        let lib = state.library.lock().unwrap();
        // A photo in _Rejects is copied but stays rejected.
        let kept: Vec<(PhotoId, Option<DxoChoice>)> = written
            .iter()
            .filter(|p| p.location == pickadee_library::Location::Event)
            .map(|p| (p.id, None))
            .collect();
        if let Some(&(first, _)) = kept.first() {
            let event = lib.photo(first)?.event;
            let done = lib.send(&kept)?.map(|action| (event, action));
            crate::commands::remember_on(&state.history, done);
        }
        Ok(Cropped {
            written: written.len(),
            no_animal,
            failed,
            photos: crate::commands::summaries(&lib, kept.iter().map(|k| k.0))?,
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e: anyhow::Error| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crop_is_centred_on_the_animal_with_room_around_it() {
        // 200 x 100 px at (400, 250): 50 px of margin on each side.
        assert_eq!(around([0.4, 0.5, 0.6, 0.7], 1000, 500), (350, 200, 300, 200));
        // At the left edge: no room sideways, so the animal stays in the middle.
        assert_eq!(around([0.0, 0.4, 0.2, 0.6], 1000, 500), (0, 150, 200, 200));
        assert_eq!(around([0.0, 0.0, 1.0, 1.0], 1000, 500), (0, 0, 1000, 500), "a wide bird is never cut");
    }

    #[test]
    fn the_crop_carries_the_time_and_place() {
        let dir = tempfile::tempdir().unwrap();
        // A "camera" JPEG with its own EXIF, made the same way.
        let mut plain = Vec::new();
        let picture = image::RgbImage::new(400, 200);
        JpegEncoder::new(&mut plain).encode_image(&picture).unwrap();
        let taken = Capture {
            local: chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap().and_hms_milli_opt(9, 43, 5, 815).unwrap(),
            offset_minutes: Some(480),
        };
        let here = (-1.51, 103.75);
        let camera = crop(&plain, 1, [0.0, 0.0, 1.0, 1.0], &exif(Some(&taken), Some(here))).unwrap();
        let source = dir.path().join("DSC1.JPG");
        std::fs::write(&source, &camera).unwrap();
        // Turned a quarter: the upright crop is tall.
        let out = one(&source, 6, [0.25, 0.25, 0.75, 0.75], dir.path()).unwrap();
        assert_eq!(out.file_name().unwrap(), "DSC1-crop.jpg");
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(pickadee_raw::read_metadata_any(&bytes).unwrap().capture, Some(taken));
        let (lat, lon) = pickadee_raw::read_gps(&bytes).unwrap();
        assert!((lat - here.0).abs() < 1e-6 && (lon - here.1).abs() < 1e-6, "{lat} {lon}");
        let img = image::load_from_memory(&bytes).unwrap();
        assert!(img.height() > img.width());
    }
}
