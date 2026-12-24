//! What the library's files take on its disk, from the sizes the catalog holds: each
//! event's, what its rejects take (marked or already in `_Rejects`, which is on the same disk), and
//! the library's totals. Read from the catalog alone, so the figures stand while the library folder
//! doesn't answer.
//!
//! Counted: photos, clips and the DNGs made from photos. Not counted: XMP sidecars (2,095 of them
//! took 2 MB beside 122 GB of rejects, measured on 14 Dec 2026), and a clip's proxy, whose size the
//! catalog doesn't have.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Result;
use rusqlite::params;

use crate::library::Library;
use crate::model::EventId;

/// An event's bytes on disk, and those of them its rejects take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventSize {
    pub bytes: u64,
    pub rejects: u64,
}

/// The library's bytes; events removed from Pickadee are left out, as from every list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibrarySizes {
    pub events: HashMap<EventId, EventSize>,
    /// Photos and their DNGs, the rejects apart.
    pub photos: u64,
    /// Clips, the rejects apart.
    pub videos: u64,
    /// Rejected photos, their DNGs and rejected clips.
    pub rejects: u64,
    /// The photos and clips shot within the days asked for.
    pub recent: u64,
}

/// Each event's bytes and those shot between ?1 and ?2, then its rejects' (which reads only the
/// decided photos, by `decisions_decided`).
const PHOTOS: &str = "SELECT event_id, SUM(size), SUM(CASE WHEN captured_ms BETWEEN ?1 AND ?2 THEN size ELSE 0 END)
     FROM photos WHERE missing = 0 GROUP BY event_id";
const PHOTO_REJECTS: &str = "SELECT p.event_id, SUM(p.size) FROM decisions d CROSS JOIN photos p ON p.id = d.photo_id
     WHERE (d.verdict <> 'undecided' OR d.stars > 0) AND d.verdict = 'reject' AND p.missing = 0 GROUP BY p.event_id";
const DNGS: &str = "SELECT p.event_id, SUM(f.size), SUM(CASE WHEN d.verdict = 'reject' THEN f.size ELSE 0 END)
     FROM dng_files f JOIN photos p ON p.id = f.photo_id LEFT JOIN decisions d ON d.photo_id = p.id
     WHERE f.size IS NOT NULL GROUP BY p.event_id";
const VIDEOS: &str = "SELECT event_id, SUM(size), SUM(CASE WHEN captured_ms BETWEEN ?1 AND ?2 THEN size ELSE 0 END)
     FROM videos WHERE missing = 0 GROUP BY event_id";
const VIDEO_REJECTS: &str = "SELECT v.event_id, SUM(v.size) FROM video_decisions d JOIN videos v ON v.id = d.video_id
     WHERE d.verdict = 'reject' AND v.missing = 0 GROUP BY v.event_id";

impl Library {
    /// What every shown event takes, and the library's totals; `recent` counts what was shot
    /// between `from_ms` and `to_ms` (as `captured_ms` is kept).
    pub fn sizes(&self, from_ms: i64, to_ms: i64) -> Result<LibrarySizes> {
        // One read transaction: a decision between two statements can't make rejects exceed photos.
        let tx = self.conn.unchecked_transaction()?;
        let mut out = LibrarySizes::default();
        for id in tx.prepare("SELECT id FROM events WHERE hidden_at IS NULL")?.query_map([], |r| r.get(0))? {
            out.events.insert(EventId(id?), EventSize::default());
        }
        type Row = (EventId, u64, u64);
        let three = |r: &rusqlite::Row| -> rusqlite::Result<Row> {
            Ok((EventId(r.get(0)?), r.get::<_, i64>(1)? as u64, r.get::<_, i64>(2)? as u64))
        };
        let two =
            |r: &rusqlite::Row| -> rusqlite::Result<Row> { Ok((EventId(r.get(0)?), r.get::<_, i64>(1)? as u64, 0)) };
        let shot = params![from_ms, to_ms];
        let photos: Vec<Row> = tx.prepare(PHOTOS)?.query_map(shot, three)?.collect::<rusqlite::Result<_>>()?;
        let photo_rejects: Vec<Row> =
            tx.prepare(PHOTO_REJECTS)?.query_map([], two)?.collect::<rusqlite::Result<_>>()?;
        let dngs: Vec<Row> = tx.prepare(DNGS)?.query_map([], three)?.collect::<rusqlite::Result<_>>()?;
        let videos: Vec<Row> = tx.prepare(VIDEOS)?.query_map(shot, three)?.collect::<rusqlite::Result<_>>()?;
        let video_rejects: Vec<Row> =
            tx.prepare(VIDEO_REJECTS)?.query_map([], two)?.collect::<rusqlite::Result<_>>()?;
        tx.commit()?;

        for (event, bytes, recent) in photos {
            let Some(e) = out.events.get_mut(&event) else { continue };
            e.bytes += bytes;
            out.photos += bytes;
            out.recent += recent;
        }
        for (event, bytes, rejected) in dngs {
            let Some(e) = out.events.get_mut(&event) else { continue };
            e.bytes += bytes;
            e.rejects += rejected;
            out.photos += bytes - rejected;
            out.rejects += rejected;
        }
        for (event, bytes, recent) in videos {
            let Some(e) = out.events.get_mut(&event) else { continue };
            e.bytes += bytes;
            out.videos += bytes;
            out.recent += recent;
        }
        for (event, rejected, _) in photo_rejects {
            let Some(e) = out.events.get_mut(&event) else { continue };
            e.rejects += rejected;
            out.rejects += rejected;
            out.photos -= rejected;
        }
        for (event, rejected, _) in video_rejects {
            let Some(e) = out.events.get_mut(&event) else { continue };
            e.rejects += rejected;
            out.rejects += rejected;
            out.videos -= rejected;
        }
        Ok(out)
    }

    /// The DNGs whose size hasn't been read yet: the walk that finds them keeps only their names.
    pub fn unmeasured_dngs(&self) -> Result<Vec<PathBuf>> {
        let mut stmt = self.conn.prepare("SELECT path FROM dng_files WHERE size IS NULL ORDER BY path")?;
        let rows = stmt.query_map([], |r| Ok(PathBuf::from(r.get::<_, String>(0)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Keeps the sizes read of DNGs.
    pub fn set_dng_sizes(&self, sizes: &[(PathBuf, u64)]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for (path, size) in sizes {
            let path = crate::library::path_text(path)?;
            tx.execute("UPDATE dng_files SET size = ?2 WHERE path = ?1", params![path, *size as i64])?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::model::*;
    use crate::testutil::{add, day};
    use crate::{Change, VideoChange};

    fn clip(lib: &Library, event: EventId, name: &str, size: u64, ms: i64) -> VideoId {
        lib.add_video(&NewVideo {
            event,
            path: Path::new(r"D:\a\camera\Video").join(name),
            original_name: name.into(),
            captured: None,
            captured_ms: Some(ms),
            camera: None,
            lens: None,
            duration_ms: None,
            size,
            xxh64: 1,
            proxy: None,
            sidecar: None,
        })
        .unwrap()
    }

    /// `add` gives every photo 100 bytes.
    #[test]
    fn an_event_counts_its_files_and_what_its_rejects_take() {
        let lib = Library::open_in_memory().unwrap();
        let (fa, fb) = (Path::new(r"D:\a"), Path::new(r"D:\b"));
        let a = lib.create_event("Egrets", fa, day(), day()).unwrap();
        let b = lib.create_event("Kites", fb, day(), day()).unwrap();
        let empty = lib.create_event("Empty", Path::new(r"D:\c"), day(), day()).unwrap();
        let p: Vec<PhotoId> =
            (0..4).map(|i| add(&lib, a, fa, &format!("DSC{i}.ARW"), Some(1_000 + i * 1_000), None)).collect();
        add(&lib, b, fb, "DSC9.ARW", None, None);
        let v = clip(&lib, a, "C0001.MP4", 1_000, 3_500);
        clip(&lib, a, "C0002.MP4", 500, 9_000);

        let s = lib.sizes(2_000, 4_000).unwrap();
        assert_eq!(s.events[&a], EventSize { bytes: 1_900, rejects: 0 });
        assert_eq!(s.events[&b], EventSize { bytes: 100, rejects: 0 });
        assert_eq!(s.events[&empty], EventSize::default(), "an event with no photo takes nothing");
        assert_eq!((s.photos, s.videos, s.rejects), (500, 1_500, 0));
        assert_eq!(s.recent, 300 + 1_000, "shot between the two times; one without a time isn't");

        // Rejecting counts, and taking it back uncounts; a reject moved to _Rejects still counts.
        lib.decide(p[0], Change::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.decide(p[1], Change::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.decide(p[2], Change::Verdict(Verdict::Keep), Source::User).unwrap();
        lib.decide_video(v, VideoChange::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.conn.execute("UPDATE photos SET location = 'rejects' WHERE id = ?1", [p[0].0]).unwrap();
        let s = lib.sizes(0, 0).unwrap();
        assert_eq!(s.events[&a], EventSize { bytes: 1_900, rejects: 1_200 });
        assert_eq!((s.photos, s.videos, s.rejects, s.recent), (300, 500, 1_200, 0));
        lib.decide(p[1], Change::Verdict(Verdict::Undecided), Source::User).unwrap();
        assert_eq!(lib.sizes(0, 0).unwrap().events[&a].rejects, 1_100);

        // A DNG counts once its size is read, with its photo's verdict; a photo gone from disk doesn't.
        let dng = |n: &str| PathBuf::from(format!(r"D:\a\{n}.dng"));
        let found = |i: usize, n: &str| (p[i], dng(n), "2026-05-23T09:00:00Z".to_string());
        lib.set_event_dngs(a, &[found(0, "r"), found(2, "k")]).unwrap();
        assert_eq!(lib.sizes(0, 0).unwrap().events[&a].bytes, 1_900, "not measured yet");
        assert_eq!(lib.unmeasured_dngs().unwrap(), vec![dng("k"), dng("r")]);
        lib.set_dng_sizes(&[(dng("r"), 40), (dng("k"), 7)]).unwrap();
        assert_eq!(lib.unmeasured_dngs().unwrap(), Vec::<PathBuf>::new());
        let s = lib.sizes(0, 0).unwrap();
        assert_eq!(s.events[&a], EventSize { bytes: 1_947, rejects: 1_140 });
        assert_eq!((s.photos, s.videos, s.rejects), (407, 500, 1_140));
        lib.set_event_dngs(a, &[found(0, "r"), found(2, "k")]).unwrap();
        assert_eq!(lib.unmeasured_dngs().unwrap(), Vec::<PathBuf>::new(), "another walk keeps the size");

        // An event removed from Pickadee leaves the figures.
        lib.conn.execute("UPDATE events SET hidden_at = '2026-12-14T00:00:00Z' WHERE id = ?1", [b.0]).unwrap();
        let s = lib.sizes(0, 0).unwrap();
        assert!(!s.events.contains_key(&b));
        assert_eq!(s.photos, 307);
    }
}
