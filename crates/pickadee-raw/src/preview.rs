//! Finds the embedded JPEG previews in a raw file's TIFF structure.

use anyhow::{Context, Result};

use crate::tiff::{TAG_JPEG_LENGTH, TAG_JPEG_OFFSET, read_ifds};

/// A run of bytes in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteRange {
    pub offset: u64,
    pub len: u64,
}

/// Every embedded JPEG described by the TIFF structure in `head` that lies inside the file.
pub fn embedded_jpegs(head: &[u8], file_len: u64) -> Result<Vec<ByteRange>> {
    Ok(read_ifds(head)?
        .iter()
        .filter_map(|ifd| {
            let offset = u64::from(ifd.value(TAG_JPEG_OFFSET)?);
            let len = u64::from(ifd.value(TAG_JPEG_LENGTH)?);
            (len > 0 && offset + len <= file_len).then_some(ByteRange { offset, len })
        })
        .collect())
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
