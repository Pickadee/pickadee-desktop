//! Minimal TIFF reader. It walks the IFD chain and SubIFDs in the first bytes of a raw file,
//! which is enough to find the embedded JPEGs and the metadata without touching the sensor data.

use std::collections::HashSet;

use anyhow::{Context, Result, bail};

pub const TAG_SUB_IFDS: u16 = 0x014A;
pub const TAG_JPEG_OFFSET: u16 = 0x0201;
pub const TAG_JPEG_LENGTH: u16 = 0x0202;

pub const TYPE_ASCII: u16 = 2;
pub const TYPE_SHORT: u16 = 3;
pub const TYPE_LONG: u16 = 4;
pub const TYPE_RATIONAL: u16 = 5;
pub const TYPE_UNDEFINED: u16 = 7;
pub const TYPE_SRATIONAL: u16 = 10;
pub const TYPE_IFD: u16 = 13;
/// Longest IFD chain followed, as a guard against corrupt files.
const MAX_CHAIN: usize = 16;
/// How deep SubIFDs are followed.
const MAX_DEPTH: usize = 3;
/// Entries with more integer values than this are not decoded; the tags we need have a few.
const MAX_VALUES: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endian {
    Little,
    Big,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub tag: u16,
    /// TIFF field type, e.g. 2 for ASCII, 3 for SHORT.
    pub kind: u16,
    pub count: u32,
    /// Position of the entry's 4-byte value field in the buffer.
    pub field: usize,
    /// Integer values (SHORT, LONG or IFD type) that lie inside the buffer; empty for other types.
    pub values: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ifd {
    pub offset: u32,
    pub entries: Vec<Entry>,
}

impl Ifd {
    pub fn entry(&self, tag: u16) -> Option<&Entry> {
        self.entries.iter().find(|e| e.tag == tag)
    }

    /// The first integer value of `tag`, if the IFD has it.
    pub fn value(&self, tag: u16) -> Option<u32> {
        self.entry(tag).and_then(|e| e.values.first().copied())
    }
}

/// The start of a TIFF-based file held in memory, with its byte order.
#[derive(Clone, Copy, Debug)]
pub struct Tiff<'a> {
    buf: &'a [u8],
    endian: Endian,
}

impl<'a> Tiff<'a> {
    pub fn new(buf: &'a [u8]) -> Result<Self> {
        let endian = match buf.get(0..4) {
            // 42, or what Panasonic (RW2) and Olympus (ORF) write in its place.
            Some(b"II*\0" | b"IIU\0" | b"IIRO" | b"IIRS") => Endian::Little,
            Some(b"MM\0*" | b"MMOR") => Endian::Big,
            _ => bail!("not a TIFF file"),
        };
        Ok(Self { buf, endian })
    }

    pub fn endian(&self) -> Endian {
        self.endian
    }

    /// The same file read as if it began at `start`: a maker note that counts its offsets from itself.
    pub fn rebased(&self, start: usize) -> Option<Self> {
        Some(Self { buf: self.buf.get(start..)?, endian: self.endian })
    }

    /// Offset of IFD0.
    pub fn first_ifd(&self) -> Result<u32> {
        self.u32_at(4).context("TIFF header is cut short")
    }

    /// The IFD at `offset`, if it lies inside the buffer.
    pub fn ifd_at(&self, offset: u32) -> Option<Ifd> {
        self.read_ifd(offset).map(|(ifd, _)| ifd)
    }

    /// `len` bytes from `start`, if they lie inside the buffer.
    pub fn slice(&self, start: usize, len: usize) -> Option<&'a [u8]> {
        self.buf.get(start..start.checked_add(len)?)
    }

    /// Where an entry's value starts: in the entry when it fits in 4 bytes, else at the offset it holds.
    pub fn value_offset(&self, e: &Entry) -> Option<usize> {
        let size = type_size(e.kind)?.checked_mul(e.count as usize)?;
        if size <= 4 { Some(e.field) } else { self.u32_at(e.field).map(|o| o as usize) }
    }

    /// An entry's value bytes, if they lie inside the buffer.
    pub fn bytes(&self, e: &Entry) -> Option<&'a [u8]> {
        self.slice(self.value_offset(e)?, type_size(e.kind)?.checked_mul(e.count as usize)?)
    }

    /// An ASCII value without trailing NULs and spaces; None when empty.
    pub fn ascii(&self, e: &Entry) -> Option<String> {
        if e.kind != TYPE_ASCII {
            return None;
        }
        let b = self.bytes(e)?;
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        let text = String::from_utf8_lossy(&b[..end]).trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    /// The first RATIONAL or SRATIONAL value as (numerator, denominator).
    pub fn rational_parts(&self, e: &Entry) -> Option<(u32, u32)> {
        if !matches!(e.kind, TYPE_RATIONAL | TYPE_SRATIONAL) || e.count == 0 {
            return None;
        }
        let at = self.value_offset(e)?;
        Some((self.u32_at(at)?, self.u32_at(at + 4)?))
    }

    /// The first RATIONAL or SRATIONAL value; None when its denominator is 0.
    pub fn rational(&self, e: &Entry) -> Option<f64> {
        let (num, den) = self.rational_parts(e)?;
        if den == 0 {
            return None;
        }
        Some(if e.kind == TYPE_SRATIONAL {
            f64::from(num as i32) / f64::from(den as i32)
        } else {
            f64::from(num) / f64::from(den)
        })
    }

    fn u16_at(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.buf.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(match self.endian {
            Endian::Little => u16::from_le_bytes(b),
            Endian::Big => u16::from_be_bytes(b),
        })
    }

    fn u32_at(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.buf.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(match self.endian {
            Endian::Little => u32::from_le_bytes(b),
            Endian::Big => u32::from_be_bytes(b),
        })
    }

    fn read_ifd(&self, offset: u32) -> Option<(Ifd, u32)> {
        let at = offset as usize;
        let count = self.u16_at(at)? as usize;
        let mut entries = Vec::with_capacity(count);
        for i in 0..count {
            let e = at + 2 + i * 12;
            let tag = self.u16_at(e)?;
            let kind = self.u16_at(e + 2)?;
            let n = self.u32_at(e + 4)?;
            entries.push(Entry { tag, kind, count: n, field: e + 8, values: self.read_values(kind, n, e + 8) });
        }
        let next = self.u32_at(at + 2 + count * 12)?;
        Some((Ifd { offset, entries }, next))
    }

    fn read_values(&self, kind: u16, count: u32, field: usize) -> Vec<u32> {
        let size = match kind {
            TYPE_SHORT => 2,
            TYPE_LONG | TYPE_IFD => 4,
            _ => return Vec::new(),
        };
        if count == 0 || count > MAX_VALUES {
            return Vec::new();
        }
        let total = size * count as usize;
        let start = if total <= 4 {
            field
        } else {
            match self.u32_at(field) {
                Some(offset) => offset as usize,
                None => return Vec::new(),
            }
        };
        (0..count as usize)
            .map_while(|i| {
                let at = start + i * size;
                if size == 2 { self.u16_at(at).map(u32::from) } else { self.u32_at(at) }
            })
            .collect()
    }
}

/// Bytes per value of a TIFF field type.
fn type_size(kind: u16) -> Option<usize> {
    Some(match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => return None,
    })
}

/// Every IFD reachable from the header: the IFD0 chain and, recursively, SubIFDs.
/// IFDs that lie beyond the end of `buf` are skipped, not an error, because callers
/// usually pass only the first part of a file.
pub fn read_ifds(buf: &[u8]) -> Result<Vec<Ifd>> {
    let tiff = Tiff::new(buf)?;
    let first = tiff.first_ifd()?;
    let mut out = Vec::new();
    walk_chain(&tiff, first, 0, &mut HashSet::new(), &mut out, &mut Vec::new());
    Ok(out)
}

/// What is read for an IFD that lies beyond the bytes at hand: room for its entries and their values.
const IFD_ROOM: u64 = 64 * 1024;

/// How many bytes of the file hold every IFD `buf` points to, when that is more than `buf` has:
/// a Nikon 1 keeps the IFD of its JPEG after a maker note of a megabyte. None when `buf` holds
/// them all, or isn't a TIFF.
pub fn ifds_reach(buf: &[u8]) -> Option<u64> {
    let tiff = Tiff::new(buf).ok()?;
    let mut missed = Vec::new();
    walk_chain(&tiff, tiff.first_ifd().ok()?, 0, &mut HashSet::new(), &mut Vec::new(), &mut missed);
    missed.into_iter().map(|at| u64::from(at) + IFD_ROOM).filter(|&end| end > buf.len() as u64).max()
}

fn walk_chain(
    t: &Tiff,
    mut offset: u32,
    depth: usize,
    seen: &mut HashSet<u32>,
    out: &mut Vec<Ifd>,
    missed: &mut Vec<u32>,
) {
    for _ in 0..MAX_CHAIN {
        if offset == 0 || !seen.insert(offset) {
            return;
        }
        let Some((ifd, next)) = t.read_ifd(offset) else {
            missed.push(offset);
            return;
        };
        let subs: Vec<u32> =
            ifd.entries.iter().filter(|e| e.tag == TAG_SUB_IFDS).flat_map(|e| e.values.iter().copied()).collect();
        out.push(ifd);
        if depth < MAX_DEPTH {
            for sub in subs {
                walk_chain(t, sub, depth + 1, seen, out, missed);
            }
        }
        offset = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{header, put_ifd, put32};

    const SHORT: u16 = 3;
    const LONG: u16 = 4;

    fn chain(le: bool) -> Vec<u8> {
        let mut b = header(le, 8, 256);
        put_ifd(&mut b, le, 8, &[(TAG_JPEG_OFFSET, LONG, 1, 1000), (TAG_JPEG_LENGTH, LONG, 1, 500)], 100);
        put_ifd(&mut b, le, 100, &[(0x0100, SHORT, 1, 160)], 0);
        b
    }

    #[test]
    fn reads_an_ifd_chain_in_both_byte_orders() {
        for le in [true, false] {
            let ifds = read_ifds(&chain(le)).unwrap();
            assert_eq!(ifds.iter().map(|i| i.offset).collect::<Vec<_>>(), vec![8, 100]);
            assert_eq!(ifds[0].value(TAG_JPEG_OFFSET), Some(1000));
            assert_eq!(ifds[0].value(TAG_JPEG_LENGTH), Some(500));
            assert_eq!(ifds[1].value(0x0100), Some(160));
        }
    }

    #[test]
    fn follows_sub_ifds() {
        let le = true;
        let mut b = header(le, 8, 512);
        put_ifd(&mut b, le, 8, &[(TAG_SUB_IFDS, LONG, 2, 200)], 0);
        put32(&mut b, le, 200, 300);
        put32(&mut b, le, 204, 400);
        put_ifd(&mut b, le, 300, &[(TAG_JPEG_OFFSET, LONG, 1, 7)], 0);
        put_ifd(&mut b, le, 400, &[(TAG_JPEG_OFFSET, LONG, 1, 9)], 0);
        let offsets: Vec<u32> = read_ifds(&b).unwrap().iter().map(|i| i.offset).collect();
        assert_eq!(offsets, vec![8, 300, 400]);
    }

    #[test]
    fn stops_at_loops_and_at_the_end_of_the_buffer() {
        let le = true;
        let mut b = header(le, 8, 64);
        put_ifd(&mut b, le, 8, &[(0x0100, LONG, 1, 1)], 8); // points at itself
        assert_eq!(read_ifds(&b).unwrap().len(), 1);

        let mut b = header(le, 8, 64);
        put_ifd(&mut b, le, 8, &[(0x0100, LONG, 1, 1)], 60_000); // next IFD lies beyond the buffer
        assert_eq!(read_ifds(&b).unwrap().len(), 1);
    }

    #[test]
    fn values_stored_beyond_the_buffer_are_left_empty() {
        let le = true;
        let mut b = header(le, 8, 64);
        put_ifd(&mut b, le, 8, &[(TAG_SUB_IFDS, LONG, 3, 90_000)], 0);
        let ifds = read_ifds(&b).unwrap();
        assert!(ifds[0].entries[0].values.is_empty());
    }

    #[test]
    fn reads_the_tiff_files_panasonic_and_olympus_number_their_own_way() {
        for (le, number) in [(true, b"U\0"), (true, b"RO"), (true, b"RS"), (false, b"OR")] {
            let mut b = chain(le);
            b[2..4].copy_from_slice(number);
            assert_eq!(read_ifds(&b).unwrap().len(), read_ifds(&chain(le)).unwrap().len(), "{number:?}");
        }
    }

    #[test]
    fn rejects_files_that_are_not_tiff() {
        assert!(read_ifds(b"\xFF\xD8\xFF\xE0 not a tiff").is_err());
        assert!(read_ifds(b"II").is_err());
    }

    #[test]
    fn reads_ascii_and_rational_values() {
        let le = true;
        let mut b = header(le, 8, 256);
        put_ifd(
            &mut b,
            le,
            8,
            &[(0x0110, TYPE_ASCII, 10, 100), (0x829A, TYPE_RATIONAL, 1, 120), (0x0112, SHORT, 1, 6)],
            0,
        );
        b[100..110].copy_from_slice(b"ILCE-6700\0");
        put32(&mut b, le, 120, 1);
        put32(&mut b, le, 124, 2500);
        let tiff = Tiff::new(&b).unwrap();
        let ifd = tiff.ifd_at(tiff.first_ifd().unwrap()).unwrap();
        assert_eq!(tiff.ascii(ifd.entry(0x0110).unwrap()).as_deref(), Some("ILCE-6700"));
        assert_eq!(tiff.rational_parts(ifd.entry(0x829A).unwrap()), Some((1, 2500)));
        assert_eq!(tiff.rational(ifd.entry(0x829A).unwrap()), Some(0.0004));
        assert_eq!(ifd.value(0x0112), Some(6));
        assert_eq!(tiff.ascii(ifd.entry(0x0112).unwrap()), None);
    }
}
