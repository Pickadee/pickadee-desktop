//! Canon CR3: boxes, as in an MP4 file. Canon's own box inside `moov` holds the EXIF as small TIFF
//! files (CMT1 the camera, CMT2 the exposure, CMT4 the position) and a thumbnail; a box after `moov`
//! holds the 1620 px preview; and the first track is the full-size JPEG.

use std::ops::Range;

use crate::preview::ByteRange;

pub fn is_cr3(head: &[u8]) -> bool {
    head.get(4..12) == Some(b"ftypcrx ")
}

/// One of the TIFF files in Canon's box: `CMT1`, `CMT2` or `CMT4`.
pub fn tiff<'a>(head: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    if !is_cr3(head) {
        return None;
    }
    let moov = child(head, &(0..usize::MAX), b"moov")?;
    head.get(child(head, &inside(child(head, &moov, b"uuid")?), name)?)
}

/// Every JPEG a CR3 holds: the thumbnail, the preview and the full-size one.
pub fn jpegs(head: &[u8], file_len: u64) -> Vec<ByteRange> {
    let mut found = Vec::new();
    for (name, body) in boxes(head, 0, file_len as usize) {
        match &name {
            b"moov" => {
                for (name, body) in boxes(head, body.start, body.end) {
                    match &name {
                        b"uuid" => found.extend(child(head, &inside(body), b"THMB").and_then(|b| held(head, b))),
                        b"trak" => found.extend(track_jpeg(head, body)),
                        _ => {}
                    }
                }
            }
            // After its 16-byte id, the preview's box counts what it holds: 8 more bytes.
            b"uuid" => found.extend(child(head, &(body.start + 24..body.end), b"PRVW").and_then(|b| held(head, b))),
            _ => {}
        }
    }
    found
}

/// The JPEG in a `THMB` or `PRVW` box: a few numbers, then the JPEG to the box's end.
/// shortcut: the JPEG's start must be in `head`; read the box's own fields if a camera puts it further on.
fn held(head: &[u8], body: Range<usize>) -> Option<ByteRange> {
    let lead = head.get(body.start..body.end.min(body.start + 64).min(head.len()))?;
    let at = body.start + lead.windows(3).position(|w| w == [0xFF, 0xD8, 0xFF])?;
    Some(ByteRange { offset: at as u64, len: (body.end - at) as u64 })
}

/// A track's one sample, when it is a JPEG: the full-size picture.
fn track_jpeg(head: &[u8], trak: Range<usize>) -> Option<ByteRange> {
    let stbl = [b"mdia", b"minf", b"stbl"].iter().try_fold(trak, |within, name| child(head, &within, name))?;
    if !head.get(child(head, &stbl, b"stsd")?)?.windows(4).any(|w| w == b"JPEG") {
        return None; // the sensor data, or an HEVC picture
    }
    let be32 = |at: usize| Some(u64::from(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?)));
    let stsz = child(head, &stbl, b"stsz")?.start;
    let co64 = child(head, &stbl, b"co64")?.start;
    // stsz: flags, one size for every sample or 0, a count, then each size. co64: flags, a count, each offset.
    let len = match be32(stsz + 4)? {
        0 => be32(stsz + 12)?,
        size => size,
    };
    Some(ByteRange { offset: be32(co64 + 8)? << 32 | be32(co64 + 12)?, len })
}

/// What a `uuid` box holds after its 16-byte id.
fn inside(uuid: Range<usize>) -> Range<usize> {
    uuid.start + 16..uuid.end
}

/// The body of the first box named `name` in `within`.
fn child(head: &[u8], within: &Range<usize>, name: &[u8; 4]) -> Option<Range<usize>> {
    boxes(head, within.start, within.end).find(|(n, _)| n == name).map(|(_, body)| body)
}

/// The boxes laid end to end in `at..end` of the file that starts with `head`: each one's name and
/// where its body lies in the file. Ends at the first box whose own first bytes `head` doesn't hold.
fn boxes(head: &[u8], mut at: usize, end: usize) -> impl Iterator<Item = ([u8; 4], Range<usize>)> + '_ {
    std::iter::from_fn(move || {
        let word = |at: usize| Some(u32::from_be_bytes(head.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize);
        let name = head.get(at.checked_add(4)?..at.checked_add(8)?)?.try_into().ok()?;
        let (body, size) = match word(at)? {
            0 => (at + 8, end.checked_sub(at)?), // to the end
            1 => (at + 16, word(at + 8)?.checked_shl(32)? | word(at + 12)?),
            size => (at + 8, size),
        };
        let next = at.checked_add(size).filter(|next| (body..=end).contains(next))?;
        at = next;
        Some((name, body..next))
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn boxed(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32 + 8).to_be_bytes()[..], name, body].concat()
    }

    /// A CR3 as a camera lays it out, with `cmt1`, `cmt2` and `cmt4` as its TIFF files, and where its
    /// thumbnail, its preview and its full-size JPEG are.
    pub(crate) fn cr3(cmt1: &[u8], cmt2: &[u8], cmt4: &[u8]) -> (Vec<u8>, [ByteRange; 3]) {
        const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xDB, 1, 2, 3, 4];
        let track = |codec: &[u8; 4], size: u32, offset: u64| {
            let stbl = [
                boxed(b"stsd", &[&[0; 12][..], b"CRAW", &[0; 8], codec].concat()),
                boxed(b"stsz", &[&[0; 4][..], &size.to_be_bytes(), &1u32.to_be_bytes()].concat()),
                boxed(b"co64", &[&[0; 4][..], &1u32.to_be_bytes(), &offset.to_be_bytes()].concat()),
            ]
            .concat();
            boxed(b"trak", &boxed(b"mdia", &boxed(b"minf", &boxed(b"stbl", &stbl))))
        };
        let canon = |full_at: u64| {
            let exif = [boxed(b"CMT1", cmt1), boxed(b"CMT2", cmt2), boxed(b"CMT4", cmt4)].concat();
            let thumb = boxed(b"THMB", &[&[0; 16][..], JPEG].concat());
            let own = boxed(b"uuid", &[&[0x85; 16][..], &exif, &thumb].concat());
            boxed(b"moov", &[own, track(b"JPEG", 5000, full_at), track(b"CMP1", 90_000, full_at + 5000)].concat())
        };
        let start = boxed(b"ftyp", b"crx \0\0\0\x01crx isom");
        let held = boxed(b"PRVW", &[&[0; 16][..], JPEG, &[9; 100]].concat());
        let preview = boxed(b"uuid", &[&[0xEA; 16][..], &[0, 0, 0, 0, 0, 0, 0, 1], &held].concat());
        // The full-size JPEG starts the `mdat` box, which follows everything else.
        let full_at = (start.len() + canon(0).len() + preview.len() + 8) as u64;
        let moov = canon(full_at);
        let thumb_at = (start.len() + moov.len() - 2 * track(b"JPEG", 0, 0).len() - JPEG.len()) as u64;
        let preview_at = (start.len() + moov.len() + 8 + 16 + 8 + 8 + 16) as u64;
        let file = [start, moov, preview, boxed(b"mdat", &[0; 64])].concat();
        let ranges = [
            ByteRange { offset: thumb_at, len: JPEG.len() as u64 },
            ByteRange { offset: full_at, len: 5000 },
            ByteRange { offset: preview_at, len: JPEG.len() as u64 + 100 },
        ];
        (file, ranges)
    }

    #[test]
    fn finds_the_thumbnail_the_full_size_jpeg_and_the_preview_but_not_the_sensor_data() {
        let (file, ranges) = cr3(b"one", b"two", b"four");
        assert!(is_cr3(&file) && !is_cr3(b"\0\0\0\x18ftypheix"));
        assert_eq!(jpegs(&file, 1_000_000), ranges);
        assert_eq!(&file[ranges[0].offset as usize..][..3], [0xFF, 0xD8, 0xFF]);
        assert_eq!(&file[ranges[2].offset as usize..][..3], [0xFF, 0xD8, 0xFF]);
        assert_eq!(tiff(&file, b"CMT2"), Some(&b"two"[..]));
        assert_eq!(tiff(&file, b"CMT4"), Some(&b"four"[..]));
    }

    #[test]
    fn a_file_cut_short_or_with_a_box_larger_than_the_file_gives_what_it_can() {
        let (file, ranges) = cr3(b"one", b"two", b"four");
        // Only the start of the file is in memory, as when reading a head: the boxes it holds are found.
        let head = &file[..ranges[2].offset as usize + 4];
        assert_eq!(jpegs(head, file.len() as u64), ranges);
        assert_eq!(jpegs(&file[..40], file.len() as u64), []);
        let mut broken = file.clone();
        broken[24..28].copy_from_slice(&u32::MAX.to_be_bytes()); // moov's size
        assert_eq!(jpegs(&broken, file.len() as u64), []);
    }
}
