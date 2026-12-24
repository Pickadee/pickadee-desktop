//! Builds small TIFF files in memory for tests.

/// A zeroed buffer of `len` bytes with a TIFF header pointing at `first_ifd`.
pub fn header(le: bool, first_ifd: u32, len: usize) -> Vec<u8> {
    let mut b = vec![0u8; len];
    b[0..4].copy_from_slice(if le { b"II*\0" } else { b"MM\0*" });
    put32(&mut b, le, 4, first_ifd);
    b
}

/// Writes an IFD at `at`. Entries are (tag, type, count, value); a SHORT with count 1 is stored inline.
pub fn put_ifd(b: &mut [u8], le: bool, at: usize, entries: &[(u16, u16, u32, u32)], next: u32) {
    put16(b, le, at, entries.len() as u16);
    for (i, &(tag, kind, count, value)) in entries.iter().enumerate() {
        let e = at + 2 + i * 12;
        put16(b, le, e, tag);
        put16(b, le, e + 2, kind);
        put32(b, le, e + 4, count);
        if kind == 3 && count == 1 {
            put16(b, le, e + 8, value as u16);
        } else {
            put32(b, le, e + 8, value);
        }
    }
    put32(b, le, at + 2 + entries.len() * 12, next);
}

pub fn put16(b: &mut [u8], le: bool, at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
}

pub fn put32(b: &mut [u8], le: bool, at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
}
