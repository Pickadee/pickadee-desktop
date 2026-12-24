//! Finds what in a raw file says where it was taken or whose camera took it: the GPS IFD,
//! serial and owner fields in every TIFF structure (the file's own and each embedded EXIF), Sony and
//! Nikon maker notes, and XMP properties. A layout it doesn't understand is refused, not guessed at.

use std::ops::Range;

use anyhow::{Context, Result, bail};
use pickadee_raw::tiff::{Endian, Entry, Ifd, Tiff, read_ifds};

const TAG_MAKE: u16 = 0x010F;
const TAG_MODEL: u16 = 0x0110;
const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_GPS_IFD: u16 = 0x8825;
const TAG_MAKER_NOTE: u16 = 0x927C;
const TAG_DNG_PRIVATE: u16 = 0xC634;
/// Owner and serial fields, and the blocks that can hold a by-line or a place (IPTC, Photoshop).
const PRIVATE: &[u16] = &[
    0x013B, // Artist
    0x8298, // Copyright
    0x83BB, // IPTC
    0x8649, // Photoshop resources
    0x9C9D, // XPAuthor
    0xA420, // ImageUniqueID
    0xA430, // CameraOwnerName
    0xA431, // BodySerialNumber
    0xA435, // LensSerialNumber
    0xC62F, // DNG CameraSerialNumber
];
/// Sony: the serial number, and the enciphered block that holds the internal serial and the shutter
/// count. Its place inside the block differs per body, so all of it goes.
const SONY_PRIVATE: &[u16] = &[0x2031, 0x9050];
/// Nikon: SerialNumber.
const NIKON_PRIVATE: &[u16] = &[0x001D, 0x00A0];
const SONY_PREFIX: &[u8] = b"SONY DSC \0\0\0";

/// XMP properties (after their namespace prefix) whose value is blanked.
const XMP_PRIVATE: &[&str] = &[
    "GPSLatitude",
    "GPSLongitude",
    "GPSAltitude",
    "GPSTimeStamp",
    "GPSDestLatitude",
    "GPSDestLongitude",
    "GPSProcessingMethod",
    "GPSAreaInformation",
    "SerialNumber",
    "BodySerialNumber",
    "LensSerialNumber",
    "CameraSerialNumber",
    "CameraOwnerName",
    "OwnerName",
    "Artist",
    "creator",
    "rights",
    "City",
    "State",
    "Country",
    "Location",
    "Sublocation",
];
/// How far past an XMP property's name its closing tag or quote is looked for.
const XMP_REACH: usize = 4096;

/// One private run of bytes.
#[derive(Debug)]
pub struct Field {
    pub what: String,
    pub range: Range<usize>,
    /// What it is overwritten with: 0 in a binary field, a space in XMP text.
    pub blank: u8,
}

/// What a file says about its place and owner.
#[derive(Debug, Default)]
pub struct Found {
    /// Every private field, blank or not.
    pub fields: Vec<Field>,
    /// The private values themselves, in every form they might be copied in, with what they are.
    pub needles: Vec<(String, Vec<u8>)>,
}

impl Found {
    /// The fields of `buf` (the file they were found in) that still hold something.
    pub fn not_blank<'a>(&'a self, buf: &'a [u8]) -> impl Iterator<Item = &'a Field> {
        self.fields.iter().filter(|f| buf[f.range.clone()].iter().any(|&b| b != f.blank))
    }

    /// Blanks every field in place: the file keeps its size and layout.
    pub fn blank(&self, buf: &mut [u8]) {
        for f in &self.fields {
            buf[f.range.clone()].fill(f.blank);
        }
    }

    fn needle(&mut self, what: &str, value: &[u8]) {
        // Shorter values would turn up in image data by chance.
        if value.len() >= 4 && value.iter().any(|&b| b != 0 && b != b' ') {
            self.needles.push((what.into(), value.to_vec()));
        }
    }
}

/// Every private field of a TIFF-based raw held whole in memory.
pub fn scan(buf: &[u8]) -> Result<Found> {
    Tiff::new(buf).context("not a TIFF-based raw (CR3, RAF, ORF and RW2 are not handled)")?;
    let mut found = Found::default();
    let make = scan_tiff(buf, 0, "", &mut found)?;
    // Embedded JPEG previews may carry their own EXIF.
    for at in positions(buf, b"Exif\0\0") {
        let root = at + 6;
        if Tiff::new(&buf[root..]).is_ok() {
            scan_tiff(buf, root, &make, &mut found)?;
        }
    }
    scan_xmp(buf, &mut found);
    Ok(found)
}

/// Walks the TIFF structure that starts at `root`; gives back the camera's make.
fn scan_tiff(buf: &[u8], root: usize, outer_make: &str, found: &mut Found) -> Result<String> {
    let tiff = Tiff::new(&buf[root..])?;
    let ifds = read_ifds(&buf[root..])?;
    let first = ifds.first().context("IFD0 lies outside the file")?;
    let text = |tag| first.entry(tag).and_then(|e| tiff.ascii(e));
    let make = text(TAG_MAKE).unwrap_or_else(|| outer_make.to_string());
    let model = text(TAG_MODEL).unwrap_or_default();
    for ifd in &ifds {
        scan_ifd(buf, root, &tiff, ifd, PRIVATE, found)?;
        if let Some(gps) = ifd.value(TAG_GPS_IFD).filter(|&o| o != 0) {
            let gps = tiff.ifd_at(gps).context("the GPS IFD lies outside the file")?;
            scan_gps(buf, root, &tiff, &gps, found)?;
        }
        if let Some(e) = ifd.entry(TAG_DNG_PRIVATE) {
            if tiff.bytes(e).is_some_and(|b| b.starts_with(b"Adobe\0")) {
                bail!("a DNG with its camera's maker note packed inside is not handled");
            }
        }
        if let Some(exif) = ifd.value(TAG_EXIF_IFD) {
            let exif = tiff.ifd_at(exif).context("the EXIF IFD lies outside the file")?;
            scan_ifd(buf, root, &tiff, &exif, PRIVATE, found)?;
            if let Some(note) = exif.entry(TAG_MAKER_NOTE) {
                scan_maker_note(buf, root, &tiff, note, &make, found).with_context(|| format!("{make} {model}"))?;
            }
        }
    }
    Ok(make)
}

/// Where an entry's value lies in the file.
fn value_range(root: usize, tiff: &Tiff, e: &Entry) -> Result<Range<usize>> {
    let len = tiff.bytes(e).with_context(|| format!("tag {:#06x} points outside the file", e.tag))?.len();
    let at = root + tiff.value_offset(e).context("a value without a place")?;
    Ok(at..at + len)
}

fn scan_ifd(buf: &[u8], root: usize, tiff: &Tiff, ifd: &Ifd, tags: &[u16], found: &mut Found) -> Result<()> {
    for e in ifd.entries.iter().filter(|e| tags.contains(&e.tag)) {
        let range = value_range(root, tiff, e)?;
        let what = format!("tag {:#06x}", e.tag);
        let value = &buf[range.clone()];
        // A text field may be copied elsewhere; binary blocks are only blanked.
        if e.kind == 2 {
            let end = value.iter().position(|&b| b == 0).unwrap_or(value.len());
            let text = value[..end].trim_ascii();
            found.needle(&what, text);
            // Some maker notes keep the same serial as a number.
            if let Some(n) = std::str::from_utf8(text).ok().filter(|t| t.len() >= 5).and_then(|t| t.parse::<u32>().ok()) {
                found.needle(&what, &n.to_le_bytes());
                found.needle(&what, &n.to_be_bytes());
            }
        }
        found.fields.push(Field { what, range, blank: 0 });
    }
    Ok(())
}

/// Every value of the GPS IFD but its version number.
fn scan_gps(buf: &[u8], root: usize, tiff: &Tiff, gps: &Ifd, found: &mut Found) -> Result<()> {
    for e in gps.entries.iter().filter(|e| e.tag != 0) {
        let range = value_range(root, tiff, e)?;
        // Latitude, longitude and their destination forms: degrees, minutes, seconds.
        if matches!(e.tag, 0x02 | 0x04 | 0x14 | 0x16) && e.kind == 5 && e.count == 3 {
            coordinate_needles(&buf[range.clone()], tiff.endian(), found);
        }
        found.fields.push(Field { what: format!("GPS tag {:#06x}", e.tag), range, blank: 0 });
    }
    Ok(())
}

/// A coordinate as cameras and programs write it: three TIFF rationals in either byte order,
/// decimal degrees as text, and degrees with minutes as text.
fn coordinate_needles(raw: &[u8], endian: Endian, found: &mut Found) {
    let words: Vec<u32> = raw
        .chunks_exact(4)
        .map(|c| {
            let c = [c[0], c[1], c[2], c[3]];
            if endian == Endian::Little { u32::from_le_bytes(c) } else { u32::from_be_bytes(c) }
        })
        .collect();
    let part = |i: usize| f64::from(words[i]) / f64::from(words[i + 1].max(1));
    let degrees = part(0) + part(2) / 60.0 + part(4) / 3600.0;
    if words.len() != 6 || degrees == 0.0 {
        return;
    }
    let what = "the original's coordinates";
    found.needle(what, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
    found.needle(what, &words.iter().flat_map(|w| w.to_be_bytes()).collect::<Vec<_>>());
    // Four decimals (about 10 m), cut and rounded.
    for text in [format!("{:.4}", (degrees * 1e4).floor() / 1e4), format!("{degrees:.4}")] {
        found.needle(what, text.as_bytes());
    }
    let whole = degrees.floor();
    let minutes = (degrees - whole) * 60.0;
    let cut = (minutes * 100.0).floor() / 100.0;
    let (m, s) = (minutes.floor(), (minutes - minutes.floor()) * 60.0);
    for text in [
        format!("{whole},{cut:.2}"),
        format!("{whole},{},{:.0}", m, s),
        format!("{whole} deg {m}' {:.0}", s.floor()),
        format!("{whole}\u{b0}{m}'{:.0}", s.floor()),
    ] {
        found.needle(what, text.as_bytes());
    }
}

fn scan_maker_note(buf: &[u8], root: usize, tiff: &Tiff, note: &Entry, make: &str, found: &mut Found) -> Result<()> {
    let at = tiff.value_offset(note).context("the maker note has no place")?;
    let start = tiff.bytes(note).context("the maker note points outside the file")?;
    let make = make.to_ascii_uppercase();
    if make.starts_with("SONY") {
        let at = if start.starts_with(SONY_PREFIX) { at + SONY_PREFIX.len() } else { at };
        let ifd = u32::try_from(at).ok().and_then(|o| tiff.ifd_at(o)).context("Sony maker note not understood")?;
        scan_ifd(buf, root, tiff, &ifd, SONY_PRIVATE, found)
    } else if make.starts_with("NIKON") && start.starts_with(b"Nikon\0") {
        // Its own TIFF structure, 10 bytes in.
        let base = root + at + 10;
        let inner = Tiff::new(buf.get(base..).context("Nikon maker note cut short")?)?;
        let ifd = inner.ifd_at(inner.first_ifd()?).context("Nikon maker note not understood")?;
        scan_ifd(buf, base, &inner, &ifd, NIKON_PRIVATE, found)
    } else {
        bail!("its maker note is not understood, so a serial number in it could not be found")
    }
}

/// Where pixels lie (strips, tiles, JPEG previews): bytes in which any few values turn up by chance.
pub fn image_data(buf: &[u8]) -> Vec<Range<usize>> {
    let ifds = read_ifds(buf).unwrap_or_default();
    let mut ranges = Vec::new();
    for ifd in &ifds {
        for (at, len) in [(0x0111, 0x0117), (0x0144, 0x0145), (0x0201, 0x0202)] {
            if let (Some(at), Some(len)) = (ifd.entry(at), ifd.entry(len)) {
                ranges.extend(at.values.iter().zip(&len.values).map(|(&a, &l)| a as usize..a as usize + l as usize));
            }
        }
    }
    ranges
}

/// The values of private XMP properties, as elements or attributes, wherever a packet lies.
fn scan_xmp(buf: &[u8], found: &mut Found) {
    for name in XMP_PRIVATE {
        for colon in positions(buf, format!(":{name}").as_bytes()) {
            let after = colon + 1 + name.len();
            let window = &buf[after..buf.len().min(after + XMP_REACH)];
            let prefix_len =
                buf[..colon].iter().rev().take_while(|b| b.is_ascii_alphanumeric() || **b == b'-').count();
            let before = colon.checked_sub(prefix_len + 1).map(|i| buf[i]);
            let prefix = &buf[colon - prefix_len..colon];
            let runs = match (before, window.first()) {
                // <exif:GPSLatitude ...>value</exif:GPSLatitude>, or a list inside it.
                (Some(b'<'), Some(b'>' | b' ' | b'\n' | b'\r' | b'\t')) => {
                    let close = [b"</", prefix, b":", name.as_bytes()].concat();
                    let Some(end) = positions(window, &close).next() else { continue };
                    text_runs(&window[..end])
                }
                // exif:GPSLatitude="value"
                (Some(b' ' | b'\n' | b'\r' | b'\t'), Some(b'=')) => {
                    let Some(&quote @ (b'"' | b'\'')) = window.get(1) else { continue };
                    let Some(end) = window[2..].iter().position(|&b| b == quote) else { continue };
                    vec![2..2 + end]
                }
                _ => continue,
            };
            for run in runs {
                let range = after + run.start..after + run.end;
                let value = buf[range.clone()].trim_ascii();
                if !value.is_empty() {
                    found.needle(&format!("XMP {name}"), value);
                }
                found.fields.push(Field { what: format!("XMP {name}"), range, blank: b' ' });
            }
        }
    }
}

/// The runs of an element's content that are outside tags and not only space.
fn text_runs(inner: &[u8]) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let Some(open) = inner.iter().position(|&b| b == b'>') else { return runs };
    let mut from = open + 1;
    let mut in_tag = false;
    for i in from..=inner.len() {
        match inner.get(i) {
            Some(b'>') if in_tag => {
                in_tag = false;
                from = i + 1;
            }
            Some(b'<') | None if !in_tag => {
                if !inner[from..i].trim_ascii().is_empty() {
                    runs.push(from..i);
                }
                in_tag = true;
            }
            _ => {}
        }
    }
    runs
}

/// Where `needle` starts in `hay`.
pub fn positions<'a>(hay: &'a [u8], needle: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    let first = needle[0];
    let last = hay.len().saturating_sub(needle.len() - 1);
    (0..last).filter(move |&i| hay[i] == first && hay[i..].starts_with(needle))
}
