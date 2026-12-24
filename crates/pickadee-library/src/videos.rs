//! Clips in the catalog (video import design, §7). Registered by the import once every file of
//! the clip is verified in the library; found again by name, size and start time, as photos are.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::NaiveDateTime;
use rusqlite::{OptionalExtension, Row, params};

use crate::library::{DATE_TIME, path_text};
use crate::{EventId, Library, Location, NewVideo, Origin, Video, VideoId};

const VIDEO_COLUMNS: &str = "id, event_id, path, original_name, captured_ms, camera, duration_ms, size, xxh64, \
     proxy_path, sidecar_path, lens, origin, missing, thumb_path, location, captured";

fn video_row(r: &Row) -> rusqlite::Result<Video> {
    let hash: String = r.get(8)?;
    Ok(Video {
        id: VideoId(r.get(0)?),
        event: EventId(r.get(1)?),
        path: PathBuf::from(r.get::<_, String>(2)?),
        original_name: r.get(3)?,
        captured_ms: r.get(4)?,
        camera: r.get(5)?,
        duration_ms: r.get(6)?,
        size: r.get::<_, i64>(7)? as u64,
        xxh64: u64::from_str_radix(&hash, 16).unwrap_or(0),
        proxy: r.get::<_, Option<String>>(9)?.map(PathBuf::from),
        sidecar: r.get::<_, Option<String>>(10)?.map(PathBuf::from),
        lens: r.get(11)?,
        origin: Origin::parse(&r.get::<_, String>(12)?).unwrap_or(Origin::Imported),
        missing: r.get(13)?,
        thumb: r.get::<_, Option<String>>(14)?.map(PathBuf::from),
        location: Location::parse(&r.get::<_, String>(15)?).unwrap_or(Location::Event),
        captured: r.get::<_, Option<String>>(16)?.and_then(|s| NaiveDateTime::parse_from_str(&s, DATE_TIME).ok()),
    })
}

impl Library {
    /// The clips Pickadee imported (origin `imported`): their camera thumbnails are kept only in the
    /// thumbnail cache, copied there at import.
    pub fn imported_clips(&self) -> Result<Vec<VideoId>> {
        let mut stmt = self.conn.prepare("SELECT id FROM videos WHERE origin = 'imported' ORDER BY id")?;
        let rows = stmt.query_map([], |r| Ok(VideoId(r.get(0)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Registers a clip whose files are verified in the library.
    pub fn add_video(&self, v: &NewVideo) -> Result<VideoId> {
        self.insert_video(v, Origin::Imported, None)
    }

    /// Registers a clip found in an event folder, where it stays: never renamed or moved. No hash is
    /// taken of it (`xxh64` 0); `thumb` is the camera's thumbnail beside it.
    pub fn add_found_video(&self, v: &NewVideo, thumb: Option<&Path>) -> Result<VideoId> {
        self.insert_video(&NewVideo { xxh64: 0, ..v.clone() }, Origin::Found, thumb)
    }

    /// Registers several found clips in one transaction (a first read of a card-sized folder).
    pub fn add_found_videos(&self, list: &[(NewVideo, Option<PathBuf>)]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for (v, thumb) in list {
            self.insert_video(&NewVideo { xxh64: 0, ..v.clone() }, Origin::Found, thumb.as_deref())?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Takes over a clip a read of the folder registered as found while the import was still
    /// copying its other files: it becomes the import's own (origin `imported`, hash, proxy, sidecar),
    /// keeping its id and any decision made on it in the meantime.
    pub fn claim_video(&self, id: VideoId, v: &NewVideo) -> Result<()> {
        let opt = |p: &Option<PathBuf>| -> Result<Option<String>> {
            p.as_deref().map(|p| path_text(p).map(str::to_string)).transpose()
        };
        self.conn.execute(
            "UPDATE videos SET origin = 'imported', original_name = ?2, captured = ?3, captured_ms = ?4, camera = ?5,
                               lens = ?6, duration_ms = ?7, size = ?8, xxh64 = ?9, proxy_path = ?10,
                               sidecar_path = ?11, thumb_path = NULL, missing = 0 WHERE id = ?1",
            params![
                id.0,
                v.original_name,
                v.captured.map(|c| c.format(DATE_TIME).to_string()),
                v.captured_ms,
                v.camera,
                v.lens,
                v.duration_ms,
                v.size as i64,
                format!("{:016x}", v.xxh64),
                opt(&v.proxy)?,
                opt(&v.sidecar)?
            ],
        )?;
        Ok(())
    }

    fn insert_video(&self, v: &NewVideo, origin: Origin, thumb: Option<&Path>) -> Result<VideoId> {
        let opt = |p: &Option<PathBuf>| -> Result<Option<String>> {
            p.as_deref().map(|p| path_text(p).map(str::to_string)).transpose()
        };
        self.conn.execute(
            "INSERT INTO videos (event_id, path, original_name, captured, captured_ms, camera, lens, duration_ms,
                                 size, xxh64, proxy_path, sidecar_path, origin, thumb_path)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                v.event.0,
                path_text(&v.path)?,
                v.original_name,
                v.captured.map(|c| c.format(DATE_TIME).to_string()),
                v.captured_ms,
                v.camera,
                v.lens,
                v.duration_ms,
                v.size as i64,
                format!("{:016x}", v.xxh64),
                opt(&v.proxy)?,
                opt(&v.sidecar)?,
                origin.as_str(),
                thumb.map(|t| path_text(t).map(str::to_string)).transpose()?
            ],
        )?;
        Ok(VideoId(self.conn.last_insert_rowid()))
    }

    /// The clip already imported with this camera name, size and start time, if any. With no start
    /// time (a clip timed by its file, with no sidecar on the card), the clip most recently added
    /// with this name and size: a file's time is no clip's identity, and a clear that stopped after
    /// removing a sidecar leaves its clip timed by its file. The caller's content check stays the
    /// proof.
    pub fn find_video(&self, original_name: &str, size: u64, captured_ms: Option<i64>) -> Result<Option<VideoId>> {
        let Some(ms) = captured_ms else {
            return Ok(self
                .conn
                .query_row(
                    "SELECT id FROM videos WHERE original_name = ?1 AND size = ?2 ORDER BY missing, id DESC LIMIT 1",
                    params![original_name, size as i64],
                    |r| r.get(0),
                )
                .optional()?
                .map(VideoId));
        };
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM videos WHERE original_name = ?1 AND size = ?2 AND captured_ms = ?3 ORDER BY missing, id LIMIT 1",
                params![original_name, size as i64, ms],
                |r| r.get(0),
            )
            .optional()?
            .map(VideoId))
    }

    /// The clip registered at this library path, if any.
    pub fn video_by_path(&self, path: &Path) -> Result<Option<VideoId>> {
        Ok(self
            .conn
            .query_row("SELECT id FROM videos WHERE path = ?1", [path_text(path)?], |r| r.get(0))
            .optional()?
            .map(VideoId))
    }

    pub fn video(&self, id: VideoId) -> Result<Video> {
        self.conn
            .query_row(&format!("SELECT {VIDEO_COLUMNS} FROM videos WHERE id = ?1"), [id.0], video_row)
            .with_context(|| format!("video {} not found", id.0))
    }

    /// The event's clips in shooting order.
    pub fn videos(&self, event: EventId) -> Result<Vec<Video>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {VIDEO_COLUMNS} FROM videos WHERE event_id = ?1 ORDER BY captured_ms IS NULL, captured_ms, id"
        ))?;
        let rows = stmt.query_map([event.0], video_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The event's clips the Videos view shows: every one whose file is there, in shooting order.
    pub fn shown_videos(&self, event: EventId) -> Result<Vec<Video>> {
        Ok(self.videos(event)?.into_iter().filter(|v| !v.missing).collect())
    }

    /// Every clip of any event, missing or not, whose file has one of these sizes, by id.
    pub fn videos_of_sizes(&self, sizes: &HashSet<u64>) -> Result<Vec<Video>> {
        let mut stmt = self.conn.prepare(&format!("SELECT {VIDEO_COLUMNS} FROM videos WHERE size = ?1"))?;
        let mut out = Vec::new();
        for size in sizes {
            out.extend(stmt.query_map([*size as i64], video_row)?.collect::<rusqlite::Result<Vec<_>>>()?);
        }
        out.sort_by_key(|v| v.id);
        Ok(out)
    }

    /// The event's clips by path, with where each came from and whether it is missing: for the
    /// read of the folder.
    pub fn video_paths(&self, event: EventId) -> Result<HashMap<PathBuf, (VideoId, Origin, bool)>> {
        let mut stmt = self.conn.prepare("SELECT path, id, origin, missing FROM videos WHERE event_id = ?1")?;
        let rows = stmt
            .query_map([event.0], |r| {
                Ok((
                    PathBuf::from(r.get::<_, String>(0)?),
                    (
                        VideoId(r.get(1)?),
                        Origin::parse(&r.get::<_, String>(2)?).unwrap_or(Origin::Imported),
                        r.get::<_, bool>(3)?,
                    ),
                ))
            })?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(rows)
    }

    /// Every clip path in the catalog, in any event, lower-cased: a path is registered once.
    pub fn all_video_paths(&self) -> Result<HashSet<String>> {
        let mut stmt = self.conn.prepare("SELECT path FROM videos")?;
        let rows = stmt
            .query_map([], |r| Ok(r.get::<_, String>(0)?.to_lowercase()))?
            .collect::<rusqlite::Result<HashSet<_>>>()?;
        Ok(rows)
    }

    /// Gives the clips of `from` that lie inside `folder` to another event in the catalog only (a
    /// subfolder of a found event made an event of its own), as `move_photos` does photos: they
    /// keep their id, path and decisions; nothing on disk moves. How many moved.
    pub fn move_videos(&self, from: EventId, to: EventId, folder: &Path) -> Result<usize> {
        let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
        let prefix = format!("{}\\", norm(folder));
        let inside: Vec<VideoId> =
            self.videos(from)?.into_iter().filter(|v| norm(&v.path).starts_with(&prefix)).map(|v| v.id).collect();
        let tx = self.nested()?;
        for id in &inside {
            tx.execute("UPDATE videos SET event_id = ?2 WHERE id = ?1", params![id.0, to.0])?;
        }
        tx.commit()?;
        Ok(inside.len())
    }

    /// A clip found at another path (the user moved it by hand, e.g. back out of `_Rejects\Video`):
    /// the row keeps its id and decisions. Its proxy and sidecar follow when given.
    pub fn relocate_video(
        &self,
        id: VideoId,
        path: &Path,
        location: Location,
        proxy: Option<&Path>,
        sidecar: Option<&Path>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE videos SET path = ?2, location = ?3, proxy_path = COALESCE(?4, proxy_path),
                               sidecar_path = COALESCE(?5, sidecar_path), missing = 0 WHERE id = ?1",
            params![
                id.0,
                path_text(path)?,
                location.as_str(),
                proxy.map(path_text).transpose()?,
                sidecar.map(path_text).transpose()?
            ],
        )?;
        Ok(())
    }

    pub fn set_video_missing(&self, id: VideoId, missing: bool) -> Result<()> {
        self.conn.execute("UPDATE videos SET missing = ?2 WHERE id = ?1", params![id.0, missing])?;
        Ok(())
    }

    /// The duration the page read from the file, for a clip whose sidecar gave none; a known
    /// duration stays. Whether it was set.
    pub fn set_video_duration(&self, id: VideoId, ms: i64) -> Result<bool> {
        let n = self
            .conn
            .execute("UPDATE videos SET duration_ms = ?2 WHERE id = ?1 AND duration_ms IS NULL", params![id.0, ms])?;
        Ok(n > 0)
    }

    /// How many clips the event has (those whose file is there).
    pub fn video_count(&self, event: EventId) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM videos WHERE event_id = ?1 AND missing = 0",
            [event.0],
            |r| r.get(0),
        )?;
        Ok(n as usize)
    }

    /// How many clips each event has (events without any are left out).
    pub fn video_counts(&self) -> Result<HashMap<EventId, usize>> {
        let mut stmt = self.conn.prepare("SELECT event_id, COUNT(*) FROM videos WHERE missing = 0 GROUP BY event_id")?;
        let rows = stmt
            .query_map([], |r| Ok((EventId(r.get(0)?), r.get::<_, i64>(1)? as usize)))?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(rows)
    }

    /// The folders holding the event's clips, each once: one `Video` folder, or several when more
    /// than one device has videos.
    pub fn video_folders(&self, event: EventId) -> Result<Vec<PathBuf>> {
        let mut out: Vec<PathBuf> = Vec::new();
        for dir in self.videos(event)?.iter().filter_map(|v| v.path.parent()) {
            if !out.iter().any(|d| d == dir) {
                out.push(dir.to_path_buf());
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Location, Origin};
    use chrono::NaiveDate;
    use std::path::Path;

    fn clip(event: EventId, dir: &Path, name: &str, ms: i64) -> NewVideo {
        NewVideo {
            event,
            path: dir.join(format!("2026-11-26_090424_{name}")),
            original_name: name.into(),
            captured: NaiveDate::from_ymd_opt(2026, 11, 26).unwrap().and_hms_opt(9, 4, 24),
            captured_ms: Some(ms),
            camera: Some("ILCE-6700".into()),
            lens: Some("FE 400-800mm F6.3-8 G OSS".into()),
            duration_ms: Some(9120),
            size: 201_476_000,
            xxh64: 0xabc,
            proxy: Some(dir.join("Proxy").join(format!("2026-11-26_090424_{name}"))),
            sidecar: None,
        }
    }

    #[test]
    fn a_clip_is_registered_found_again_and_listed() {
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
        let event = lib.create_event("Bay", Path::new(r"\\nas\events\2026-11-26_Bay"), d, d).unwrap();
        let dir = Path::new(r"\\nas\events\2026-11-26_Bay\camera\Video");
        let a = lib.add_video(&clip(event, dir, "C0398.MP4", 2_000)).unwrap();
        let b = lib.add_video(&clip(event, dir, "C0397.MP4", 1_000)).unwrap();

        assert_eq!(lib.find_video("C0397.MP4", 201_476_000, Some(1_000)).unwrap(), Some(b));
        assert_eq!(lib.find_video("C0397.MP4", 201_476_000, Some(1_001)).unwrap(), None, "another start");
        assert_eq!(lib.find_video("C0397.MP4", 201_476_000, None).unwrap(), Some(b), "no start: name and size");
        assert_eq!(lib.find_video("C0397.MP4", 201_476_001, None).unwrap(), None, "another size");
        assert_eq!(lib.find_video("C0399.MP4", 201_476_000, None).unwrap(), None, "another name");
        let v = lib.video(a).unwrap();
        assert_eq!((v.xxh64, v.duration_ms, v.camera.as_deref()), (0xabc, Some(9120), Some("ILCE-6700")));
        assert_eq!(v.proxy, Some(dir.join("Proxy").join("2026-11-26_090424_C0398.MP4")));
        assert_eq!(v.sidecar, None);
        let order: Vec<VideoId> = lib.videos(event).unwrap().iter().map(|v| v.id).collect();
        assert_eq!(order, vec![b, a], "shooting order");
        assert_eq!(lib.video_counts().unwrap().get(&event), Some(&2));
        assert_eq!(lib.video_count(event).unwrap(), 2);
        let other = lib.create_event("Cove", Path::new(r"D:\f"), d, d).unwrap();
        assert_eq!(lib.video_count(other).unwrap(), 0, "an event with no clips");
        assert_eq!(lib.video_folders(event).unwrap(), vec![dir.to_path_buf()]);
        assert_eq!(lib.video_by_path(&dir.join("2026-11-26_090424_C0397.MP4")).unwrap(), Some(b));
        assert_eq!(lib.video_by_path(&dir.join("2026-11-26_090424_C0399.MP4")).unwrap(), None);
    }

    #[test]
    fn without_a_start_the_latest_clip_of_that_name_and_size_is_found() {
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
        let event = lib.create_event("Bay", Path::new(r"D:\e"), d, d).unwrap();
        // Two cards' C0001, of one size, in two device folders.
        let _old = lib.add_video(&clip(event, Path::new(r"D:\e\camera\Video"), "C0001.MP4", 1)).unwrap();
        let new = lib.add_video(&clip(event, Path::new(r"D:\e\gopro\Video"), "C0001.MP4", 2)).unwrap();
        assert_eq!(lib.find_video("C0001.MP4", 201_476_000, None).unwrap(), Some(new));
    }

    #[test]
    fn clips_of_two_devices_give_two_video_folders_once_each() {
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
        let event = lib.create_event("Bay", Path::new(r"D:\e"), d, d).unwrap();
        let cam = Path::new(r"D:\e\camera\Video");
        let gopro = Path::new(r"D:\e\gopro\Video");
        lib.add_video(&clip(event, cam, "C1.MP4", 1)).unwrap();
        lib.add_video(&clip(event, gopro, "GX1.MP4", 2)).unwrap();
        lib.add_video(&clip(event, cam, "C2.MP4", 3)).unwrap();
        assert_eq!(lib.video_folders(event).unwrap(), vec![cam.to_path_buf(), gopro.to_path_buf()]);
    }

    #[test]
    fn photos_never_see_a_video() {
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
        let event = lib.create_event("Bay", Path::new(r"D:\e"), d, d).unwrap();
        lib.add_video(&clip(event, Path::new(r"D:\e\camera\Video"), "C0397.MP4", 1)).unwrap();
        assert!(lib.photos(event).unwrap().is_empty());
        assert_eq!(lib.find_photo("C0397.MP4", 201_476_000, Some(1)).unwrap(), None);
    }

    #[test]
    fn a_found_clip_is_registered_with_its_thumbnail_and_no_hash() {
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
        let event = lib.create_event("Bay", Path::new(r"\\nas\events\2026-11-24_Bay"), d, d).unwrap();
        let dir = Path::new(r"\\nas\events\2026-11-24_Bay\camera\CLIP");
        let mut c = clip(event, dir, "C0412.MP4", 5);
        c.path = dir.join("C0412.MP4");
        c.proxy = Some(dir.parent().unwrap().join("SUB").join("C0412S03.MP4"));
        let thumb = dir.parent().unwrap().join("THMBNL").join("C0412T01.JPG");
        let id = lib.add_found_video(&c, Some(&thumb)).unwrap();
        let v = lib.video(id).unwrap();
        assert_eq!((v.origin, v.missing, v.location), (Origin::Found, false, Location::Event));
        assert_eq!(v.thumb, Some(thumb));
        assert_eq!(v.lens.as_deref(), Some("FE 400-800mm F6.3-8 G OSS"));
        assert_eq!(v.xxh64, 0, "no hash is taken of a found clip");
        assert_eq!(v.captured, NaiveDate::from_ymd_opt(2026, 11, 26).unwrap().and_hms_opt(9, 4, 24), "the camera's wall time");
        let paths = lib.video_paths(event).unwrap();
        assert_eq!(paths.get(&dir.join("C0412.MP4")), Some(&(id, Origin::Found, false)));
    }

    #[test]
    fn clips_inside_a_folder_move_to_another_event_and_a_moved_clip_keeps_its_row() {
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
        let year = lib.create_event("Year", Path::new(r"D:\y"), d, d).unwrap();
        let trip = lib.create_event("Trip", Path::new(r"D:\y\trip"), d, d).unwrap();
        let a = lib.add_video(&clip(year, Path::new(r"D:\y\trip\camera\Video"), "C1.MP4", 1)).unwrap();
        let b = lib.add_video(&clip(year, Path::new(r"D:\y\trip2\camera\Video"), "C2.MP4", 2)).unwrap();
        assert_eq!(lib.move_videos(year, trip, Path::new(r"d:\Y\TRIP")).unwrap(), 1);
        assert_eq!((lib.video(a).unwrap().event, lib.video(b).unwrap().event), (trip, year));
        assert!(lib.all_video_paths().unwrap().contains(&lib.video(b).unwrap().path.to_string_lossy().to_lowercase()));
        let to = Path::new(r"D:\y\trip\gopro\Video\x.MP4");
        lib.relocate_video(a, to, Location::Rejects, Some(Path::new(r"D:\p.MP4")), None).unwrap();
        let v = lib.video(a).unwrap();
        assert_eq!((v.path.as_path(), v.location, v.proxy.as_deref()), (to, Location::Rejects, Some(Path::new(r"D:\p.MP4"))));
    }

    #[test]
    fn a_missing_clip_leaves_the_counts_and_comes_back() {
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
        let event = lib.create_event("Bay", Path::new(r"D:\e"), d, d).unwrap();
        let a = lib.add_video(&clip(event, Path::new(r"D:\e\camera\Video"), "C1.MP4", 1)).unwrap();
        lib.add_video(&clip(event, Path::new(r"D:\e\camera\Video"), "C2.MP4", 2)).unwrap();
        lib.set_video_missing(a, true).unwrap();
        assert_eq!(lib.video_count(event).unwrap(), 1);
        assert_eq!(lib.video_counts().unwrap().get(&event), Some(&1));
        assert_eq!(lib.shown_videos(event).unwrap().len(), 1);
        assert_eq!(lib.videos(event).unwrap().len(), 2, "every row, for the card clear");
        lib.set_video_missing(a, false).unwrap();
        assert_eq!(lib.video_count(event).unwrap(), 2);
    }

    #[test]
    fn a_duration_is_set_once() {
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
        let event = lib.create_event("Bay", Path::new(r"D:\e"), d, d).unwrap();
        let mut c = clip(event, Path::new(r"D:\e\gopro\Video"), "GX1.MP4", 1);
        c.duration_ms = None;
        let id = lib.add_video(&c).unwrap();
        assert!(lib.set_video_duration(id, 12_340).unwrap());
        assert!(!lib.set_video_duration(id, 99).unwrap(), "a known duration stays");
        assert_eq!(lib.video(id).unwrap().duration_ms, Some(12_340));
    }}
