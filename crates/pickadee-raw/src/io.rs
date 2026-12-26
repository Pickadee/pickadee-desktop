//! Reading the parts of a raw file the viewer needs. Files are only ever opened for reading, and
//! each read of a photo opens it once (fast-events stage A §5.2): the head, then the byte ranges
//! it needs, through the same open file. A raw already in memory reads the same way from its bytes.
//! A HEIF photo is read whole instead, and its JPEGs are made (heif.rs).

use std::borrow::Cow;
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result};

use crate::heif::{heif_jpeg, is_heif};
use crate::metadata::{facts_beyond, heif_exif};
use crate::preview::{ByteRange, embedded_jpegs, jpeg_size, largest_jpeg};
use crate::tiff::ifds_reach;

/// How much of a raw file is read to find its structure. On an A6700 ARW the maker note
/// ends within the first 43 KB and the IFD of the big JPEG sits about 138 KB in.
pub const HEAD_LEN: usize = 512 * 1024;
/// How much of an embedded JPEG's start is read to find its size: its start-of-frame marker is
/// within its first 64 KB on the Sony and Nikon files Pickadee reads.
pub const SIZE_PROBE: u64 = 65_536;

/// Up to `max` bytes from the start of the file.
pub fn read_prefix(path: &Path, max: usize) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut buf = vec![0; max];
    let mut filled = 0;
    while filled < max {
        let n = file.read(&mut buf[filled..])?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    buf.truncate(filled);
    Ok(buf)
}

/// The part of the photo at `path` its metadata is in: the first `HEAD_LEN` bytes, or all of a HEIF photo
/// or a DNG that keeps it further on, as phones do.
pub fn read_head(path: &Path) -> std::io::Result<Vec<u8>> {
    let head = read_prefix(path, HEAD_LEN)?;
    let beyond = if is_heif(&head) { heif_exif(&head).is_none() } else { facts_beyond(&head) };
    if head.len() == HEAD_LEN && beyond {
        return std::fs::read(path);
    }
    Ok(head)
}

/// Exactly the bytes in `range`.
pub fn read_range(path: &Path, range: ByteRange) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(range.offset))?;
    let mut buf = vec![0; range.len as usize];
    file.read_exact(&mut buf)?;
    Ok(buf)
}

/// The largest embedded JPEG of a raw file, read without touching the sensor data: one open.
pub fn read_embedded_jpeg(path: &Path) -> Result<Vec<u8>> {
    let mut file = File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let len = file.metadata().with_context(|| format!("reading {}", path.display()))?.len();
    let mut head = head_of(&mut file).with_context(|| format!("reading {}", path.display()))?;
    if is_heif(&head) {
        file.read_to_end(&mut head).with_context(|| format!("reading {}", path.display()))?;
        return heif_jpeg(&head, None).with_context(|| format!("in {}", path.display()));
    }
    let range = largest_jpeg(&head, len).with_context(|| format!("in {}", path.display()))?;
    range_of(&mut file, &head, range).with_context(|| format!("reading the JPEG of {}", path.display()))
}

/// The same from a raw's bytes already in memory: the part of `raw` that is its largest JPEG.
pub fn full_jpeg_in(raw: &[u8]) -> Result<Cow<'_, [u8]>> {
    if is_heif(raw) {
        return Ok(Cow::Owned(heif_jpeg(raw, None)?));
    }
    let range = largest_jpeg(&head_of(&mut Cursor::new(raw))?, raw.len() as u64)?;
    let jpeg = raw.get(range.offset as usize..(range.offset + range.len) as usize);
    Ok(Cow::Borrowed(jpeg.context("the JPEG reaches past the file")?))
}

/// The smallest embedded JPEG at least `min_width` pixels wide, for thumbnails; the largest when
/// none is wide enough. On an A6700 ARW this is the 1616×1080 preview. One open.
pub fn read_small_jpeg(path: &Path, min_width: u32) -> Result<Vec<u8>> {
    let mut file = File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let len = file.metadata().with_context(|| format!("reading {}", path.display()))?.len();
    small_jpeg_from(&mut file, len, min_width).with_context(|| format!("reading a JPEG of {}", path.display()))
}

/// The same from a raw's bytes already in memory (the viewer's raw, the engine's): no read of the file.
pub fn small_jpeg_in(raw: &[u8], min_width: u32) -> Result<Vec<u8>> {
    small_jpeg_from(&mut Cursor::new(raw), raw.len() as u64, min_width)
}

/// The same from `r`, `len` bytes, read from its start: the head; `SIZE_PROBE` bytes of each
/// JPEG's start the head doesn't hold, for its width (four times that when it isn't there); then
/// the chosen JPEG, unless the head holds it.
pub fn small_jpeg_from<R: Read + Seek>(r: &mut R, len: u64, min_width: u32) -> Result<Vec<u8>> {
    let mut head = head_of(r)?;
    if is_heif(&head) {
        r.read_to_end(&mut head)?;
        return heif_jpeg(&head, Some(min_width));
    }
    let mut sized = Vec::new();
    for range in embedded_jpegs(&head, len)? {
        // A second, longer look for a JPEG that starts with its EXIF and XMP, as a Fuji's does.
        for probe in [SIZE_PROBE, 4 * SIZE_PROBE] {
            let start = range_of(r, &head, ByteRange { offset: range.offset, len: range.len.min(probe) })?;
            if let Some((w, _)) = jpeg_size(&start) {
                sized.push((w, range));
                break;
            }
        }
    }
    let pick = sized
        .iter()
        .filter(|(w, _)| *w >= min_width)
        .min_by_key(|(w, _)| *w)
        .or_else(|| sized.iter().max_by_key(|(w, _)| *w))
        .map(|(_, r)| *r)
        .context("no embedded JPEG")?;
    Ok(range_of(r, &head, pick)?)
}

/// How far the head grows for an IFD that lies beyond `HEAD_LEN`.
const HEAD_MAX: u64 = 4 * 1024 * 1024;

/// The first `HEAD_LEN` bytes of `r` (fewer in a smaller file), from where it is: its start. More
/// when they point at an IFD farther on, up to `HEAD_MAX`: the JPEG may be described there.
fn head_of<R: Read>(r: &mut R) -> std::io::Result<Vec<u8>> {
    let mut head = Vec::with_capacity(HEAD_LEN);
    (&mut *r).take(HEAD_LEN as u64).read_to_end(&mut head)?;
    // An IFD read this way may point at one farther still.
    for _ in 0..3 {
        let Some(reach) = ifds_reach(&head).filter(|&reach| reach <= HEAD_MAX) else { break };
        if (&mut *r).take(reach - head.len() as u64).read_to_end(&mut head)? == 0 {
            break;
        }
    }
    Ok(head)
}

/// The bytes of `range`: from `head` when it holds them, else read from `r`.
fn range_of<R: Read + Seek>(r: &mut R, head: &[u8], range: ByteRange) -> std::io::Result<Vec<u8>> {
    if let Some(inside) = head.get(range.offset as usize..(range.offset + range.len) as usize) {
        return Ok(inside.to_vec());
    }
    r.seek(SeekFrom::Start(range.offset))?;
    let mut buf = vec![0; range.len as usize];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{header, put_ifd};
    use crate::tiff::{TAG_JPEG_LENGTH, TAG_JPEG_OFFSET};
    use std::io::{Cursor, SeekFrom};

    /// Counts the bytes read and the seeks.
    struct Counting<R> {
        inner: R,
        read: u64,
        seeks: u32,
    }

    impl<R: Read> Read for Counting<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.read += n as u64;
            Ok(n)
        }
    }

    impl<R: Seek> Seek for Counting<R> {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.seeks += 1;
            self.inner.seek(to)
        }
    }

    /// An 800 KB file with three JPEGs: 160 px wide inside the head, 1616 and 6192 px beyond it.
    fn three_jpegs() -> (Vec<u8>, [ByteRange; 3]) {
        let le = true;
        let mut b = header(le, 8, 800_000);
        let ranges = [
            ByteRange { offset: 3_000, len: 30 },
            ByteRange { offset: 600_000, len: 40_000 },
            ByteRange { offset: 700_000, len: 90_000 },
        ];
        put_ifd(&mut b, le, 8, &[(TAG_JPEG_OFFSET, 4, 1, 3_000), (TAG_JPEG_LENGTH, 4, 1, 30)], 60);
        put_ifd(&mut b, le, 60, &[(TAG_JPEG_OFFSET, 4, 1, 600_000), (TAG_JPEG_LENGTH, 4, 1, 40_000)], 120);
        put_ifd(&mut b, le, 120, &[(TAG_JPEG_OFFSET, 4, 1, 700_000), (TAG_JPEG_LENGTH, 4, 1, 90_000)], 0);
        for (r, w) in ranges.iter().zip([160u16, 1616, 6192]) {
            let at = r.offset as usize;
            // Start of image, then a start-of-frame: 8 bits, 120 px high, `w` wide.
            b[at..at + 11].copy_from_slice(&[
                0xFF,
                0xD8,
                0xFF,
                0xC0,
                0x00,
                0x11,
                0x08,
                0x00,
                0x78,
                (w >> 8) as u8,
                w as u8,
            ]);
        }
        (b, ranges)
    }

    #[test]
    fn a_small_jpeg_is_one_read_of_the_head_then_one_of_each_jpeg_beyond_it() {
        let (b, [small, preview, full]) = three_jpegs();
        let slice = |r: ByteRange| b[r.offset as usize..(r.offset + r.len) as usize].to_vec();
        let mut f = Counting { inner: Cursor::new(&b[..]), read: 0, seeks: 0 };
        assert_eq!(small_jpeg_from(&mut f, b.len() as u64, 1600).unwrap(), slice(preview));
        // The head; the size probe of each JPEG beyond it (the first is inside the head); the pick.
        assert_eq!(f.read, HEAD_LEN as u64 + preview.len + SIZE_PROBE + preview.len);
        assert_eq!(f.seeks, 3);
        assert_eq!(small_jpeg_in(&b, 1).unwrap(), slice(small), "the smallest at least 1 px wide");
        assert_eq!(small_jpeg_in(&b, 7000).unwrap(), slice(full), "none wide enough: the largest");
        let file = temp_file(&b);
        assert_eq!(read_small_jpeg(file.path(), 1600).unwrap(), slice(preview), "a file reads the same");
        assert_eq!(read_embedded_jpeg(file.path()).unwrap(), slice(full));
        assert_eq!(full_jpeg_in(&b).unwrap(), slice(full), "and so do its bytes in memory");
    }

    /// A Fuji JPEG holds 64 KB of EXIF, then its XMP, before its size: 78 KB in on an X-S10.
    #[test]
    fn finds_the_size_of_a_jpeg_that_starts_with_its_exif_and_xmp() {
        let mut jpeg = vec![0xFF, 0xD8];
        for len in [65_448u16, 12_288] {
            jpeg.extend([0xFF, 0xE1]);
            jpeg.extend(len.to_be_bytes());
            jpeg.resize(jpeg.len() + len as usize - 2, 0);
        }
        jpeg.extend([0xFF, 0xC0, 0x00, 0x11, 0x08, 0x0B, 0x80, 0x11, 0x40]); // 4416 px wide
        jpeg.resize(100_000, 0);
        let le = true;
        let mut b = header(le, 8, 700_000);
        put_ifd(&mut b, le, 8, &[(TAG_JPEG_OFFSET, 4, 1, 600_000), (TAG_JPEG_LENGTH, 4, 1, 100_000)], 0);
        b[600_000..].copy_from_slice(&jpeg);
        assert_eq!(small_jpeg_in(&b, 320).unwrap(), jpeg);
    }

    /// A Nikon 1 keeps the IFD of its JPEG after a maker note of a megabyte, past the head.
    #[test]
    fn reads_on_to_an_ifd_that_lies_beyond_the_head() {
        let le = true;
        let ifd_at = HEAD_LEN + 500_000;
        let jpeg = ifd_at + 300..ifd_at + 40_300;
        let mut b = header(le, 8, jpeg.end);
        put_ifd(&mut b, le, 8, &[(crate::tiff::TAG_SUB_IFDS, 4, 1, ifd_at as u32)], 0);
        put_ifd(&mut b, le, ifd_at, &[(TAG_JPEG_OFFSET, 4, 1, jpeg.start as u32), (TAG_JPEG_LENGTH, 4, 1, 40_000)], 0);
        // Start of image, then a start-of-frame: 8 bits, 120 px high, 1616 wide.
        let start = [0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x78, 0x06, 0x50];
        b[jpeg.start..jpeg.start + 11].copy_from_slice(&start);
        assert_eq!(small_jpeg_in(&b, 320).unwrap(), b[jpeg.clone()]);
        assert_eq!(&full_jpeg_in(&b).unwrap()[..], &b[jpeg.clone()], "its bytes in memory");
        assert_eq!(read_embedded_jpeg(temp_file(&b).path()).unwrap(), b[jpeg], "a file");

        // An IFD said to be farther than any head may grow is left unread, and nothing more is read.
        let mut far = header(le, 8, HEAD_LEN + 1000);
        put_ifd(&mut far, le, 8, &[(crate::tiff::TAG_SUB_IFDS, 4, 1, 3_000_000_000)], 0);
        let mut f = Counting { inner: Cursor::new(&far[..]), read: 0, seeks: 0 };
        assert!(small_jpeg_from(&mut f, far.len() as u64, 320).is_err());
        assert_eq!(f.read, HEAD_LEN as u64);
    }

    /// A folder and a file named in Chinese read like any other.
    #[test]
    fn reads_a_file_under_chinese_names() {
        let (b, [_, preview, full]) = three_jpegs();
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("东湾");
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("翠鸟 一号.ARW");
        std::fs::write(&path, &b).unwrap();
        let slice = |r: ByteRange| &b[r.offset as usize..(r.offset + r.len) as usize];
        assert_eq!(read_prefix(&path, 4).unwrap(), b"II*\0");
        assert_eq!(read_small_jpeg(&path, 1600).unwrap(), slice(preview));
        assert_eq!(read_embedded_jpeg(&path).unwrap(), slice(full));
    }

    fn temp_file(bytes: &[u8]) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), bytes).unwrap();
        file
    }

    #[test]
    fn reads_a_prefix_and_a_range() {
        let file = temp_file(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(read_prefix(file.path(), 4).unwrap(), vec![0, 1, 2, 3]);
        assert_eq!(read_prefix(file.path(), 100).unwrap().len(), 10);
        assert_eq!(read_range(file.path(), ByteRange { offset: 2, len: 3 }).unwrap(), vec![2, 3, 4]);
    }

    #[test]
    fn reads_the_embedded_jpeg_of_a_file() {
        let le = true;
        let mut b = header(le, 8, 4096);
        put_ifd(&mut b, le, 8, &[(TAG_JPEG_OFFSET, 4, 1, 3000), (TAG_JPEG_LENGTH, 4, 1, 4)], 0);
        b[3000..3004].copy_from_slice(&[0xFF, 0xD8, 0xFF, 0xD9]);
        let file = temp_file(&b);
        assert_eq!(read_embedded_jpeg(file.path()).unwrap(), vec![0xFF, 0xD8, 0xFF, 0xD9]);
    }
}
