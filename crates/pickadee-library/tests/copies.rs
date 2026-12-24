//! The local copies' index (fast-newest-events spec §6 and §8): the size, the free space, the order
//! out, and what is never taken out. Here the tests give the call that removes a file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use pickadee_library::copies::{Kind, LocalCopies, Remover, Synced, scan};

const REMOVE: Option<Remover> = Some(|p| std::fs::remove_file(p));

/// A cache folder with files of 100 bytes each, and its index.
struct Rig {
    dir: tempfile::TempDir,
    copies: LocalCopies,
}

impl Rig {
    fn new(remove: Option<Remover>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let copies = LocalCopies::open(&dir.path().join("cache"), remove).unwrap();
        Self { dir, copies }
    }

    fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }

    fn write(&self, relative: &str) -> PathBuf {
        let path = self.cache().join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, [0u8; 100]).unwrap();
        path
    }

    fn sync(&mut self, event_of: &HashMap<i64, i64>) -> Synced {
        self.copies.sync(scan(&self.cache()).unwrap(), event_of).unwrap()
    }

    /// Writes and lists a copy for `event`.
    fn keep(&mut self, relative: &str, event: i64) -> PathBuf {
        let path = self.write(relative);
        self.copies.note(&path, Some(event)).unwrap();
        path
    }

    /// Every file under the cache but the index's own.
    fn files(&self) -> Vec<String> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                if e.path().is_dir() {
                    walk(&e.path(), root, out);
                } else if !e.file_name().to_string_lossy().starts_with("cache.sqlite") {
                    out.push(e.path().strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.cache(), &self.cache(), &mut out);
        out.sort();
        out
    }
}

#[test]
fn copies_stay_under_the_budget_and_above_the_floor() {
    let mut r = Rig::new(None);
    r.copies.set_limits(250, 1000);
    r.copies.rank(&[1]);
    assert!(r.copies.room(Kind::Preview, Some(1), 100, None).unwrap());
    r.keep("previews/1.jpg", 1);
    r.keep("previews/2.jpg", 1);
    assert_eq!(r.copies.used(), 200);
    assert!(!r.copies.room(Kind::Preview, Some(1), 100, None).unwrap(), "300 of 250");
    assert!(r.copies.room(Kind::Preview, Some(1), 50, Some(1050)).unwrap(), "1000 stay free");
    assert!(!r.copies.room(Kind::Preview, Some(1), 50, Some(1049)).unwrap(), "999 would");
}

#[test]
fn the_order_out_is_unwanted_then_heavy_then_thumbnails_from_the_last_event_up() {
    let mut r = Rig::new(REMOVE);
    r.keep("thumbs/1.jpg", 10);
    r.keep("previews/1.jpg", 10);
    r.keep("thumbs/eyes/1-0.5000-0.5000.jpg", 10);
    r.keep("thumbs/2.jpg", 20);
    r.keep("previews/2.jpg", 20);
    r.keep("thumbs/3.jpg", 30);
    r.keep("previews/3.jpg", 30);
    r.keep("thumbs/portraits/3-a.jpg", 30);
    r.copies.rank(&[10, 20]); // 30 is wanted by none
    let gone = |r: &mut Rig, budget| {
        let before = r.files();
        r.copies.set_limits(budget, 0);
        r.copies.trim(None).unwrap();
        let after = r.files();
        before.into_iter().filter(|f| !after.contains(f)).collect::<Vec<_>>()
    };
    assert_eq!(gone(&mut r, 800), Vec::<String>::new());
    assert_eq!(gone(&mut r, 500), ["previews/3.jpg", "thumbs/3.jpg", "thumbs/portraits/3-a.jpg"]);
    assert_eq!(gone(&mut r, 400), ["previews/2.jpg"]);
    assert_eq!(gone(&mut r, 200), ["previews/1.jpg", "thumbs/eyes/1-0.5000-0.5000.jpg"]);
    assert_eq!(gone(&mut r, 100), ["thumbs/2.jpg"], "the first event's thumbnails are the last to go");
    assert_eq!(r.copies.used(), 100);
}

#[test]
fn a_disk_almost_full_takes_copies_out_until_the_floor_is_free() {
    let mut r = Rig::new(REMOVE);
    for id in 1..=5 {
        r.keep(&format!("previews/{id}.jpg"), 1);
    }
    r.copies.rank(&[1]);
    r.copies.set_limits(10_000, 1000);
    assert_eq!(r.copies.trim(Some(1000)).unwrap().files, 0);
    assert_eq!(r.copies.trim(Some(800)).unwrap().files, 2, "200 bytes short");
    assert_eq!(r.copies.trim(Some(0)).unwrap().files, 3, "nothing more to give");
}

#[test]
fn a_copy_takes_only_the_room_of_those_before_it_in_the_order() {
    let mut r = Rig::new(REMOVE);
    r.copies.rank(&[10, 20]);
    r.copies.set_limits(200, 0);
    r.keep("previews/1.jpg", 10);
    r.keep("previews/2.jpg", 20);
    assert!(!r.copies.room(Kind::Preview, Some(20), 100, None).unwrap(), "not its own event's");
    assert!(!r.copies.room(Kind::Preview, Some(30), 100, None).unwrap(), "nor for an event no one wants");
    assert_eq!(r.files().len(), 2, "and a refusal takes nothing out");
    assert!(r.copies.room(Kind::Preview, Some(10), 100, None).unwrap());
    assert_eq!(r.files(), ["previews/1.jpg"], "the last event's went");
    r.keep("previews/3.jpg", 10);
    assert!(!r.copies.room(Kind::Eye, Some(10), 100, None).unwrap());
    assert!(r.copies.room(Kind::Thumb, Some(20), 100, None).unwrap(), "a thumbnail goes before a preview");
}

#[test]
fn nothing_is_taken_out_without_a_remover_or_before_the_events_are_ranked() {
    let mut r = Rig::new(None);
    r.keep("previews/1.jpg", 9);
    r.copies.rank(&[1]);
    r.copies.set_limits(100, 0);
    assert!(!r.copies.room(Kind::Thumb, Some(1), 100, None).unwrap());
    r.copies.set_limits(0, 0);
    r.copies.trim(Some(0)).unwrap();
    let path = r.cache().join("previews/1.jpg");
    assert!(!r.copies.take_out(&path).unwrap());
    assert_eq!(r.files(), ["previews/1.jpg"]);

    let mut r = Rig::new(REMOVE);
    r.keep("previews/1.jpg", 9);
    r.copies.set_limits(0, 0);
    assert!(!r.copies.room(Kind::Thumb, Some(1), 100, None).unwrap());
    r.copies.trim(None).unwrap();
    assert_eq!(r.files(), ["previews/1.jpg"], "not ranked yet: every event would look unwanted");
}

#[test]
fn only_a_listed_copy_inside_the_picture_folders_is_taken_out() {
    let mut r = Rig::new(REMOVE);
    r.copies.rank(&[]);
    let photo = r.dir.path().join("library").join("1.jpg");
    std::fs::create_dir_all(photo.parent().unwrap()).unwrap();
    std::fs::write(&photo, b"a photo").unwrap();
    let outside = [
        photo.clone(),
        r.cache().join("../library/1.jpg"),
        r.cache().join("previews/../../library/1.jpg"),
        r.write("thumbs/videos/4.jpg"),
        r.write("other/4.jpg"),
        r.write("4.jpg"),
        r.write("previews/readme.jpg"),
        r.write("previews/4.ARW"),
        r.write("thumbs/ids-never-reused"),
        r.cache().join("previews"),
    ];
    for path in &outside {
        assert!(r.copies.note(path, Some(1)).is_err(), "{} can't be listed", path.display());
        assert!(!r.copies.take_out(path).unwrap(), "{}", path.display());
        assert!(path.exists(), "{}", path.display());
    }
    let unlisted = r.write("previews/5.jpg");
    assert!(!r.copies.take_out(&unlisted).unwrap() && unlisted.exists(), "not in the index");
    r.copies.note(&unlisted, None).unwrap();
    assert!(r.copies.take_out(&unlisted).unwrap() && !unlisted.exists());
    std::fs::create_dir_all(r.cache().join("previews/6.jpg")).unwrap();
    r.copies.note(&r.cache().join("previews/6.jpg"), None).unwrap();
    assert!(!r.copies.take_out(&r.cache().join("previews/6.jpg")).unwrap(), "a folder with a copy's name");
    assert!(r.cache().join("previews/6.jpg").exists());
}

/// A picture folder replaced by a link: what it leads to isn't the cache's.
#[cfg(windows)]
#[test]
fn a_folder_that_is_a_link_to_elsewhere_is_left_alone() {
    let mut r = Rig::new(REMOVE);
    r.copies.rank(&[]);
    let library = r.dir.path().join("library");
    std::fs::create_dir_all(&library).unwrap();
    std::fs::write(library.join("7.jpg"), b"a photo").unwrap();
    std::fs::create_dir_all(r.cache()).unwrap();
    let link = r.cache().join("previews");
    let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&library).output().unwrap();
    assert!(made.status.success(), "a junction needs no rights");
    let through = link.join("7.jpg");
    assert!(through.exists());
    assert_eq!(r.sync(&HashMap::new()), Synced::default(), "not listed");
    r.copies.note(&through, None).unwrap();
    assert!(!r.copies.take_out(&through).unwrap());
    r.copies.set_limits(0, 0);
    r.copies.trim(Some(0)).unwrap();
    assert_eq!(std::fs::read(library.join("7.jpg")).unwrap(), b"a photo");
}

#[test]
fn the_index_is_made_to_match_the_folders() {
    let mut r = Rig::new(REMOVE);
    r.write("thumbs/1.jpg");
    r.write("thumbs/videos/1.jpg");
    r.write("thumbs/eyes/1-0.5000-0.2500.jpg");
    r.write("previews/2-small.jpg");
    r.write("previews/3.jpg.99-0.part"); // being written
    let old = r.write("previews/4.jpg.99-0.part");
    let file = std::fs::File::options().write(true).open(&old).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(7200)).unwrap();
    drop(file);
    let events = HashMap::from([(1, 10), (2, 20), (4, 10)]);
    assert_eq!(r.sync(&events), Synced { listed: 4, dropped: 0 });
    assert_eq!(r.copies.used(), 400);
    assert_eq!(r.sync(&events), Synced::default());
    std::fs::remove_file(r.cache().join("thumbs/1.jpg")).unwrap();
    assert_eq!(r.sync(&events), Synced { listed: 0, dropped: 1 });
    // One kept while the folders were looked through stays listed.
    let found = scan(&r.cache()).unwrap();
    let late = r.keep("previews/9.jpg", 10);
    assert_eq!(r.copies.sync(found, &events).unwrap(), Synced::default());
    assert!(r.copies.lists(&late).unwrap());
    assert!(r.copies.take_out(&late).unwrap());
    assert_eq!(r.copies.of(20).unwrap(), [r.cache().join("previews").join("2-small.jpg")].into());
    r.copies.rank(&[10, 20]);
    r.copies.set_limits(200, 0);
    r.copies.trim(None).unwrap();
    assert!(!old.exists(), "what a stopped write left goes first");
    // Photo 2 moved to the first event, and the first's photo left the catalog.
    r.copies.place(&HashMap::from([(2, 10)])).unwrap();
    r.copies.set_limits(100, 0);
    r.copies.trim(None).unwrap();
    assert_eq!(r.files(), ["previews/2-small.jpg", "previews/3.jpg.99-0.part", "thumbs/videos/1.jpg"]);
}

#[test]
fn a_moved_eye_takes_its_old_inset_out() {
    let mut r = Rig::new(REMOVE);
    r.keep("thumbs/eyes/1-0.5000-0.5000.jpg", 1);
    let new = r.keep("thumbs/eyes/1-0.6000-0.5000.jpg", 1);
    r.keep("thumbs/eyes/11-0.5000-0.5000.jpg", 1);
    r.keep("thumbs/1.jpg", 1);
    r.copies.forget_eyes(1, &new).unwrap();
    assert_eq!(r.files(), ["thumbs/1.jpg", "thumbs/eyes/1-0.6000-0.5000.jpg", "thumbs/eyes/11-0.5000-0.5000.jpg"]);
}

#[test]
fn the_index_survives_a_restart_and_a_damaged_one_starts_again_from_the_files() {
    let mut r = Rig::new(REMOVE);
    r.keep("previews/1.jpg", 1);
    r.copies.opened(7, "2026-12-14").unwrap();
    r.copies.opened(7, "2026-12-15").unwrap();
    let cache = r.cache();
    let Rig { dir, copies } = r;
    drop(copies);
    let again = LocalCopies::open(&cache, REMOVE).unwrap();
    assert_eq!(again.used(), 100);
    assert_eq!(again.last_opened().unwrap(), HashMap::from([(7, "2026-12-15".to_string())]));
    drop(again);
    std::fs::write(cache.join("cache.sqlite"), vec![7u8; 8192]).unwrap();
    let mut damaged = LocalCopies::open(&cache, REMOVE).unwrap();
    assert_eq!(damaged.used(), 0);
    assert_eq!(damaged.sync(scan(&cache).unwrap(), &HashMap::from([(1, 1)])).unwrap().listed, 1);
    assert_eq!(std::fs::read(cache.join("cache.sqlite")).unwrap(), vec![7u8; 8192], "left as it was");
    drop(dir);
}

#[test]
fn raws_have_a_budget_of_their_own() {
    let mut r = Rig::new(None);
    r.copies.rank(&[1]);
    r.copies.set_limits(200, 100);
    assert!(!r.copies.room(Kind::Raw, Some(1), 100, None).unwrap(), "no raw budget set: none kept");
    r.copies.set_raw_budget(300);
    for id in 1..=3 {
        let path = r.write(&format!("raws/{id}.arw"));
        r.copies.note_raw(&path, Some(1), 100, 7).unwrap();
    }
    assert!(!r.copies.room(Kind::Raw, Some(1), 100, None).unwrap(), "300 of 300");
    assert!(r.copies.room(Kind::Preview, Some(1), 100, None).unwrap(), "the pictures' budget is apart");
    assert_eq!((r.copies.used_by(true), r.copies.used_by(false)), (300, 0));
    // The disk's floor counts both: 250 free, 100 must stay.
    r.copies.set_raw_budget(10_000);
    assert!(r.copies.room(Kind::Raw, Some(1), 150, Some(250)).unwrap());
    assert!(!r.copies.room(Kind::Raw, Some(1), 151, Some(250)).unwrap());
}

#[test]
fn a_raw_copy_remembers_its_original_and_forgets_it_when_distrusted() {
    let mut r = Rig::new(None);
    let path = r.write("raws/12.arw");
    r.copies.note_raw(&path, Some(1), 100, 1_700_000_000_000_000_000).unwrap();
    assert_eq!(r.copies.original(12).unwrap(), Some((100, 1_700_000_000_000_000_000)));
    assert_eq!(r.copies.original(13).unwrap(), None);
    r.copies.distrust(12).unwrap();
    assert_eq!(r.copies.original(12).unwrap(), None, "its original changed");
    // One found in the folder but never noted is listed, but has no original to trust.
    r.write("raws/14.cr3");
    r.sync(&HashMap::from([(14, 1)]));
    assert!(r.copies.lists(&r.cache().join("raws/14.cr3")).unwrap());
    assert_eq!(r.copies.original(14).unwrap(), None);
    // Only `<id>.<ext>` is a raw copy's name.
    r.write("raws/15.arw.xmp");
    r.write("raws/16-x.arw");
    r.write("raws/17.ARW");
    r.sync(&HashMap::new());
    for name in ["raws/15.arw.xmp", "raws/16-x.arw", "raws/17.ARW"] {
        assert!(!r.copies.lists(&r.cache().join(name)).unwrap(), "{name}");
    }
}

#[test]
fn raws_make_room_from_those_furthest_from_the_user_and_only_from_raws() {
    let mut r = Rig::new(REMOVE);
    r.copies.rank(&[1]);
    r.copies.set_limits(1000, 0);
    r.copies.set_raw_budget(300);
    r.keep("previews/1.jpg", 1);
    for id in [5, 3, 4] {
        let path = r.write(&format!("raws/{id}.arw"));
        r.copies.note_raw(&path, Some(1), 100, 7).unwrap();
    }
    // On 3; 4, 6, 5 ahead, in that order (photo numbers needn't follow capture order).
    r.copies.rank_raws(&[3, 4, 6, 5, 7]);
    assert!(!r.copies.raw_room(8, 100, None).unwrap(), "not ahead: it takes no one's room");
    assert!(!r.copies.raw_room(7, 100, None).unwrap(), "furthest ahead: nobody is further");
    assert!(r.copies.raw_room(6, 100, None).unwrap());
    assert_eq!(r.files(), ["previews/1.jpg", "raws/3.arw", "raws/4.arw"], "5 was furthest, no picture went");
    let keep = |r: &mut Rig, id: i64| {
        let path = r.write(&format!("raws/{id}.arw"));
        r.copies.note_raw(&path, Some(1), 100, 7).unwrap();
    };
    keep(&mut r, 6);
    // The user moved on to 4: 3 is behind and goes first.
    r.copies.rank_raws(&[4, 6, 5]);
    assert!(r.copies.raw_room(5, 100, None).unwrap());
    assert_eq!(r.files(), ["previews/1.jpg", "raws/4.arw", "raws/6.arw"]);
    assert_eq!(r.copies.original(3).unwrap(), None);
    // Under a smaller budget, trim takes the furthest first too.
    keep(&mut r, 5);
    r.copies.set_raw_budget(200);
    r.copies.trim(None).unwrap();
    assert_eq!(r.files(), ["previews/1.jpg", "raws/4.arw", "raws/6.arw"]);
}
