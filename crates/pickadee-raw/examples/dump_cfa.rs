//! For the denoise rig (tools/denoise-rig/README.md), not the app: writes a raw file's cropped sensor
//! data as little-endian u16 (`<stem>.bin`), the viewer's frame metadata (`<stem>.json`), and the
//! camera's small and full-size JPEGs (`<stem>.small.jpg`, `<stem>.full.jpg`), where `<stem>` is the
//! raw's file name without its extension. The folder defaults to the repo's data\dev\denoise-rig.
//! It only reads the raw.
//!
//!     cargo run -p pickadee-raw --example dump_cfa -- <raw file> [<folder>]

use std::path::{Path, PathBuf};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let Some(raw) = args.get(1) else { anyhow::bail!("usage: dump_cfa <raw file> [<folder>]") };
    let folder = args.get(2).map(PathBuf::from).unwrap_or_else(|| {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("data").join("dev").join("denoise-rig")
    });
    std::fs::create_dir_all(&folder)?;
    let path = Path::new(raw);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("frame");
    let out = |ext: &str| folder.join(format!("{stem}.{ext}"));

    let img = pickadee_raw::decode(&std::fs::read(path)?)?.cropped();
    let cam = pickadee_raw::rgb_from_cam(&img.matrix).unwrap_or(pickadee_raw::IDENTITY);
    // The raw's mean green as src-tauri/src/tone.rs measures it (every third photosite): the rig
    // brings it to the small JPEG's brightness, as the app does.
    let pattern = img.cfa.as_bytes();
    let (mut sum, mut n) = (0f64, 0u64);
    for y in (0..img.height).step_by(3) {
        for x in (0..img.width).step_by(3) {
            let i = (y % 2) * 2 + x % 2;
            if pattern.get(i) != Some(&b'G') {
                continue;
            }
            let v = (f32::from(img.data[y * img.width + x]) - img.black[i]) / (img.white[i] - img.black[i]);
            sum += f64::from(v.clamp(0.0, 1.0));
            n += 1;
        }
    }
    let meta = serde_json::json!({
        "width": img.width, "height": img.height, "cfa": img.cfa,
        "black": img.black, "white": img.white,
        "wb": img.wb.iter().map(|v| if v.is_finite() { Some(*v) } else { None }).collect::<Vec<_>>(),
        "cam": cam, "orientation": img.orientation, "rawMeanGreen": sum / n.max(1) as f64,
    });
    std::fs::write(out("json"), meta.to_string())?;
    let mut le = Vec::with_capacity(img.data.len() * 2);
    for v in &img.data {
        le.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(out("bin"), le)?;
    std::fs::write(out("small.jpg"), pickadee_raw::read_small_jpeg(path, 1)?)?;
    std::fs::write(out("full.jpg"), pickadee_raw::read_embedded_jpeg(path)?)?;
    println!("{} x {} {} -> {}", img.width, img.height, img.cfa, out("bin").display());
    Ok(())
}
