//! Imports of the fixture card into temporary libraries.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use chrono::{NaiveDate, TimeZone};
use pickadee_ingest::clips::scan_clips;
use pickadee_ingest::copy::{CopyIo, FsIo, WriteSync};
use pickadee_ingest::device::{Device, card_device};
use pickadee_ingest::import::{CardContents, EventChoice, run_card_import, run_card_import_with, run_import};
use pickadee_ingest::scan::scan_card;
use pickadee_ingest::testkit::{gopro_card, sony_card, sony_card_with_clips};
use pickadee_library::{Change, Library, Source, Step, Verdict};
use xxhash_rust::xxh64::xxh64;

fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 5, d).unwrap()
}

/// (relative path, hash, modified time) of every file under `root`.
fn snapshot(root: &Path) -> Vec<(String, u64, std::time::SystemTime)> {
    let mut out: Vec<_> = walkdir::WalkDir::new(root)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| {
            let rel = e.path().strip_prefix(root).unwrap().to_string_lossy().into_owned();
            (rel, xxh64(&std::fs::read(e.path()).unwrap(), 0), e.metadata().unwrap().modified().unwrap())
        })
        .collect();
    out.sort();
    out
}

fn photo_hashes(root: &Path) -> Vec<u64> {
    let mut v: Vec<u64> =
        snapshot(root).into_iter().filter(|(rel, ..)| !rel.ends_with(".xmp")).map(|(_, h, _)| h).collect();
    v.sort();
    v
}

struct Setup {
    card: tempfile::TempDir,
    library: tempfile::TempDir,
    _data: tempfile::TempDir,
    lib: std::sync::Mutex<Library>,
}

impl Setup {
    fn lib(&self) -> std::sync::MutexGuard<'_, Library> {
        self.lib.lock().unwrap()
    }
}

fn setup() -> Setup {
    let card = tempfile::tempdir().unwrap();
    sony_card(card.path());
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let lib = Library::open(&data.path().join("catalog.sqlite")).unwrap();
    Setup { card, library, _data: data, lib: std::sync::Mutex::new(lib) }
}

fn import(s: &Setup, choices: &[EventChoice], io: &dyn CopyIo) -> pickadee_ingest::import::ImportReport {
    let scanned = scan_card(s.card.path()).unwrap();
    run_import(&s.lib, s.library.path(), &scanned, choices, io, &mut |_| {}, &AtomicBool::new(false)).unwrap()
}

fn named(days: &[u32], name: &str) -> EventChoice {
    EventChoice { days: days.iter().map(|d| day(*d)).collect(), name: name.into(), join: None }
}

#[test]
fn photos_are_in_their_bursts_while_the_card_copies() {
    // Cull can be open on the event while the card copies ("Keep culling"): each registered photo
    // is already in its burst, not a single until the last file is in.
    let s = setup();
    let scanned = scan_card(s.card.path()).unwrap();
    // The first update of each file (1-based), with the catalog's bursts then.
    let mut seen: Vec<(usize, Vec<Vec<String>>)> = Vec::new();
    let mut progress = |p: pickadee_ingest::import::Progress| {
        if seen.last().is_some_and(|(f, _)| *f == p.file) {
            return;
        }
        let lib = s.lib();
        let mut groups = Vec::new();
        for e in lib.events().unwrap() {
            for b in lib.bursts(e.id).unwrap() {
                groups.push(b.photos.iter().map(|p| lib.photo(*p).unwrap().original_name).collect());
            }
        }
        seen.push((p.file, groups));
    };
    run_import(&s.lib, s.library.path(), &scanned, &[], &FsIo, &mut progress, &AtomicBool::new(false)).unwrap();
    let names = |v: &[&str]| v.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let at = |file: usize| &seen.iter().find(|(f, _)| *f == file).unwrap().1;
    // A photo is read back while the next one copies, and at most two wait for their check: by the
    // time file N starts, photos up to N-3 are in their bursts. So the three frames DSC03933-35 are
    // one burst by the 6th file, and the single DSC03950 (4th) a burst of its own after them by the 7th.
    let frames = names(&["DSC03933.ARW", "DSC03934.ARW", "DSC03935.ARW"]);
    assert_eq!(at(6)[0], frames, "{seen:?}");
    assert_eq!(at(7)[..2], [frames.clone(), names(&["DSC03950.ARW"])], "{seen:?}");
}

/// A card whose read-backs wait (up to 1 s) for the next card file to open: counts the read-backs
/// that ran while the next photo was copying.
#[derive(Default)]
struct Overlap {
    opened: AtomicUsize,
    overlapped: AtomicUsize,
    read_backs: AtomicUsize,
}

impl CopyIo for Overlap {
    fn open_src(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        FsIo.open_src(p)
    }
    fn create_part(&self, p: &Path) -> io::Result<Box<dyn WriteSync>> {
        FsIo.create_part(p)
    }
    fn read_back(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        self.read_backs.fetch_add(1, Ordering::SeqCst);
        let before = self.opened.load(Ordering::SeqCst);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while std::time::Instant::now() < until {
            if self.opened.load(Ordering::SeqCst) > before {
                self.overlapped.fetch_add(1, Ordering::SeqCst);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        FsIo.read_back(p)
    }
}

#[test]
fn a_photo_is_read_back_while_the_next_one_copies() {
    let s = setup();
    let io = Overlap::default();
    let report = import(&s, &[], &io);
    assert_eq!((report.imported, report.failed.len()), (7, 0), "{report:?}");
    // 8 read-backs (7 photos and a companion JPG). One after the other, none would see the next file
    // open. Side by side, most do: not the last ones, nor DSC03951, the 23rd's last photo, whose
    // check the 24th waits for (a new shoot day finds its event with every photo before it in).
    let (overlapped, read_backs) = (io.overlapped.load(Ordering::SeqCst), io.read_backs.load(Ordering::SeqCst));
    assert_eq!(read_backs, 8);
    assert!(overlapped >= 3, "{overlapped} of {read_backs} read-backs ran while the next photo copied");
}

fn parts_in(root: &Path) -> Vec<PathBuf> {
    walkdir::WalkDir::new(root)
        .into_iter()
        .flatten()
        .map(|e| e.path().to_path_buf())
        .filter(|p| p.to_string_lossy().ends_with(".part"))
        .collect()
}

/// A library whose read-back of one photo panics.
struct PanickyReadBack {
    bad: String,
}

impl CopyIo for PanickyReadBack {
    fn open_src(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        FsIo.open_src(p)
    }
    fn create_part(&self, p: &Path) -> io::Result<Box<dyn WriteSync>> {
        FsIo.create_part(p)
    }
    fn read_back(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        if p.to_string_lossy().ends_with(&format!("{}.part", self.bad)) {
            panic!("a read-back that panics");
        }
        FsIo.read_back(p)
    }
}

#[test]
fn a_check_that_panics_stops_the_import_and_leaves_no_part() {
    let s = setup();
    let scanned = scan_card(s.card.path()).unwrap();
    // DSC03960 has a companion JPG, written and waiting with it.
    let bad = scanned.iter().find(|p| p.companion.is_some()).unwrap().original_name.clone();
    let report = import(&s, &[], &PanickyReadBack { bad: bad.clone() });
    assert!(report.stopped.as_deref().is_some_and(|w| w.contains(&bad)), "{report:?}");
    assert!(parts_in(s.library.path()).is_empty(), "{:?}", parts_in(s.library.path()));
    let lib = s.lib();
    let names: Vec<String> =
        lib.events().unwrap().iter().flat_map(|e| lib.photos(e.id).unwrap()).map(|p| p.original_name).collect();
    assert!(!names.contains(&bad), "{names:?}");
    // The photos before it are in (and DSC03961 after it, when it was already handed over).
    assert!(report.imported >= 5, "{report:?}");
}

/// A card that sets `cancel` when its `n`th file opens (Stop pressed while photos wait for their check).
struct CancelAt<'a> {
    opened: AtomicUsize,
    n: usize,
    cancel: &'a AtomicBool,
}

impl CopyIo for CancelAt<'_> {
    fn open_src(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        if self.opened.fetch_add(1, Ordering::SeqCst) + 1 == self.n {
            self.cancel.store(true, Ordering::SeqCst);
        }
        FsIo.open_src(p)
    }
    fn create_part(&self, p: &Path) -> io::Result<Box<dyn WriteSync>> {
        FsIo.create_part(p)
    }
    fn read_back(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        FsIo.read_back(p)
    }
}

#[test]
fn a_stop_while_photos_wait_for_their_check_ends_them_and_leaves_no_part() {
    let s = setup();
    let scanned = scan_card(s.card.path()).unwrap();
    let cancel = AtomicBool::new(false);
    let io = CancelAt { opened: AtomicUsize::new(0), n: 4, cancel: &cancel };
    let report = run_import(&s.lib, s.library.path(), &scanned, &[], &io, &mut |_| {}, &cancel).unwrap();
    // The 4th photo's copy stopped; the three before it were written and are checked and in the catalog.
    assert_eq!(report.imported, 3, "{report:?}");
    assert!(report.stopped.as_deref().is_some_and(|s| s.contains("cancelled")), "{report:?}");
    assert!(parts_in(s.library.path()).is_empty(), "{:?}", parts_in(s.library.path()));
    // Every photo file in the library has its catalog row, and no row lacks its file.
    let lib = s.lib();
    let mut rows = 0;
    for e in lib.events().unwrap() {
        for p in lib.photos(e.id).unwrap() {
            assert!(p.path.exists(), "{p:?}");
            rows += 1;
        }
    }
    let files = walkdir::WalkDir::new(s.library.path())
        .into_iter()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("arw")))
        .count();
    assert_eq!((rows, files), (3, 3));
}

/// A card that takes 250 ms per read: slow enough for the import's speed to show.
struct SlowCard;

struct SlowReader(std::fs::File);

impl io::Read for SlowReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        std::thread::sleep(std::time::Duration::from_millis(250));
        self.0.read(buf)
    }
}

impl CopyIo for SlowCard {
    fn open_src(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        Ok(Box::new(SlowReader(std::fs::File::open(p)?)))
    }
    fn create_part(&self, p: &Path) -> io::Result<Box<dyn WriteSync>> {
        FsIo.create_part(p)
    }
    fn read_back(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        FsIo.read_back(p)
    }
}

/// A slow card whose copies of one photo never read back right (a mismatch, twice). The photo is
/// told by its library name: its read-back runs while the next photo copies.
struct SlowCardBadPhoto {
    /// The bad photo's card name, which its library name ends with.
    bad: String,
    read_backs: AtomicUsize,
}

impl CopyIo for SlowCardBadPhoto {
    fn open_src(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        SlowCard.open_src(p)
    }
    fn create_part(&self, p: &Path) -> io::Result<Box<dyn WriteSync>> {
        FsIo.create_part(p)
    }
    fn read_back(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        let mut bytes = std::fs::read(p)?;
        if p.to_string_lossy().ends_with(&format!("{}.part", self.bad)) {
            self.read_backs.fetch_add(1, Ordering::SeqCst);
            if let Some(b) = bytes.first_mut() {
                *b ^= 0xFF;
            }
        }
        Ok(Box::new(io::Cursor::new(bytes)))
    }
}

#[test]
fn bytes_done_never_goes_back_after_a_mismatch() {
    let s = setup();
    let scanned = scan_card(s.card.path()).unwrap();
    let io = SlowCardBadPhoto { bad: scanned[1].original_name.clone(), read_backs: AtomicUsize::new(0) };
    let mut seen = Vec::new();
    let report =
        run_import(&s.lib, s.library.path(), &scanned, &[], &io, &mut |p| seen.push(p), &AtomicBool::new(false))
            .unwrap();
    assert_eq!(report.failed.len(), 1, "{report:?}");
    // Checked behind the copy, retried once from the card, failed: not in the library or the
    // catalog, nothing left behind, and every other photo imported.
    assert_eq!(report.failed[0].0, scanned[1].path);
    assert_eq!(io.read_backs.load(Ordering::SeqCst), 2);
    assert_eq!((report.imported, report.stopped.as_deref()), (6, None), "{report:?}");
    assert!(parts_in(s.library.path()).is_empty());
    let lib = s.lib();
    let in_catalog: Vec<String> = lib
        .events()
        .unwrap()
        .iter()
        .flat_map(|e| lib.photos(e.id).unwrap())
        .map(|p| p.original_name)
        .collect();
    assert!(!in_catalog.contains(&scanned[1].original_name), "{in_catalog:?}");
    drop(lib);
    assert!(!walkdir::WalkDir::new(s.library.path()).into_iter().flatten().any(|e| {
        e.file_name().to_string_lossy().ends_with(&scanned[1].original_name)
    }));
    // The bad photo sent updates while it copied, then the next photo started.
    let start = seen.iter().find(|p| p.file == 2).unwrap().bytes_done;
    assert!(seen.iter().any(|p| p.file == 2 && p.bytes_done > start), "{seen:?}");
    assert!(seen.iter().any(|p| p.file == 3));
    for w in seen.windows(2) {
        assert!(w[1].bytes_done >= w[0].bytes_done, "went back: {:?} then {:?}", w[0], w[1]);
    }
}

#[test]
fn progress_carries_the_speed_after_the_warm_up() {
    use pickadee_ingest::speed::SpeedTag;
    let s = setup();
    let scanned = scan_card(s.card.path()).unwrap();
    let mut seen = Vec::new();
    let t0 = std::time::Instant::now();
    run_import(
        &s.lib,
        s.library.path(),
        &scanned,
        &[],
        &SlowCard,
        &mut |p| seen.push((t0.elapsed(), p)),
        &AtomicBool::new(false),
    )
    .unwrap();
    // Nothing for the first two seconds, then a speed on every update.
    assert!(seen.iter().filter(|(at, _)| at.as_secs_f64() < 1.9).all(|(_, p)| p.mbs.is_none()));
    let with: Vec<_> = seen.iter().filter_map(|(_, p)| p.mbs.map(|m| (m, p))).collect();
    assert!(!with.is_empty(), "{seen:?}");
    // Kilobytes over seconds of reads: Slow, but under 1 MB/s it is a stall, and no side is
    // named (which side is named is tested in `speed`).
    for (mbs, p) in &with {
        assert!(*mbs < 1.0);
        assert_eq!(p.speed, Some(SpeedTag::Slow));
        assert_eq!(p.slow_side, None, "{p:?}");
    }
    // Updates also come while a file copies: the same file again, with more of its bytes.
    assert!(seen.windows(2).any(|w| w[0].1.file == w[1].1.file && w[1].1.bytes_done > w[0].1.bytes_done), "{seen:?}");
    assert!(seen.windows(2).all(|w| w[1].0 >= w[0].0));
}

#[test]
fn imports_a_card_into_event_folders() {
    let s = setup();
    let card_before = snapshot(s.card.path());
    let report = import(&s, &[named(&[23], "Mangrove egrets")], &FsIo);
    assert_eq!((report.imported, report.skipped), (7, 0));
    assert!(report.failed.is_empty() && report.stopped.is_none(), "{report:?}");
    assert_eq!(snapshot(s.card.path()), card_before, "the card must not change");

    let egrets = s.library.path().join("2026-05-23_Mangrove egrets");
    let unnamed = s.library.path().join("2026-05-24");
    let (egrets, unnamed) = (egrets.join("camera"), unnamed.join("camera"));
    for name in [
        "DSC03933.ARW",
        "DSC03934.ARW",
        "DSC03950.ARW",
        "DSC03951.ARW",
    ] {
        assert!(egrets.join(name).exists(), "{name}");
    }
    assert!(unnamed.join("DSC03960.ARW").exists());
    assert!(unnamed.join("DSC03960.JPG").exists(), "the companion sits next to its raw");
    assert!(unnamed.join("DSC03961.JPG").exists());

    let events = s.lib().events().unwrap();
    assert_eq!(events.len(), 2);
    let egret_event = s.lib().event_by_folder(egrets.parent().unwrap()).unwrap().unwrap();
    let bursts: Vec<usize> = s.lib().bursts(egret_event).unwrap().iter().map(|b| b.photos.len()).collect();
    assert_eq!(bursts, vec![3, 1, 1]);
    assert_eq!(s.lib().steps_done(egret_event).unwrap(), vec![Step::Import]);
    let first_id = s.lib().bursts(egret_event).unwrap()[0].photos[0];
    let first = s.lib().photo(first_id).unwrap();
    assert_eq!(first.original_name, "DSC03933.ARW");
    assert_eq!(first.camera.as_deref(), Some("ILCE-6700"));
    assert_eq!(first.iso, Some(3200));
    assert_eq!(first.xxh64, xxh64(&std::fs::read(&first.path).unwrap(), 0));

    let mut card_photos = photo_hashes(&s.card.path().join("DCIM"));
    card_photos.retain(|h| *h != xxh64(b"memo", 0));
    assert_eq!(photo_hashes(s.library.path()), card_photos, "every photo and companion arrived intact");
}

#[test]
fn a_reinserted_card_offers_only_new_photos() {
    let s = setup();
    import(&s, &[], &FsIo);
    let again = import(&s, &[], &FsIo);
    assert_eq!((again.imported, again.skipped), (0, 7));
}

#[test]
fn joining_adds_days_to_an_existing_event() {
    let s = setup();
    let scanned = scan_card(s.card.path()).unwrap();
    let first_day: Vec<_> =
        scanned.iter().filter(|p| pickadee_ingest::days::shoot_day(p.local) == day(23)).cloned().collect();
    run_import(
        &s.lib,
        s.library.path(),
        &first_day,
        &[named(&[23], "Pyrenees")],
        &FsIo,
        &mut |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let event = s.lib().events().unwrap()[0].id;
    let report = import(&s, &[EventChoice { days: vec![day(24)], name: String::new(), join: Some(event) }], &FsIo);
    assert_eq!((report.imported, report.skipped), (2, 5));
    assert_eq!(s.lib().events().unwrap().len(), 1);
    let e = s.lib().event(event).unwrap();
    assert_eq!((e.first_day, e.last_day), (day(23), day(24)));
    assert!(e.folder.join("camera").join("DSC03960.ARW").exists());
}

#[test]
fn an_existing_folder_of_the_user_is_never_reused() {
    let s = setup();
    let theirs = s.library.path().join("2026-05-23_Mangrove egrets");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("notes.txt"), b"mine").unwrap();
    import(&s, &[named(&[23], "Mangrove egrets")], &FsIo);
    assert_eq!(std::fs::read_dir(&theirs).unwrap().count(), 1, "nothing added to the user's folder");
    assert!(
        s.library
            .path()
            .join("2026-05-23_Mangrove egrets-2")
            .join("camera")
            .join("DSC03933.ARW")
            .exists()
    );
}

/// Another body's card of 23 May whose counter gives names the first card's photos have: DSC03933
/// (of the same size as theirs), DSC03950 with a JPG, and DSC03934 as a JPG only.
fn second_body(root: &Path) {
    use pickadee_ingest::testkit::{synth_jpeg, synth_raw_by, write};
    let d = "DCIM/100MSDCF";
    write(root, &format!("{d}/DSC03933.ARW"), &synth_raw_by("ILCE-7RM6", "2026:05:23 11:00:00", "000", 400, 3000));
    write(root, &format!("{d}/DSC03934.JPG"), &synth_jpeg("2026:05:23 11:00:05", "000"));
    write(root, &format!("{d}/DSC03950.ARW"), &synth_raw_by("ILCE-7RM6", "2026:05:23 11:01:00", "000", 400, 3500));
    write(root, &format!("{d}/DSC03950.JPG"), &synth_jpeg("2026:05:23 11:01:00", "000"));
    write(root, &format!("{d}/DSC09000.ARW"), &synth_raw_by("ILCE-7RM6", "2026:05:23 11:02:00", "000", 400, 3600));
}

#[test]
fn two_bodies_photos_of_one_name_go_to_two_folders_and_keep_their_names() {
    let s = setup();
    import(&s, &[named(&[23], "Bay")], &FsIo);
    let folder = s.library.path().join("2026-05-23_Bay");
    let bay = s.lib().event_by_folder(&folder).unwrap().unwrap();
    let first = folder.join("camera");
    let before = snapshot(&first);
    let body = tempfile::tempdir().unwrap();
    second_body(body.path());
    let size = |p: PathBuf| p.metadata().unwrap().len();
    assert_eq!(
        size(first.join("DSC03933.ARW")),
        size(body.path().join("DCIM/100MSDCF/DSC03933.ARW")),
        "only their content tells them apart"
    );
    let join = EventChoice { days: vec![day(23)], name: String::new(), join: Some(bay) };
    let r = import_card(&s, body.path(), false, std::slice::from_ref(&join));
    assert!(r.failed.is_empty() && r.stopped.is_none(), "{r:?}");
    assert_eq!(r.imported, 4);
    // The first body's photos are as they were; a name nobody has goes beside them.
    let after = snapshot(&first);
    assert!(before.iter().all(|f| after.contains(f)), "nothing replaced");
    assert_eq!(after.len(), before.len() + 1);
    assert!(first.join("DSC09000.ARW").exists());
    let second = folder.join("camera-2");
    assert_eq!(names_in(&second), ["DSC03933.ARW", "DSC03934.JPG", "DSC03950.ARW", "DSC03950.JPG"]);
    assert!(parts_in(s.library.path()).is_empty());
    // The card again: every photo is known, and nothing is copied twice.
    let again = import_card(&s, body.path(), false, &[join]);
    assert_eq!((again.imported, again.skipped), (0, 4));
    // Rejected, each goes to its own folder's rejects under its name, and comes back.
    let twins: Vec<_> =
        s.lib().photos(bay).unwrap().into_iter().filter(|p| p.original_name == "DSC03933.ARW").collect();
    assert_eq!(twins.len(), 2);
    for p in &twins {
        s.lib().decide(p.id, Change::Verdict(Verdict::Reject), Source::User).unwrap();
    }
    s.lib().sync_sidecars().unwrap();
    assert!(s.lib().confirm_rejects(bay).unwrap().failed.is_empty());
    for dir in [&first, &second] {
        assert!(dir.join("_Rejects").join("DSC03933.ARW").exists(), "{}", dir.display());
    }
    for p in &twins {
        s.lib().restore(p.id, Verdict::Keep).unwrap();
        assert_eq!(s.lib().photo(p.id).unwrap().path, p.path);
        assert!(p.path.exists());
    }
}

#[test]
fn a_card_whose_counter_started_over_keeps_both_photos_of_one_name() {
    use pickadee_ingest::testkit::{synth_raw, write};
    let s = setup();
    // Two folders of one card, one name and one size: the second copies while the first is checked.
    write(s.card.path(), "DCIM/101MSDCF/DSC03933.ARW", &synth_raw("2026:05:23 09:43:05", "130", 600, 3000));
    let r = import(&s, &[], &FsIo);
    assert!(r.failed.is_empty() && r.stopped.is_none(), "{r:?}");
    assert_eq!(r.imported, 8);
    let ev = s.library.path().join("2026-05-23");
    assert_eq!(names_in(&ev.join("camera-2")), ["DSC03933.ARW"]);
    assert_ne!(
        std::fs::read(ev.join("camera").join("DSC03933.ARW")).unwrap(),
        std::fs::read(ev.join("camera-2").join("DSC03933.ARW")).unwrap()
    );
    let mut card = photo_hashes(&s.card.path().join("DCIM"));
    card.retain(|h| *h != xxh64(b"memo", 0));
    assert_eq!(photo_hashes(s.library.path()), card, "every photo arrived intact");
}

#[test]
fn photos_imported_under_the_earlier_dated_names_are_known() {
    let s = setup();
    import(&s, &[named(&[23], "Bay")], &FsIo);
    let folder = s.library.path().join("2026-05-23_Bay");
    let bay = s.lib().event_by_folder(&folder).unwrap().unwrap();
    // As an earlier Pickadee left them: the date and time before the camera's name.
    let photos = s.lib().photos(bay).unwrap();
    let mut dated = Vec::new();
    for p in &photos {
        let to = p.path.with_file_name(format!("2026-05-23_094305_{}", p.original_name));
        std::fs::rename(&p.path, &to).unwrap();
        s.lib().relocate_photo(p.id, &to, p.location).unwrap();
        dated.push(to);
    }
    let again = import(&s, &[], &FsIo);
    assert_eq!((again.imported, again.skipped), (0, 7));
    assert!(dated.iter().all(|p| p.exists()), "and they keep the names they have");
}

/// A card pulled after `n` files were opened.
struct PulledAfter {
    opened: AtomicUsize,
    n: usize,
}

impl CopyIo for PulledAfter {
    fn open_src(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        if self.opened.fetch_add(1, Ordering::SeqCst) >= self.n {
            return Err(io::Error::new(io::ErrorKind::NotFound, "device removed"));
        }
        FsIo.open_src(p)
    }
    fn create_part(&self, p: &Path) -> io::Result<Box<dyn WriteSync>> {
        FsIo.create_part(p)
    }
    fn read_back(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        FsIo.read_back(p)
    }
}

#[test]
fn a_pulled_card_stops_the_import_and_the_next_one_finishes_it() {
    let s = setup();
    let report = import(&s, &[], &PulledAfter { opened: AtomicUsize::new(0), n: 3 });
    assert_eq!(report.imported, 3);
    assert!(report.stopped.is_some());
    let leftovers: Vec<PathBuf> = walkdir::WalkDir::new(s.library.path())
        .into_iter()
        .flatten()
        .map(|e| e.path().to_path_buf())
        .filter(|p| p.to_string_lossy().ends_with(".part"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    let rest = import(&s, &[], &FsIo);
    assert_eq!((rest.imported, rest.skipped), (4, 3));
    assert_eq!(
        s.lib().events().unwrap().len(),
        2,
        "one event per shoot day, not a second one for the rest of the 23rd"
    );
    assert!(!s.library.path().join("2026-05-23-2").exists());
}

#[test]
fn import_then_culling_never_loses_a_photo() {
    let s = setup();
    import(&s, &[named(&[23, 24], "Weekend")], &FsIo);
    let before = photo_hashes(s.library.path());
    let event = s.lib().events().unwrap()[0].id;
    let photos = s.lib().photos(event).unwrap();
    s.lib().decide(photos[0].id, Change::Verdict(Verdict::Reject), Source::User).unwrap();
    s.lib().decide(photos[5].id, Change::Verdict(Verdict::Reject), Source::User).unwrap(); // has a companion JPG
    s.lib().decide(photos[1].id, Change::Stars(5), Source::User).unwrap();
    s.lib().sync_sidecars().unwrap();
    let report = s.lib().confirm_rejects(event).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(photo_hashes(s.library.path()), before);
}

#[test]
fn an_event_without_a_photo_on_the_cards_day_takes_its_photos() {
    let s = setup();
    let folder = s.library.path().join("2026-05-23_Le Teich");
    let empty = s.lib().create_event("Le Teich", &folder, day(23), day(23)).unwrap();
    let report = import(&s, &[], &FsIo);
    assert_eq!(report.imported, 7);
    let e = s.lib().event(empty).unwrap();
    assert_eq!((e.first_day, e.last_day, &e.folder), (day(23), day(23), &folder));
    assert_eq!(s.lib().photos(empty).unwrap().len(), 5, "the 23rd's shoot day");
    assert!(folder.join("camera").join("DSC03933.ARW").exists());
    assert_eq!(s.lib().events().unwrap().len(), 2, "the 24th is a new event");
}

/// `setup` with the card whose photos were given stars in the camera (`rated_card`).
fn rated_setup() -> Setup {
    let s = setup();
    std::fs::remove_dir_all(s.card.path().join("DCIM")).unwrap();
    pickadee_ingest::testkit::rated_card(s.card.path());
    s
}

/// Imports `scanned` and gives the card's photos in the order their copies started.
fn copy_order(s: &Setup, scanned: &[pickadee_ingest::scan::ScannedPhoto], choices: &[EventChoice]) -> Vec<String> {
    let mut order: Vec<String> = Vec::new();
    let mut progress = |p: pickadee_ingest::import::Progress| {
        if order.last() != Some(&p.current) {
            order.push(p.current);
        }
    };
    let report =
        run_import(&s.lib, s.library.path(), scanned, choices, &FsIo, &mut progress, &AtomicBool::new(false)).unwrap();
    assert_eq!((report.imported, report.failed.len(), &report.stopped), (scanned.len(), 0, &None), "{report:?}");
    order
}

#[test]
fn the_most_starred_photos_copy_first() {
    let s = rated_setup();
    let scanned = scan_card(s.card.path()).unwrap();
    // 5 stars, then 4, 3 and 1, then the photos without stars; capture order within a level.
    assert_eq!(
        copy_order(&s, &scanned, &[]),
        [
            "DSC03934.ARW",
            "DSC03960.ARW",
            "DSC03950.ARW",
            "DSC03961.JPG",
            "DSC03935.ARW",
            "DSC03933.ARW",
            "DSC03951.ARW"
        ]
    );
    // Whatever the order, each photo is in its shoot day's event, in capture order, in its burst.
    let lib = s.lib();
    let events = lib.events().unwrap();
    let on = |d: u32| events.iter().find(|e| e.first_day == day(d)).unwrap();
    let bursts = |d: u32| -> Vec<Vec<String>> {
        let groups = lib.bursts(on(d).id).unwrap();
        groups.iter().map(|b| b.photos.iter().map(|p| lib.photo(*p).unwrap().original_name).collect()).collect()
    };
    assert_eq!(events.len(), 2);
    assert_eq!(
        bursts(23),
        [vec!["DSC03933.ARW", "DSC03934.ARW", "DSC03935.ARW"], vec!["DSC03950.ARW"], vec!["DSC03951.ARW"]]
    );
    assert_eq!(bursts(24), [vec!["DSC03960.ARW"], vec!["DSC03961.JPG"]]);
    let camera = on(24).folder.join("camera");
    assert!(camera.join("DSC03960.ARW").exists());
    assert!(camera.join("DSC03960.JPG").exists(), "the companion travels with its raw");
    assert!(on(23).folder.join("camera").join("DSC03934.ARW").exists());
    assert!(parts_in(s.library.path()).is_empty());
}

#[test]
fn a_card_without_stars_copies_in_capture_order() {
    let s = setup();
    let scanned = scan_card(s.card.path()).unwrap();
    let names: Vec<String> = scanned.iter().map(|p| p.original_name.clone()).collect();
    assert_eq!(copy_order(&s, &scanned, &[]), names);
}

#[test]
fn only_the_photos_still_to_copy_are_ordered_by_stars() {
    // A card put back in after a first import: what is new goes by stars, the rest is skipped.
    let s = rated_setup();
    let scanned = scan_card(s.card.path()).unwrap();
    let (first, _): (Vec<_>, Vec<_>) = scanned.iter().cloned().partition(|p| p.stars() == 5);
    assert_eq!(copy_order(&s, &first, &[]), ["DSC03934.ARW", "DSC03960.ARW"]);
    let mut order: Vec<String> = Vec::new();
    let mut progress = |p: pickadee_ingest::import::Progress| {
        if order.last() != Some(&p.current) {
            order.push(p.current);
        }
    };
    let report =
        run_import(&s.lib, s.library.path(), &scanned, &[], &FsIo, &mut progress, &AtomicBool::new(false)).unwrap();
    assert_eq!((report.imported, report.skipped), (5, 2));
    assert_eq!(order, ["DSC03950.ARW", "DSC03961.JPG", "DSC03935.ARW", "DSC03933.ARW", "DSC03951.ARW"]);
}

#[test]
fn new_photos_reopen_cull_and_rejects() {
    let s = setup();
    let scanned = scan_card(s.card.path()).unwrap();
    let first_day: Vec<_> =
        scanned.iter().filter(|p| pickadee_ingest::days::shoot_day(p.local) == day(23)).cloned().collect();
    run_import(
        &s.lib,
        s.library.path(),
        &first_day,
        &[named(&[23, 24], "Weekend")],
        &FsIo,
        &mut |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let event = s.lib().events().unwrap()[0].id;
    s.lib().mark_step_done(event, Step::Cull).unwrap();
    s.lib().mark_step_done(event, Step::Rejects).unwrap();
    let report = import(&s, &[], &FsIo);
    assert_eq!(report.imported, 2, "the 24th's photos join the Weekend event");
    assert_eq!(
        s.lib().steps_done(event).unwrap(),
        vec![Step::Import],
        "Cull and Rejects open again for the new photos"
    );
}

#[test]
fn a_found_event_takes_a_card_only_when_chosen() {
    let s = setup();
    // A folder of the user's in the library covering the card's days (plan nas-events).
    let folder = s.library.path().join("2026-05_Mangroves");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("theirs.txt"), b"the user's").unwrap();
    let found = s.lib().create_found_event(&folder, "Mangroves", day(1), day(31)).unwrap();

    // Its days don't pull the card in by themselves: the card makes events of its own.
    let report = import(&s, &[], &FsIo);
    assert_eq!(report.imported, 7);
    assert!(!report.events.contains(&found));
    assert!(s.lib().photos(found).unwrap().is_empty());

    // Chosen, it takes the card's days (every event may be written to, decided 2026-11-22).
    let s = setup();
    let folder = s.library.path().join("2026-05_Mangroves");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("theirs.txt"), b"the user's").unwrap();
    let found = s.lib().create_found_event(&folder, "Mangroves", day(1), day(31)).unwrap();
    let join = EventChoice { days: vec![day(23), day(24)], name: String::new(), join: Some(found) };
    let report = import(&s, &[join], &FsIo);
    assert!(report.events.contains(&found));
    assert!(!s.lib().photos(found).unwrap().is_empty());
    assert_eq!(std::fs::read(folder.join("theirs.txt")).unwrap(), b"the user's", "the user's own files stay");
}

/// A friend's card of the same 23 May, shot with `model`.
fn friends(model: &str) -> (tempfile::TempDir, Vec<pickadee_ingest::scan::ScannedPhoto>) {
    let card = tempfile::tempdir().unwrap();
    pickadee_ingest::testkit::friends_card(card.path(), model);
    let scanned = scan_card(card.path()).unwrap();
    assert_eq!(scanned.len(), 2);
    (card, scanned)
}

fn run(
    s: &Setup,
    scanned: &[pickadee_ingest::scan::ScannedPhoto],
    choices: &[EventChoice],
) -> pickadee_ingest::import::ImportReport {
    run_import(&s.lib, s.library.path(), scanned, choices, &FsIo, &mut |_| {}, &AtomicBool::new(false)).unwrap()
}

#[test]
fn another_cameras_card_of_the_same_day_gets_its_own_event() {
    let s = setup();
    import(&s, &[named(&[23], "Mangrove egrets")], &FsIo);
    let mine = s.lib().event_by_folder(&s.library.path().join("2026-05-23_Mangrove egrets")).unwrap().unwrap();
    let (_card, scanned) = friends("ILCE-7RM5");

    // What the import panel shows: the 23rd's event was shot with another camera.
    let cameras = pickadee_ingest::import::day_cameras(&scanned);
    assert_eq!(
        pickadee_ingest::import::match_day(&s.lib(), day(23), &cameras[&day(23)]).unwrap(),
        pickadee_ingest::import::DayMatch::Other(mine, vec!["ILCE-6700".into()])
    );

    // A one-click import (the panel sends the day as a new event): its own event, its own folder.
    let report = run(&s, &scanned, &[named(&[23], "")]);
    assert_eq!(report.imported, 2);
    assert!(!report.events.contains(&mine), "{report:?}");
    assert_eq!(s.lib().photos(mine).unwrap().len(), 5, "the user's event is as it was");
    let theirs = report.events[0];
    assert_eq!(s.lib().event_cameras(theirs).unwrap(), vec!["ILCE-7RM5"]);
    assert!(s.lib().event(theirs).unwrap().folder.join("camera").join("DSC00101.ARW").exists());

    // Inserted again with a third photo: it goes back to the friend's event, not the user's.
    let more = tempfile::tempdir().unwrap();
    pickadee_ingest::testkit::friends_card(more.path(), "ILCE-7RM5");
    pickadee_ingest::testkit::write(
        more.path(),
        "DCIM/100MSDCF/DSC00103.ARW",
        &pickadee_ingest::testkit::synth_raw_by("ILCE-7RM5", "2026:05:23 08:20:00", "000", 400, 4002),
    );
    let report = run(&s, &scan_card(more.path()).unwrap(), &[]);
    assert_eq!((report.imported, report.skipped), (1, 2));
    assert_eq!(report.events, vec![theirs]);
    // And the user's own camera still finds the user's event first.
    let cameras = std::collections::BTreeSet::from(["ILCE-6700".to_string()]);
    assert_eq!(
        pickadee_ingest::import::match_day(&s.lib(), day(23), &cameras).unwrap(),
        pickadee_ingest::import::DayMatch::Same(mine)
    );
}

#[test]
fn another_cameras_card_joins_the_days_event_only_when_chosen() {
    let s = setup();
    import(&s, &[named(&[23], "Mangrove egrets")], &FsIo);
    let mine = s.lib().events().unwrap().into_iter().find(|e| e.name == "Mangrove egrets").unwrap().id;
    let (_card, scanned) = friends("Z 8");
    let report = run(&s, &scanned, &[EventChoice { days: vec![day(23)], name: String::new(), join: Some(mine) }]);
    assert_eq!(report.events, vec![mine]);
    assert_eq!(s.lib().photos(mine).unwrap().len(), 7);
    assert_eq!(s.lib().event_cameras(mine).unwrap(), vec!["ILCE-6700", "Z 8"]);
}

#[test]
fn a_day_whose_event_cant_tell_its_camera_still_takes_the_card() {
    // An event with no photos yet has no camera: the card goes to it as before.
    let s = setup();
    let folder = s.library.path().join("2026-05-23_Le Teich");
    let empty = s.lib().create_event("Le Teich", &folder, day(23), day(23)).unwrap();
    let (_card, scanned) = friends("ILCE-7RM5");
    let cameras = pickadee_ingest::import::day_cameras(&scanned);
    assert_eq!(
        pickadee_ingest::import::match_day(&s.lib(), day(23), &cameras[&day(23)]).unwrap(),
        pickadee_ingest::import::DayMatch::Same(empty)
    );
    assert_eq!(run(&s, &scanned, &[]).events, vec![empty]);
}

/// The card at `card`, read as the app reads it.
fn contents(card: &Path, videos: bool) -> CardContents {
    CardContents {
        photos: scan_card(card).unwrap(),
        clips: if videos { scan_clips(card).unwrap() } else { Vec::new() },
        device: card_device(card),
    }
}

fn import_card(s: &Setup, card: &Path, videos: bool, choices: &[EventChoice]) -> pickadee_ingest::import::ImportReport {
    let c = contents(card, videos);
    run_card_import(&s.lib, s.library.path(), &c, choices, &FsIo, &mut |_| {}, &mut |_, _| {}, &AtomicBool::new(false))
        .unwrap()
}

#[test]
fn clips_copy_after_the_photos_whatever_their_stars() {
    let s = setup();
    sony_card_with_clips(s.card.path());
    pickadee_ingest::testkit::rated_card(s.card.path());
    let c = contents(s.card.path(), true);
    // (which clip, 0 while the photos copy; the file) at each file's first update.
    let mut seen: Vec<(usize, String)> = Vec::new();
    let mut progress = |p: pickadee_ingest::import::Progress| {
        if seen.last().is_none_or(|(_, current)| *current != p.current) {
            seen.push((p.video, p.current));
        }
    };
    let r = run_card_import(
        &s.lib,
        s.library.path(),
        &c,
        &[],
        &FsIo,
        &mut progress,
        &mut |_, _| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!((r.imported, r.videos_imported), (7, 4), "{r:?}");
    assert_eq!(seen[0], (0, "DSC03934.ARW".to_string()), "a 5-star photo first");
    assert_eq!(seen.iter().position(|(video, _)| *video > 0), Some(7), "the seven photos, then the clips: {seen:?}");
    assert!(seen[7..].iter().all(|(video, _)| *video > 0), "{seen:?}");
}

/// The app makes each photo's small pictures from the card once its copy is checked: it hears of
/// every photo that came in, with its id and event, and of none that didn't.
#[test]
fn each_photo_is_told_of_once_its_copy_is_in_the_catalog() {
    let s = setup();
    let c = contents(s.card.path(), false);
    let run = || {
        let mut told = Vec::new();
        let mut on_photo = |event, id, photo: &pickadee_ingest::scan::ScannedPhoto| {
            let p = s.lib().photo(id).unwrap();
            assert_eq!((p.event, &p.original_name), (event, &photo.original_name));
            assert!(p.path.exists() && photo.path.starts_with(s.card.path()), "{}", photo.path.display());
            told.push(id);
        };
        let never = AtomicBool::new(false);
        let r = run_card_import_with(
            &s.lib,
            s.library.path(),
            &c,
            &[],
            &FsIo,
            &mut |_| {},
            &mut on_photo,
            &mut |_, _| {},
            &never,
        )
        .unwrap();
        assert_eq!(told.len(), r.imported);
        r
    };
    assert_eq!(run().imported, c.photos.len());
    assert_eq!(run().imported, 0, "already there: nothing to tell");
}

/// A card that goes away when the copy reaches the file named `gone`.
struct PulledAt {
    gone: &'static str,
}

impl CopyIo for PulledAt {
    fn open_src(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        if p.file_name().is_some_and(|n| n == self.gone) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "device removed"));
        }
        FsIo.open_src(p)
    }
    fn create_part(&self, p: &Path) -> io::Result<Box<dyn WriteSync>> {
        FsIo.create_part(p)
    }
    fn read_back(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        FsIo.read_back(p)
    }
}

#[test]
fn a_cards_clips_land_in_video_beside_its_photos() {
    let s = setup();
    sony_card_with_clips(s.card.path());
    let mut thumbs = Vec::new();
    let c = contents(s.card.path(), true);
    let r = run_card_import(
        &s.lib,
        s.library.path(),
        &c,
        &[named(&[23], "Mangrove egrets")],
        &FsIo,
        &mut |_| {},
        &mut |id, clip| thumbs.push((id, clip.thumb.clone())),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(r.failed.is_empty() && r.stopped.is_none(), "{r:?}");
    assert_eq!((r.imported, r.videos_imported, r.videos_skipped), (7, 4, 0));

    let camera = s.library.path().join("2026-05-23_Mangrove egrets").join("camera");
    let video = camera.join("Video");
    assert!(camera.join("DSC03933.ARW").exists(), "photos in camera");
    assert!(video.join("C0397.MP4").exists());
    assert!(video.join("C0397M01.XML").exists(), "its sidecar beside it");
    assert!(video.join("Proxy").join("C0397.MP4").exists(), "the proxy under the original's name");
    assert!(!video.join("C0397T01.JPG").exists(), "no thumbnail in the library");
    let day24 = s.library.path().join("2026-05-24").join("camera").join("Video");
    assert!(day24.join("C0398.MP4").exists(), "C0398 is on the 24th");
    assert!(!day24.join("Proxy").exists(), "no proxy, no Proxy folder");

    let ev = s.lib().event_by_folder(&s.library.path().join("2026-05-23_Mangrove egrets")).unwrap().unwrap();
    let vids = s.lib().videos(ev).unwrap();
    let c0397 = vids.iter().find(|v| v.original_name == "C0397.MP4").unwrap();
    assert_eq!(c0397.xxh64, xxh64(&std::fs::read(&c0397.path).unwrap(), 0));
    assert_eq!(c0397.duration_ms, Some(9120));
    assert_eq!(c0397.camera.as_deref(), Some("ILCE-6700"));
    assert!(c0397.proxy.as_ref().unwrap().exists() && c0397.sidecar.as_ref().unwrap().exists());
    assert!(
        s.lib().photos(ev).unwrap().iter().all(|p| !p.original_name.ends_with(".MP4")),
        "no video among the photos"
    );
    assert_eq!(thumbs.len(), 4, "one callback per registered clip");
    assert!(thumbs.iter().any(|(_, t)| t.as_ref().is_some_and(|t| t.ends_with("C0397T01.JPG"))));

    // Inserted again: nothing new.
    let again = import_card(&s, s.card.path(), true, &[]);
    assert_eq!((again.imported, again.videos_imported, again.videos_skipped), (0, 0, 4));
}

#[test]
fn with_videos_off_the_clips_stay_out_of_the_library() {
    let s = setup();
    sony_card_with_clips(s.card.path());
    let r = import_card(&s, s.card.path(), false, &[]);
    assert_eq!((r.imported, r.videos_imported), (7, 0));
    assert!(snapshot(s.library.path()).iter().all(|(rel, ..)| !rel.ends_with(".MP4")));
}

#[test]
fn a_new_dcim_clip_with_an_old_ones_name_and_size_is_imported() {
    let s = setup();
    // An action camera restarts its numbering and cuts chapters of one size: two cards, two days,
    // one name and size, told apart by the file's time only.
    let card = |filmed: chrono::DateTime<chrono::Local>| {
        let dir = tempfile::tempdir().unwrap();
        gopro_card(dir.path());
        let clip = dir.path().join("DCIM").join("100GOPRO").join("GX010034.MP4");
        std::fs::File::options().write(true).open(&clip).unwrap().set_modified(filmed.into()).unwrap();
        dir
    };
    let first = card(chrono::Local.with_ymd_and_hms(2026, 5, 23, 10, 20, 0).unwrap());
    let r = import_card(&s, first.path(), true, &[]);
    assert_eq!((r.videos_imported, r.videos_skipped), (1, 0), "{r:?}");
    let second = card(chrono::Local.with_ymd_and_hms(2026, 5, 24, 9, 0, 0).unwrap());
    let r = import_card(&s, second.path(), true, &[]);
    assert_eq!((r.videos_imported, r.videos_skipped), (1, 0), "a new clip, not one already there: {r:?}");
    assert_eq!(s.lib().events_for_day(day(24)).unwrap().len(), 1, "a day with only a video gets an event");
    // The same card again: its clip is there.
    let r = import_card(&s, second.path(), true, &[]);
    assert_eq!((r.videos_imported, r.videos_skipped), (0, 1));
}

#[test]
fn a_clip_whose_library_path_the_catalog_already_holds_is_skipped_not_an_error() {
    let s = setup();
    let gopro = tempfile::tempdir().unwrap();
    gopro_card(gopro.path());
    let filmed = chrono::Local.with_ymd_and_hms(2026, 5, 23, 10, 20, 0).unwrap();
    let clip = gopro.path().join("DCIM").join("100GOPRO").join("GX010034.MP4");
    std::fs::File::options().write(true).open(&clip).unwrap().set_modified(filmed.into()).unwrap();
    let folder = s.library.path().join("2026-05-23_Bay");
    let bay = s.lib().create_event("Bay", &folder, day(23), day(23)).unwrap();
    // The catalog already holds a row at the path the clip copies to, under another start (as
    // after a time-zone change), so it isn't found as already imported.
    let dest = folder.join("gopro").join("Video").join("GX010034.MP4");
    let size = std::fs::metadata(&clip).unwrap().len();
    s.lib()
        .add_video(&pickadee_library::NewVideo {
            event: bay,
            path: dest.clone(),
            original_name: "GX010034.MP4".into(),
            captured: None,
            captured_ms: Some(0),
            camera: None,
            lens: None,
            duration_ms: None,
            size,
            xxh64: 1,
            proxy: None,
            sidecar: None,
        })
        .unwrap();
    let join = EventChoice { days: vec![day(23)], name: String::new(), join: Some(bay) };
    let c = contents(gopro.path(), true);
    let r = run_card_import(
        &s.lib,
        s.library.path(),
        &c,
        &[join],
        &FsIo,
        &mut |_| {},
        &mut |_, _| {},
        &AtomicBool::new(false),
    )
    .expect("one clip never ends the import with an error");
    assert_eq!((r.imported, r.videos_imported, r.videos_skipped), (1, 0, 1), "{r:?}");
    assert_eq!(s.lib().videos(bay).unwrap().len(), 1, "no second row");
}

#[test]
fn an_import_takes_over_a_clip_a_read_found_while_it_was_copying() {
    let s = setup();
    sony_card_with_clips(s.card.path());
    let folder = s.library.path().join("2026-05-23_Bay");
    let bay = s.lib().create_event("Bay", &folder, day(23), day(23)).unwrap();
    // A read of the folder registered the original at its final path, before the proxy and sidecar
    // were copied: found, no hash, no proxy.
    let dest = folder.join("camera").join("Video").join("C0397.MP4");
    let found = s
        .lib()
        .add_found_video(
            &pickadee_library::NewVideo {
                event: bay,
                path: dest.clone(),
                original_name: "C0397.MP4".into(),
                captured: None,
                captured_ms: Some(0),
                camera: None,
                lens: None,
                duration_ms: None,
                size: 1,
                xxh64: 0,
                proxy: None,
                sidecar: None,
            },
            None,
        )
        .unwrap();
    let join = EventChoice { days: vec![day(23)], name: String::new(), join: Some(bay) };
    let c = contents(s.card.path(), true);
    let mut called = Vec::new();
    let r = run_card_import(
        &s.lib,
        s.library.path(),
        &c,
        &[join],
        &FsIo,
        &mut |_| {},
        &mut |id, _| called.push(id),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(r.failed.is_empty() && r.stopped.is_none(), "{r:?}");
    assert_eq!(r.videos_skipped, 0, "{r:?}");
    assert_eq!(called.iter().filter(|id| **id == found).count(), 1, "the callback runs for the taken-over clip");
    let vids = s.lib().videos(bay).unwrap();
    assert_eq!(vids.len(), 1, "one row");
    let v = &vids[0];
    assert_eq!((v.id, v.origin), (found, pickadee_library::Origin::Imported));
    assert_eq!((v.original_name.as_str(), v.camera.as_deref()), ("C0397.MP4", Some("ILCE-6700")));
    assert_ne!(v.xxh64, 0);
    assert!(v.proxy.as_ref().is_some_and(|p| p.exists()));
}

#[test]
fn a_gopro_card_lands_in_gopro_beside_the_camera() {
    let s = setup();
    import_card(&s, s.card.path(), true, &[named(&[23], "Bay")]);
    let gopro = tempfile::tempdir().unwrap();
    gopro_card(gopro.path());
    // Its clip has no sidecar: its time is the file's, here the 23rd's morning.
    let filmed = chrono::Local.with_ymd_and_hms(2026, 5, 23, 10, 20, 0).unwrap();
    let clip = gopro.path().join("DCIM").join("100GOPRO").join("GX010034.MP4");
    std::fs::File::options().write(true).open(&clip).unwrap().set_modified(filmed.into()).unwrap();
    assert_eq!(card_device(gopro.path()), Device::GoPro);
    let folder = s.library.path().join("2026-05-23_Bay");
    let bay = s.lib().event_by_folder(&folder).unwrap().unwrap();
    let join = EventChoice { days: vec![day(23)], name: String::new(), join: Some(bay) };
    let r = import_card(&s, gopro.path(), true, &[join]);
    assert_eq!((r.imported, r.videos_imported), (1, 1), "{r:?}");
    let names = |d: PathBuf| -> Vec<String> {
        d.read_dir().unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()
    };
    assert!(names(folder.join("gopro")).iter().any(|n| n.ends_with("GOPR0012.JPG")));
    assert_eq!(names(folder.join("gopro").join("Video")), vec!["GX010034.MP4"]);
    assert!(folder.join("camera").join("DSC03933.ARW").exists(), "the camera's stay apart");
}

#[test]
fn a_camera_card_joined_to_an_old_layout_event_follows_it() {
    let s = setup();
    // An event laid out the old way: a photo directly in its folder.
    let folder = s.library.path().join("2026-05-23_Old");
    std::fs::create_dir_all(&folder).unwrap();
    let old = folder.join("DSC00001.ARW");
    std::fs::write(&old, b"old raw").unwrap();
    let ev = s.lib().create_event("Old", &folder, day(23), day(23)).unwrap();
    s.lib().add_photo(&pickadee_library::NewPhoto::new(ev, old, "DSC00001.ARW", 7, 1)).unwrap();
    sony_card_with_clips(s.card.path());
    let join = EventChoice { days: vec![day(23)], name: String::new(), join: Some(ev) };
    let r = import_card(&s, s.card.path(), true, &[join]);
    assert!(r.failed.is_empty() && r.stopped.is_none(), "{r:?}");
    assert_eq!(r.videos_imported, 4);
    assert!(folder.join("DSC03933.ARW").exists(), "beside the photos already there");
    assert_eq!(std::fs::read(folder.join("DSC00001.ARW")).unwrap(), b"old raw", "which stay where they are");
    assert!(!folder.join("camera").exists());
    assert!(folder.join("Video").join("C0397.MP4").exists(), "videos at the event's top");
    let vids = s.lib().videos(ev).unwrap();
    assert_eq!(vids.len(), 1, "C0397 is the 23rd's clip");
    assert!(vids.iter().all(|v| v.path.parent() == Some(folder.join("Video").as_path())), "{vids:?}");
}

#[test]
fn an_import_stopped_between_a_clips_files_is_finished_by_the_next_one() {
    let s = setup();
    sony_card_with_clips(s.card.path());
    // The card goes away when C0397's proxy copies: its original is in, its proxy not.
    let c = contents(s.card.path(), true);
    let pulled = PulledAt { gone: "C0397S03.MP4" };
    let r = run_card_import(
        &s.lib,
        s.library.path(),
        &c,
        &[],
        &pulled,
        &mut |_| {},
        &mut |_, _| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(r.stopped.is_some());
    assert_eq!(r.videos_imported, 0, "C0397 is not registered without its proxy");
    let again = import_card(&s, s.card.path(), true, &[]);
    assert!(again.stopped.is_none(), "{again:?}");
    assert_eq!(again.videos_imported, 4);
    // The original copied before is reused, not copied twice (no `camera-2`), and its proxy and
    // sidecar join it.
    let video = s.library.path().join("2026-05-23").join("camera").join("Video");
    assert_eq!(names_in(&video), ["C0397.MP4", "C0397M01.XML", "Proxy"]);
    assert!(!s.library.path().join("2026-05-23").join("camera-2").exists());
    assert_eq!(names_in(&video.join("Proxy")), ["C0397.MP4"]);
}

/// The names in `dir`, sorted.
fn names_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        dir.read_dir().unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[test]
fn a_clip_whose_name_holds_another_file_goes_to_the_next_folder_with_its_proxy_and_sidecar() {
    let s = setup();
    sony_card_with_clips(s.card.path());
    let folder = s.library.path().join("2026-05-23_Bay");
    let ev = s.lib().create_event("Bay", &folder, day(23), day(23)).unwrap();
    // Another clip of C0397's size already holds its name.
    let video = folder.join("camera").join("Video");
    std::fs::create_dir_all(&video).unwrap();
    std::fs::write(video.join("C0397.MP4"), vec![1u8; 4000]).unwrap();
    let join = EventChoice { days: vec![day(23)], name: String::new(), join: Some(ev) };
    let r = import_card(&s, s.card.path(), true, &[join]);
    assert!(r.failed.is_empty() && r.stopped.is_none(), "{r:?}");
    assert_eq!(names_in(&video), ["C0397.MP4"], "the other clip, alone");
    assert_eq!(std::fs::read(video.join("C0397.MP4")).unwrap(), vec![1u8; 4000], "and untouched");
    let video = folder.join("camera-2").join("Video");
    assert_eq!(names_in(&video), ["C0397.MP4", "C0397M01.XML", "Proxy"]);
    assert_eq!(names_in(&video.join("Proxy")), ["C0397.MP4"]);
    let vids = s.lib().videos(ev).unwrap();
    let c0397 = vids.iter().find(|v| v.original_name == "C0397.MP4").unwrap();
    assert_eq!(c0397.path, video.join("C0397.MP4"));
    assert_eq!(c0397.proxy, Some(video.join("Proxy").join("C0397.MP4")));
    assert_eq!(c0397.sidecar, Some(video.join("C0397M01.XML")));
}

#[test]
fn a_clip_whose_proxy_cant_follow_its_originals_name_is_failed_not_registered() {
    let s = setup();
    sony_card_with_clips(s.card.path());
    let folder = s.library.path().join("2026-05-23_Bay");
    let ev = s.lib().create_event("Bay", &folder, day(23), day(23)).unwrap();
    // A different file of the proxy's size holds its name: told apart only once the original is in.
    let video = folder.join("camera").join("Video");
    std::fs::create_dir_all(video.join("Proxy")).unwrap();
    std::fs::write(video.join("Proxy").join("C0397.MP4"), vec![2u8; 400]).unwrap();
    let join = EventChoice { days: vec![day(23)], name: String::new(), join: Some(ev) };
    let r = import_card(&s, s.card.path(), true, &[join]);
    assert!(r.stopped.is_none(), "{r:?}");
    assert_eq!(r.failed.len(), 1, "{r:?}");
    assert!(r.failed[0].0.ends_with("C0397S03.MP4") && r.failed[0].1.contains("proxy's name is taken"), "{r:?}");
    assert_eq!(r.videos_imported, 3);
    assert!(s.lib().videos(ev).unwrap().is_empty(), "C0397, the 23rd's clip, is not registered");
}

/// A card whose copies of the file named `bad` never read back right (a mismatch, twice).
struct BadReadBack {
    bad: &'static str,
    last_src: std::sync::Mutex<PathBuf>,
}

impl CopyIo for BadReadBack {
    fn open_src(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        *self.last_src.lock().unwrap() = p.to_path_buf();
        FsIo.open_src(p)
    }
    fn create_part(&self, p: &Path) -> io::Result<Box<dyn WriteSync>> {
        FsIo.create_part(p)
    }
    fn read_back(&self, p: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        let mut bytes = std::fs::read(p)?;
        if self.last_src.lock().unwrap().file_name().is_some_and(|n| n == self.bad)
            && let Some(b) = bytes.first_mut()
        {
            *b ^= 0xFF;
        }
        Ok(Box::new(io::Cursor::new(bytes)))
    }
}

#[test]
fn a_clip_whose_proxy_never_copies_right_is_failed_not_registered() {
    let s = setup();
    sony_card_with_clips(s.card.path());
    let c = contents(s.card.path(), true);
    let io = BadReadBack { bad: "C0397S03.MP4", last_src: Default::default() };
    let r =
        run_card_import(&s.lib, s.library.path(), &c, &[], &io, &mut |_| {}, &mut |_, _| {}, &AtomicBool::new(false))
            .unwrap();
    assert!(r.stopped.is_none(), "a mismatch doesn't stop the import: {r:?}");
    assert_eq!(r.failed.len(), 1, "{r:?}");
    assert!(r.failed[0].0.ends_with("C0397S03.MP4"));
    assert_eq!(r.videos_imported, 3, "the other clips are in");
    let ev = s.lib().event_by_folder(&s.library.path().join("2026-05-23")).unwrap().unwrap();
    assert!(s.lib().videos(ev).unwrap().iter().all(|v| v.original_name != "C0397.MP4"));
    assert!(s.lib().steps_done(ev).unwrap().is_empty(), "the import isn't done");
}

#[test]
fn a_stop_before_the_first_file_makes_no_event() {
    let s = setup();
    sony_card_with_clips(s.card.path());
    let c = contents(s.card.path(), true);
    let r =
        run_card_import(&s.lib, s.library.path(), &c, &[], &FsIo, &mut |_| {}, &mut |_, _| {}, &AtomicBool::new(true))
            .unwrap();
    assert_eq!(r.stopped.as_deref(), Some("cancelled"));
    assert_eq!((r.imported, r.videos_imported), (0, 0));
    assert!(s.lib().events().unwrap().is_empty());
    assert_eq!(s.library.path().read_dir().unwrap().count(), 0, "no folder made");
}

#[test]
fn a_camera_card_joined_to_an_event_whose_photos_are_all_rejected_follows_it() {
    let s = setup();
    // An event laid out the old way whose every photo was rejected: they sit in its `_Rejects`.
    let folder = s.library.path().join("2026-05-23_Old");
    std::fs::create_dir_all(&folder).unwrap();
    let old = folder.join("DSC00001.ARW");
    std::fs::write(&old, b"old raw").unwrap();
    let ev = s.lib().create_event("Old", &folder, day(23), day(23)).unwrap();
    let id = s.lib().add_photo(&pickadee_library::NewPhoto::new(ev, old, "DSC00001.ARW", 7, 1)).unwrap();
    s.lib().decide(id, Change::Verdict(Verdict::Reject), Source::User).unwrap();
    s.lib().sync_sidecars().unwrap();
    assert!(s.lib().confirm_rejects(ev).unwrap().failed.is_empty());
    assert_eq!(s.lib().photo(id).unwrap().path.parent(), Some(folder.join("_Rejects").as_path()));
    let join = EventChoice { days: vec![day(23)], name: String::new(), join: Some(ev) };
    let r = import_card(&s, s.card.path(), true, &[join]);
    assert!(r.failed.is_empty() && r.stopped.is_none(), "{r:?}");
    assert!(folder.join("DSC03933.ARW").exists(), "at the event's top, as before");
    assert!(!folder.join("camera").exists());
}

#[test]
fn a_cards_cameras_count_its_clips_by_day() {
    let card = tempfile::tempdir().unwrap();
    sony_card_with_clips(card.path());
    let mut clips = scan_clips(card.path()).unwrap();
    // C0398 (24 May) with a blank camera: the day is there, with no camera.
    clips.iter_mut().find(|c| c.original_name == "C0398.MP4").unwrap().camera = Some("  ".into());
    let only_clips = CardContents { photos: vec![], clips, device: Device::Camera };
    let cameras = pickadee_ingest::import::card_cameras(&only_clips);
    assert_eq!(cameras[&day(23)].iter().collect::<Vec<_>>(), vec!["ILCE-6700"], "C0397's sidecar names it");
    assert!(cameras[&day(24)].is_empty());
    let with_photos = CardContents { photos: scan_card(card.path()).unwrap(), ..only_clips };
    let cameras = pickadee_ingest::import::card_cameras(&with_photos);
    assert_eq!(cameras[&day(24)].iter().collect::<Vec<_>>(), vec!["ILCE-6700"], "the 24th's photos");
}

/// A card, a library, an event and files named in Chinese import, get their sidecars and go
/// to the rejects folder like any other.
#[test]
fn chinese_names_import_get_sidecars_and_move_to_rejects() {
    let card = tempfile::Builder::new().prefix("卡").tempdir().unwrap();
    sony_card(card.path());
    let dcim = card.path().join("DCIM").join("100MSDCF");
    for (from, to) in [("DSC03933.ARW", "东湾翠鸟.ARW"), ("DSC03961.JPG", "白鹭 一号.JPG")] {
        std::fs::rename(dcim.join(from), dcim.join(to)).unwrap();
    }
    let library = tempfile::Builder::new().prefix("照片库").tempdir().unwrap();
    let data = tempfile::Builder::new().prefix("数据").tempdir().unwrap();
    let lib = Library::open(&data.path().join("catalog.sqlite")).unwrap();
    let s = Setup { card, library, _data: data, lib: std::sync::Mutex::new(lib) };

    let report = import(&s, &[named(&[23, 24], "东湾")], &FsIo);
    assert_eq!(report.imported, 7);
    let event = s.lib().events().unwrap().remove(0);
    assert_eq!(event.name, "东湾");
    assert!(event.folder.ends_with("2026-05-23_东湾"), "{}", event.folder.display());
    let before = photo_hashes(s.library.path());

    let photos = s.lib().photos(event.id).unwrap();
    let chinese: Vec<_> = photos.iter().filter(|p| !p.original_name.is_ascii()).collect();
    assert_eq!(chinese.len(), 2);
    for p in &chinese {
        assert_eq!(p.path.file_name().unwrap().to_str(), Some(p.original_name.as_str()));
        assert!(p.captured.is_some(), "its metadata was read: {}", p.original_name);
        s.lib().decide(p.id, Change::Verdict(Verdict::Reject), Source::User).unwrap();
    }
    s.lib().sync_sidecars().unwrap();
    for p in &chinese {
        assert!(p.path.with_extension("xmp").exists(), "{}", p.path.display());
    }
    let report = s.lib().confirm_rejects(event.id).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    for p in &chinese {
        let moved = s.lib().photo(p.id).unwrap().path;
        assert!(moved.exists() && moved.parent().unwrap().ends_with("_Rejects"), "{}", moved.display());
        assert!(moved.with_extension("xmp").exists());
    }
    assert_eq!(photo_hashes(s.library.path()), before);
    for p in &chinese {
        s.lib().restore(p.id, Verdict::Keep).unwrap();
        assert_eq!(s.lib().photo(p.id).unwrap().path, p.path);
    }
}
