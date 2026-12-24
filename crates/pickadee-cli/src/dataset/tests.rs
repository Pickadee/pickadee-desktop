//! Small made-up raws with a fake place and fake serial numbers, in both byte orders.

use super::*;

const SERIAL: &str = "SN4471902";
const LENS_SERIAL: &str = "LN8830516";
const OWNER: &str = "Test Owner";
const NIKON_SERIAL: &str = "7734519";

struct Builder {
    bytes: Vec<u8>,
    le: bool,
}

impl Builder {
    fn new(le: bool) -> Self {
        let mut bytes = vec![0; 8192];
        bytes[..2].copy_from_slice(if le { b"II" } else { b"MM" });
        let mut b = Self { bytes, le };
        b.put16(2, 42);
        b.put32(4, 8);
        b
    }

    fn put16(&mut self, at: usize, v: u16) {
        self.bytes[at..at + 2].copy_from_slice(&if self.le { v.to_le_bytes() } else { v.to_be_bytes() });
    }

    fn put32(&mut self, at: usize, v: u32) {
        self.bytes[at..at + 4].copy_from_slice(&if self.le { v.to_le_bytes() } else { v.to_be_bytes() });
    }

    fn text(&mut self, at: usize, text: &str) {
        self.bytes[at..at + text.len()].copy_from_slice(text.as_bytes());
    }

    /// Entries are (tag, type, count, value or offset).
    fn ifd(&mut self, at: usize, entries: &[(u16, u16, u32, u32)]) {
        self.put16(at, entries.len() as u16);
        for (i, &(tag, kind, count, value)) in entries.iter().enumerate() {
            let e = at + 2 + i * 12;
            self.put16(e, tag);
            self.put16(e + 2, kind);
            self.put32(e + 4, count);
            if kind == 3 && count == 1 { self.put16(e + 8, value as u16) } else { self.put32(e + 8, value) }
        }
    }
}

/// A Nikon-like raw: GPS, serials, owner, a maker note with its own serial, XMP and "image" bytes.
fn raw(le: bool) -> Vec<u8> {
    let mut b = Builder::new(le);
    b.ifd(8, &[(0x010F, 2, 6, 200), (0x8769, 4, 1, 300), (0x8825, 4, 1, 700)]);
    b.text(200, "NIKON\0");
    b.ifd(300, &[(0xA430, 2, 11, 400), (0xA431, 2, 10, 420), (0xA435, 2, 10, 440), (0x927C, 7, 200, 500)]);
    b.text(400, OWNER);
    b.text(420, SERIAL);
    b.text(440, LENS_SERIAL);
    // The maker note: "Nikon\0", version, then its own TIFF structure 10 bytes in.
    b.text(500, "Nikon\0\x02\x11\0\0");
    let mut inner = Builder::new(le);
    inner.ifd(8, &[(0x001D, 2, 8, 100)]);
    inner.text(100, NIKON_SERIAL);
    b.bytes[510..700].copy_from_slice(&inner.bytes[..190]);
    b.ifd(700, &[(0x0000, 1, 4, 2), (0x0002, 5, 3, 800), (0x0004, 5, 3, 824)]);
    for (at, parts) in [(800, [51, 28, 4035]), (824, [12, 34, 5678])] {
        for (i, v) in parts.into_iter().enumerate() {
            b.put32(at + i * 8, v);
            b.put32(at + i * 8 + 4, if i == 2 { 100 } else { 1 });
        }
    }
    b.text(1000, "<x><exif:GPSLatitude>51,28.6725N</exif:GPSLatitude><a aux:SerialNumber=\"XMP99812\"/>");
    for (i, byte) in b.bytes[4000..].iter_mut().enumerate() {
        *byte = (i % 251) as u8;
    }
    b.bytes
}

fn set(samples: &[(&str, Vec<u8>)]) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let (input, out) = (dir.path().join("samples"), dir.path().join("out"));
    fs::create_dir(&input).unwrap();
    for (file, bytes) in samples {
        fs::write(input.join(file), bytes).unwrap();
    }
    (dir, input, out)
}

/// Why the check refuses the set.
fn refusal(out: &Path, input: &Path) -> String {
    format!("{:#}", check(out, input, None).expect_err("the set should be refused"))
}

fn has(bytes: &[u8], value: &str) -> bool {
    privacy::positions(bytes, value.as_bytes()).next().is_some()
}

#[test]
fn build_blanks_every_field_and_leaves_size_and_image_bytes() {
    for le in [true, false] {
        let original = raw(le);
        let (_dir, input, out) = set(&[("keep__DSC1.NEF", original.clone())]);
        build(&input, &out, &Options::default()).unwrap();
        let copy = fs::read(out.join("keep__DSC1.NEF")).unwrap();
        assert_eq!(copy.len(), original.len());
        assert_eq!(copy[4000..], original[4000..]);
        for value in [SERIAL, LENS_SERIAL, OWNER, NIKON_SERIAL, "51,28.6725N", "XMP99812"] {
            assert!(has(&original, value) && !has(&copy, value), "{value}");
        }
        assert!(copy[800..848].iter().all(|&b| b == 0), "coordinates");
        assert_eq!(fs::read(input.join("keep__DSC1.NEF")).unwrap(), original, "the original is untouched");
        check(&out, &input, None).unwrap();
    }
}

#[test]
fn check_refuses_a_coordinate_left_anywhere() {
    let original = raw(true);
    let dms = original[800..824].to_vec();
    let (_dir, input, out) = set(&[("keep__DSC1.NEF", original)]);
    build(&input, &out, &Options::default()).unwrap();
    let path = out.join("keep__DSC1.NEF");
    let good = fs::read(&path).unwrap();
    // In a maker note's spare room, as XMP text, and in a preview's own EXIF.
    let mut preview = b"Exif\0\0".to_vec();
    let mut inner = Builder::new(true);
    inner.ifd(8, &[(0x8825, 4, 1, 40)]);
    inner.ifd(40, &[(0x0002, 5, 3, 80)]);
    inner.put32(80, 7);
    preview.extend_from_slice(&inner.bytes[..128]);
    for (at, leak, why) in [
        (660, dms, "coordinates left"),
        (1200, b"51.4778".to_vec(), "coordinates left"),
        (1300, b"<exif:GPSLongitude>3,4.5E</exif:GPSLongitude>".to_vec(), "XMP GPSLongitude is not blank"),
        (2000, preview, "GPS tag 0x0002 is not blank"),
    ] {
        let mut bytes = good.clone();
        bytes[at..at + leak.len()].copy_from_slice(&leak);
        fs::write(&path, bytes).unwrap();
        let text = refusal(&out, &input);
        assert!(text.contains(why), "{why}: {text}");
    }
}

#[test]
fn a_value_the_fields_miss_leaves_the_file_out() {
    let mut original = raw(true);
    let serial_copy = SERIAL.as_bytes();
    original[660..660 + serial_copy.len()].copy_from_slice(serial_copy);
    let (_dir, input, out) = set(&[("keep__DSC1.NEF", original)]);
    build(&input, &out, &Options::default()).unwrap();
    assert!(!out.join("keep__DSC1.NEF").exists());
    assert_eq!(fs::read_to_string(out.join(MANIFEST)).unwrap().lines().count(), 1);
}

#[test]
fn a_serial_as_a_number_counts_outside_the_pixels_only() {
    let number = NIKON_SERIAL.parse::<u32>().unwrap().to_le_bytes();
    for (at, kept) in [(5000, true), (660, false)] {
        let mut original = raw(true);
        let mut head = Builder { bytes: original[..200].to_vec(), le: true };
        head.ifd(8, &[(0x010F, 2, 6, 200), (0x0111, 4, 1, 4000), (0x0117, 4, 1, 4192), (0x8769, 4, 1, 300), (0x8825, 4, 1, 700)]);
        original[..200].copy_from_slice(&head.bytes);
        original[at..at + 4].copy_from_slice(&number);
        let (_dir, input, out) = set(&[("keep__DSC1.NEF", original)]);
        build(&input, &out, &Options::default()).unwrap();
        assert_eq!(out.join("keep__DSC1.NEF").exists(), kept, "at byte {at}");
    }
}

#[test]
fn an_unknown_maker_note_or_layout_leaves_the_file_out() {
    let mut other = raw(true);
    other[200..206].copy_from_slice(b"CANON\0");
    let (_dir, input, out) = set(&[("keep__DSC1.CR2", other), ("keep__DSC2.CR3", vec![0; 64])]);
    build(&input, &out, &Options::default()).unwrap();
    assert_eq!(fs::read_dir(&out).unwrap().count(), 1, "only the manifest");
}

#[test]
fn check_refuses_extra_sidecar_elements_changed_image_bytes_and_stray_files() {
    let (_dir, input, out) = set(&[("reject__soft__DSC1.NEF", raw(true))]);
    build(&input, &out, &Options::default()).unwrap();
    check(&out, &input, None).unwrap();

    let xmp = out.join("reject__soft__DSC1.xmp");
    let sidecar = fs::read_to_string(&xmp).unwrap();
    assert!(sidecar.contains("xmp:Rating=\"-1\"") && sidecar.contains("soft"));
    fs::write(&xmp, sidecar.replace("</rdf:RDF>", "<a:City>x</a:City></rdf:RDF>")).unwrap();
    assert!(refusal(&out, &input).contains("extra element"));
    fs::write(&xmp, sidecar).unwrap();

    let path = out.join("reject__soft__DSC1.NEF");
    let good = fs::read(&path).unwrap();
    let mut changed = good.clone();
    changed[5000] ^= 1;
    fs::write(&path, changed).unwrap();
    assert!(refusal(&out, &input).contains("image bytes changed"));
    fs::write(&path, &good[..good.len() - 1]).unwrap();
    assert!(refusal(&out, &input).contains("size changed"));
    fs::write(&path, good).unwrap();

    fs::write(out.join("notes.txt"), SERIAL).unwrap();
    let text = refusal(&out, &input);
    assert!(text.contains("not in manifest") && text.contains("tag 0xa431 left"), "{text}");
}

#[test]
fn build_never_overwrites() {
    let (_dir, input, out) = set(&[("keep__DSC1.NEF", raw(true))]);
    fs::create_dir(&out).unwrap();
    fs::write(out.join("keep__DSC1.NEF"), b"mine").unwrap();
    assert!(build(&input, &out, &Options::default()).is_err());
    assert_eq!(fs::read(out.join("keep__DSC1.NEF")).unwrap(), b"mine");
    assert!(write_new(&out.join("keep__DSC1.NEF"), b"other").is_err());
}
