//! Finds the embedded JPEG previews in a raw file's TIFF structure.

use anyhow::{Context, Result};

use crate::cr3;
use crate::metadata::{TAG_EXIF_IFD, TAG_MAKER_NOTE};
use crate::tiff::{TAG_JPEG_LENGTH, TAG_JPEG_OFFSET, Tiff, read_ifds};

const TAG_WIDTH: u16 = 0x0100;
const TAG_HEIGHT: u16 = 0x0101;
const TAG_BITS_PER_SAMPLE: u16 = 0x0102;
const TAG_COMPRESSION: u16 = 0x0103;
const TAG_STRIP_OFFSETS: u16 = 0x0111;
const TAG_STRIP_BYTE_COUNTS: u16 = 0x0117;
/// Panasonic RW2: a whole JPEG as one tag's value.
const TAG_JPEG_FROM_RAW: u16 = 0x002E;
const OLYMPUS_CAMERA_SETTINGS: u16 = 0x2020;
const OLYMPUS_PREVIEW_START: u16 = 0x0101;
const OLYMPUS_PREVIEW_LENGTH: u16 = 0x0102;

/// A run of bytes in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteRange {
    pub offset: u64,
    pub len: u64,
}

/// Every embedded JPEG described by the TIFF structure in `head` that lies inside the file.
pub fn embedded_jpegs(head: &[u8], file_len: u64) -> Result<Vec<ByteRange>> {
    let found = if cr3::is_cr3(head) {
        cr3::jpegs(head, file_len)
    } else if let Some(jpeg) = raf_jpeg(head) {
        vec![jpeg]
    } else {
        tiff_jpegs(head)?
    };
    Ok(found
        .into_iter()
        .filter(|r| r.len > 0 && r.offset.checked_add(r.len).is_some_and(|end| end <= file_len))
        .collect())
}

/// Where a Fuji RAF's header says the camera's JPEG is. The JPEG holds the EXIF too.
pub(crate) fn raf_jpeg(head: &[u8]) -> Option<ByteRange> {
    let be32 = |at: usize| Some(u64::from(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?)));
    head.starts_with(b"FUJIFILMCCD-RAW").then_some(ByteRange { offset: be32(84)?, len: be32(88)? })
}

fn tiff_jpegs(head: &[u8]) -> Result<Vec<ByteRange>> {
    let tiff = Tiff::new(head)?;
    Ok(read_ifds(head)?
        .iter()
        .flat_map(|ifd| {
            let pair = |offset: u16, len: u16| Some((u64::from(ifd.value(offset)?), u64::from(ifd.value(len)?)));
            // A preview kept as one JPEG strip (Canon CR2, DNG) has 8 bits a sample. Canon's sensor
            // data is a JPEG strip too, a lossless one that no screen shows: it has more.
            let preview_strip = matches!(ifd.value(TAG_COMPRESSION), Some(6 | 7))
                && ifd.value(TAG_BITS_PER_SAMPLE) == Some(8)
                && ifd.entry(TAG_STRIP_OFFSETS).is_some_and(|e| e.count == 1);
            // The oldest CR2s (EOS 20D) call a small uncompressed picture a JPEG strip: a JPEG is
            // smaller than its pixels.
            let pixels = ifd.value(TAG_WIDTH).zip(ifd.value(TAG_HEIGHT)).map(|(w, h)| u64::from(w) * u64::from(h) * 3);
            [
                pair(TAG_JPEG_OFFSET, TAG_JPEG_LENGTH),
                preview_strip
                    .then(|| pair(TAG_STRIP_OFFSETS, TAG_STRIP_BYTE_COUNTS))
                    .flatten()
                    .filter(|&(_, len)| pixels.is_none_or(|p| len < p)),
                ifd.entry(TAG_JPEG_FROM_RAW).and_then(|e| Some((tiff.value_offset(e)? as u64, u64::from(e.count)))),
            ]
        })
        .flatten()
        .chain(olympus_preview(&tiff))
        .map(|(offset, len)| ByteRange { offset, len })
        .collect())
}

/// The preview Olympus and OM System keep in the maker note: its camera settings say where it is,
/// counting from the note's own start.
fn olympus_preview(tiff: &Tiff) -> Option<(u64, u64)> {
    let exif = tiff.ifd_at(tiff.ifd_at(tiff.first_ifd().ok()?)?.value(TAG_EXIF_IFD)?)?;
    let start = tiff.value_offset(exif.entry(TAG_MAKER_NOTE)?)?;
    let ifd_at = [(&b"OLYMPUS\0II"[..], 12), (&b"OM SYSTEM\0\0\0II"[..], 16)]
        .into_iter()
        .find_map(|(maker, ifd_at)| (tiff.slice(start, maker.len())? == maker).then_some(ifd_at))?;
    let note = tiff.rebased(start)?;
    let settings = note.ifd_at(note.ifd_at(ifd_at)?.value(OLYMPUS_CAMERA_SETTINGS)?)?;
    Some((
        start as u64 + u64::from(settings.value(OLYMPUS_PREVIEW_START)?),
        u64::from(settings.value(OLYMPUS_PREVIEW_LENGTH)?),
    ))
}

/// The largest embedded JPEG: on an A6700 ARW the 6192×4128 one; on a D5300 NEF the 6000×4000 one.
pub fn largest_jpeg(head: &[u8], file_len: u64) -> Result<ByteRange> {
    embedded_jpegs(head, file_len)?.into_iter().max_by_key(|r| r.len).context("no embedded JPEG found")
}

/// Width and height from a JPEG's start-of-frame marker.
pub fn jpeg_size(jpeg: &[u8]) -> Option<(u32, u32)> {
    if jpeg.get(0..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut at = 2;
    loop {
        if *jpeg.get(at)? != 0xFF {
            return None;
        }
        let mut m = at + 1;
        while *jpeg.get(m)? == 0xFF {
            m += 1; // fill bytes
        }
        let marker = *jpeg.get(m)?;
        let seg = m + 1;
        let len = u16::from_be_bytes([*jpeg.get(seg)?, *jpeg.get(seg + 1)?]) as usize;
        let is_frame = (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if is_frame {
            let h = u16::from_be_bytes([*jpeg.get(seg + 3)?, *jpeg.get(seg + 4)?]);
            let w = u16::from_be_bytes([*jpeg.get(seg + 5)?, *jpeg.get(seg + 6)?]);
            return Some((u32::from(w), u32::from(h)));
        }
        at = seg + len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{header, put_ifd};

    const LONG: u16 = 4;

    #[test]
    fn picks_the_largest_jpeg_that_fits_in_the_file() {
        let le = true;
        let mut b = header(le, 8, 256);
        put_ifd(&mut b, le, 8, &[(TAG_JPEG_OFFSET, LONG, 1, 1000), (TAG_JPEG_LENGTH, LONG, 1, 300)], 60);
        put_ifd(&mut b, le, 60, &[(TAG_JPEG_OFFSET, LONG, 1, 2000), (TAG_JPEG_LENGTH, LONG, 1, 5000)], 120);
        put_ifd(&mut b, le, 120, &[(TAG_JPEG_OFFSET, LONG, 1, 10), (TAG_JPEG_LENGTH, LONG, 1, 9_000_000)], 0);
        assert_eq!(largest_jpeg(&b, 100_000).unwrap(), ByteRange { offset: 2000, len: 5000 });
    }

    #[test]
    fn lists_every_embedded_jpeg_that_fits() {
        let le = true;
        let mut b = header(le, 8, 256);
        put_ifd(&mut b, le, 8, &[(TAG_JPEG_OFFSET, LONG, 1, 1000), (TAG_JPEG_LENGTH, LONG, 1, 300)], 60);
        put_ifd(&mut b, le, 60, &[(TAG_JPEG_OFFSET, LONG, 1, 2000), (TAG_JPEG_LENGTH, LONG, 1, 5000)], 0);
        assert_eq!(
            embedded_jpegs(&b, 100_000).unwrap(),
            vec![ByteRange { offset: 1000, len: 300 }, ByteRange { offset: 2000, len: 5000 }]
        );
    }

    #[test]
    fn a_panasonic_raw_gives_the_jpeg_one_tag_holds_whole() {
        let le = true;
        let mut b = header(le, 8, 64);
        b[2] = 0x55;
        put_ifd(&mut b, le, 8, &[(TAG_JPEG_FROM_RAW, 7, 5000, 2000)], 0);
        assert_eq!(embedded_jpegs(&b, 100_000).unwrap(), vec![ByteRange { offset: 2000, len: 5000 }]);
    }

    #[test]
    fn a_preview_kept_as_one_jpeg_strip_is_found_and_the_sensors_strips_are_not() {
        let le = true;
        let strip = |bits: u32, at: u32| {
            [
                (TAG_BITS_PER_SAMPLE, 3, 1, bits),
                (TAG_COMPRESSION, 3, 1, 6),
                (TAG_STRIP_OFFSETS, LONG, 1, at),
                (TAG_STRIP_BYTE_COUNTS, LONG, 1, 700),
            ]
        };
        let mut b = header(le, 8, 256);
        put_ifd(&mut b, le, 8, &strip(8, 3000), 80);
        // Canon keeps the sensor data as a JPEG strip too: lossless, and no picture for a screen.
        put_ifd(&mut b, le, 80, &strip(14, 9000), 0);
        assert_eq!(embedded_jpegs(&b, 100_000).unwrap(), vec![ByteRange { offset: 3000, len: 700 }]);
    }

    /// The EOS 20D calls a small uncompressed picture a JPEG strip: it has a byte for every sample.
    #[test]
    fn a_strip_as_large_as_its_pixels_is_no_jpeg() {
        let le = true;
        let strip = |w: u32, h: u32, len: u32, at: u32| {
            [
                (TAG_WIDTH, 3, 1, w),
                (TAG_HEIGHT, 3, 1, h),
                (TAG_BITS_PER_SAMPLE, 3, 1, 8),
                (TAG_COMPRESSION, 3, 1, 6),
                (TAG_STRIP_OFFSETS, LONG, 1, at),
                (TAG_STRIP_BYTE_COUNTS, LONG, 1, len),
            ]
        };
        let mut b = header(le, 8, 256);
        put_ifd(&mut b, le, 8, &strip(1536, 1024, 251_390, 9728), 100);
        put_ifd(&mut b, le, 100, &strip(384, 256, 384 * 256 * 3, 268_304), 0);
        assert_eq!(embedded_jpegs(&b, 10_000_000).unwrap(), vec![ByteRange { offset: 9728, len: 251_390 }]);
    }

    /// Olympus and OM System keep the preview in the maker note, and count from the note's own start.
    #[test]
    fn an_olympus_raw_gives_the_preview_its_maker_note_holds() {
        let le = true;
        for (maker, ifd_at) in [(&b"OLYMPUS\0II\x03\0"[..], 12), (&b"OM SYSTEM\0\0\0II\x04\0"[..], 16)] {
            let mut b = header(le, 8, 600);
            b[2..4].copy_from_slice(b"RO");
            put_ifd(&mut b, le, 8, &[(TAG_EXIF_IFD, LONG, 1, 40)], 0);
            put_ifd(&mut b, le, 40, &[(TAG_MAKER_NOTE, 7, 300, 100)], 0);
            b[100..100 + maker.len()].copy_from_slice(maker);
            put_ifd(&mut b, le, 100 + ifd_at, &[(OLYMPUS_CAMERA_SETTINGS, 13, 1, 60)], 0);
            put_ifd(
                &mut b,
                le,
                160,
                &[(OLYMPUS_PREVIEW_START, LONG, 1, 4000), (OLYMPUS_PREVIEW_LENGTH, LONG, 1, 900)],
                0,
            );
            assert_eq!(embedded_jpegs(&b, 100_000).unwrap(), vec![ByteRange { offset: 4100, len: 900 }], "{maker:?}");
        }
    }

    #[test]
    fn a_fuji_raw_gives_the_jpeg_its_header_points_at() {
        let mut b = vec![0; 200];
        b[..16].copy_from_slice(b"FUJIFILMCCD-RAW ");
        b[84..92].copy_from_slice(&[0, 0, 0, 148, 0, 0, 0x13, 0x88]);
        assert_eq!(embedded_jpegs(&b, 100_000).unwrap(), vec![ByteRange { offset: 148, len: 5000 }]);
        assert_eq!(embedded_jpegs(&b, 4000).unwrap(), vec![], "a JPEG that reaches past the file");
    }

    /// A damaged Canon CR3 gives its JPEG's place as a 64-bit number: any at all.
    #[test]
    fn a_jpeg_said_to_start_past_any_file_is_left_out() {
        let (mut file, [thumb, full, preview]) = crate::cr3::tests::cr3(b"", b"", b"");
        let at = file.windows(8).position(|w| w == full.offset.to_be_bytes()).unwrap();
        file[at..at + 8].copy_from_slice(&u64::MAX.to_be_bytes());
        assert_eq!(embedded_jpegs(&file, file.len() as u64).unwrap(), [thumb, preview]);
    }

    #[test]
    fn errors_when_there_is_no_jpeg() {
        let le = true;
        let mut b = header(le, 8, 64);
        put_ifd(&mut b, le, 8, &[(0x0100, LONG, 1, 6192)], 0);
        assert!(largest_jpeg(&b, 100_000).is_err());
    }

    #[test]
    fn reads_the_size_from_the_start_of_frame() {
        let jpeg = [
            0xFF, 0xD8, // start of image
            0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, // APP0 with 2 bytes of data
            0xFF, 0xC0, 0x00, 0x11, 0x08, // SOF0, length 17, 8 bits
            0x10, 0x20, // height 4128
            0x18, 0x30, // width 6192
            0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, // components (not read)
        ];
        assert_eq!(jpeg_size(&jpeg), Some((6192, 4128)));
        assert_eq!(jpeg_size(&[0x00, 0x01]), None);
        assert_eq!(jpeg_size(&jpeg[..12]), None);
    }
}
