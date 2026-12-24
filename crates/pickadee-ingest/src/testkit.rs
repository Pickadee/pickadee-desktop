//! Synthetic cards for tests: tiny TIFF "raws" and JPEGs with real EXIF structure, laid out like
//! the user's A6700 card. Not used by the app itself.

use std::path::Path;

/// A TIFF value.
pub enum Value {
    Ascii(String),
    Short(u16),
    Long(u32),
    Rational(u32, u32),
    Bytes(Vec<u8>),
}

/// A little-endian TIFF: IFD0 holds `ifd0`, plus a link to an EXIF IFD holding `exif`.
pub fn synth_tiff(ifd0: &[(u16, Value)], exif: &[(u16, Value)]) -> Vec<u8> {
    let ifd0_entries = ifd0.len() + 1;
    let exif_at = 8 + 2 + 12 * ifd0_entries + 4;
    let data_at = exif_at + 2 + 12 * exif.len() + 4;
    let mut out = vec![0u8; data_at];
    out[0..4].copy_from_slice(b"II*\0");
    out[4..8].copy_from_slice(&8u32.to_le_bytes());
    let link = Value::Long(exif_at as u32);
    let mut first: Vec<(u16, &Value)> = ifd0.iter().map(|(t, v)| (*t, v)).collect();
    first.push((0x8769, &link));
    let second: Vec<(u16, &Value)> = exif.iter().map(|(t, v)| (*t, v)).collect();
    let mut data = Vec::new();
    write_ifd(&mut out, 8, &first, &mut data, data_at);
    write_ifd(&mut out, exif_at, &second, &mut data, data_at);
    out.extend(data);
    out
}

fn write_ifd(out: &mut [u8], at: usize, entries: &[(u16, &Value)], data: &mut Vec<u8>, data_at: usize) {
    out[at..at + 2].copy_from_slice(&(entries.len() as u16).to_le_bytes());
    for (i, (tag, value)) in entries.iter().enumerate() {
        let e = at + 2 + i * 12;
        let (kind, count, bytes): (u16, usize, Vec<u8>) = match value {
            Value::Ascii(s) => (2, s.len() + 1, [s.as_bytes(), &[0u8][..]].concat()),
            Value::Short(v) => (3, 1, v.to_le_bytes().to_vec()),
            Value::Long(v) => (4, 1, v.to_le_bytes().to_vec()),
            Value::Rational(n, d) => (5, 1, [n.to_le_bytes(), d.to_le_bytes()].concat()),
            Value::Bytes(b) => (1, b.len(), b.clone()),
        };
        out[e..e + 2].copy_from_slice(&tag.to_le_bytes());
        out[e + 2..e + 4].copy_from_slice(&kind.to_le_bytes());
        out[e + 4..e + 8].copy_from_slice(&(count as u32).to_le_bytes());
        if bytes.len() <= 4 {
            out[e + 8..e + 8 + bytes.len()].copy_from_slice(&bytes);
        } else {
            let offset = (data_at + data.len()) as u32;
            out[e + 8..e + 12].copy_from_slice(&offset.to_le_bytes());
            data.extend_from_slice(&bytes);
        }
    }
}

fn exif(dto: &str, subsec: &str, focal_mm: u32) -> Vec<(u16, Value)> {
    vec![
        (0x8827, Value::Short(3200)),
        (0x9003, Value::Ascii(dto.into())),
        (0x9011, Value::Ascii("+08:00".into())),
        (0x920A, Value::Rational(focal_mm * 10, 10)),
        (0x9291, Value::Ascii(subsec.into())),
    ]
}

/// An A6700 "raw" taken at `dto` (EXIF form), with `pad` filler bytes after the TIFF structure.
pub fn synth_raw(dto: &str, subsec: &str, focal_mm: u32, pad: usize) -> Vec<u8> {
    synth_raw_by("ILCE-6700", dto, subsec, focal_mm, pad)
}

/// `synth_raw` from another Sony body (`model`, as EXIF names it).
pub fn synth_raw_by(model: &str, dto: &str, subsec: &str, focal_mm: u32, pad: usize) -> Vec<u8> {
    let mut bytes = synth_tiff(
        &[(0x010F, Value::Ascii("SONY".into())), (0x0110, Value::Ascii(model.into()))],
        &exif(dto, subsec, focal_mm),
    );
    bytes.extend((0..pad).map(|i| (i % 251) as u8));
    bytes
}

/// The XMP packet an A6700 writes in every photo: the stars given in the camera, 0 for none.
fn camera_xmp(stars: u8) -> Vec<u8> {
    format!(
        "<?xpacket begin='\u{feff}' id='W5M0MpCehiHzreSzNTczkc9d'?>\n<x:xmpmeta xmlns:x='adobe:ns:meta/' x:xmptk=''>\n\
         <rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\n <rdf:Description rdf:about=''\n  \
         xmlns:xmp='http://ns.adobe.com/xap/1.0/'>\n  <xmp:Rating>{stars}</xmp:Rating>\n </rdf:Description>\n\
         </rdf:RDF>\n</x:xmpmeta>"
    )
    .into_bytes()
}

/// `synth_raw` given `stars` in the camera.
pub fn synth_raw_rated(dto: &str, subsec: &str, focal_mm: u32, pad: usize, stars: u8) -> Vec<u8> {
    let mut bytes = synth_tiff(
        &[
            (0x010F, Value::Ascii("SONY".into())),
            (0x0110, Value::Ascii("ILCE-6700".into())),
            (0x02BC, Value::Bytes(camera_xmp(stars))),
        ],
        &exif(dto, subsec, focal_mm),
    );
    bytes.extend((0..pad).map(|i| (i % 251) as u8));
    bytes
}

/// A JPEG whose APP1 segment holds the same EXIF as `synth_raw`.
pub fn synth_jpeg(dto: &str, subsec: &str) -> Vec<u8> {
    jpeg_of(dto, subsec, None)
}

/// `synth_jpeg` given `stars` in the camera: its XMP packet is in a second APP1 segment.
pub fn synth_jpeg_rated(dto: &str, subsec: &str, stars: u8) -> Vec<u8> {
    jpeg_of(dto, subsec, Some(stars))
}

fn jpeg_of(dto: &str, subsec: &str, stars: Option<u8>) -> Vec<u8> {
    let tiff = synth_tiff(
        &[(0x010F, Value::Ascii("SONY".into())), (0x0110, Value::Ascii("ILCE-6700".into()))],
        &exif(dto, subsec, 600),
    );
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
    jpeg.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
    jpeg.extend_from_slice(b"Exif\0\0");
    jpeg.extend_from_slice(&tiff);
    if let Some(stars) = stars {
        let xmp = [&b"http://ns.adobe.com/xap/1.0/\0"[..], &camera_xmp(stars)].concat();
        jpeg.extend_from_slice(&[0xFF, 0xE1]);
        jpeg.extend_from_slice(&((xmp.len() + 2) as u16).to_be_bytes());
        jpeg.extend_from_slice(&xmp);
    }
    jpeg.extend_from_slice(&[0xFF, 0xD9]);
    jpeg
}

pub fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
}

/// An A6700-like card:
/// - 23 May: a three-frame burst DSC03933–35 at 09:43:05, a single DSC03950 at 09:50, and
///   DSC03951 at 02:10 on the 24th, which still belongs to the 23rd's shoot day;
/// - 24 May: DSC03960 at 15:00 with a JPG companion, and DSC03961, a JPG-only photo;
/// - things to ignore: a video, Sony's database, a voice memo.
pub fn sony_card(root: &Path) {
    let d = "DCIM/100MSDCF";
    write(root, &format!("{d}/DSC03933.ARW"), &synth_raw("2026:05:23 09:43:05", "120", 600, 3000));
    write(root, &format!("{d}/DSC03934.ARW"), &synth_raw("2026:05:23 09:43:05", "240", 600, 3001));
    write(root, &format!("{d}/DSC03935.ARW"), &synth_raw("2026:05:23 09:43:05", "360", 600, 3002));
    write(root, &format!("{d}/DSC03950.ARW"), &synth_raw("2026:05:23 09:50:00", "000", 600, 3003));
    write(root, &format!("{d}/DSC03951.ARW"), &synth_raw("2026:05:24 02:10:00", "000", 200, 3004));
    write(root, &format!("{d}/DSC03960.ARW"), &synth_raw("2026:05:24 15:00:00", "000", 400, 3005));
    write(root, &format!("{d}/DSC03960.JPG"), &synth_jpeg("2026:05:24 15:00:00", "000"));
    write(root, &format!("{d}/DSC03961.JPG"), &synth_jpeg("2026:05:24 15:00:01", "000"));
    write(root, &format!("{d}/DSC03970.WAV"), b"memo");
    write(root, "PRIVATE/M4ROOT/CLIP/C0376.MP4", b"video");
    write(root, "PRIVATE/DATABASE/DATABASE.BIN", b"db");
}

/// `sony_card`'s photos, some given stars in the camera: DSC03934 (the burst's middle frame) and
/// DSC03960 (the 24th, with its companion) 5, DSC03950 4, the JPG-only DSC03961 3, DSC03935 1.
/// DSC03933 says no stars and DSC03951 has no packet at all.
pub fn rated_card(root: &Path) {
    let d = "DCIM/100MSDCF";
    write(root, &format!("{d}/DSC03933.ARW"), &synth_raw_rated("2026:05:23 09:43:05", "120", 600, 3000, 0));
    write(root, &format!("{d}/DSC03934.ARW"), &synth_raw_rated("2026:05:23 09:43:05", "240", 600, 3001, 5));
    write(root, &format!("{d}/DSC03935.ARW"), &synth_raw_rated("2026:05:23 09:43:05", "360", 600, 3002, 1));
    write(root, &format!("{d}/DSC03950.ARW"), &synth_raw_rated("2026:05:23 09:50:00", "000", 600, 3003, 4));
    write(root, &format!("{d}/DSC03951.ARW"), &synth_raw("2026:05:24 02:10:00", "000", 200, 3004));
    write(root, &format!("{d}/DSC03960.ARW"), &synth_raw_rated("2026:05:24 15:00:00", "000", 400, 3005, 5));
    write(root, &format!("{d}/DSC03960.JPG"), &synth_jpeg_rated("2026:05:24 15:00:00", "000", 5));
    write(root, &format!("{d}/DSC03961.JPG"), &synth_jpeg_rated("2026:05:24 15:00:01", "000", 3));
}

/// Someone else's card of the same 23 May, shot with `model`: DSC00101 and DSC00102 that morning.
pub fn friends_card(root: &Path, model: &str) {
    let d = "DCIM/100MSDCF";
    write(root, &format!("{d}/DSC00101.ARW"), &synth_raw_by(model, "2026:05:23 08:10:00", "000", 400, 4000));
    write(root, &format!("{d}/DSC00102.ARW"), &synth_raw_by(model, "2026:05:23 08:12:00", "000", 400, 4001));
}

/// A clip's Sony sidecar (`C0397M01.XML`), trimmed to what Pickadee reads.
pub fn sony_sidecar(created: &str, frames: u32, fps: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<NonRealTimeMeta xmlns="urn:schemas-professionalDisc:nonRealTimeMeta:ver.2.20" lastUpdate="{created}">
	<Duration value="{frames}"/>
	<CreationDate value="{created}"/>
	<VideoFormat>
		<VideoFrame videoCodec="HEVC_3840_2160_M10P@L51HT" captureFps="{fps}" formatFps="{fps}"/>
	</VideoFormat>
	<Device manufacturer="Sony" modelName="ILCE-6700" serialNo="4294967295"/>
	<Lens modelName="FE 400-800mm F6.3-8 G OSS"/>
</NonRealTimeMeta>
"#
    )
}

/// `sony_card`, plus clips as the A6700 records them (28 Nov 2026's card): `C0376.MP4` already on
/// it (no sidecar, no proxy); `C0397` on 23 May with its sidecar, proxy and thumbnail; `C0398` on
/// 24 May with a sidecar and thumbnail but no proxy; a `MOV` under `DCIM` (another camera's); and
/// an action camera's `LRV` and `THM`, which are not clips. The camera's database stays.
pub fn sony_card_with_clips(root: &Path) {
    sony_card(root);
    let m4 = "PRIVATE/M4ROOT";
    write(root, &format!("{m4}/CLIP/C0397.MP4"), &vec![7u8; 4000]);
    write(root, &format!("{m4}/CLIP/C0397M01.XML"), sony_sidecar("2026-05-23T10:15:02+08:00", 456, "50p").as_bytes());
    write(root, &format!("{m4}/SUB/C0397S03.MP4"), &vec![8u8; 400]);
    write(root, &format!("{m4}/THMBNL/C0397T01.JPG"), b"thumb 0397");
    write(root, &format!("{m4}/CLIP/C0398.MP4"), &vec![9u8; 3000]);
    write(root, &format!("{m4}/CLIP/C0398M01.XML"), sony_sidecar("2026-05-24T16:00:00+08:00", 100, "50p").as_bytes());
    write(root, &format!("{m4}/THMBNL/C0398T01.JPG"), b"thumb 0398");
    write(root, &format!("{m4}/MEDIAPRO.XML"), b"<MediaProfile/>");
    write(root, "DCIM/100MSDCF/MAH00012.MOV", &vec![5u8; 2000]);
    write(root, "DCIM/100MSDCF/GL010001.LRV", b"low res");
    write(root, "DCIM/100MSDCF/GX010001.THM", b"thumb");
}

/// An action camera's card: one photo and one clip in `DCIM/100GOPRO`, no sidecar, no proxy.
pub fn gopro_card(root: &Path) {
    write(root, "DCIM/100GOPRO/GOPR0012.JPG", &synth_jpeg("2026:05:23 10:15:00", "000"));
    write(root, "DCIM/100GOPRO/GX010034.MP4", &vec![3u8; 2500]);
}
