//! The catalog: one SQLite file on this computer (spec §5.2, §7.1).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::{Local, NaiveDate, NaiveDateTime};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};

use crate::bursts::{Frame, follows, frame_number, group};
use crate::model::*;
use crate::schema;

pub(crate) const DATE: &str = "%Y-%m-%d";
pub(crate) const DATE_TIME: &str = "%Y-%m-%dT%H:%M:%S%.3f";
const PHOTO_COLUMNS: &str = "id, event_id, path, original_name, captured, captured_ms, camera, focal_mm, iso, size, xxh64, af_x, af_y, location, burst_id, lens, exposure, f_number, orientation";
/// What an event's counts sum, over `photos p JOIN decisions d` (`counts_row` reads them).
pub(crate) const COUNT_COLUMNS: &str = "COUNT(*),
     COALESCE(SUM(d.verdict <> 'undecided'), 0),
     COALESCE(SUM(d.verdict = 'keep'), 0),
     COALESCE(SUM(d.verdict = 'keep' AND d.stars = 5), 0),
     COALESCE(SUM(d.verdict = 'reject' AND p.location = 'event'), 0),
     COALESCE(SUM(p.location = 'rejects'), 0)";
/// An event's bursts with their photos (`Library::bursts`): the event's bursts by `bursts_by_event`,
/// each one's photos by `photos_by_burst`.
pub(crate) const BURSTS: &str = "SELECT b.id, b.position, p.id FROM bursts b JOIN photos p ON p.burst_id = b.id
     WHERE b.event_id = ?1 AND p.missing = 0 ORDER BY b.position, p.captured_ms IS NULL, p.captured_ms, p.id";

/// The photo columns with a table's name before each (`p.id, p.event_id, …`), in `photo_row`'s
/// order, for a join.
pub(crate) fn photo_columns_of(table: &str) -> String {
    PHOTO_COLUMNS.split(", ").map(|c| format!("{table}.{c}")).collect::<Vec<_>>().join(", ")
}

/// How many columns `photo_row` reads: a join's next columns start there.
pub(crate) fn photo_column_count() -> usize {
    PHOTO_COLUMNS.split(", ").count()
}
const CHECKPOINT_COLUMNS: &str = "event_id, step, photo_id, filter, zoom, compare_pin";
const EVENT_COLUMNS: &str =
    "id, name, folder, first_day, last_day, region, origin, writes, analyse, read_at, missing_at, hidden_at";
/// The tables whose `event_id` refers to `events(id)` (see `schema.rs`), emptied before the
/// event itself goes (`root::drop_event`). `photos` and `videos` refer to it too.
pub(crate) const EVENT_TABLES: &[&str] =
    &["checkpoints", "event_steps", "open_tabs", "bursts", "cull_stats", "relinks", "folder_moves"];

pub struct Library {
    pub(crate) conn: Connection,
}

/// A transaction, or a part of the one that is open already (`Library::in_one`): a savepoint is either.
/// Dropped before `commit`, what was written since it began is taken back.
pub(crate) struct Nested<'a> {
    conn: &'a Connection,
    done: bool,
}

impl Nested<'_> {
    pub(crate) fn commit(mut self) -> Result<()> {
        self.conn.execute_batch("RELEASE nested")?;
        self.done = true;
        Ok(())
    }
}

impl std::ops::Deref for Nested<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Drop for Nested<'_> {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.conn.execute_batch("ROLLBACK TO nested; RELEASE nested");
        }
    }
}

pub(crate) fn now() -> String {
    Local::now().to_rfc3339()
}

pub(crate) fn path_text(path: &Path) -> Result<&str> {
    path.to_str().with_context(|| format!("{} is not valid Unicode", path.display()))
}

/// What a finished Cull said about the piles (Cull two piles §6), one row per Done.
/// `frames`, `rescued` and `demoted` are snapshots of the whole event when Cull was done (read the
/// latest row); `looked` counts the photos shown in that Cull session (sum it across rows).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CullStats {
    /// The event's photos at that moment.
    pub frames: u32,
    /// Distinct photos shown on Cull in that session.
    pub looked: u32,
    /// Kept by the user's own key while the engine had them in the Reject pile (snapshot).
    pub rescued: u32,
    /// Rejected by the user's own key while the engine had them in the Keep pile (snapshot).
    pub demoted: u32,
}

/// What the stepper and the event cards count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventCounts {
    pub photos: usize,
    pub decided: usize,
    pub keepers: usize,
    pub five_star: usize,
    /// Rejected and still in the event folder: waiting for step 4.
    pub rejects_marked: usize,
    /// Already in `_Rejects`.
    pub rejects_moved: usize,
}

impl Library {
    /// Opens (or creates) the catalog file and brings its schema up to date.
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("opening the catalog {}", path.display()))?;
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    /// The catalog's schema version (`PRAGMA user_version`).
    pub fn catalog_version(&self) -> Result<usize> {
        Ok(self.conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? as usize)
    }

    /// The database itself, for a program that reads the catalog in its own way (Pickadee Training,
    /// through `open_reader`). Pickadee's own code goes through this crate.
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// A read-only connection to the catalog at `path` (fast-events stage A §5.1): the screens'
    /// reads and the image routes use it, so they never wait on a write to the main connection.
    /// WAL lets it read while that one writes. It doesn't migrate: open the main connection first
    /// (it brings the schema up to date and makes the WAL files a read-only one can't make).
    pub fn open_reader(path: &Path) -> Result<Self> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path, flags)
            .with_context(|| format!("opening the catalog {} to read", path.display()))?;
        conn.pragma_update(None, "query_only", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self { conn })
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        schema::migrate(&conn)?;
        Ok(Self { conn })
    }

    pub(crate) fn nested(&self) -> Result<Nested<'_>> {
        self.conn.execute_batch("SAVEPOINT nested")?;
        Ok(Nested { conn: &self.conn, done: false })
    }

    /// What `work` writes is one transaction: all of it, or nothing when it fails or the app stops on the
    /// way. For the writes that say so (`nested`): the others open a transaction of their own, which fails
    /// in here.
    pub fn in_one<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let tx = self.nested()?;
        let out = work()?;
        tx.commit()?;
        Ok(out)
    }

    /// How many rows this connection has written since it was opened. The same number as before
    /// means nothing was written through it meanwhile: something worked out from the catalog
    /// then still holds, when this is the one connection that writes (the app's main one).
    pub fn changes(&self) -> u64 {
        self.conn.total_changes()
    }

    /// Moves whenever another connection has written to the catalog: the same number as before means
    /// what was read through this connection still holds. Only comparable with this connection's own.
    pub fn data_version(&self) -> Result<i64> {
        Ok(self.conn.pragma_query_value(None, "data_version", |r| r.get(0))?)
    }

    /// The events with a photo whose file is there, from the index alone (`photos_in_events`).
    pub fn events_with_photos(&self) -> Result<std::collections::HashSet<EventId>> {
        let mut stmt = self.conn.prepare("SELECT DISTINCT event_id FROM photos WHERE missing = 0")?;
        let rows = stmt.query_map([], |r| Ok(EventId(r.get(0)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// The catalog's own notes (`catalog_info`) whose key starts with `prefix`, by key.
    pub fn notes(&self, prefix: &str) -> Result<std::collections::HashMap<String, String>> {
        let mut stmt = self.conn.prepare("SELECT key, value FROM catalog_info WHERE substr(key, 1, length(?1)) = ?1")?;
        let rows = stmt.query_map([prefix], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Writes one of the catalog's own notes, over the one it had under `key`.
    pub fn set_note(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO catalog_info (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    pub fn create_event(
        &self,
        name: &str,
        folder: &Path,
        first_day: NaiveDate,
        last_day: NaiveDate,
    ) -> Result<EventId> {
        self.conn.execute(
            "INSERT INTO events (name, folder, first_day, last_day, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                name,
                path_text(folder)?,
                first_day.format(DATE).to_string(),
                last_day.format(DATE).to_string(),
                now()
            ],
        )?;
        Ok(EventId(self.conn.last_insert_rowid()))
    }

    pub fn event(&self, id: EventId) -> Result<Event> {
        self.conn
            .query_row(&format!("SELECT {EVENT_COLUMNS} FROM events WHERE id = ?1"), [id.0], event_row)
            .with_context(|| format!("event {} not found", id.0))
    }

    /// Whether the catalog has any event (the first run's question, plan
    /// shell-a): one row looked at, none loaded.
    pub fn has_events(&self) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM events)", [], |r| r.get(0))?)
    }

    /// How many events the catalog holds, missing ones included (the sidebar's count,
    /// plan shell-a): counted, none loaded.
    pub fn event_count(&self) -> Result<usize> {
        let n: i64 = self.conn.query_row("SELECT COUNT(*) FROM events WHERE hidden_at IS NULL", [], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// When an event's photos were last read (`read_at`), the newest over every event, as stored;
    /// None before any read. Times are compared as instants, whatever their offsets.
    pub fn last_read(&self) -> Result<Option<String>> {
        let mut stmt = self.conn.prepare("SELECT read_at FROM events WHERE read_at IS NOT NULL")?;
        let times = stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(times
            .into_iter()
            .filter_map(|t| chrono::DateTime::parse_from_rfc3339(&t).ok().map(|at| (at, t)))
            .max_by_key(|(at, _)| *at)
            .map(|(_, t)| t))
    }

    /// All events, most recent first.
    /// The events that show (not removed from Pickadee), newest first: every list the user sees.
    pub fn shown_events(&self) -> Result<Vec<Event>> {
        Ok(self.events()?.into_iter().filter(|e| e.hidden_at.is_none()).collect())
    }

    /// The events the user removed from Pickadee, the latest removed first (Settings brings them back).
    pub fn hidden_events(&self) -> Result<Vec<Event>> {
        let mut hidden: Vec<Event> = self.events()?.into_iter().filter(|e| e.hidden_at.is_some()).collect();
        hidden.sort_by(|a, b| b.hidden_at.cmp(&a.hidden_at).then(b.id.cmp(&a.id)));
        Ok(hidden)
    }

    /// Removes the event from Pickadee: it leaves every list and its open tab closes. Only the catalog
    /// changes, and only these two rows: its photos, decisions, analysis and checkpoint stay,
    /// and nothing on disk is touched. `show_event` brings it back as it was.
    pub fn hide_event(&self, event: EventId) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let n =
            tx.execute("UPDATE events SET hidden_at = COALESCE(hidden_at, ?2) WHERE id = ?1", params![event.0, now()])?;
        if n != 1 {
            bail!("event {} not found", event.0);
        }
        tx.execute("DELETE FROM open_tabs WHERE event_id = ?1", [event.0])?;
        tx.commit()?;
        Ok(())
    }

    /// Brings a removed event back into every list.
    pub fn show_event(&self, event: EventId) -> Result<()> {
        self.update_event(event, "UPDATE events SET hidden_at = ?2 WHERE id = ?1", None::<String>)
    }

    pub fn events(&self) -> Result<Vec<Event>> {
        let mut stmt =
            self.conn.prepare(&format!("SELECT {EVENT_COLUMNS} FROM events ORDER BY first_day DESC, id DESC"))?;
        let rows = stmt.query_map([], event_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Sets the countries of the event (None: back to guessing from the name). Codes are stored
    /// upper case, sorted, without repeats.
    pub fn set_event_region(&self, id: EventId, codes: Option<&[String]>) -> Result<()> {
        let text = codes.map(|c| {
            let mut c: Vec<String> =
                c.iter().map(|x| x.trim().to_ascii_uppercase()).filter(|x| !x.is_empty()).collect();
            c.sort();
            c.dedup();
            c.join(",")
        });
        let n = self.conn.execute("UPDATE events SET region = ?2 WHERE id = ?1", params![id.0, text])?;
        if n != 1 {
            bail!("event {} not found", id.0);
        }
        Ok(())
    }

    /// The most recent event whose days include `day` and that a card's photos may go into: not a
    /// found event that is read only (plan nas-events), nor one whose folder is gone.
    pub fn event_for_day(&self, day: NaiveDate) -> Result<Option<EventId>> {
        let d = day.format(DATE).to_string();
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM events WHERE first_day <= ?1 AND last_day >= ?1
                     AND writes = 1 AND missing_at IS NULL AND hidden_at IS NULL
                 ORDER BY id DESC LIMIT 1",
                [d],
                |r| r.get(0),
            )
            .optional()?
            .map(EventId))
    }

    /// Every event `event_for_day` chooses from, most recent first: two people's cards of the same
    /// day can be two events.
    pub fn events_for_day(&self, day: NaiveDate) -> Result<Vec<EventId>> {
        let d = day.format(DATE).to_string();
        let mut stmt = self.conn.prepare(
            "SELECT id FROM events WHERE first_day <= ?1 AND last_day >= ?1
                 AND writes = 1 AND missing_at IS NULL AND hidden_at IS NULL
             ORDER BY id DESC",
        )?;
        let rows = stmt.query_map([d], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
        Ok(rows.into_iter().map(EventId).collect())
    }

    /// The camera models the event's photos were shot with, sorted; none for an event without
    /// photos or whose photos don't say.
    pub fn event_cameras(&self, event: EventId) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT camera FROM photos WHERE event_id = ?1 AND camera IS NOT NULL AND camera <> ''
             ORDER BY camera",
        )?;
        let rows = stmt.query_map([event.0], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    /// A folder Pickadee didn't create, found on the NAS (plan nas-events): read only and not analysed
    /// until the user says so.
    pub fn create_found_event(
        &self,
        folder: &Path,
        name: &str,
        first_day: NaiveDate,
        last_day: NaiveDate,
    ) -> Result<EventId> {
        self.conn.execute(
            "INSERT INTO events (name, folder, first_day, last_day, created_at, origin, writes, analyse)
             VALUES (?1, ?2, ?3, ?4, ?5, 'found', 0, 0)",
            params![
                name,
                path_text(folder)?,
                first_day.format(DATE).to_string(),
                last_day.format(DATE).to_string(),
                now()
            ],
        )?;
        Ok(EventId(self.conn.last_insert_rowid()))
    }

    /// Switches Pickadee's writing into the event's folder on or off: sidecars, and moves into
    /// `_Rejects`. Sidecars that waited meanwhile are written once it is on.
    pub fn set_event_writes(&self, event: EventId, on: bool) -> Result<()> {
        self.update_event(event, "UPDATE events SET writes = ?2 WHERE id = ?1", on)
    }

    /// Whether the engine analyses the event's photos.
    pub fn set_event_analyse(&self, event: EventId, on: bool) -> Result<()> {
        self.update_event(event, "UPDATE events SET analyse = ?2 WHERE id = ?1", on)
    }

    /// The event's photos were read just now.
    pub fn mark_event_read(&self, event: EventId) -> Result<()> {
        self.update_event(event, "UPDATE events SET read_at = ?2 WHERE id = ?1", now())
    }

    /// The event's folder is gone from the NAS (it keeps the time it was first seen gone), or back.
    pub fn set_event_missing(&self, event: EventId, missing: bool) -> Result<()> {
        let at = missing.then(now);
        self.update_event(event, "UPDATE events SET missing_at = CASE WHEN ?2 IS NULL THEN NULL ELSE COALESCE(missing_at, ?2) END WHERE id = ?1", at)
    }

    /// A found event's name from its folder again, unless the user named it, and its days when `day` is given (not read yet).
    pub fn set_found_event_name(&self, event: EventId, name: &str, day: Option<NaiveDate>) -> Result<()> {
        self.update_event(
            event,
            "UPDATE events SET name = CASE named WHEN 0 THEN ?2 ELSE name END WHERE id = ?1 AND origin = 'found'",
            name,
        )?;
        if let Some(d) = day {
            let d = d.format(DATE).to_string();
            self.update_event(event, "UPDATE events SET first_day = ?2, last_day = ?2 WHERE id = ?1", d)?;
        }
        Ok(())
    }

    fn update_event(&self, event: EventId, sql: &str, value: impl rusqlite::ToSql) -> Result<()> {
        let n = self.conn.execute(sql, params![event.0, value])?;
        if n != 1 {
            bail!("event {} not found", event.0);
        }
        Ok(())
    }

    /// Every photo the catalog has for the event, missing ones too, by path: what a re-read of a
    /// found event compares the folder against.
    pub fn found_photo_paths(&self, event: EventId) -> Result<HashMap<PathBuf, (PhotoId, bool)>> {
        let mut stmt = self.conn.prepare("SELECT path, id, missing FROM photos WHERE event_id = ?1")?;
        let rows = stmt
            .query_map([event.0], |r| Ok((PathBuf::from(r.get::<_, String>(0)?), (PhotoId(r.get(1)?), r.get(2)?))))?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(rows)
    }

    /// Gives photos to another event in the catalog only (a subfolder of a found event made an event
    /// of its own): they keep their id, path, decision and engine results; nothing on disk moves.
    /// Their bursts are cleared: the caller regroups both events.
    pub fn move_photos(&self, photos: &[PhotoId], to: EventId) -> Result<()> {
        let tx = self.nested()?;
        for p in photos {
            tx.execute("UPDATE photos SET event_id = ?2, burst_id = NULL WHERE id = ?1", params![p.0, to.0])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Registers a photo found in a found event's folder (plan nas-events). It has no hash (reading
    /// the NAS's raws whole would take hours), sits in `location`, and starts at `start`, read
    /// from a sidecar already beside it: logged with source `found` and not marked for writing,
    /// so nothing is written back.
    pub fn add_found_photo(&self, p: &NewPhoto, location: Location, start: Option<&Decision>) -> Result<PhotoId> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO photos (event_id, path, original_name, captured, captured_ms, camera, lens, focal_mm, iso,
                                 exposure, f_number, size, xxh64, af_x, af_y, orientation, location)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, '', ?13, ?14, ?15, ?16)",
            params![
                p.event.0,
                path_text(&p.path)?,
                p.original_name,
                p.captured.map(|c| c.format(DATE_TIME).to_string()),
                p.captured_ms,
                p.camera,
                p.lens,
                p.focal_mm,
                p.iso,
                p.exposure,
                p.f_number,
                p.size as i64,
                p.af.map(|a| a.0),
                p.af.map(|a| a.1),
                p.orientation,
                location.as_str()
            ],
        )?;
        let id = PhotoId(tx.last_insert_rowid());
        tx.execute("INSERT INTO decisions (photo_id, updated_at) VALUES (?1, ?2)", params![id.0, now()])?;
        if let Some(start) = start {
            crate::decisions::write_decision(&tx, id, &Decision::default(), start, Source::Found, false, None)?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Marks a photo whose file is gone (hidden from the event's screens), or back.
    pub fn set_photo_missing(&self, photo: PhotoId, missing: bool) -> Result<()> {
        let n = self.conn.execute("UPDATE photos SET missing = ?2 WHERE id = ?1", params![photo.0, missing])?;
        if n != 1 {
            bail!("photo {} not found", photo.0);
        }
        Ok(())
    }

    /// A photo whose file the user moved inside the event's folder (a renamed subfolder, seen by a
    /// rescan): its new path and location, and its file is there. Its id, decision, engine results
    /// and burst stay.
    pub fn relocate_photo(&self, photo: PhotoId, path: &Path, location: Location) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE photos SET path = ?2, location = ?3, missing = 0 WHERE id = ?1",
            params![photo.0, path_text(path)?, location.as_str()],
        )?;
        if n != 1 {
            bail!("photo {} not found", photo.0);
        }
        Ok(())
    }

    /// Sets the event's first and last day from its photos' shoot days (04:00 to 03:59, spec §3).
    /// Nothing changes while no photo has a capture time.
    pub fn update_event_days(&self, event: EventId) -> Result<()> {
        self.conn.execute(
            "UPDATE events SET first_day = r.first, last_day = r.last
             FROM (SELECT MIN(date(captured, '-4 hours')) AS first, MAX(date(captured, '-4 hours')) AS last
                   FROM photos WHERE event_id = ?1 AND missing = 0 AND captured IS NOT NULL) AS r
             WHERE events.id = ?1 AND r.first IS NOT NULL",
            [event.0],
        )?;
        Ok(())
    }

    /// Registers a photo, undecided.
    pub fn add_photo(&self, p: &NewPhoto) -> Result<PhotoId> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO photos (event_id, path, original_name, captured, captured_ms, camera, lens, focal_mm, iso,
                                 exposure, f_number, size, xxh64, af_x, af_y, orientation)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                p.event.0,
                path_text(&p.path)?,
                p.original_name,
                p.captured.map(|c| c.format(DATE_TIME).to_string()),
                p.captured_ms,
                p.camera,
                p.lens,
                p.focal_mm,
                p.iso,
                p.exposure,
                p.f_number,
                p.size as i64,
                format!("{:016x}", p.xxh64),
                p.af.map(|a| a.0),
                p.af.map(|a| a.1),
                p.orientation
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute("INSERT INTO decisions (photo_id, updated_at) VALUES (?1, ?2)", params![id, now()])?;
        tx.commit()?;
        Ok(PhotoId(id))
    }

    /// Remembers that the photo's file can't be read and why, as this version of the app (`app`)
    /// found it. A photo that is gone is left alone.
    pub fn set_unreadable(&self, photo: PhotoId, reason: &str, app: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO unreadable (photo_id, reason, app) SELECT id, ?2, ?3 FROM photos WHERE id = ?1
             ON CONFLICT (photo_id) DO UPDATE SET reason = excluded.reason, app = excluded.app",
            rusqlite::params![photo.0, reason, app],
        )?;
        Ok(())
    }

    /// The event's photos this version of the app found it can't read, each with why.
    pub fn unreadable(&self, event: EventId, app: &str) -> Result<Vec<(PhotoId, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT u.photo_id, u.reason FROM unreadable u JOIN photos p ON p.id = u.photo_id
             WHERE p.event_id = ?1 AND u.app = ?2 ORDER BY u.photo_id",
        )?;
        let rows = stmt.query_map(rusqlite::params![event.0, app], |r| Ok((PhotoId(r.get(0)?), r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn photo(&self, id: PhotoId) -> Result<Photo> {
        self.conn
            .query_row(&format!("SELECT {PHOTO_COLUMNS} FROM photos WHERE id = ?1"), [id.0], photo_row)
            .with_context(|| format!("photo {} not found", id.0))
    }

    /// The event's photos in capture order; photos without a capture time come last.
    pub fn photos(&self, event: EventId) -> Result<Vec<Photo>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {PHOTO_COLUMNS} FROM photos WHERE event_id = ?1 AND missing = 0 ORDER BY captured_ms IS NULL, captured_ms, id"
        ))?;
        let rows = stmt.query_map([event.0], photo_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Every photo's event, by their ids: where the index of local copies puts each picture.
    pub fn photo_events(&self) -> Result<std::collections::HashMap<i64, i64>> {
        let mut stmt = self.conn.prepare("SELECT id, event_id FROM photos")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn save_checkpoint(&self, cp: &Checkpoint) -> Result<()> {
        self.conn.execute(
            "INSERT INTO checkpoints (event_id, step, photo_id, filter, zoom, compare_pin, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(event_id) DO UPDATE SET step = excluded.step, photo_id = excluded.photo_id,
                 filter = excluded.filter, zoom = excluded.zoom, compare_pin = excluded.compare_pin,
                 updated_at = excluded.updated_at",
            params![
                cp.event.0,
                cp.step.as_str(),
                cp.photo.map(|p| p.0),
                cp.filter,
                cp.zoom.as_str(),
                cp.compare_pin.map(|p| p.0),
                now()
            ],
        )?;
        Ok(())
    }

    pub fn checkpoint(&self, event: EventId) -> Result<Option<Checkpoint>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {CHECKPOINT_COLUMNS} FROM checkpoints WHERE event_id = ?1"),
                [event.0],
                checkpoint_row,
            )
            .optional()?)
    }

    /// The checkpoint saved most recently: what Resume on the home screen opens.
    pub fn last_checkpoint(&self) -> Result<Option<Checkpoint>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {CHECKPOINT_COLUMNS} FROM checkpoints WHERE event_id IN (SELECT id FROM events WHERE hidden_at IS NULL) ORDER BY updated_at DESC, rowid DESC LIMIT 1"),
                [],
                checkpoint_row,
            )
            .optional()?)
    }

    /// The open tabs, without events that no longer exist.
    pub fn open_tabs(&self) -> Result<OpenTabs> {
        let mut stmt = self.conn.prepare(
            "SELECT t.event_id, t.active FROM open_tabs t JOIN events e ON e.id = t.event_id WHERE e.hidden_at IS NULL ORDER BY t.position",
        )?;
        let rows: Vec<(i64, bool)> =
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(OpenTabs {
            events: rows.iter().map(|r| EventId(r.0)).collect(),
            active: rows.iter().find(|r| r.1).map(|r| EventId(r.0)),
        })
    }

    /// Replaces the open tabs. Events that don't exist are left out, and so is an active one
    /// that isn't among the tabs.
    pub fn save_open_tabs(&self, tabs: &OpenTabs) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM open_tabs", [])?;
        for (position, event) in tabs.events.iter().enumerate() {
            tx.execute(
                "INSERT OR IGNORE INTO open_tabs (event_id, position, active)
                 SELECT id, ?2, ?3 FROM events WHERE id = ?1",
                params![event.0, position as i64, tabs.active == Some(*event)],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn mark_step_done(&self, event: EventId, step: Step) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO event_steps (event_id, step, done_at) VALUES (?1, ?2, ?3)",
            params![event.0, step.as_str(), now()],
        )?;
        Ok(())
    }

    /// Records what a finished Cull said about the piles: one row per call.
    pub fn save_cull_stats(&self, event: EventId, s: CullStats) -> Result<()> {
        self.conn.execute(
            "INSERT INTO cull_stats (event_id, at, frames, looked, rescued, demoted) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![event.0, now(), s.frames, s.looked, s.rescued, s.demoted],
        )?;
        Ok(())
    }

    pub fn event_counts(&self, event: EventId) -> Result<EventCounts> {
        Ok(self.conn.query_row(
            &format!(
                "SELECT {COUNT_COLUMNS} FROM photos p JOIN decisions d ON d.photo_id = p.id
                 WHERE p.event_id = ?1 AND p.missing = 0"
            ),
            [event.0],
            |r| counts_row(r, 0),
        )?)
    }

    /// The event's cover (spec §10.1): its highest-rated keeper, the earliest on a tie; before any
    /// keeper, its first photo.
    pub fn cover(&self, event: EventId) -> Result<Option<PhotoId>> {
        Ok(self
            .conn
            .query_row(
                "SELECT p.id FROM photos p JOIN decisions d ON d.photo_id = p.id WHERE p.event_id = ?1 AND p.missing = 0
                 ORDER BY (d.verdict = 'keep') DESC, d.stars DESC, p.captured_ms IS NULL, p.captured_ms, p.id LIMIT 1",
                [event.0],
                |r| r.get(0),
            )
            .optional()?
            .map(PhotoId))
    }

    /// Marks steps as not done again: new photos joined the event and need them (spec §4.2).
    pub fn reopen_steps(&self, event: EventId, steps: &[Step]) -> Result<()> {
        for step in steps {
            self.conn.execute(
                "DELETE FROM event_steps WHERE event_id = ?1 AND step = ?2",
                params![event.0, step.as_str()],
            )?;
        }
        Ok(())
    }

    /// The steps marked done, in flow order.
    pub fn steps_done(&self, event: EventId) -> Result<Vec<Step>> {
        let mut stmt = self.conn.prepare("SELECT step FROM event_steps WHERE event_id = ?1")?;
        let mut steps: Vec<Step> = stmt
            .query_map([event.0], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .iter()
            .filter_map(|s| Step::parse(s))
            .collect();
        steps.sort();
        Ok(steps)
    }

    /// Recomputes the event's bursts from its photos.
    pub fn regroup_bursts(&self, event: EventId) -> Result<()> {
        let tx = self.nested()?;
        self.regroup_in(&tx, event)?;
        tx.commit()?;
        Ok(())
    }

    /// Whether a photo of the event that is there is in no burst: grouping puts every one in a burst, so a
    /// read or an import was stopped before it.
    pub fn has_ungrouped(&self, event: EventId) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM photos WHERE event_id = ?1 AND missing = 0 AND burst_id IS NULL)",
            [event.0],
            |r| r.get(0),
        )?)
    }

    /// `regroup_bursts` inside a transaction of the caller's.
    pub(crate) fn regroup_in(&self, tx: &Connection, event: EventId) -> Result<()> {
        let photos = self.photos(event)?;
        let frames: Vec<Frame> = photos
            .iter()
            .map(|p| Frame { number: frame_number(&p.original_name), captured_ms: p.captured_ms, focal_mm: p.focal_mm })
            .collect();
        tx.execute("UPDATE photos SET burst_id = NULL WHERE event_id = ?1", [event.0])?;
        tx.execute("DELETE FROM bursts WHERE event_id = ?1", [event.0])?;
        for (position, members) in group(&frames).iter().enumerate() {
            tx.execute("INSERT INTO bursts (event_id, position) VALUES (?1, ?2)", params![event.0, position as i64])?;
            let burst = tx.last_insert_rowid();
            for &i in members {
                tx.execute("UPDATE photos SET burst_id = ?1 WHERE id = ?2", params![burst, photos[i].id.0])?;
            }
        }
        Ok(())
    }

    /// Puts a photo just added to its event into its burst at once: an import registers a card's
    /// photos one by one, the best-rated first, and Cull may be open on the event while it copies.
    /// The photo takes its place in capture order among the photos already there: it joins the
    /// burst of the photo before it or of the photo after it when it continues that one, joins the
    /// two into one burst when it continues both, or else is a burst of its own between them. The
    /// other bursts stay as they are. The whole event is regrouped only for what this can't place:
    /// a photo without a capture time (this one or another), neighbours never grouped, or a photo
    /// that breaks a burst in two.
    pub fn place_in_burst(&self, photo: PhotoId) -> Result<()> {
        let p = self.photo(photo)?;
        let Some(ms) = p.captured_ms else { return self.regroup_bursts(p.event) };
        let untimed: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM photos WHERE event_id = ?1 AND missing = 0 AND id != ?2 AND captured_ms IS NULL)",
            params![p.event.0, photo.0],
            |r| r.get(0),
        )?;
        if untimed {
            return self.regroup_bursts(p.event);
        }
        // The photos just before and just after this one in capture order: (frame, burst).
        let neighbour = |sql: &str| -> Result<Option<(Frame, Option<i64>)>> {
            Ok(self
                .conn
                .query_row(sql, params![p.event.0, photo.0, ms], |r| {
                    let frame = Frame {
                        number: frame_number(&r.get::<_, String>(0)?),
                        captured_ms: r.get(1)?,
                        focal_mm: r.get(2)?,
                    };
                    Ok((frame, r.get::<_, Option<i64>>(3)?))
                })
                .optional()?)
        };
        let before = neighbour(
            "SELECT original_name, captured_ms, focal_mm, burst_id FROM photos
             WHERE event_id = ?1 AND missing = 0 AND id != ?2 AND (captured_ms < ?3 OR (captured_ms = ?3 AND id < ?2))
             ORDER BY captured_ms DESC, id DESC LIMIT 1",
        )?;
        let after = neighbour(
            "SELECT original_name, captured_ms, focal_mm, burst_id FROM photos
             WHERE event_id = ?1 AND missing = 0 AND id != ?2 AND (captured_ms > ?3 OR (captured_ms = ?3 AND id > ?2))
             ORDER BY captured_ms, id LIMIT 1",
        )?;
        // A photo beside this one that was never grouped: group them all.
        if [&before, &after].into_iter().flatten().any(|(_, burst)| burst.is_none()) {
            return self.regroup_bursts(p.event);
        }
        let me = Frame { number: frame_number(&p.original_name), captured_ms: p.captured_ms, focal_mm: p.focal_mm };
        let joins_before = before.as_ref().is_some_and(|(frame, _)| follows(frame, &me));
        let joins_after = after.as_ref().is_some_and(|(frame, _)| follows(&me, frame));
        let before = before.and_then(|(_, burst)| burst);
        let after = after.and_then(|(_, burst)| burst);
        let tx = self.conn.unchecked_transaction()?;
        let position = |burst: i64| tx.query_row("SELECT position FROM bursts WHERE id = ?1", [burst], |r| r.get::<_, i64>(0));
        let burst = match (before, after) {
            // Between two frames of one burst: it stays one burst only if this frame continues it
            // both ways; else the burst breaks in two.
            (Some(b), Some(a)) if a == b => {
                if !(joins_before && joins_after) {
                    drop(tx);
                    return self.regroup_bursts(p.event);
                }
                b
            }
            // It joins the burst before it and the burst after it into one.
            (Some(b), Some(a)) if joins_before && joins_after => {
                let gone = position(a)?;
                tx.execute("UPDATE photos SET burst_id = ?1 WHERE burst_id = ?2", params![b, a])?;
                tx.execute("DELETE FROM bursts WHERE id = ?1", [a])?;
                tx.execute(
                    "UPDATE bursts SET position = position - 1 WHERE event_id = ?1 AND position > ?2",
                    params![p.event.0, gone],
                )?;
                b
            }
            (Some(b), _) if joins_before => b,
            (_, Some(a)) if joins_after => a,
            // A burst of its own, in the place of the burst after it: that one and the later ones move up.
            (_, Some(a)) => {
                let at = position(a)?;
                tx.execute(
                    "UPDATE bursts SET position = position + 1 WHERE event_id = ?1 AND position >= ?2",
                    params![p.event.0, at],
                )?;
                tx.execute("INSERT INTO bursts (event_id, position) VALUES (?1, ?2)", params![p.event.0, at])?;
                tx.last_insert_rowid()
            }
            // A burst of its own after the others.
            (_, None) => {
                tx.execute(
                    "INSERT INTO bursts (event_id, position)
                     SELECT ?1, COALESCE(MAX(position) + 1, 0) FROM bursts WHERE event_id = ?1",
                    [p.event.0],
                )?;
                tx.last_insert_rowid()
            }
        };
        tx.execute("UPDATE photos SET burst_id = ?1 WHERE id = ?2", params![burst, photo.0])?;
        tx.commit()?;
        Ok(())
    }

    /// The photo already imported with this camera name, size and capture time, if any.
    /// This is how a re-inserted card offers only its new photos.
    pub fn find_photo(&self, original_name: &str, size: u64, captured_ms: Option<i64>) -> Result<Option<PhotoId>> {
        let Some(ms) = captured_ms else { return Ok(None) };
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM photos WHERE original_name = ?1 AND size = ?2 AND captured_ms = ?3 LIMIT 1",
                params![original_name, size as i64, ms],
                |r| r.get(0),
            )
            .optional()?
            .map(PhotoId))
    }

    pub fn event_by_folder(&self, folder: &Path) -> Result<Option<EventId>> {
        Ok(self
            .conn
            .query_row("SELECT id FROM events WHERE folder = ?1", [path_text(folder)?], |r| r.get(0))
            .optional()?
            .map(EventId))
    }

    /// Widens the event's dates to include `day` (a joined shoot day).
    pub fn extend_event(&self, event: EventId, day: NaiveDate) -> Result<()> {
        let d = day.format(DATE).to_string();
        self.conn.execute(
            "UPDATE events SET first_day = MIN(first_day, ?2), last_day = MAX(last_day, ?2) WHERE id = ?1",
            params![event.0, d],
        )?;
        Ok(())
    }

    /// Whether the event has a photo or a clip.
    pub fn has_media(&self, event: EventId) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM photos WHERE event_id = ?1) OR EXISTS(SELECT 1 FROM videos WHERE event_id = ?1)",
            [event.0],
            |r| r.get(0),
        )?)
    }

    /// What was kept about a species (plan species-guide), by its casefolded "genus species":
    /// (fetched at, body).
    pub fn species_note(&self, scientific: &str) -> Result<Option<(String, String)>> {
        Ok(self
            .conn
            .query_row("SELECT fetched_at, body FROM species_notes WHERE scientific = ?1", [scientific], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?)
    }

    /// Every species note kept: (casefolded "genus species", body).
    pub fn species_notes(&self) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare("SELECT scientific, body FROM species_notes")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Replaces what is kept about a species, fetched now.
    pub fn save_species_note(&self, scientific: &str, body: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO species_notes (scientific, body, fetched_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(scientific) DO UPDATE SET body = excluded.body, fetched_at = excluded.fetched_at",
            params![scientific, body, now()],
        )?;
        Ok(())
    }

    /// The event's bursts in capture order, each with its photos in capture order.
    pub fn bursts(&self, event: EventId) -> Result<Vec<Burst>> {
        let mut stmt = self.conn.prepare(BURSTS)?;
        let rows =
            stmt.query_map([event.0], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))?;
        let mut bursts: Vec<Burst> = Vec::new();
        for row in rows {
            let (id, position, photo) = row?;
            match bursts.last_mut() {
                Some(b) if b.id == id => b.photos.push(PhotoId(photo)),
                _ => bursts.push(Burst { id, position: position as usize, photos: vec![PhotoId(photo)] }),
            }
        }
        Ok(bursts)
    }

    /// One burst's photos in capture order.
    pub fn burst_photos(&self, burst: i64) -> Result<Vec<PhotoId>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id FROM photos WHERE burst_id = ?1 AND missing = 0 ORDER BY captured_ms IS NULL, captured_ms, id",
        )?;
        let ids = stmt.query_map([burst], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids.into_iter().map(PhotoId).collect())
    }
}

fn date(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, DATE).unwrap_or(NaiveDate::MIN)
}

fn event_row(r: &Row) -> rusqlite::Result<Event> {
    Ok(Event {
        id: EventId(r.get(0)?),
        name: r.get(1)?,
        folder: PathBuf::from(r.get::<_, String>(2)?),
        first_day: date(&r.get::<_, String>(3)?),
        last_day: date(&r.get::<_, String>(4)?),
        region: r
            .get::<_, Option<String>>(5)?
            .map(|t| t.split(',').map(str::trim).filter(|c| !c.is_empty()).map(str::to_string).collect()),
        origin: Origin::parse(&r.get::<_, String>(6)?).unwrap_or(Origin::Imported),
        writes: r.get(7)?,
        analyse: r.get(8)?,
        read_at: r.get(9)?,
        missing_at: r.get(10)?,
        hidden_at: r.get(11)?,
    })
}

pub(crate) fn photo_row(r: &Row) -> rusqlite::Result<Photo> {
    let af = match (r.get::<_, Option<f64>>(11)?, r.get::<_, Option<f64>>(12)?) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => None,
    };
    Ok(Photo {
        id: PhotoId(r.get(0)?),
        event: EventId(r.get(1)?),
        path: PathBuf::from(r.get::<_, String>(2)?),
        original_name: r.get(3)?,
        captured: r.get::<_, Option<String>>(4)?.and_then(|s| NaiveDateTime::parse_from_str(&s, DATE_TIME).ok()),
        captured_ms: r.get(5)?,
        camera: r.get(6)?,
        focal_mm: r.get(7)?,
        iso: r.get(8)?,
        size: r.get::<_, i64>(9)? as u64,
        xxh64: u64::from_str_radix(&r.get::<_, String>(10)?, 16).unwrap_or(0),
        af,
        location: Location::parse(&r.get::<_, String>(13)?).unwrap_or(Location::Event),
        burst: r.get(14)?,
        lens: r.get(15)?,
        exposure: r.get(16)?,
        f_number: r.get(17)?,
        orientation: r.get::<_, i64>(18)? as u16,
    })
}

/// The six sums of `COUNT_COLUMNS`, from column `at`.
pub(crate) fn counts_row(r: &Row, at: usize) -> rusqlite::Result<EventCounts> {
    let n = |i: usize| r.get::<_, i64>(at + i).map(|v| v as usize);
    Ok(EventCounts {
        photos: n(0)?,
        decided: n(1)?,
        keepers: n(2)?,
        five_star: n(3)?,
        rejects_marked: n(4)?,
        rejects_moved: n(5)?,
    })
}

fn checkpoint_row(r: &Row) -> rusqlite::Result<Checkpoint> {
    Ok(Checkpoint {
        event: EventId(r.get(0)?),
        step: Step::parse(&r.get::<_, String>(1)?).unwrap_or(Step::Import),
        photo: r.get::<_, Option<i64>>(2)?.map(PhotoId),
        filter: r.get(3)?,
        zoom: Zoom::parse(&r.get::<_, String>(4)?).unwrap_or(Zoom::Fit),
        compare_pin: r.get::<_, Option<i64>>(5)?.map(PhotoId),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{add, day, library_with_event};

    #[test]
    fn the_catalog_says_its_schema_version() {
        let lib = Library::open_in_memory().unwrap();
        assert_eq!(lib.catalog_version().unwrap(), crate::schema::schema_version());
        assert!(crate::schema::schema_version() >= 18);
    }

    #[test]
    fn a_reader_sees_what_the_catalog_writes_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        // The writer first, as Pickadee opens them: it migrates and makes the WAL files.
        let lib = Library::open(&path).unwrap();
        let reader = Library::open_reader(&path).unwrap();
        assert!(!reader.has_events().unwrap());
        let e = lib.create_event("Egrets", Path::new(r"D:\e"), day(), day()).unwrap();
        assert_eq!(reader.event(e).unwrap().name, "Egrets", "a commit is seen at once");
        assert!(reader.create_event("No", Path::new(r"D:\n"), day(), day()).is_err(), "the reader can't write");
        assert_eq!(lib.event_count().unwrap(), 1);
    }

    #[test]
    fn has_events_says_whether_the_catalog_has_any_event() {
        let lib = Library::open_in_memory().unwrap();
        assert!(!lib.has_events().unwrap(), "a new catalog");
        let (lib, _) = library_with_event(Path::new(r"\\nas\events\2026-05-23_Mangrove egrets"));
        assert!(lib.has_events().unwrap());
    }

    #[test]
    fn counts_the_events_and_finds_when_the_last_was_read() {
        let lib = Library::open_in_memory().unwrap();
        assert_eq!(lib.event_count().unwrap(), 0);
        assert_eq!(lib.last_read().unwrap(), None);
        let a = lib.create_event("A", Path::new(r"\\nas\events\A"), day(), day()).unwrap();
        let b = lib.create_event("B", Path::new(r"\\nas\events\B"), day(), day()).unwrap();
        lib.create_event("C", Path::new(r"\\nas\events\C"), day(), day()).unwrap();
        assert_eq!(lib.event_count().unwrap(), 3);
        assert_eq!(lib.last_read().unwrap(), None, "none read yet");
        let read = |e: EventId, at: &str| {
            lib.conn.execute("UPDATE events SET read_at = ?2 WHERE id = ?1", params![e.0, at]).unwrap()
        };
        read(a, "2026-11-09T12:40:47+08:00");
        read(b, "2026-11-09T05:00:00+00:00");
        // 05:00 UTC is 13:00 in Hong Kong: the newest, whatever the offsets.
        assert_eq!(lib.last_read().unwrap().as_deref(), Some("2026-11-09T05:00:00+00:00"));
        lib.mark_event_read(a).unwrap();
        assert_eq!(lib.last_read().unwrap(), lib.event(a).unwrap().read_at, "Pickadee's own stamp, just now");
    }

    #[test]
    fn events_and_photos_round_trip() {
        let folder = Path::new(r"\\nas\events\2026-05-23_Mangrove egrets");
        let (lib, event) = library_with_event(folder);
        assert_eq!(lib.events().unwrap()[0].folder, folder);
        let mut p = NewPhoto::new(
            event,
            folder.join("2026-05-23_094305_DSC03933.ARW"),
            "DSC03933.ARW",
            37_500_000,
            0x0123_4567_89ab_cdef,
        );
        p.captured = NaiveDateTime::parse_from_str("2026-05-23T09:43:05.120", DATE_TIME).ok();
        p.captured_ms = Some(2_000);
        p.camera = Some("ILCE-6700".into());
        p.iso = Some(5000);
        p.af = Some((0.468, 0.461));
        p.orientation = 6;
        p.lens = Some("FE 200-600mm F5.6-6.3 G OSS".into());
        p.exposure = Some("1/2500".into());
        p.f_number = Some(8.0);
        let late = lib.add_photo(&p).unwrap();
        let early = add(&lib, event, folder, "DSC03932.ARW", Some(1_000), None);
        let undated = add(&lib, event, folder, "DSC00001.ARW", None, None);
        let order: Vec<PhotoId> = lib.photos(event).unwrap().iter().map(|p| p.id).collect();
        assert_eq!(order, vec![early, late, undated]);
        let got = lib.photo(late).unwrap();
        assert_eq!(got.xxh64, 0x0123_4567_89ab_cdef);
        assert_eq!(got.size, 37_500_000);
        assert_eq!(got.af, Some((0.468, 0.461)));
        assert_eq!(got.captured, p.captured);
        assert_eq!(got.iso, Some(5000));
        assert_eq!(got.location, Location::Event);
        assert_eq!(got.original_name, "DSC03933.ARW");
        assert_eq!(got.orientation, 6);
        assert_eq!(got.lens.as_deref(), Some("FE 200-600mm F5.6-6.3 G OSS"));
        assert_eq!(got.exposure.as_deref(), Some("1/2500"));
        assert_eq!(got.f_number, Some(8.0));
        assert_eq!(lib.photo(early).unwrap().orientation, 1);
    }

    #[test]
    fn checkpoints_are_saved_per_event_and_the_last_one_resumes() {
        let (lib, a) = library_with_event(Path::new(r"D:\a"));
        let b = lib.create_event("Kingfisher", Path::new(r"D:\b"), day(), day()).unwrap();
        let photo = add(&lib, a, Path::new(r"D:\a"), "DSC03933.ARW", Some(1), None);
        assert_eq!(lib.checkpoint(a).unwrap(), None);
        let cp = Checkpoint {
            event: a,
            step: Step::Cull,
            photo: Some(photo),
            filter: "undecided".into(),
            zoom: Zoom::Eye,
            compare_pin: None,
        };
        lib.save_checkpoint(&cp).unwrap();
        assert_eq!(lib.checkpoint(a).unwrap(), Some(cp.clone()));
        let cp_b = Checkpoint {
            event: b,
            step: Step::Rejects,
            photo: None,
            filter: "all".into(),
            zoom: Zoom::Fit,
            compare_pin: None,
        };
        lib.save_checkpoint(&cp_b).unwrap();
        assert_eq!(lib.last_checkpoint().unwrap(), Some(cp_b));
        let moved_on = Checkpoint { step: Step::Rejects, ..cp };
        lib.save_checkpoint(&moved_on).unwrap();
        assert_eq!(lib.checkpoint(a).unwrap(), Some(moved_on.clone()));
        assert_eq!(lib.last_checkpoint().unwrap(), Some(moved_on));
    }

    #[test]
    fn steps_are_marked_once() {
        let (lib, event) = library_with_event(Path::new(r"D:\a"));
        lib.mark_step_done(event, Step::Cull).unwrap();
        lib.mark_step_done(event, Step::Import).unwrap();
        lib.mark_step_done(event, Step::Cull).unwrap();
        assert_eq!(lib.steps_done(event).unwrap(), vec![Step::Import, Step::Cull]);
    }

    #[test]
    fn each_finished_cull_saves_one_row_of_counts() {
        let lib = Library::open_in_memory().unwrap();
        let event = lib.create_event("Kingfisher", Path::new(r"D:\k"), day(), day()).unwrap();
        lib.save_cull_stats(event, CullStats { frames: 9, looked: 5, rescued: 2, demoted: 1 }).unwrap();
        lib.save_cull_stats(event, CullStats { frames: 9, looked: 9, rescued: 0, demoted: 0 }).unwrap();
        let rows: Vec<(i64, i64, i64, i64, i64)> = lib
            .conn
            .prepare("SELECT event_id, frames, looked, rescued, demoted FROM cull_stats ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(rows, vec![(event.0, 9, 5, 2, 1), (event.0, 9, 9, 0, 0)]);
    }

    #[test]
    fn a_catalog_file_opens_twice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        let event = {
            let lib = Library::open(&path).unwrap();
            lib.create_event("Kingfisher", Path::new(r"D:\k"), day(), day()).unwrap()
        };
        let lib = Library::open(&path).unwrap();
        assert_eq!(lib.event(event).unwrap().name, "Kingfisher");
        let version: i64 = lib.conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version as usize, schema::schema_version());
    }

    /// A catalog whose events, photos and clips took the highest free id is made to never
    /// give one twice, its rows, ids, indexes and references kept.
    #[test]
    fn a_catalog_from_before_unique_ids_keeps_its_rows_and_never_gives_an_id_twice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        let indexes = |conn: &Connection| -> Vec<(String, String)> {
            conn.prepare(
                "SELECT name, sql FROM sqlite_master WHERE type IN ('index', 'trigger') AND tbl_name IN ('events', 'photos', 'videos')
                 ORDER BY name",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
        };
        let before = {
            let conn = Connection::open(&path).unwrap();
            for sql in schema::MIGRATIONS {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", schema::MIGRATIONS.len() as i64).unwrap();
            conn.execute_batch(
                "INSERT INTO events (name, folder, first_day, last_day, created_at) VALUES ('HaiBin', 'D:\\b', '2026-11-29', '2026-11-29', 'x');
                 INSERT INTO photos (event_id, path, original_name, size, xxh64) VALUES (1, 'D:\\b\\1.ARW', '1.ARW', 1, '');
                 INSERT INTO photos (event_id, path, original_name, size, xxh64) VALUES (1, 'D:\\b\\2.ARW', '2.ARW', 1, '');
                 INSERT INTO decisions (photo_id, verdict, updated_at) VALUES (2, 'keep', 'x');
                 INSERT INTO videos (event_id, path, original_name, size, xxh64) VALUES (1, 'D:\\b\\C1.MP4', 'C1.MP4', 1, '0');",
            )
            .unwrap();
            assert!(!conn.query_row("SELECT sql FROM sqlite_master WHERE name = 'photos'", [], |r| r.get::<_, String>(0)).unwrap().contains("AUTOINCREMENT"));
            indexes(&conn)
        };

        let lib = Library::open(&path).unwrap();
        for table in ["events", "photos", "videos"] {
            let sql: String = lib.conn.query_row("SELECT sql FROM sqlite_master WHERE name = ?1", [table], |r| r.get(0)).unwrap();
            assert!(sql.contains("AUTOINCREMENT"), "{sql}");
        }
        assert_eq!(indexes(&lib.conn), before, "the same indexes and triggers");
        let fk: i64 = lib.conn.pragma_query_value(None, "foreign_keys", |r| r.get(0)).unwrap();
        assert_eq!(fk, 1, "references are checked again");
        let broken: i64 = lib.conn.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap();
        assert_eq!(broken, 0);
        let e = lib.events().unwrap()[0].id;
        assert_eq!(lib.photos(e).unwrap().iter().map(|p| p.id.0).collect::<Vec<_>>(), [1, 2], "rows and ids kept");
        assert_eq!(lib.decision(PhotoId(2)).unwrap().verdict, Verdict::Keep);
        assert!(lib.conn.execute("DELETE FROM photos WHERE id = 2", []).is_err(), "its decision still refers to it");

        // The highest photo goes; the next one doesn't take its id.
        lib.conn.execute_batch("DELETE FROM decisions WHERE photo_id = 2; DELETE FROM photos WHERE id = 2;").unwrap();
        let next = lib.add_photo(&NewPhoto::new(e, PathBuf::from(r"D:\b\3.ARW"), "3.ARW", 1, 1)).unwrap();
        assert_eq!(next, PhotoId(3));
        drop(lib);
        // Made once: opened again, nothing is rebuilt.
        let lib = Library::open(&path).unwrap();
        assert_eq!(lib.photo(PhotoId(3)).unwrap().original_name, "3.ARW");
    }

    /// The same on a copy of a real catalog (`PICKADEE_CATALOG_COPY`, a file that may be changed):
    /// `cargo test -p pickadee-library a_real_catalog_copy -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_real_catalog_copy_never_gives_an_id_twice() {
        let Some(path) = std::env::var_os("PICKADEE_CATALOG_COPY") else { return };
        let count = |lib: &Library, sql: &str| -> i64 { lib.conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        let facts = |lib: &Library| {
            ["SELECT count(*) FROM events", "SELECT count(*) FROM photos", "SELECT max(id) FROM photos", "SELECT count(*) FROM videos", "SELECT count(*) FROM decisions", "SELECT count(*) FROM engine_results", "SELECT count(*) FROM sqlite_master WHERE type = 'index'"]
                .map(|sql| count(lib, sql))
        };
        let start = std::time::Instant::now();
        let lib = Library::open(Path::new(&path)).unwrap();
        println!("opened and made unique in {:?}: {:?}", start.elapsed(), facts(&lib));
        assert!(count(&lib, "SELECT count(*) FROM sqlite_master WHERE name = 'photos' AND sql LIKE '%AUTOINCREMENT%'") == 1);
        assert_eq!(count(&lib, "SELECT count(*) FROM pragma_foreign_key_check"), 0);
        assert_eq!(count(&lib, "SELECT seq FROM sqlite_sequence WHERE name = 'photos'"), count(&lib, "SELECT max(id) FROM photos"));
    }

    #[test]
    fn a_version_7_catalogs_events_stay_pickadees_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        {
            // A catalog of seven migrations, one event, one photo.
            let conn = Connection::open(&path).unwrap();
            for sql in &schema::MIGRATIONS[..7] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 7).unwrap();
            conn.execute(
                "INSERT INTO events (name, folder, first_day, last_day, created_at)
                 VALUES ('Tanzania', 'D:\\t', '2026-02-19', '2026-02-24', 'x')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO photos (event_id, path, original_name, size, xxh64) VALUES (1, 'D:\\t\\a.ARW', 'a.ARW', 1, '0')",
                [],
            )
            .unwrap();
        }
        let lib = Library::open(&path).unwrap();
        let version: i64 = lib.conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version as usize, schema::schema_version());
        let indexes: Vec<String> = lib
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND name IN ('photos_by_burst', 'log_by_photo') ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(indexes, ["log_by_photo", "photos_by_burst"], "V9: a burst's photos and a photo's log by index");
        let e = &lib.events().unwrap()[0];
        assert_eq!((e.origin, e.writes, e.analyse), (Origin::Imported, true, true));
        assert_eq!((e.read_at.as_deref(), e.missing_at.as_deref()), (None, None));
        assert_eq!(lib.photos(e.id).unwrap().len(), 1, "its photo isn't missing");
        // New events of Pickadee's get the same.
        let new = lib.event(lib.create_event("Egrets", Path::new(r"D:\e"), day(), day()).unwrap()).unwrap();
        assert_eq!((new.origin, new.writes, new.analyse), (Origin::Imported, true, true));
    }

    #[test]
    fn a_version_18_catalog_says_imported_for_what_the_app_made() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        {
            // As earlier builds left it: another word in both columns, and in their CHECKs.
            let conn = Connection::open(&path).unwrap();
            for sql in &schema::MIGRATIONS[..18] {
                conn.execute_batch(&sql.replace("'imported'", "'before'")).unwrap();
            }
            conn.pragma_update(None, "user_version", 18).unwrap();
            conn.execute_batch(
                "INSERT INTO events (name, folder, first_day, last_day, created_at, origin)
                 VALUES ('A', 'D:\\a', '2026-11-01', '2026-11-01', 'x', 'before'), ('B', 'D:\\b', '2026-11-02', '2026-11-02', 'x', 'found');
                 INSERT INTO videos (event_id, path, original_name, size, xxh64, origin)
                 VALUES (1, 'D:\\a\\C1.MP4', 'C1.MP4', 1, '0', 'before'), (2, 'D:\\b\\C2.MP4', 'C2.MP4', 1, '0', 'found');",
            )
            .unwrap();
        }
        let lib = Library::open(&path).unwrap();
        for table in ["events", "videos"] {
            let said: Vec<(i64, String)> = lib
                .conn
                .prepare(&format!("SELECT id, origin FROM {table} ORDER BY id"))
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            assert_eq!(said, [(1, "imported".to_string()), (2, "found".to_string())], "{table}");
            let sql: String =
                lib.conn.query_row("SELECT sql FROM sqlite_master WHERE name = ?1", [table], |r| r.get(0)).unwrap();
            assert!(!sql.contains("before") && sql.contains("AUTOINCREMENT"), "{sql}");
            assert!(lib.conn.execute(&format!("UPDATE {table} SET origin = 'other'"), []).is_err(), "{table}: checked");
        }
        let broken: i64 = lib.conn.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap();
        assert_eq!(broken, 0);
    }

    #[test]
    fn a_version_21_catalog_loses_its_plans_and_keeps_its_events_and_their_countries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        {
            // No country set, one the user set, a plan with no country, and an event never planned.
            let conn = Connection::open(&path).unwrap();
            for sql in &schema::MIGRATIONS[..21] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 21).unwrap();
            conn.execute_batch(
                "INSERT INTO events (id, name, folder, first_day, last_day, created_at, region) VALUES
                     (1, 'Le Teich', 'D:\\1', '2026-11-10', '2026-11-10', 'x', NULL),
                     (2, 'Coast', 'D:\\2', '2026-11-11', '2026-11-11', 'x', 'ES'),
                     (3, 'Open sea', 'D:\\3', '2026-11-12', '2026-11-12', 'x', NULL),
                     (4, 'Egrets', 'D:\\4', '2026-11-13', '2026-11-13', 'x', NULL);
                 INSERT INTO plans (event_id, place, lat, lon, timezone, country, created_at, updated_at) VALUES
                     (1, 'Le Teich', 44.6, -1.0, 'Europe/Paris', 'FR', 'x', 'x'),
                     (2, 'Le Teich', 44.6, -1.0, 'Europe/Paris', 'FR', 'x', 'x'),
                     (3, 'Somewhere', 0.0, 0.0, 'UTC', '', 'x', 'x');
                 INSERT INTO forecasts (event_id, kind, fetched_at, body) VALUES (1, 'likely', 'x', '{}');
                 INSERT INTO event_steps (event_id, step, done_at) VALUES (1, 'plan', 'x'), (1, 'import', 'x');
                 INSERT INTO checkpoints (event_id, step, filter, zoom, updated_at) VALUES
                     (1, 'plan', 'all', 'fit', 'x'), (4, 'cull', 'all', 'fit', 'x');",
            )
            .unwrap();
        }
        let lib = Library::open(&path).unwrap();
        assert_eq!(lib.catalog_version().unwrap() as usize, schema::schema_version());
        let region = |id: i64| lib.event(EventId(id)).unwrap().region;
        assert_eq!(region(1), Some(vec!["FR".to_string()]), "the plan's country");
        assert_eq!(region(2), Some(vec!["ES".to_string()]), "the user's choice wins");
        assert_eq!((region(3), region(4)), (None, None));
        assert_eq!(lib.steps_done(EventId(1)).unwrap(), vec![Step::Import]);
        assert_eq!(lib.checkpoint(EventId(1)).unwrap(), None);
        assert_eq!(lib.checkpoint(EventId(4)).unwrap().unwrap().step, Step::Cull);
        let left: i64 = lib
            .conn
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE name IN ('plans', 'forecasts')", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn a_version_10_catalog_measures_its_marked_photos_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        let (marked, plain) = {
            let lib = Library::open(&path).unwrap();
            let e = lib.create_event("Egrets", Path::new(r"D:\e"), day(), day()).unwrap();
            let add = |name: &str, n: u64| {
                lib.add_photo(&crate::model::NewPhoto::new(e, format!(r"D:\e\{name}").into(), name, 1, n)).unwrap()
            };
            let (marked, plain) = (add("a.ARW", 1), add("b.ARW", 2));
            lib.decide(marked, crate::Change::Eye(Some((0.4, 0.3))), crate::Source::User).unwrap();
            // Results as the engine left them before this version: the marked photo measured at the model's eye.
            for p in [marked, plain] {
                lib.save_engine_result(
                    p,
                    "facts-1",
                    &crate::engine::EngineResult::Done("{}".into()),
                    lib.engine_job(p, "facts-1").unwrap().unwrap().eye,
                )
                .unwrap();
            }
            assert!(lib.engine_result(marked, "facts-1").unwrap().is_some());
            lib.conn
                .execute_batch(
                    "DROP TABLE unreadable; DROP TRIGGER photo_named; DROP TRIGGER photo_unnamed; DROP TRIGGER photo_renamed; DROP TABLE photo_names; DROP INDEX photos_by_gear; DROP TABLE folder_moves; ALTER TABLE events DROP COLUMN named; DROP TABLE relinks; DROP INDEX photos_by_size; DROP INDEX moves_by_photo; DROP TABLE photo_exports; DROP TABLE cull_stats; DROP TABLE scene_vectors; DROP TABLE dng_files; DROP TABLE scene_moves; DROP TABLE video_moves; DROP TABLE video_log; DROP TABLE video_decisions; DROP TABLE videos",
                )
                .unwrap();
            lib.conn.execute_batch(schema::MIGRATIONS[6]).unwrap(); // the plans V22 drops
            lib.conn.pragma_update(None, "user_version", 10).unwrap();
            (marked, plain)
        };
        let lib = Library::open(&path).unwrap();
        let version: i64 = lib.conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version as usize, schema::schema_version());
        assert_eq!(lib.engine_result(marked, "facts-1").unwrap(), None, "V11 deleted the row");
        assert_eq!(lib.engine_job(marked, "facts-1").unwrap().map(|j| j.eye), Some(Some((0.4, 0.3))), "waiting again");
        assert!(lib.engine_job(plain, "facts-1").unwrap().is_none(), "an unmarked photo keeps its result");
        assert!(lib.engine_result(plain, "facts-1").unwrap().is_some());
    }

    /// V16's indexes, by name, with what each holds.
    fn card_and_burst_indexes(conn: &Connection) -> Vec<(String, String)> {
        conn.prepare(
            "SELECT name, sql FROM sqlite_master WHERE type = 'index'
             AND name IN ('photos_in_events', 'decisions_decided', 'results_by_engine', 'bursts_by_event') ORDER BY name",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    #[test]
    fn a_new_and_a_version_15_catalog_have_the_card_and_burst_indexes() {
        let fresh = card_and_burst_indexes(&Library::open_in_memory().unwrap().conn);
        let names: Vec<&str> = fresh.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["bursts_by_event", "decisions_decided", "photos_in_events", "results_by_engine"]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        {
            // A catalog as fast-events stage 0 left it: fifteen migrations, an event, a kept photo.
            let conn = Connection::open(&path).unwrap();
            for sql in &schema::MIGRATIONS[..15] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 15).unwrap();
            conn.execute_batch(
                "INSERT INTO events (name, folder, first_day, last_day, created_at)
                     VALUES ('Tanzania', 'D:\\t', '2026-02-19', '2026-02-24', 'x');
                 INSERT INTO bursts (event_id, position) VALUES (1, 0);
                 INSERT INTO photos (event_id, path, original_name, size, xxh64, burst_id)
                     VALUES (1, 'D:\\t\\a.ARW', 'a.ARW', 1, '0', 1);
                 INSERT INTO decisions (photo_id, verdict, stars, updated_at) VALUES (1, 'keep', 4, 'x');",
            )
            .unwrap();
            assert!(card_and_burst_indexes(&conn).is_empty());
        }
        let lib = Library::open(&path).unwrap();
        let version: i64 = lib.conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version as usize, schema::schema_version());
        assert_eq!(card_and_burst_indexes(&lib.conn), fresh, "the same indexes as a new catalog's");
        let e = lib.events().unwrap()[0].id;
        let facts = lib.all_card_facts("facts-1").unwrap();
        assert_eq!(facts[&e], lib.card_facts(e, "facts-1").unwrap());
        assert_eq!((facts[&e].counts.keepers, facts[&e].cover), (1, Some((PhotoId(1), 1))));
        assert_eq!(lib.bursts(e).unwrap()[0].photos, [PhotoId(1)]);
    }

    #[test]
    fn a_species_note_is_kept_and_replaced() {
        let lib = Library::open_in_memory().unwrap();
        assert_eq!(lib.species_note("milvus migrans").unwrap(), None);
        lib.save_species_note("milvus migrans", r#"{"title":"Black kite"}"#).unwrap();
        lib.save_species_note("egretta garzetta", r#"{"missing":true}"#).unwrap();
        let (at, body) = lib.species_note("milvus migrans").unwrap().unwrap();
        assert_eq!(body, r#"{"title":"Black kite"}"#);
        assert!(chrono::DateTime::parse_from_rfc3339(&at).is_ok(), "{at}");
        lib.save_species_note("milvus migrans", r#"{"title":"Black kite","iucn":"LC"}"#).unwrap();
        assert_eq!(lib.species_note("milvus migrans").unwrap().unwrap().1, r#"{"title":"Black kite","iucn":"LC"}"#);
        assert_eq!(lib.species_note("egretta garzetta").unwrap().unwrap().1, r#"{"missing":true}"#);
        let rows: i64 = lib.conn.query_row("SELECT COUNT(*) FROM species_notes", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 2, "replaced, not added");
    }

    #[test]
    fn a_found_event_is_read_only_and_waits_to_be_analysed() {
        let lib = Library::open_in_memory().unwrap();
        let folder = Path::new(r"\\nas\events\2026-02_Tanzania");
        let first = NaiveDate::from_ymd_opt(2026, 2, 1).unwrap();
        let e = lib.create_found_event(folder, "Tanzania", first, first).unwrap();
        let event = lib.event(e).unwrap();
        assert_eq!((event.name.as_str(), event.folder.as_path(), event.first_day), ("Tanzania", folder, first));
        assert_eq!(
            (event.origin, event.writes, event.analyse, event.read_at.clone()),
            (Origin::Found, false, false, None)
        );
        assert_eq!(lib.event_by_folder(folder).unwrap(), Some(e));

        lib.set_event_writes(e, true).unwrap();
        lib.set_event_analyse(e, true).unwrap();
        lib.mark_event_read(e).unwrap();
        let event = lib.event(e).unwrap();
        assert!(event.writes && event.analyse);
        assert!(chrono::DateTime::parse_from_rfc3339(event.read_at.as_deref().unwrap()).is_ok());
        lib.set_event_writes(e, false).unwrap();
        assert!(!lib.event(e).unwrap().writes);

        lib.set_event_missing(e, true).unwrap();
        let gone = lib.event(e).unwrap().missing_at.unwrap();
        lib.set_event_missing(e, true).unwrap();
        assert_eq!(lib.event(e).unwrap().missing_at.unwrap(), gone, "it keeps when it was first seen gone");
        lib.set_event_missing(e, false).unwrap();
        assert_eq!(lib.event(e).unwrap().missing_at, None, "back");
        assert!(lib.set_event_writes(EventId(999), true).is_err());
    }

    #[test]
    fn a_found_events_days_come_from_its_photos_and_a_card_never_goes_into_it_read_only() {
        let lib = Library::open_in_memory().unwrap();
        let folder = Path::new(r"\\nas\events\2026-02_Tanzania");
        let first = NaiveDate::from_ymd_opt(2026, 2, 1).unwrap();
        let e = lib.create_found_event(folder, "Tanzania", first, first).unwrap();
        let photo = |name: &str, at: &str| {
            let mut p = NewPhoto::new(e, folder.join(name), name, 100, 0);
            p.captured = NaiveDateTime::parse_from_str(at, DATE_TIME).ok();
            p
        };
        lib.add_found_photo(&photo("DSC1.ARW", "2026-02-19T06:30:00.000"), Location::Event, None).unwrap();
        // 02:10 on the 25th belongs to the 24th's shoot day.
        lib.add_found_photo(&photo("DSC2.ARW", "2026-02-25T02:10:00.000"), Location::Event, None).unwrap();
        let undated = lib.add_found_photo(&photo("DSC3.ARW", "x"), Location::Event, None).unwrap();
        lib.update_event_days(e).unwrap();
        let event = lib.event(e).unwrap();
        let d = |m: u32, day: u32| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
        assert_eq!((event.first_day, event.last_day), (d(2, 19), d(2, 24)));
        assert_eq!(lib.photo(undated).unwrap().xxh64, 0, "found photos have no hash");

        // A card's 20 February doesn't go into the read-only event; once it writes, it does.
        assert_eq!(lib.event_for_day(d(2, 20)).unwrap(), None);
        lib.set_event_writes(e, true).unwrap();
        assert_eq!(lib.event_for_day(d(2, 20)).unwrap(), Some(e));
        lib.set_event_missing(e, true).unwrap();
        assert_eq!(lib.event_for_day(d(2, 20)).unwrap(), None, "nor into one whose folder is gone");

        // An event without capture times keeps its days.
        let other = lib
            .create_found_event(Path::new(r"\\nas\events\Hong Kong 2023"), "Hong Kong 2023", d(3, 1), d(3, 1))
            .unwrap();
        lib.update_event_days(other).unwrap();
        assert_eq!(lib.event(other).unwrap().first_day, d(3, 1));
    }

    #[test]
    fn a_found_photo_starts_from_its_sidecar_and_a_missing_one_is_hidden() {
        use crate::decisions::Change;
        let lib = Library::open_in_memory().unwrap();
        let folder = Path::new(r"\\nas\events\2025-04_RajaAmpat");
        let e = lib.create_found_event(folder, "RajaAmpat", day(), day()).unwrap();
        let start = Decision { verdict: Verdict::Keep, stars: 4, ..Decision::default() };
        let rated = lib
            .add_found_photo(&NewPhoto::new(e, folder.join("a.ARW"), "a.ARW", 1, 0), Location::Event, Some(&start))
            .unwrap();
        let rejected = lib
            .add_found_photo(
                &NewPhoto::new(e, folder.join("_app_rejected").join("b.ARW"), "b.ARW", 1, 0),
                Location::Rejects,
                None,
            )
            .unwrap();
        assert_eq!(lib.decision(rated).unwrap(), start);
        assert_eq!(lib.photo(rejected).unwrap().location, Location::Rejects);
        let rows: Vec<(String, String, String)> = lib
            .conn
            .prepare("SELECT field, after, source FROM decision_log WHERE photo_id = ?1 ORDER BY id")
            .unwrap()
            .query_map([rated.0], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![("verdict".into(), "keep".into(), "found".into()), ("stars".into(), "4".into(), "found".into())]
        );
        let dirty: i64 = lib.conn.query_row("SELECT SUM(sidecar_dirty) FROM decisions", [], |r| r.get(0)).unwrap();
        assert_eq!(dirty, 0, "nothing to write back");

        let paths = lib.found_photo_paths(e).unwrap();
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[&folder.join("a.ARW")], (rated, false));

        lib.decide(rejected, Change::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.set_photo_missing(rated, true).unwrap();
        assert_eq!(lib.photos(e).unwrap().iter().map(|p| p.id).collect::<Vec<_>>(), vec![rejected]);
        assert_eq!(lib.event_counts(e).unwrap().photos, 1, "the counts leave it out");
        assert_eq!(lib.cover(e).unwrap(), Some(rejected));
        assert_eq!(
            lib.found_photo_paths(e).unwrap()[&folder.join("a.ARW")],
            (rated, true),
            "but it stays in the catalog"
        );
        assert_eq!(lib.photo(rated).unwrap().id, rated);
        lib.set_photo_missing(rated, false).unwrap();
        assert_eq!(lib.photos(e).unwrap().len(), 2, "back");
    }

    /// `EVENT_TABLES` names every table whose column refers to `events(id)`, read from the schema
    /// itself so a table added later is counted too.
    #[test]
    fn every_table_that_refers_to_events_is_known() {
        let lib = Library::open_in_memory().unwrap();
        let mut stmt = lib
            .conn
            .prepare(
                "SELECT DISTINCT m.name FROM sqlite_master m JOIN pragma_foreign_key_list(m.name) f
                 WHERE m.type = 'table' AND f.\"table\" = 'events' ORDER BY m.name",
            )
            .unwrap();
        let tables: Vec<String> = stmt.query_map([], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        let mut known = [EVENT_TABLES, &["photos", "videos"]].concat();
        known.sort();
        assert_eq!(tables, known);
    }

    #[test]
    fn open_tabs_are_kept_in_order_with_the_active_one() {
        let (lib, a) = library_with_event(Path::new(r"D:\a"));
        let b = lib.create_event("Kingfisher", Path::new(r"D:\b"), day(), day()).unwrap();
        let c = lib.create_event("Tanzania", Path::new(r"D:\c"), day(), day()).unwrap();
        assert_eq!(lib.open_tabs().unwrap(), OpenTabs { events: vec![], active: None });
        let tabs = OpenTabs { events: vec![c, a, b], active: Some(a) };
        lib.save_open_tabs(&tabs).unwrap();
        assert_eq!(lib.open_tabs().unwrap(), tabs);
        lib.save_open_tabs(&OpenTabs { events: vec![b], active: None }).unwrap();
        assert_eq!(lib.open_tabs().unwrap(), OpenTabs { events: vec![b], active: None }, "replaced, home on screen");
        let gone = OpenTabs { events: vec![a, EventId(999)], active: Some(EventId(999)) };
        lib.save_open_tabs(&gone).unwrap();
        assert_eq!(lib.open_tabs().unwrap(), OpenTabs { events: vec![a], active: None }, "unknown events are left out");
    }

    #[test]
    fn an_events_region_is_unset_none_or_countries() {
        let lib = Library::open_in_memory().unwrap();
        let e = lib.create_event("Tanzania", Path::new(r"C:\lib\2026-02-19_Tanzania"), day(), day()).unwrap();
        assert_eq!(lib.event(e).unwrap().region, None, "never set: guessed from the name");
        lib.set_event_region(e, Some(&["TZ".to_string(), "KE".to_string()])).unwrap();
        assert_eq!(lib.event(e).unwrap().region, Some(vec!["KE".to_string(), "TZ".to_string()]), "upper case, sorted");
        lib.set_event_region(e, Some(&["tz".to_string(), " TZ ".to_string()])).unwrap();
        assert_eq!(lib.event(e).unwrap().region, Some(vec!["TZ".to_string()]), "without repeats");
        lib.set_event_region(e, Some(&[])).unwrap();
        assert_eq!(lib.event(e).unwrap().region, Some(vec![]), "no region, by choice");
        lib.set_event_region(e, None).unwrap();
        assert_eq!(lib.events().unwrap()[0].region, None);
        assert!(lib.set_event_region(EventId(999), None).is_err());
    }

    #[test]
    fn bursts_are_stored_in_capture_order() {
        let folder = Path::new(r"D:\e");
        let (lib, event) = library_with_event(folder);
        let c = add(&lib, event, folder, "DSC03935.ARW", Some(240), Some(600.0));
        let a = add(&lib, event, folder, "DSC03933.ARW", Some(0), Some(600.0));
        let b = add(&lib, event, folder, "DSC03934.ARW", Some(120), Some(600.0));
        let single = add(&lib, event, folder, "DSC03990.ARW", Some(60_000), Some(600.0));
        lib.regroup_bursts(event).unwrap();
        let bursts = lib.bursts(event).unwrap();
        assert_eq!(bursts.iter().map(|b| b.photos.clone()).collect::<Vec<_>>(), vec![vec![a, b, c], vec![single]]);
        assert_eq!(bursts.iter().map(|b| b.position).collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(lib.photo(a).unwrap().burst, Some(bursts[0].id));
        assert_eq!(lib.burst_photos(bursts[0].id).unwrap(), vec![a, b, c], "one burst's photos, in capture order");
        lib.regroup_bursts(event).unwrap(); // regrouping replaces, never duplicates
        assert_eq!(lib.bursts(event).unwrap().len(), 2);
    }

    #[test]
    fn a_photo_takes_its_burst_as_soon_as_it_is_placed() {
        // An import registers a card's photos one by one while Cull may be open on the event.
        let folder = Path::new(r"D:\e");
        let (lib, event) = library_with_event(folder);
        let place = |name: &str, ms: i64, focal: f64| {
            let id = add(&lib, event, folder, name, Some(ms), Some(focal));
            lib.place_in_burst(id).unwrap();
            id
        };
        let groups = || lib.bursts(event).unwrap().iter().map(|b| (b.position, b.photos.clone())).collect::<Vec<_>>();
        let a = place("DSC03933.ARW", 0, 600.0);
        let b = place("DSC03934.ARW", 120, 600.0);
        assert_eq!(groups(), vec![(0, vec![a, b])], "the next frame joins the burst");
        let zoomed = place("DSC03935.ARW", 240, 400.0);
        let late = place("DSC03936.ARW", 60_000, 400.0);
        assert_eq!(groups(), vec![(0, vec![a, b]), (1, vec![zoomed]), (2, vec![late])], "new bursts come after");
        // A photo that lands between photos already placed takes its place among them, and the
        // bursts it doesn't touch stay as they are (a regroup would make them all again).
        let gap = place("DSC03940.ARW", 60_200, 400.0);
        assert_eq!(groups().len(), 4);
        let ids = || lib.bursts(event).unwrap().iter().map(|b| b.id).collect::<Vec<_>>();
        let before = ids();
        let between = place("DSC03937.ARW", 60_100, 400.0);
        assert_eq!(groups(), vec![(0, vec![a, b]), (1, vec![zoomed]), (2, vec![late, between]), (3, vec![gap])]);
        assert_eq!(ids(), before, "it joined the burst before it");
        let alone = place("DSC03920.ARW", 30_000, 400.0);
        assert_eq!(
            groups(),
            vec![(0, vec![a, b]), (1, vec![zoomed]), (2, vec![alone]), (3, vec![late, between]), (4, vec![gap])],
            "a burst of its own opens between the others"
        );
        assert_eq!([&ids()[..2], &ids()[3..]].concat(), before, "the others are the same bursts");
        let placed = groups();
        lib.regroup_bursts(event).unwrap();
        assert_eq!(groups(), placed, "the same bursts as a regroup");
    }

    #[test]
    fn photos_placed_in_any_order_make_the_bursts_of_a_regroup() {
        // An import copies a card's best-rated photos first, so photos land out of capture order:
        // before, after and between the ones already there, joining two bursts into one.
        let frames: [(&str, i64, f64); 11] = [
            ("DSC00010.ARW", 0, 600.0),
            ("DSC00011.ARW", 100, 600.0),
            ("DSC00012.ARW", 200, 600.0),
            ("DSC00013.ARW", 300, 600.0),
            ("DSC00014.ARW", 5_000, 600.0),
            ("DSC00020.ARW", 60_000, 600.0),
            ("DSC00021.ARW", 60_100, 600.0),
            ("DSC00022.ARW", 60_200, 600.0),
            ("DSC00023.ARW", 60_300, 400.0),
            ("DSC00024.ARW", 60_400, 400.0),
            // The same instant as the frame before it, and not the next number.
            ("DSC00030.ARW", 60_400, 400.0),
        ];
        let folder = Path::new(r"D:\e");
        let mut seed = 7u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n
        };
        let mut orders: Vec<Vec<usize>> = vec![(0..frames.len()).rev().collect(), vec![6, 2, 9, 0, 1, 3, 4, 5, 7, 8, 10]];
        for _ in 0..200 {
            let mut order: Vec<usize> = (0..frames.len()).collect();
            for i in (1..order.len()).rev() {
                order.swap(i, next(i + 1));
            }
            orders.push(order);
        }
        for order in orders {
            let (lib, event) = library_with_event(folder);
            let mut placed: Vec<(i64, PhotoId, Frame)> = Vec::new();
            for &i in &order {
                let (name, ms, focal) = frames[i];
                let id = add(&lib, event, folder, name, Some(ms), Some(focal));
                lib.place_in_burst(id).unwrap();
                placed.push((ms, id, Frame { number: frame_number(name), captured_ms: Some(ms), focal_mm: Some(focal) }));
                placed.sort_by_key(|(ms, id, _)| (*ms, *id));
                let sorted: Vec<Frame> = placed.iter().map(|p| p.2).collect();
                let expected: Vec<(usize, Vec<PhotoId>)> = group(&sorted)
                    .iter()
                    .enumerate()
                    .map(|(position, members)| (position, members.iter().map(|&m| placed[m].1).collect()))
                    .collect();
                let got: Vec<(usize, Vec<PhotoId>)> =
                    lib.bursts(event).unwrap().iter().map(|b| (b.position, b.photos.clone())).collect();
                assert_eq!(got, expected, "after {name}, in order {order:?}");
            }
        }
    }

    #[test]
    fn a_photo_between_photos_never_grouped_groups_them_all() {
        let folder = Path::new(r"D:\e");
        let (lib, event) = library_with_event(folder);
        let a = add(&lib, event, folder, "DSC03933.ARW", Some(0), Some(600.0));
        let c = add(&lib, event, folder, "DSC03935.ARW", Some(240), Some(600.0));
        let untimed = add(&lib, event, folder, "DSC03999.ARW", None, None);
        let b = add(&lib, event, folder, "DSC03934.ARW", Some(120), Some(600.0));
        lib.place_in_burst(b).unwrap();
        let groups: Vec<Vec<PhotoId>> = lib.bursts(event).unwrap().iter().map(|b| b.photos.clone()).collect();
        assert_eq!(groups, vec![vec![a, b, c], vec![untimed]]);
    }

    #[test]
    fn finds_known_photos_and_events_by_folder() {
        let folder = Path::new(r"D:\e");
        let (lib, event) = library_with_event(folder);
        let id = add(&lib, event, folder, "DSC03933.ARW", Some(1_000), None);
        assert_eq!(lib.find_photo("DSC03933.ARW", 100, Some(1_000)).unwrap(), Some(id));
        assert_eq!(lib.find_photo("DSC03933.ARW", 101, Some(1_000)).unwrap(), None);
        assert_eq!(lib.find_photo("DSC03933.ARW", 100, None).unwrap(), None);
        assert_eq!(lib.event_by_folder(folder).unwrap(), Some(event));
        assert_eq!(lib.event_by_folder(Path::new(r"D:\other")).unwrap(), None);
        let next = day().succ_opt().unwrap();
        lib.extend_event(event, next).unwrap();
        lib.extend_event(event, day().pred_opt().unwrap()).unwrap();
        let e = lib.event(event).unwrap();
        assert_eq!((e.first_day, e.last_day), (day().pred_opt().unwrap(), next));
    }

    #[test]
    fn counts_cover_and_reopened_steps() {
        use crate::decisions::Change;
        let folder = Path::new(r"D:\e");
        let (lib, event) = library_with_event(folder);
        let a = add(&lib, event, folder, "DSC1.ARW", Some(1), None);
        let b = add(&lib, event, folder, "DSC2.ARW", Some(2), None);
        let c = add(&lib, event, folder, "DSC3.ARW", Some(3), None);
        add(&lib, event, folder, "DSC4.ARW", Some(4), None);
        assert_eq!(lib.cover(event).unwrap(), Some(a), "before any decision: the first photo");
        lib.decide(a, Change::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.decide(b, Change::Stars(3), Source::User).unwrap();
        lib.decide(c, Change::Stars(5), Source::User).unwrap();
        assert_eq!(
            lib.event_counts(event).unwrap(),
            EventCounts { photos: 4, decided: 3, keepers: 2, five_star: 1, rejects_marked: 1, rejects_moved: 0 }
        );
        assert_eq!(lib.cover(event).unwrap(), Some(c), "the highest-rated keeper");
        lib.mark_step_done(event, Step::Import).unwrap();
        lib.mark_step_done(event, Step::Cull).unwrap();
        lib.mark_step_done(event, Step::Rejects).unwrap();
        lib.reopen_steps(event, &[Step::Cull, Step::Rejects]).unwrap();
        assert_eq!(lib.steps_done(event).unwrap(), vec![Step::Import]);
        let empty = lib.create_event("Empty", Path::new(r"D:\x"), day(), day()).unwrap();
        assert_eq!(lib.event_counts(empty).unwrap(), EventCounts::default());
        assert_eq!(lib.cover(empty).unwrap(), None);
    }

    #[test]
    fn a_hidden_event_leaves_every_list_and_comes_back_as_it_was() {
        use crate::decisions::Change;
        let folder = Path::new(r"D:\e");
        let (lib, event) = library_with_event(folder);
        let photo = add(&lib, event, folder, "DSC1.ARW", Some(1), None);
        lib.decide(photo, Change::Stars(4), Source::User).unwrap();
        let other = lib.create_event("Other", Path::new(r"D:\o"), day(), day()).unwrap();
        lib.save_open_tabs(&OpenTabs { events: vec![event, other], active: Some(event) }).unwrap();
        let cp = Checkpoint {
            event,
            step: Step::Cull,
            photo: Some(photo),
            filter: "all".into(),
            zoom: Zoom::Fit,
            compare_pin: None,
        };
        lib.save_checkpoint(&cp).unwrap();
        let before = lib.event(event).unwrap();
        assert!(lib.waiting_for_engine("e", None, 10).unwrap().iter().any(|j| j.event == event));

        lib.hide_event(event).unwrap();
        assert_eq!(lib.event_count().unwrap(), 1);
        assert_eq!(lib.shown_events().unwrap().iter().map(|e| e.id).collect::<Vec<_>>(), vec![other]);
        assert_eq!(lib.hidden_events().unwrap().iter().map(|e| e.id).collect::<Vec<_>>(), vec![event]);
        assert_eq!(lib.events().unwrap().len(), 2, "still in the catalog");
        assert_eq!(lib.open_tabs().unwrap(), OpenTabs { events: vec![other], active: None }, "its tab closed");
        assert_eq!(lib.last_checkpoint().unwrap(), None, "Continue doesn't offer it");
        assert!(!lib.events_for_day(day()).unwrap().contains(&event), "a card's day doesn't go into it");
        assert_eq!(lib.event_for_day(day()).unwrap(), Some(other));
        assert!(lib.waiting_for_engine("e", None, 10).unwrap().iter().all(|j| j.event != event), "not analysed");
        assert_eq!(lib.decision(photo).unwrap().stars, 4, "its decisions stay");
        assert_eq!(lib.checkpoint(event).unwrap(), Some(cp.clone()));

        lib.show_event(event).unwrap();
        assert_eq!(lib.event(event).unwrap(), before, "back as it was");
        assert_eq!(lib.event_count().unwrap(), 2);
        assert_eq!(lib.last_checkpoint().unwrap(), Some(cp));
        assert!(lib.hide_event(EventId(999)).is_err());
    }

    #[test]
    fn a_catalog_without_the_hidden_column_gets_it_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        {
            let lib = Library::open(&path).unwrap();
            lib.create_event("Kingfisher", Path::new(r"D:\k"), day(), day()).unwrap();
            lib.conn.execute_batch("ALTER TABLE events DROP COLUMN hidden_at").unwrap();
        }
        let lib = Library::open(&path).unwrap();
        assert_eq!(lib.events().unwrap()[0].hidden_at, None);
        drop(lib);
        Library::open(&path).unwrap();
    }

    #[test]
    fn a_days_events_and_the_cameras_they_were_shot_with() {
        let lib = Library::open_in_memory().unwrap();
        let d = |n: u32| NaiveDate::from_ymd_opt(2026, 5, n).unwrap();
        let mine = lib.create_event("Egrets", Path::new(r"D:\lib\a"), d(23), d(24)).unwrap();
        let theirs = lib.create_event("", Path::new(r"D:\lib\b"), d(23), d(23)).unwrap();
        lib.create_event("Later", Path::new(r"D:\lib\c"), d(25), d(25)).unwrap();
        assert_eq!(lib.events_for_day(d(23)).unwrap(), vec![theirs, mine], "most recent first");
        assert_eq!(lib.events_for_day(d(24)).unwrap(), vec![mine]);
        assert_eq!(lib.events_for_day(d(22)).unwrap(), vec![]);

        let shot = |event: EventId, name: &str, camera: Option<&str>| {
            let mut p = NewPhoto::new(event, PathBuf::from(format!(r"D:\lib\{name}")), name, 1, 0);
            p.camera = camera.map(str::to_string);
            lib.add_photo(&p).unwrap();
        };
        assert_eq!(lib.event_cameras(mine).unwrap(), Vec::<String>::new(), "no photos yet");
        shot(mine, "1.ARW", Some("ILCE-6700"));
        shot(mine, "2.ARW", Some("ILCE-6700"));
        shot(mine, "3.ARW", None);
        shot(mine, "4.ARW", Some("ILCE-1"));
        shot(theirs, "5.ARW", None);
        assert_eq!(lib.event_cameras(mine).unwrap(), vec!["ILCE-1", "ILCE-6700"]);
        assert_eq!(lib.event_cameras(theirs).unwrap(), Vec::<String>::new(), "photos that don't say");
    }

    /// Why a file can't be read is kept per photo, believed only by the version that said so.
    #[test]
    fn an_unreadable_file_is_remembered_with_why() {
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("Kites", std::path::Path::new("k"), day, day).unwrap();
        let photo = lib.add_photo(&NewPhoto::new(event, "k/a.jpg".into(), "a.jpg", 1, 1)).unwrap();
        lib.set_unreadable(photo, "unreadable: a PNG", "1.0").unwrap();
        lib.set_unreadable(photo, "unreadable: a HEIC", "1.0").unwrap();
        lib.set_unreadable(PhotoId(99), "gone", "1.0").unwrap();
        assert_eq!(lib.unreadable(event, "1.0").unwrap(), [(photo, "unreadable: a HEIC".to_string())]);
        assert!(lib.unreadable(event, "1.1").unwrap().is_empty());
        lib.conn.execute_batch("DELETE FROM decisions; DELETE FROM photos").unwrap();
        assert!(lib.unreadable(event, "1.0").unwrap().is_empty());
    }
}
