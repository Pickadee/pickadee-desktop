//! Camera metadata from a raw file's TIFF structure: EXIF basics, the capture time, Sony's
//! AF point (MakerNote tag 0x2027, which usually lands on the body, not the eye) and the stars
//! given in the camera (its XMP packet).

use anyhow::{Context, Result};
use chrono::{Duration, NaiveDateTime};

use crate::cr3;
use crate::heif::is_heif;
use crate::preview::raf_jpeg;
use crate::tiff::{Endian, Entry, Ifd, Tiff};

const TAG_MAKE: u16 = 0x010F;
const TAG_MODEL: u16 = 0x0110;
const TAG_ORIENTATION: u16 = 0x0112;
/// The XMP packet. An A6700 writes one in every ARW, holding only `<xmp:Rating>`.
const TAG_XMP: u16 = 0x02BC;
/// Rating, as Windows and some cameras write it.
const TAG_RATING: u16 = 0x4746;
pub(crate) const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_GPS_IFD: u16 = 0x8825;
const TAG_EXPOSURE_TIME: u16 = 0x829A;
const TAG_F_NUMBER: u16 = 0x829D;
const TAG_ISO: u16 = 0x8827;
const TAG_DATE_TIME_ORIGINAL: u16 = 0x9003;
const TAG_OFFSET_TIME_ORIGINAL: u16 = 0x9011;
const TAG_FOCAL_LENGTH: u16 = 0x920A;
pub(crate) const TAG_MAKER_NOTE: u16 = 0x927C;
const TAG_SUBSEC_TIME_ORIGINAL: u16 = 0x9291;
const TAG_BODY_SERIAL: u16 = 0xA431;
const TAG_LENS_MODEL: u16 = 0xA434;
const SONY_FOCUS_LOCATION: u16 = 0x2027;
/// RW2 keeps the ISO in its first IFD, not in the EXIF.
const TAG_PANASONIC_ISO: u16 = 0x0017;
/// Sony maker notes may start with this before their IFD.
const SONY_PREFIX: &[u8; 12] = b"SONY DSC \0\0\0";
/// What a JPEG's EXIF and XMP APP1 segments start with.
const JPEG_EXIF: &[u8] = b"Exif\0\0";
const JPEG_XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const MAX_STARS: u8 = 5;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metadata {
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    pub serial: Option<String>,
    pub capture: Option<Capture>,
    pub iso: Option<u32>,
    /// Exposure time as (numerator, denominator), e.g. (1, 2500).
    pub exposure: Option<(u32, u32)>,
    pub f_number: Option<f64>,
    pub focal_mm: Option<f64>,
    /// EXIF orientation, 1 to 8.
    pub orientation: Option<u16>,
    pub af_point: Option<AfPoint>,
    /// The stars given in the camera, 0 (none) to 5. None when the file doesn't say.
    pub rating: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Capture {
    /// Camera local time, with sub-seconds when the camera recorded them.
    pub local: NaiveDateTime,
    /// Offset from UTC in minutes, when the camera recorded it.
    pub offset_minutes: Option<i32>,
}

impl Capture {
    /// Milliseconds since the Unix epoch. Without an offset the local time is taken as UTC.
    pub fn epoch_ms(&self) -> i64 {
        self.local.and_utc().timestamp_millis() - i64::from(self.offset_minutes.unwrap_or(0)) * 60_000
    }
}

/// Sony's focus point, in unrotated sensor coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AfPoint {
    pub sensor_w: u16,
    pub sensor_h: u16,
    pub x: u16,
    pub y: u16,
}

impl AfPoint {
    /// The point as fractions of the sensor's width and height.
    pub fn fraction(&self) -> (f64, f64) {
        (f64::from(self.x) / f64::from(self.sensor_w), f64::from(self.y) / f64::from(self.sensor_h))
    }

    /// The same point once the picture is turned 90° anticlockwise.
    fn quarter_turn(self) -> AfPoint {
        let (w, h) = (self.sensor_w, self.sensor_h);
        AfPoint { sensor_w: h, sensor_h: w, x: self.y, y: w.saturating_sub(self.x) }
    }
}

/// Reads the metadata from the first part of a raw file (`HEAD_LEN` bytes is enough).
pub fn read_metadata(head: &[u8]) -> Result<Metadata> {
    if cr3::is_cr3(head) {
        // Canon keeps the camera and the exposure in two TIFF files of their own.
        let (tiff, ifd0) = first_ifd(cr3::tiff(head, b"CMT1").context("the CR3 has no EXIF")?)?;
        let mut m = camera(&tiff, &ifd0);
        if let Some((tiff, exif)) = cr3::tiff(head, b"CMT2").and_then(|t| first_ifd(t).ok()) {
            exposure(&mut m, &tiff, &exif);
        }
        m.rating = xmp_rating(head);
        return Ok(m);
    }
    let (tiff, ifd0) = first_ifd(exif_tiff(head).context("the camera's JPEG has no EXIF")?)?;
    let mut m = camera(&tiff, &ifd0);
    if let Some(exif) = ifd0.value(TAG_EXIF_IFD).and_then(|o| tiff.ifd_at(o)) {
        exposure(&mut m, &tiff, &exif);
    }
    // An Android phone's DNG has no EXIF IFD, and an old Leica's lacks the date: they are in the first one.
    exposure(&mut m, &tiff, &ifd0);
    m.iso = m.iso.or(ifd0.value(TAG_PANASONIC_ISO));
    Ok(m)
}

/// Whether the facts of the TIFF file that starts with `head` lie beyond it: some phones and drones
/// write them after the picture.
pub(crate) fn facts_beyond(head: &[u8]) -> bool {
    let Ok(tiff) = Tiff::new(head) else { return false };
    let Some(ifd0) = tiff.first_ifd().ok().and_then(|o| tiff.ifd_at(o)) else { return true };
    ifd0.value(TAG_EXIF_IFD).is_some_and(|o| tiff.ifd_at(o).is_none())
}

/// The TIFF structure that holds a raw file's EXIF: the file itself, or the one in a Fuji RAF's JPEG.
fn exif_tiff(head: &[u8]) -> Option<&[u8]> {
    match raf_jpeg(head) {
        Some(jpeg) => jpeg_app1(head.get(jpeg.offset as usize..)?, JPEG_EXIF),
        None => Some(head),
    }
}

fn first_ifd(tiff: &[u8]) -> Result<(Tiff<'_>, Ifd)> {
    let tiff = Tiff::new(tiff)?;
    let ifd = tiff.ifd_at(tiff.first_ifd()?).context("IFD0 lies outside the bytes read")?;
    Ok((tiff, ifd))
}

/// What the first IFD says: the camera, how it was held, the stars given in it.
fn camera(tiff: &Tiff, ifd0: &Ifd) -> Metadata {
    Metadata {
        make: text(tiff, ifd0, TAG_MAKE),
        model: text(tiff, ifd0, TAG_MODEL),
        orientation: ifd0.value(TAG_ORIENTATION).map(|v| v as u16),
        rating: match ifd0.entry(TAG_XMP).and_then(|e| tiff.bytes(e)) {
            Some(xmp) => xmp_rating(xmp),
            None => ifd0.value(TAG_RATING).and_then(|v| stars(i64::from(v))),
        },
        ..Metadata::default()
    }
}

/// What the EXIF IFD, or another that holds the same tags, adds to what `m` has.
fn exposure(m: &mut Metadata, tiff: &Tiff, exif: &Ifd) {
    m.lens = m.lens.take().or_else(|| text(tiff, exif, TAG_LENS_MODEL));
    m.serial = m.serial.take().or_else(|| text(tiff, exif, TAG_BODY_SERIAL));
    m.iso = m.iso.or_else(|| exif.value(TAG_ISO));
    m.exposure = m.exposure.or_else(|| tiff.rational_parts(exif.entry(TAG_EXPOSURE_TIME)?));
    m.f_number = m.f_number.or_else(|| tiff.rational(exif.entry(TAG_F_NUMBER)?));
    m.focal_mm = m.focal_mm.or_else(|| tiff.rational(exif.entry(TAG_FOCAL_LENGTH)?));
    m.capture = m.capture.or_else(|| {
        parse_capture(
            &text(tiff, exif, TAG_DATE_TIME_ORIGINAL)?,
            text(tiff, exif, TAG_SUBSEC_TIME_ORIGINAL).as_deref(),
            text(tiff, exif, TAG_OFFSET_TIME_ORIGINAL).as_deref(),
        )
    });
    if m.make.as_deref().is_some_and(|make| make.eq_ignore_ascii_case("SONY")) {
        m.af_point = m.af_point.or_else(|| sony_af_point(tiff, exif.entry(TAG_MAKER_NOTE)?));
    }
}

/// Metadata from the first part of a raw file or of a JPEG (whose EXIF sits in an APP1 segment,
/// and its XMP packet in another), or from `read_head`'s part of a HEIF photo.
pub fn read_metadata_any(head: &[u8]) -> Result<Metadata> {
    if is_heif(head) {
        let mut m = read_metadata(heif_exif(head).context("the HEIF photo has no EXIF")?)?;
        m.rating = xmp_rating(head);
        // Its JPEGs come out upright (heif.rs), so the EXIF's own orientation is already applied. The AF
        // point is still where the sensor read it.
        m.orientation = Some(1);
        m.af_point = m.af_point.map(|af| (0..heif_quarter_turns(head)).fold(af, |af, _| af.quarter_turn()));
        return Ok(m);
    }
    if head.starts_with(&[0xFF, 0xD8]) {
        // The TIFF structure's offsets count from its start.
        let mut m = read_metadata(jpeg_app1(head, JPEG_EXIF).context("the JPEG has no EXIF")?)?;
        if let Some(xmp) = jpeg_app1(head, JPEG_XMP) {
            m.rating = xmp_rating(xmp);
        }
        Ok(m)
    } else {
        read_metadata(head)
    }
}

/// Where the camera says the photo was taken, as (latitude, longitude) in degrees, from the first
/// part of a raw file or of a JPEG. None without a GPS block, or without a position in it.
pub fn read_gps(head: &[u8]) -> Option<(f64, f64)> {
    // A CR3's GPS block is a TIFF file of its own; elsewhere the first IFD says where it is.
    let (tiff, gps) = match cr3::tiff(head, b"CMT4") {
        Some(own) => first_ifd(own).ok()?,
        None => {
            let (tiff, ifd0) = first_ifd(match head {
                [0xFF, 0xD8, ..] => jpeg_app1(head, JPEG_EXIF)?,
                _ if is_heif(head) => heif_exif(head)?,
                _ => exif_tiff(head)?,
            })
            .ok()?;
            let gps = tiff.ifd_at(ifd0.value(TAG_GPS_IFD)?)?;
            (tiff, gps)
        }
    };
    // Latitude (tag 2) and longitude (4) are degrees, minutes, seconds; tags 1 and 3 the hemisphere.
    let coordinate = |tag: u16, south_or_west: &str, max: f64| {
        let bytes = tiff.bytes(gps.entry(tag + 1).filter(|e| e.count == 3)?)?;
        let word = |i: usize| -> Option<f64> {
            let b: [u8; 4] = bytes.get(i * 4..i * 4 + 4)?.try_into().ok()?;
            Some(f64::from(match tiff.endian() {
                Endian::Little => u32::from_le_bytes(b),
                Endian::Big => u32::from_be_bytes(b),
            }))
        };
        let mut degrees = 0.0;
        for (i, unit) in [1.0, 60.0, 3600.0].into_iter().enumerate() {
            degrees += word(2 * i)? / word(2 * i + 1)? / unit;
        }
        let sign = if text(&tiff, &gps, tag)?.eq_ignore_ascii_case(south_or_west) { -1.0 } else { 1.0 };
        (degrees.is_finite() && degrees <= max).then_some(sign * degrees)
    };
    Some((coordinate(1, "S", 90.0)?, coordinate(3, "W", 180.0)?))
}

/// A number of stars, when `n` is one.
fn stars(n: i64) -> Option<u8> {
    u8::try_from(n).ok().filter(|n| *n <= MAX_STARS)
}

/// The stars in an XMP packet: `<xmp:Rating>5</xmp:Rating>` (a Sony camera's form) or
/// `xmp:Rating="5"`. None without one, or when it isn't 0 to 5 (-1 marks a rejected photo).
fn xmp_rating(xmp: &[u8]) -> Option<u8> {
    const NAME: &[u8] = b"xmp:Rating";
    let at = xmp.windows(NAME.len()).position(|w| w == NAME)? + NAME.len();
    let rest = &xmp[at..];
    let value = match rest.first()? {
        b'>' => &rest[1..],
        _ => match rest.trim_ascii_start().strip_prefix(b"=")?.trim_ascii_start() {
            [b'"' | b'\'', value @ ..] => value,
            _ => return None,
        },
    };
    let value = value.trim_ascii_start();
    let end = value.iter().position(|b| !(b.is_ascii_digit() || *b == b'-')).unwrap_or(value.len());
    stars(std::str::from_utf8(&value[..end]).ok()?.parse().ok()?)
}

/// The TIFF structure of a HEIF photo's EXIF, found by how it starts rather than through the file's index.
/// shortcut: an EXIF item without the usual `Exif\0\0` isn't found; read `iinf` and `iloc` if one turns up.
pub(crate) fn heif_exif(heif: &[u8]) -> Option<&[u8]> {
    let at = heif.windows(10).position(|w| w == b"Exif\0\0II*\0" || w == b"Exif\0\0MM\0*")?;
    Some(&heif[at + JPEG_EXIF.len()..])
}

/// How many times a HEIF photo's container (its `irot` box) turns the picture 90° anticlockwise.
fn heif_quarter_turns(head: &[u8]) -> u8 {
    head.windows(8).position(|w| w == b"\0\0\0\x09irot").and_then(|at| head.get(at + 8)).map_or(0, |turns| turns & 3)
}

/// The body, after `prefix`, of the JPEG's first APP1 segment that starts with it.
fn jpeg_app1<'a>(jpeg: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    let mut at = 2;
    loop {
        if *jpeg.get(at)? != 0xFF {
            return None;
        }
        let marker = *jpeg.get(at + 1)?;
        if marker == 0xDA || marker == 0xD9 {
            return None; // image data or the end: there was no EXIF before it
        }
        let len = u16::from_be_bytes([*jpeg.get(at + 2)?, *jpeg.get(at + 3)?]) as usize;
        let body = jpeg.get(at + 4..at + 2 + len)?;
        if marker == 0xE1 && body.starts_with(prefix) {
            return Some(&body[prefix.len()..]);
        }
        at += 2 + len;
    }
}

fn text(tiff: &Tiff, ifd: &Ifd, tag: u16) -> Option<String> {
    ifd.entry(tag).and_then(|e| tiff.ascii(e))
}

/// FocusLocation = [sensor width, sensor height, x, y]; all zeros means no point.
fn sony_af_point(tiff: &Tiff, note: &Entry) -> Option<AfPoint> {
    let start = tiff.value_offset(note)?;
    let has_prefix = tiff.slice(start, SONY_PREFIX.len()) == Some(&SONY_PREFIX[..]);
    let ifd_at = if has_prefix { start + SONY_PREFIX.len() } else { start };
    let ifd = tiff.ifd_at(u32::try_from(ifd_at).ok()?)?;
    let [w, h, x, y] = ifd.entry(SONY_FOCUS_LOCATION)?.values.as_slice() else { return None };
    if *w == 0 || *h == 0 || (*x == 0 && *y == 0) {
        return None;
    }
    Some(AfPoint { sensor_w: *w as u16, sensor_h: *h as u16, x: *x as u16, y: *y as u16 })
}

/// EXIF "YYYY:MM:DD HH:MM:SS", sub-second digits and "+HH:MM".
fn parse_capture(dto: &str, subsec: Option<&str>, offset: Option<&str>) -> Option<Capture> {
    let mut local = NaiveDateTime::parse_from_str(dto.trim(), "%Y:%m:%d %H:%M:%S").ok()?;
    if let Some(digits) = subsec.map(str::trim).filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())) {
        let ms: i64 = format!("{:0<3}", &digits[..digits.len().min(3)]).parse().ok()?;
        local += Duration::milliseconds(ms);
    }
    Some(Capture { local, offset_minutes: offset.and_then(parse_offset) })
}

fn parse_offset(s: &str) -> Option<i32> {
    let s = s.trim();
    let sign = match s.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let (h, m) = s[1..].split_once(':')?;
    Some(sign * (h.parse::<i32>().ok()? * 60 + m.parse::<i32>().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{header, put_ifd, put16, put32};

    fn sony_file() -> Vec<u8> {
        let le = true;
        let mut b = header(le, 8, 1024);
        put_ifd(
            &mut b,
            le,
            8,
            &[(TAG_MAKE, 2, 5, 200), (TAG_MODEL, 2, 10, 210), (TAG_ORIENTATION, 3, 1, 1), (TAG_EXIF_IFD, 4, 1, 300)],
            0,
        );
        b[200..205].copy_from_slice(b"SONY\0");
        b[210..220].copy_from_slice(b"ILCE-6700\0");
        put_ifd(
            &mut b,
            le,
            300,
            &[
                (TAG_EXPOSURE_TIME, 5, 1, 600),
                (TAG_F_NUMBER, 5, 1, 608),
                (TAG_ISO, 3, 1, 3200),
                (TAG_DATE_TIME_ORIGINAL, 2, 20, 620),
                (TAG_OFFSET_TIME_ORIGINAL, 2, 7, 650),
                (TAG_FOCAL_LENGTH, 5, 1, 660),
                (TAG_MAKER_NOTE, 7, 100, 700),
                (TAG_SUBSEC_TIME_ORIGINAL, 2, 4, u32::from_le_bytes(*b"815\0")), // 4 bytes: stored inline
            ],
            0,
        );
        put32(&mut b, le, 600, 1);
        put32(&mut b, le, 604, 2500);
        put32(&mut b, le, 608, 10);
        put32(&mut b, le, 612, 1);
        b[620..640].copy_from_slice(b"2026:05:23 09:58:08\0");
        b[650..657].copy_from_slice(b"+08:00\0");
        put32(&mut b, le, 660, 8000);
        put32(&mut b, le, 664, 10);
        b[700..712].copy_from_slice(SONY_PREFIX);
        put_ifd(&mut b, le, 712, &[(SONY_FOCUS_LOCATION, 3, 4, 800)], 0);
        for (i, v) in [6192u16, 4128, 2950, 3001].into_iter().enumerate() {
            put16(&mut b, le, 800 + i * 2, v);
        }
        b
    }

    #[test]
    fn reads_exif_and_the_sony_af_point() {
        let m = read_metadata(&sony_file()).unwrap();
        assert_eq!(m.make.as_deref(), Some("SONY"));
        assert_eq!(m.model.as_deref(), Some("ILCE-6700"));
        assert_eq!(m.orientation, Some(1));
        assert_eq!(m.iso, Some(3200));
        assert_eq!(m.exposure, Some((1, 2500)));
        assert_eq!(m.f_number, Some(10.0));
        assert_eq!(m.focal_mm, Some(800.0));
        let capture = m.capture.unwrap();
        assert_eq!(capture.local.to_string(), "2026-05-23 09:58:08.815");
        assert_eq!(capture.offset_minutes, Some(480));
        assert_eq!(m.af_point, Some(AfPoint { sensor_w: 6192, sensor_h: 4128, x: 2950, y: 3001 }));
        let (fx, fy) = m.af_point.unwrap().fraction();
        assert!((fx - 0.4764).abs() < 0.0001 && (fy - 0.7270).abs() < 0.0001);
    }

    #[test]
    fn reads_the_iso_a_panasonic_raw_keeps_in_its_first_ifd() {
        let le = true;
        let mut b = header(le, 8, 128);
        b[2] = 0x55;
        put_ifd(&mut b, le, 8, &[(TAG_PANASONIC_ISO, 3, 1, 400), (TAG_EXIF_IFD, 4, 1, 60)], 0);
        put_ifd(&mut b, le, 60, &[], 0);
        assert_eq!(read_metadata(&b).unwrap().iso, Some(400));
    }

    /// An Android phone's DNG has no EXIF IFD, a Leica M9's lacks the date: the first IFD holds what is missing.
    #[test]
    fn reads_the_date_and_exposure_a_dng_keeps_in_its_first_ifd() {
        let le = true;
        let mut b = header(le, 8, 256);
        let own = [(TAG_ISO, 3, 1, 100), (TAG_DATE_TIME_ORIGINAL, 2, 20, 200)];
        put_ifd(&mut b, le, 8, &own, 0);
        b[200..220].copy_from_slice(b"2020:09:20 11:25:15\0");
        let m = read_metadata(&b).unwrap();
        assert_eq!((m.iso, m.capture.unwrap().local.to_string()), (Some(100), "2020-09-20 11:25:15".into()));

        put_ifd(&mut b, le, 8, &[own[0], own[1], (TAG_EXIF_IFD, 4, 1, 100)], 0);
        put_ifd(&mut b, le, 100, &[(TAG_ISO, 3, 1, 400)], 0);
        let m = read_metadata(&b).unwrap();
        assert_eq!((m.iso, m.capture.is_some()), (Some(400), true), "the EXIF IFD comes first");
    }

    /// Some phones and drones write the IFDs after the picture, past the head.
    #[test]
    fn reads_the_facts_of_a_dng_that_keeps_them_past_its_picture() {
        let le = true;
        let at = crate::HEAD_LEN + 500_000;
        let file = |first: usize| {
            let mut b = header(le, first as u32, at + 100);
            put_ifd(&mut b, le, first, &[(TAG_ISO, 3, 1, 100)], 0);
            b
        };
        let mut exif_last = file(at);
        exif_last[4..8].copy_from_slice(&8u32.to_le_bytes());
        put_ifd(&mut exif_last, le, 8, &[(TAG_EXIF_IFD, 4, 1, at as u32)], 0);
        let read = |b: &[u8]| {
            let f = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(f.path(), b).unwrap();
            crate::read_head(f.path()).unwrap()
        };
        for b in [file(at), exif_last] {
            assert_eq!(read_metadata_any(&read(&b)).ok().and_then(|m| m.iso), Some(100));
        }
        assert_eq!(read(&file(8)).len(), crate::HEAD_LEN, "any other raw is read no further");
    }

    /// A HEIF photo's EXIF, wherever it is in the file, its stars, and the AF point where it is on
    /// the picture once turned: the picture itself comes out upright.
    #[test]
    fn reads_the_exif_of_a_heif_photo() {
        let heif = |turns: u8, gap: usize| {
            let start = [b"\0\0\0\x18ftypheix\0\0\0\0mif1heix\0\0\0\x09irot", &[turns][..]].concat();
            [&start[..], b"<xmp:Rating>4</xmp:Rating>", &vec![0; gap], b"\0\0\0\x06Exif\0\0", &sony_file()].concat()
        };
        let plain = read_metadata(&sony_file()).unwrap();
        let m = read_metadata_any(&heif(0, 10)).unwrap();
        assert_eq!(m, Metadata { rating: Some(4), orientation: Some(1), ..plain });
        let af = |turns| read_metadata_any(&heif(turns, 10)).unwrap().af_point.unwrap();
        assert_eq!(af(1), AfPoint { sensor_w: 4128, sensor_h: 6192, x: 3001, y: 6192 - 2950 });
        assert_eq!(af(2), AfPoint { sensor_w: 6192, sensor_h: 4128, x: 6192 - 2950, y: 4128 - 3001 });
        assert_eq!(af(3), AfPoint { sensor_w: 4128, sensor_h: 6192, x: 4128 - 3001, y: 2950 });

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("IMG_1.HEIC");
        std::fs::write(&path, heif(0, crate::HEAD_LEN)).unwrap();
        assert!(read_metadata_any(&crate::read_prefix(&path, crate::HEAD_LEN).unwrap()).is_err());
        assert_eq!(read_metadata_any(&crate::read_head(&path).unwrap()).unwrap().model.as_deref(), Some("ILCE-6700"));
    }

    /// `sony_file` with the camera's XMP packet in IFD0 (tag 0x02BC), as an A6700 writes it.
    fn rated_file(xmp: &str) -> Vec<u8> {
        let le = true;
        let mut b = sony_file();
        let at = b.len() as u32;
        put_ifd(
            &mut b,
            le,
            8,
            &[
                (TAG_MAKE, 2, 5, 200),
                (TAG_MODEL, 2, 10, 210),
                (TAG_ORIENTATION, 3, 1, 1),
                (TAG_XMP, 1, xmp.len() as u32, at),
                (TAG_EXIF_IFD, 4, 1, 300),
            ],
            0,
        );
        b.extend_from_slice(xmp.as_bytes());
        b
    }

    /// The packet an A6700 writes, padding left out.
    fn camera_xmp(stars: i32) -> String {
        format!(
            "<?xpacket begin='\u{feff}' id='W5M0MpCehiHzreSzNTczkc9d'?>\n<x:xmpmeta xmlns:x='adobe:ns:meta/' x:xmptk=''>\n\
             <rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\n <rdf:Description rdf:about=''\n  \
             xmlns:xmp='http://ns.adobe.com/xap/1.0/'>\n  <xmp:Rating>{stars}</xmp:Rating>\n </rdf:Description>\n\
             </rdf:RDF>\n</x:xmpmeta>"
        )
    }

    #[test]
    fn reads_the_stars_given_in_the_camera() {
        assert_eq!(read_metadata(&sony_file()).unwrap().rating, None, "no packet: the file doesn't say");
        for stars in 0..=5 {
            let m = read_metadata(&rated_file(&camera_xmp(stars))).unwrap();
            assert_eq!(m.rating, Some(stars as u8));
            assert_eq!(m.model.as_deref(), Some("ILCE-6700"), "the rest is still read");
        }
        // The attribute form other programs write.
        let attr = r#"<rdf:Description rdf:about="" xmp:Rating="4" xmp:CreatorTool="x"/>"#;
        assert_eq!(read_metadata(&rated_file(attr)).unwrap().rating, Some(4));
        let single = "<rdf:Description xmp:Rating = '2'/>";
        assert_eq!(read_metadata(&rated_file(single)).unwrap().rating, Some(2));
        // Not stars: a rejected mark, a number out of range, no number, a packet cut short.
        for xmp in [camera_xmp(-1), camera_xmp(6), "<xmp:Rating></xmp:Rating>".into(), "<xmp:Rating".into()] {
            assert_eq!(read_metadata(&rated_file(&xmp)).unwrap().rating, None, "{xmp}");
        }
    }

    #[test]
    fn reads_the_rating_tag_when_there_is_no_packet() {
        let le = true;
        let mut b = sony_file();
        put_ifd(&mut b, le, 8, &[(TAG_MAKE, 2, 5, 200), (TAG_RATING, 3, 1, 3), (TAG_EXIF_IFD, 4, 1, 300)], 0);
        assert_eq!(read_metadata(&b).unwrap().rating, Some(3));
        put_ifd(&mut b, le, 8, &[(TAG_MAKE, 2, 5, 200), (TAG_RATING, 3, 1, 99), (TAG_EXIF_IFD, 4, 1, 300)], 0);
        assert_eq!(read_metadata(&b).unwrap().rating, None);
    }

    #[test]
    fn reads_the_stars_from_a_jpegs_xmp_segment() {
        let tiff = sony_file();
        let xmp = camera_xmp(5);
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpeg.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
        jpeg.extend_from_slice(b"Exif\0\0");
        jpeg.extend_from_slice(&tiff);
        let without = [&jpeg[..], &[0xFF, 0xD9]].concat();
        assert_eq!(read_metadata_any(&without).unwrap().rating, None);
        jpeg.extend_from_slice(&[0xFF, 0xE1]);
        jpeg.extend_from_slice(&((JPEG_XMP.len() + xmp.len() + 2) as u16).to_be_bytes());
        jpeg.extend_from_slice(JPEG_XMP);
        jpeg.extend_from_slice(xmp.as_bytes());
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        let m = read_metadata_any(&jpeg).unwrap();
        assert_eq!(m.rating, Some(5));
        assert_eq!(m.iso, Some(3200));
    }

    #[test]
    fn capture_time_uses_subseconds_and_the_offset() {
        let c = parse_capture("2026:05:23 09:58:08", Some("815"), Some("+08:00")).unwrap();
        assert_eq!(c.epoch_ms(), 1_779_501_488_815); // 2026-05-23T01:58:08.815Z
        let c = parse_capture("2026:05:23 09:58:08", Some("8"), None).unwrap();
        assert_eq!(c.local.to_string(), "2026-05-23 09:58:08.800");
        assert_eq!(c.offset_minutes, None);
        assert_eq!(parse_capture("not a date", None, None), None);
        assert_eq!(parse_capture("2026:05:23 09:58:08", None, Some("-05:30")).unwrap().offset_minutes, Some(-330));
    }

    #[test]
    fn reads_the_gps_position() {
        assert_eq!(read_gps(&sony_file()), None, "no GPS block");
        let (lat, lon) = read_gps(&gps_file().0).unwrap();
        assert!((lat + 1.51).abs() < 1e-9 && (lon - 103.75).abs() < 1e-9, "{lat} {lon}");
    }

    /// `sony_file` taken at 1.51° S, 103.75° E, and where its GPS block is.
    fn gps_file() -> (Vec<u8>, u32) {
        let le = true;
        let mut b = sony_file();
        let at = b.len();
        b.resize(at + 200, 0);
        put_ifd(&mut b, le, 8, &[(TAG_GPS_IFD, 4, 1, at as u32)], 0);
        let (lat, lon) = (at + 80, at + 104);
        let entries = [
            (1, 2, 2, u32::from_le_bytes(*b"S\0\0\0")),
            (2, 5, 3, lat as u32),
            (3, 2, 2, u32::from_le_bytes(*b"E\0\0\0")),
            (4, 5, 3, lon as u32),
        ];
        put_ifd(&mut b, le, at, &entries, 0);
        for (start, parts) in [(lat, [1, 30, 36]), (lon, [103, 45, 0])] {
            for (i, v) in parts.into_iter().enumerate() {
                put32(&mut b, le, start + i * 8, v);
                put32(&mut b, le, start + i * 8 + 4, 1);
            }
        }
        (b, at as u32)
    }

    /// A Canon CR3 keeps the camera, the exposure and the position in three TIFF files of its own.
    #[test]
    fn reads_the_exif_and_the_position_of_a_canon_cr3() {
        let (mut exposure, (mut position, gps_at)) = (sony_file(), gps_file());
        put32(&mut exposure, true, 4, 300); // its first IFD is the EXIF one
        put32(&mut position, true, 4, gps_at);
        let (cr3, _) = crate::cr3::tests::cr3(&sony_file(), &exposure, &position);
        assert_eq!(read_metadata_any(&cr3).unwrap(), read_metadata(&sony_file()).unwrap());
        assert_eq!(read_gps(&cr3), read_gps(&gps_file().0));
    }

    /// A Fuji RAF's EXIF is in the camera's JPEG, which the RAF's own header points at.
    #[test]
    fn reads_the_exif_and_the_position_of_a_fuji_raf() {
        let raf = |tiff: &[u8]| {
            let mut raf = vec![0; 148];
            raf[..16].copy_from_slice(b"FUJIFILMCCD-RAW ");
            let jpeg = jpeg_with(tiff);
            raf[84..92].copy_from_slice(&[&148u32.to_be_bytes()[..], &(jpeg.len() as u32).to_be_bytes()].concat());
            [raf, jpeg].concat()
        };
        assert_eq!(read_metadata_any(&raf(&sony_file())).unwrap(), read_metadata(&sony_file()).unwrap());
        assert_eq!(read_gps(&raf(&gps_file().0)), read_gps(&gps_file().0));
    }

    /// A JPEG whose EXIF is `tiff`.
    fn jpeg_with(tiff: &[u8]) -> Vec<u8> {
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xE1];
        jpeg.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
        jpeg.extend_from_slice(b"Exif\0\0");
        jpeg.extend_from_slice(tiff);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        jpeg
    }

    #[test]
    fn reads_exif_from_a_jpeg() {
        let jpeg = jpeg_with(&sony_file());
        let m = read_metadata_any(&jpeg).unwrap();
        assert_eq!(m.model.as_deref(), Some("ILCE-6700"));
        assert_eq!(m.iso, Some(3200));
        assert_eq!(read_metadata_any(&sony_file()).unwrap(), read_metadata(&sony_file()).unwrap());
        assert!(read_metadata_any(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2]).is_err());
    }
}
