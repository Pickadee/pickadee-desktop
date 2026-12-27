//! Engine results (spec §7.1, §11.2, §16.1). A photo waits for the engine until it has a `done`
//! or `failed` row for the current engine version. A worker crash on a photo is counted; the
//! second crash marks it failed, so one bad file can't stop the queue.
//!
//! One exception: a new eye mark on a photo (Cull two piles §4) clears its results, crash counts
//! included, so the engine measures it again at the mark; and a result measured at an older mark
//! than the photo's current one is not stored (`save_engine_result`). A done result of a marked photo
//! whose facts were not measured at the mark waits again too (`WAITING`).

use std::path::PathBuf;

use anyhow::Result;
use rusqlite::{OptionalExtension, Row, params};

use crate::library::{Library, now};
use crate::model::{EventId, PhotoId};

/// Crashes on one photo before it is marked failed.
pub const MAX_CRASHES: i64 = 2;
/// The failure of a photo the worker stopped on (it crashed, or took longer than its time).
pub const CRASHED: &str = "the engine stopped on this photo";

/// A photo for the engine.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineJob {
    pub photo: PhotoId,
    pub event: EventId,
    pub path: PathBuf,
    /// AF point as fractions of the sensor, unrotated.
    pub af: Option<(f64, f64)>,
    /// The user's eye mark, as fractions of the stored image (Cull two piles §4).
    pub eye: Option<(f64, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EngineResult {
    /// The facts, as JSON.
    Done(String),
    Failed(String),
}

/// An event as the engine's passes read it (`Library::engine_stamps`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineStamp {
    /// What `Library::analysed` counts: the event's photos with a result, done or failed. Asked
    /// of each event in turn, that count alone took seconds over the whole catalog.
    pub analysed: usize,
    /// The same line as long as nothing the passes read of the event changed.
    pub line: String,
}

/// Photos of events the engine is to analyse (`analyse`: every event of Pickadee's, and a found one
/// once opened, plan nas-events) whose file is there, and the event's folder too: read while that is
/// gone, they would all fail. Also waiting: a done result of a marked photo
/// that was not measured at the mark (no `eye_source` of "mark" in its facts, or facts that do not
/// parse), never a failed one.
const WAITING: &str = "SELECT p.id, p.event_id, p.path, p.af_x, p.af_y, d.eye_x, d.eye_y FROM photos p
     JOIN events e ON e.id = p.event_id
     LEFT JOIN decisions d ON d.photo_id = p.id
     LEFT JOIN engine_results r ON r.photo_id = p.id AND r.engine = ?1
     WHERE (r.status IS NULL OR r.status = 'crashed'
            OR (r.status = 'done' AND d.eye_x IS NOT NULL AND (NOT json_valid(r.facts) OR json_extract(r.facts, '$.eye_source') IS NOT 'mark')))
       AND e.analyse = 1 AND e.hidden_at IS NULL AND e.missing_at IS NULL AND p.missing = 0";

/// The result to show for photo `p`: its done or failed one for engine `?2`, else its last done one
/// from another version. A new version measures the whole library again, which takes hours; until
/// it reaches a photo, the old result stays on screen.
pub(crate) const SHOWN: &str = "SELECT s.rowid FROM engine_results s
     WHERE s.photo_id = p.id AND (s.status = 'done' OR (s.engine = ?2 AND s.status = 'failed'))
     ORDER BY s.engine = ?2 DESC, s.rowid DESC LIMIT 1";

fn job_row(r: &Row) -> rusqlite::Result<EngineJob> {
    let af = match (r.get::<_, Option<f64>>(3)?, r.get::<_, Option<f64>>(4)?) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => None,
    };
    let eye = match (r.get::<_, Option<f64>>(5)?, r.get::<_, Option<f64>>(6)?) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => None,
    };
    Ok(EngineJob {
        photo: PhotoId(r.get(0)?),
        event: EventId(r.get(1)?),
        path: PathBuf::from(r.get::<_, String>(2)?),
        af,
        eye,
    })
}

/// A result row as the catalog keeps it: a done one with its facts, or a failed one; anything
/// else (a crash counted, a done row without facts) is still waiting.
pub(crate) fn result_of(status: &str, facts: Option<String>, error: Option<String>) -> Option<EngineResult> {
    match (status, facts) {
        ("done", Some(facts)) => Some(EngineResult::Done(facts)),
        ("failed", _) => Some(EngineResult::Failed(error.unwrap_or_default())),
        _ => None,
    }
}

impl Library {
    /// Up to `limit` photos waiting for `engine`: the photos of `prefer` in capture order first,
    /// then the newest photos of other events. Last of all, those already kept or rejected that an
    /// older version measured. That is asked of the index alone and of decided photos
    /// only: reading each result's status made this, run once per photo, three times slower.
    pub fn waiting_for_engine(&self, engine: &str, prefer: Option<EventId>, limit: usize) -> Result<Vec<EngineJob>> {
        let mut stmt = self.conn.prepare(&format!(
            "{WAITING} ORDER BY CASE WHEN d.verdict <> 'undecided'
                    THEN EXISTS (SELECT 1 FROM engine_results o WHERE o.photo_id = p.id AND o.engine <> ?1) ELSE 0 END,
                p.event_id IS ?2 DESC,
                CASE WHEN p.event_id IS ?2 THEN p.captured_ms END,
                p.captured_ms DESC, p.id
             LIMIT ?3"
        ))?;
        let rows = stmt.query_map(params![engine, prefer.map(|e| e.0), limit as i64], job_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// How many photos wait for `engine` (what `waiting_for_engine` would give without a limit),
    /// for the count the title bar shows. One pass over the photos, as each
    /// `waiting_for_engine` is: ask it while photos wait, not on every tick of an idle engine.
    pub fn waiting_count(&self, engine: &str) -> Result<usize> {
        let n: i64 = self.conn.query_row(&format!("SELECT COUNT(*) FROM ({WAITING})"), params![engine], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// The photo as a job if it is still waiting for `engine`.
    pub fn engine_job(&self, photo: PhotoId, engine: &str) -> Result<Option<EngineJob>> {
        Ok(self.conn.query_row(&format!("{WAITING} AND p.id = ?2"), params![engine, photo.0], job_row).optional()?)
    }

    /// Stores the engine's result for the photo. `measured_eye` is the eye mark the job carried
    /// (None for no mark, or for a result with no job). The row is written only while the photo's
    /// eye mark is still that one: when the user moved the mark during the analysis, the result was
    /// measured at the old eye, so nothing is written (and Ok returned) and the photo stays
    /// waiting, to be measured again at the new mark.
    pub fn save_engine_result(
        &self,
        photo: PhotoId,
        engine: &str,
        result: &EngineResult,
        measured_eye: Option<(f64, f64)>,
    ) -> Result<()> {
        let (status, facts, error) = match result {
            EngineResult::Done(f) => ("done", Some(f.as_str()), None),
            EngineResult::Failed(e) => ("failed", None, Some(e.as_str())),
        };
        self.conn.execute(
            "INSERT INTO engine_results (photo_id, engine, status, facts, error, at)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6
             WHERE (SELECT eye_x FROM decisions WHERE photo_id = ?1) IS ?7
               AND (SELECT eye_y FROM decisions WHERE photo_id = ?1) IS ?8
             ON CONFLICT (photo_id, engine) DO UPDATE
             SET status = excluded.status, facts = excluded.facts, error = excluded.error, at = excluded.at",
            params![photo.0, engine, status, facts, error, now(), measured_eye.map(|e| e.0), measured_eye.map(|e| e.1)],
        )?;
        Ok(())
    }

    /// Replaces the facts of the photo's done result for `engine` (its species named afterwards).
    /// False when it has none: it was measured again meanwhile, or never was. The row's time
    /// moves too, so `engine_stamps` sees the change.
    pub fn set_engine_facts(&self, photo: PhotoId, engine: &str, facts: &str) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE engine_results SET facts = ?3, at = ?4 WHERE photo_id = ?1 AND engine = ?2 AND status = 'done'",
            params![photo.0, engine, facts, now()],
        )? == 1)
    }

    /// One line per event with photos whose file is there, saying what the engine's passes over
    /// it read: its photos and the bursts they are in, its results for `engine` and when each was
    /// last written, its scene vectors from `scene_model`. While an event's line stays the same,
    /// none of that changed, and a pass that found nothing to do there has nothing to do again.
    /// In one statement, reading no facts. The results' times are summed, their seconds
    /// and their millionths apart, so a result written again moves the line whatever the order
    /// of the times as text (they carry the time zone they were written in).
    pub fn engine_stamps(
        &self,
        engine: &str,
        scene_model: &str,
    ) -> Result<std::collections::HashMap<EventId, EngineStamp>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.event_id, COUNT(*), COALESCE(SUM((p.id * COALESCE(p.burst_id, 0)) % 1000000007), 0),
                    COUNT(r.photo_id), COALESCE(SUM(CAST(strftime('%s', r.at) AS INTEGER)), 0),
                    COALESCE(SUM(CAST(substr(r.at, 21, 6) AS INTEGER)), 0), COUNT(v.photo_id)
             FROM photos p
             LEFT JOIN engine_results r
               ON r.photo_id = p.id AND r.engine = ?1 AND r.status IN ('done', 'failed')
             LEFT JOIN scene_vectors v ON v.photo_id = p.id AND v.model = ?2
             WHERE p.missing = 0
             GROUP BY p.event_id",
        )?;
        let rows = stmt.query_map(params![engine, scene_model], |r| {
            let n = |i: usize| r.get::<_, i64>(i);
            let line = format!("{} {} {} {} {} {}", n(1)?, n(2)?, n(3)?, n(4)?, n(5)?, n(6)?);
            Ok((EventId(n(0)?), EngineStamp { analysed: n(3)? as usize, line }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Counts a worker crash on the photo; true when that makes it failed.
    pub fn engine_crashed(&self, photo: PhotoId, engine: &str) -> Result<bool> {
        self.conn.execute(
            "INSERT INTO engine_results (photo_id, engine, status, error, crashes, at)
             VALUES (?1, ?2, CASE WHEN 1 >= ?3 THEN 'failed' ELSE 'crashed' END, ?5, 1, ?4)
             ON CONFLICT (photo_id, engine) DO UPDATE
             SET crashes = crashes + 1,
                 status = CASE WHEN crashes + 1 >= ?3 THEN 'failed' ELSE 'crashed' END,
                 error = excluded.error,
                 at = excluded.at",
            params![photo.0, engine, MAX_CRASHES, now(), CRASHED],
        )?;
        let status: String = self.conn.query_row(
            "SELECT status FROM engine_results WHERE photo_id = ?1 AND engine = ?2",
            params![photo.0, engine],
            |r| r.get(0),
        )?;
        Ok(status == "failed")
    }

    /// The photo failed (or crashed the worker) under `engine`: it waits again, crash count cleared.
    /// A done result is left alone. True when it waits again.
    pub fn engine_retry(&self, photo: PhotoId, engine: &str) -> Result<bool> {
        let n = self.conn.execute(
            "DELETE FROM engine_results WHERE photo_id = ?1 AND engine = ?2 AND status IN ('failed', 'crashed')",
            params![photo.0, engine],
        )?;
        Ok(n > 0)
    }

    /// Failures that may not happen again wait again (once a run of the app): the worker stopped on
    /// the photo (a hang or a crash, often the GPU), or its file couldn't be read (a drive or the NAS
    /// away), or was a HEIF photo with no decoder on this computer (the user can add Windows' own).
    /// A file that doesn't decode stays failed, except the A7R VI's lossy compressed raws
    /// (Sony ARW 6) that an older build refused: only the old decoder names that mode, so
    /// these rows go once. So do those of a sensor or a compression Pickadee doesn't decode, now
    /// measured on the camera's JPEG: with none in the file, the worker's error says so, and stays.
    /// Returns how many wait again.
    pub fn retry_passing_failures(&self, engine: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM engine_results WHERE engine = ?1 AND status = 'failed'
               AND (error = ?2 OR error LIKE 'reading %' OR error LIKE 'decoding %, mode: ''arw6''%'
                    OR error LIKE '%no HEIF decoder on this %'
                    OR (error LIKE 'decoding %' AND error NOT LIKE '%no JPEG in it either%'
                        AND (error LIKE '%unsupported sensor layout%' OR error LIKE '%not a colour-filter-array image%'
                             OR error LIKE '%NEF compression % is not supported%')))",
            params![engine, CRASHED],
        )?)
    }

    /// The photo's result for `engine`; None while it is waiting.
    pub fn engine_result(&self, photo: PhotoId, engine: &str) -> Result<Option<EngineResult>> {
        self.result_by("SELECT status, facts, error FROM engine_results WHERE photo_id = ?1 AND engine = ?2", photo, engine)
    }

    /// The photo's result to show (`SHOWN`): an older version's while it waits for `engine`. To
    /// know whether it waits, ask `engine_result`.
    pub fn shown_result(&self, photo: PhotoId, engine: &str) -> Result<Option<EngineResult>> {
        let sql = format!(
            "SELECT r.status, r.facts, r.error FROM photos p JOIN engine_results r ON r.rowid = ({SHOWN}) WHERE p.id = ?1"
        );
        self.result_by(&sql, photo, engine)
    }

    fn result_by(&self, sql: &str, photo: PhotoId, engine: &str) -> Result<Option<EngineResult>> {
        let row: Option<(String, Option<String>, Option<String>)> = self
            .conn
            .prepare_cached(sql)?
            .query_row(params![photo.0, engine], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        Ok(row.and_then(|(status, facts, error)| result_of(&status, facts, error)))
    }

    /// How many of the event's photos have a result (done or failed) for `engine`.
    pub fn analysed(&self, event: EventId, engine: &str) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM photos p JOIN engine_results r ON r.photo_id = p.id AND r.engine = ?2
             WHERE p.event_id = ?1 AND p.missing = 0 AND r.status IN ('done', 'failed')",
            params![event.0, engine],
            |r| r.get(0),
        )?;
        Ok(n as usize)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use chrono::NaiveDate;

    use super::*;
    use crate::model::NewPhoto;

    const E: &str = "facts-1";

    fn setup() -> (Library, EventId, EventId, Vec<PhotoId>) {
        let lib = Library::open_in_memory().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let a = lib.create_event("Egrets", Path::new(r"D:\a"), day, day).unwrap();
        let b = lib.create_event("Kingfisher", Path::new(r"D:\b"), day, day).unwrap();
        let mut ids = Vec::new();
        for (i, (event, ms)) in [(a, 1_000), (a, 2_000), (b, 5_000), (b, 9_000)].into_iter().enumerate() {
            let mut p = NewPhoto::new(event, format!(r"D:\x\DSC{i}.ARW").into(), &format!("DSC{i}.ARW"), 1, i as u64);
            p.captured_ms = Some(ms);
            p.af = (i == 0).then_some((0.4, 0.6));
            ids.push(lib.add_photo(&p).unwrap());
        }
        (lib, a, b, ids)
    }

    #[test]
    fn the_preferred_event_goes_first_then_the_newest_photos() {
        let (lib, a, b, ids) = setup();
        let order = |prefer| lib.waiting_for_engine(E, prefer, 10).unwrap().iter().map(|j| j.photo).collect::<Vec<_>>();
        assert_eq!(order(Some(a)), vec![ids[0], ids[1], ids[3], ids[2]]);
        assert_eq!(order(Some(b)), vec![ids[2], ids[3], ids[1], ids[0]]);
        assert_eq!(order(None), vec![ids[3], ids[2], ids[1], ids[0]]);
        let first = &lib.waiting_for_engine(E, Some(a), 1).unwrap()[0];
        assert_eq!((first.event, first.af, first.path.as_path()), (a, Some((0.4, 0.6)), Path::new(r"D:\x\DSC0.ARW")));
    }

    #[test]
    fn results_take_photos_off_the_queue_per_engine_version() {
        let (lib, a, _, ids) = setup();
        lib.save_engine_result(ids[0], E, &EngineResult::Done("{\"lap_af\":3}".into()), None).unwrap();
        lib.save_engine_result(ids[1], E, &EngineResult::Failed("not a raw".into()), None).unwrap();
        assert_eq!(lib.analysed(a, E).unwrap(), 2);
        assert_eq!(lib.engine_result(ids[0], E).unwrap(), Some(EngineResult::Done("{\"lap_af\":3}".into())));
        assert!(lib.engine_job(ids[0], E).unwrap().is_none(), "done: not waiting");
        assert!(lib.waiting_for_engine(E, Some(a), 10).unwrap().iter().all(|j| j.event != a));
        assert_eq!(
            lib.waiting_for_engine("facts-2", Some(a), 10).unwrap().len(),
            4,
            "a new version analyses everything again"
        );
        assert_eq!(lib.engine_job(ids[2], E).unwrap().map(|j| j.photo), Some(ids[2]));
        // Facts named afterwards replace a done result's only.
        assert!(lib.set_engine_facts(ids[0], E, "{\"lap_af\":4}").unwrap());
        assert_eq!(lib.engine_result(ids[0], E).unwrap(), Some(EngineResult::Done("{\"lap_af\":4}".into())));
        assert!(!lib.set_engine_facts(ids[1], E, "{}").unwrap(), "failed");
        assert!(!lib.set_engine_facts(ids[2], E, "{}").unwrap(), "waiting");
        assert!(!lib.set_engine_facts(ids[0], "facts-2", "{}").unwrap(), "another version");
        assert_eq!(lib.engine_result(ids[1], E).unwrap(), Some(EngineResult::Failed("not a raw".into())));
    }

    #[test]
    fn a_new_version_shows_the_old_results_until_it_has_its_own() {
        let (lib, a, _, ids) = setup();
        let done = |s: &str| EngineResult::Done(s.into());
        // The newest version's is the last written, whatever its name sorts as.
        lib.save_engine_result(ids[0], "facts-9", &done("9"), None).unwrap();
        lib.save_engine_result(ids[0], "facts-10", &done("10"), None).unwrap();
        lib.save_engine_result(ids[1], "facts-10", &EngineResult::Failed("not a raw".into()), None).unwrap();
        let shown = |i: usize| lib.shown_result(ids[i], "facts-11").unwrap();
        assert_eq!((shown(0), shown(1), shown(2)), (Some(done("10")), None, None), "an old failure is not shown");
        // It still waits, and counts as not analysed.
        assert_eq!(lib.engine_result(ids[0], "facts-11").unwrap(), None);
        assert!(lib.engine_job(ids[0], "facts-11").unwrap().is_some());
        assert_eq!(lib.analysed(a, "facts-11").unwrap(), 0);
        assert!(!lib.engine_crashed(ids[0], "facts-11").unwrap());
        assert_eq!(shown(0), Some(done("10")), "a crash counted is still waiting");
        lib.save_engine_result(ids[0], "facts-11", &EngineResult::Failed("gone".into()), None).unwrap();
        assert_eq!(shown(0), Some(EngineResult::Failed("gone".into())), "its own result, even failed");
        lib.save_engine_result(ids[0], "facts-11", &done("11"), None).unwrap();
        assert_eq!(shown(0), Some(done("11")));
        // A new eye mark clears the old versions' too: they were measured at another eye.
        lib.decide(ids[0], crate::Change::Eye(Some((0.4, 0.3))), crate::Source::User).unwrap();
        assert_eq!(shown(0), None);
    }

    #[test]
    fn decided_photos_with_an_old_result_are_measured_last() {
        let (lib, a, b, ids) = setup();
        for i in [0, 1, 3] {
            lib.save_engine_result(ids[i], E, &EngineResult::Done("{}".into()), None).unwrap();
        }
        // Kept, rejected, and kept but never measured: that one has nothing to show, so it keeps its turn.
        lib.decide(ids[0], crate::Change::Stars(3), crate::Source::User).unwrap();
        lib.decide(ids[3], crate::Change::Verdict(crate::Verdict::Reject), crate::Source::User).unwrap();
        lib.decide(ids[2], crate::Change::Stars(3), crate::Source::User).unwrap();
        let order =
            |p| lib.waiting_for_engine("facts-2", p, 10).unwrap().iter().map(|j| j.photo).collect::<Vec<_>>();
        assert_eq!(order(None), vec![ids[2], ids[1], ids[3], ids[0]]);
        assert_eq!(order(Some(a)), vec![ids[1], ids[2], ids[0], ids[3]], "the open event first within each");
        assert_eq!(order(Some(b)), vec![ids[2], ids[1], ids[3], ids[0]]);
        assert_eq!(lib.waiting_count("facts-2").unwrap(), 4);
    }

    #[test]
    fn an_events_stamp_moves_with_its_photos_bursts_results_and_vectors_only() {
        let (lib, a, b, ids) = setup();
        let stamps = || lib.engine_stamps(E, "scene-1").unwrap();
        let start = stamps();
        assert_eq!(start.len(), 2);
        // What moved `a`'s line and left `b`'s: told by comparing with the lines before.
        let moved = |before: &std::collections::HashMap<EventId, EngineStamp>, why: &str| {
            let now = stamps();
            assert_ne!(now[&a], before[&a], "{why}");
            assert_eq!(now[&b], before[&b], "{why}: the other event's line stays");
            now
        };
        assert_eq!(stamps(), start, "nothing written: the same lines");
        lib.set_event_analyse(a, false).unwrap();
        lib.decide(ids[0], crate::Change::Stars(3), crate::Source::User).unwrap();
        assert_eq!(stamps(), start, "an event's settings and a decision are not what the passes read");

        lib.save_engine_result(ids[0], E, &EngineResult::Done("{}".into()), None).unwrap();
        let s = moved(&start, "a result");
        lib.save_engine_result(ids[1], "facts-2", &EngineResult::Done("{}".into()), None).unwrap();
        assert_eq!(stamps(), s, "another engine version's result doesn't count");
        // The result was written a while ago; its facts are written again now.
        lib.conn.execute("UPDATE engine_results SET at = '2026-05-23T10:00:00.123456+08:00'", []).unwrap();
        let s = moved(&s, "an older time");
        assert!(lib.set_engine_facts(ids[0], E, "{\"species\":[]}").unwrap());
        moved(&s, "facts written again");
        // Written again within the same second: the millionths tell.
        lib.conn.execute("UPDATE engine_results SET at = '2026-05-23T10:00:00.123456+08:00'", []).unwrap();
        let s = stamps();
        lib.conn.execute("UPDATE engine_results SET at = '2026-05-23T10:00:00.123457+08:00'", []).unwrap();
        let s = moved(&s, "a millionth of a second later");
        // The same moment written in another time zone is the same moment.
        lib.conn.execute("UPDATE engine_results SET at = '2026-05-23T03:00:00.123457+01:00'", []).unwrap();
        assert_eq!(stamps(), s);
        lib.engine_crashed(ids[1], E).unwrap();
        assert_eq!(stamps(), s, "a crash counted is still waiting");
        lib.engine_crashed(ids[1], E).unwrap();
        let s = moved(&s, "the second crash is a failed result");
        assert_eq!((s[&a].analysed, s[&b].analysed), (lib.analysed(a, E).unwrap(), 0), "as `analysed` counts");
        assert_eq!(s[&a].analysed, 2);

        lib.regroup_bursts(a).unwrap();
        let s = moved(&s, "bursts");
        lib.regroup_bursts(a).unwrap();
        assert_eq!(stamps(), s, "the same bursts again");
        lib.save_scene_vector(ids[0], "scene-1", &[0, 0], None).unwrap();
        let s = moved(&s, "a scene vector");
        lib.save_scene_vector(ids[1], "scene-0", &[0, 0], None).unwrap();
        assert_eq!(stamps(), s, "another scene model's vector doesn't count");
        lib.set_photo_missing(ids[1], true).unwrap();
        moved(&s, "a photo whose file is gone");
        // An event with no photo there has no line.
        lib.set_photo_missing(ids[0], true).unwrap();
        assert!(!stamps().contains_key(&a));
    }

    #[test]
    fn the_catalogs_notes_are_kept_by_key_and_read_by_prefix() {
        let (lib, ..) = setup();
        assert!(lib.notes("species.").unwrap().is_empty());
        lib.set_note("species.1", "a").unwrap();
        lib.set_note("species.12", "b").unwrap();
        lib.set_note("bursts.1", "c").unwrap();
        lib.set_note("species.1", "d").unwrap();
        let got = lib.notes("species.").unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!((got["species.1"].as_str(), got["species.12"].as_str()), ("d", "b"));
        assert_eq!(lib.notes("bursts.").unwrap().len(), 1);
    }

    #[test]
    fn the_engine_skips_events_not_to_analyse_and_missing_photos() {
        let (lib, a, b, ids) = setup();
        lib.set_event_analyse(b, false).unwrap();
        let order = || lib.waiting_for_engine(E, None, 10).unwrap().iter().map(|j| j.photo).collect::<Vec<_>>();
        assert_eq!(order(), vec![ids[1], ids[0]], "b's photos wait until it is analysed");
        assert!(lib.engine_job(ids[2], E).unwrap().is_none());
        // A found event (analyse 0 when found) the same.
        let found = lib
            .create_found_event(Path::new(r"\\nas\events\2025_Bali"), "Bali", NaiveDate::MIN, NaiveDate::MIN)
            .unwrap();
        let p = lib
            .add_found_photo(
                &NewPhoto::new(found, r"\\nas\events\2025_Bali\x.ARW".into(), "x.ARW", 1, 0),
                crate::Location::Event,
                None,
            )
            .unwrap();
        assert!(!order().contains(&p));
        lib.set_event_analyse(found, true).unwrap();
        assert!(order().contains(&p), "opened: it is analysed");
        lib.set_photo_missing(ids[1], true).unwrap();
        assert!(!order().contains(&ids[1]), "a photo whose file is gone isn't");
        lib.set_event_analyse(b, true).unwrap();
        assert_eq!(order().len(), 4);
        lib.set_event_missing(found, true).unwrap();
        assert!(!order().contains(&p), "nor those of an event whose folder is gone");
        lib.set_event_missing(found, false).unwrap();
        assert_eq!(order().len(), 4);
        assert_eq!(lib.analysed(a, E).unwrap(), 0);
    }

    #[test]
    fn the_count_of_waiting_photos_is_the_queue_without_a_limit() {
        let (lib, _, b, ids) = setup();
        let queue = || lib.waiting_for_engine(E, None, 100).unwrap().len();
        assert_eq!((lib.waiting_count(E).unwrap(), queue()), (4, 4));
        // A result, done or failed, takes a photo off; a crash counted once leaves it waiting.
        lib.save_engine_result(ids[0], E, &EngineResult::Done("{}".into()), None).unwrap();
        lib.save_engine_result(ids[1], E, &EngineResult::Failed("not a raw".into()), None).unwrap();
        assert!(!lib.engine_crashed(ids[2], E).unwrap());
        assert_eq!((lib.waiting_count(E).unwrap(), queue()), (2, 2));
        assert!(lib.engine_crashed(ids[2], E).unwrap(), "the second crash fails it");
        assert_eq!(lib.waiting_count(E).unwrap(), 1);
        // A new eye mark puts an analysed photo back; an event not to analyse and a missing file don't count.
        lib.decide(ids[0], crate::Change::Eye(Some((0.4, 0.3))), crate::Source::User).unwrap();
        assert_eq!((lib.waiting_count(E).unwrap(), queue()), (2, 2));
        lib.set_event_analyse(b, false).unwrap();
        assert_eq!(lib.waiting_count(E).unwrap(), 1);
        lib.set_photo_missing(ids[0], true).unwrap();
        assert_eq!((lib.waiting_count(E).unwrap(), queue()), (0, 0));
        assert_eq!(lib.waiting_count("facts-2").unwrap(), 1, "another version: ids[1], whose event is analysed");
    }

    /// What the count costs on a catalog of 60,000 photos, 1,200 of them waiting, beside
    /// the `waiting_for_engine` the engine already runs for each photo:
    /// `cargo test -p pickadee-library the_count_on_60_000 -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_count_on_60_000_photos() {
        let lib = Library::open_in_memory().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let mut ids = Vec::new();
        for e in 0..50 {
            let event = lib.create_event(&format!("Event {e}"), Path::new(&format!(r"D:\e{e}")), day, day).unwrap();
            for i in 0..1_200u64 {
                let mut p = NewPhoto::new(event, format!(r"D:\e{e}\DSC{i}.ARW").into(), &format!("DSC{i}.ARW"), 1, e * 10_000 + i);
                p.captured_ms = Some((e * 10_000 + i) as i64);
                ids.push(lib.add_photo(&p).unwrap());
            }
        }
        // Every event analysed but the last.
        for id in &ids[..58_800] {
            lib.save_engine_result(*id, E, &EngineResult::Done("{\"eye_source\":\"af\"}".into()), None).unwrap();
        }
        assert_eq!(lib.waiting_count(E).unwrap(), 1_200);
        let time = |what: &str, f: &dyn Fn()| {
            let start = std::time::Instant::now();
            for _ in 0..20 {
                f();
            }
            println!("{what}: {:?} each", start.elapsed() / 20);
        };
        time("waiting_count", &|| assert_eq!(lib.waiting_count(E).unwrap(), 1_200));
        time("waiting_for_engine, 1 photo", &|| assert_eq!(lib.waiting_for_engine(E, None, 1).unwrap().len(), 1));
    }

    #[test]
    fn a_new_eye_mark_puts_the_photo_back_in_the_queue_with_its_mark() {
        let (lib, _, _, ids) = setup();
        let a = ids[0];
        // A photo analysed for E is not waiting; marking its eye clears its result, and the job carries the mark.
        lib.save_engine_result(a, E, &EngineResult::Done("{}".into()), None).unwrap();
        assert!(lib.engine_job(a, E).unwrap().is_none());
        lib.decide(a, crate::Change::Eye(Some((0.4, 0.3))), crate::Source::User).unwrap();
        let job = lib.engine_job(a, E).unwrap().expect("waiting again");
        assert_eq!(job.eye, Some((0.4, 0.3)));
        // Stars don't touch the result.
        lib.save_engine_result(a, E, &EngineResult::Done("{\"eye_source\":\"mark\"}".into()), job.eye).unwrap();
        lib.decide(a, crate::Change::Stars(3), crate::Source::User).unwrap();
        assert!(lib.engine_job(a, E).unwrap().is_none());
    }

    #[test]
    fn a_result_measured_at_an_old_eye_is_not_stored() {
        let (lib, _, _, ids) = setup();
        let a = ids[0];
        let job = lib.engine_job(a, E).unwrap().expect("waiting");
        assert_eq!(job.eye, None);
        // The user marks the eye while the worker is still measuring.
        lib.decide(a, crate::Change::Eye(Some((0.4, 0.3))), crate::Source::User).unwrap();
        lib.save_engine_result(a, E, &EngineResult::Done("{}".into()), job.eye).unwrap();
        let again = lib.engine_job(a, E).unwrap().expect("still waiting");
        assert_eq!(again.eye, Some((0.4, 0.3)));
        lib.save_engine_result(a, E, &EngineResult::Done("{\"eye_source\":\"mark\"}".into()), again.eye).unwrap();
        assert!(lib.engine_job(a, E).unwrap().is_none());
    }

    #[test]
    fn undoing_an_eye_mark_puts_the_photo_back_in_the_queue() {
        let (lib, _, _, ids) = setup();
        let a = ids[0];
        let mark = lib.decide(a, crate::Change::Eye(Some((0.4, 0.3))), crate::Source::User).unwrap().unwrap();
        lib.save_engine_result(a, E, &EngineResult::Done("{\"eye_source\":\"mark\"}".into()), Some((0.4, 0.3)))
            .unwrap();
        assert!(lib.engine_job(a, E).unwrap().is_none());
        lib.undo(mark).unwrap();
        assert_eq!(lib.engine_job(a, E).unwrap().expect("waiting again").eye, None);
    }

    #[test]
    fn a_result_after_a_crash_takes_the_photo_off_the_queue() {
        let (lib, _, _, ids) = setup();
        let a = ids[0];
        assert!(!lib.engine_crashed(a, E).unwrap());
        assert!(lib.engine_job(a, E).unwrap().is_some(), "crashed once: still waiting");
        lib.save_engine_result(a, E, &EngineResult::Done("{}".into()), None).unwrap();
        assert!(lib.engine_job(a, E).unwrap().is_none(), "no longer waiting");
        assert_eq!(lib.engine_result(a, E).unwrap(), Some(EngineResult::Done("{}".into())));
    }

    #[test]
    fn a_done_result_not_measured_at_the_mark_waits_again() {
        let (lib, _, _, ids) = setup();
        let a = ids[0];
        lib.decide(a, crate::Change::Eye(Some((0.4, 0.3))), crate::Source::User).unwrap();
        let mark = Some((0.4, 0.3));
        lib.save_engine_result(a, E, &EngineResult::Done("{\"lap_af\":3}".into()), mark).unwrap();
        assert!(lib.engine_job(a, E).unwrap().is_some(), "no eye_source: measured at the model's eye");
        lib.save_engine_result(a, E, &EngineResult::Done("{\"eye_source\":\"mark\"}".into()), mark).unwrap();
        assert!(lib.engine_job(a, E).unwrap().is_none(), "measured at the mark");
        lib.save_engine_result(a, E, &EngineResult::Failed("bad".into()), mark).unwrap();
        assert!(lib.engine_job(a, E).unwrap().is_none(), "a failed row never waits");
        // An unmarked photo's done result without eye_source is fine.
        lib.save_engine_result(ids[1], E, &EngineResult::Done("{}".into()), None).unwrap();
        assert!(lib.engine_job(ids[1], E).unwrap().is_none());
    }

    #[test]
    fn malformed_facts_on_a_marked_done_row_are_measured_again_without_breaking_the_queue() {
        let (lib, _, _, ids) = setup();
        let a = ids[0];
        lib.decide(a, crate::Change::Eye(Some((0.4, 0.3))), crate::Source::User).unwrap();
        lib.save_engine_result(a, E, &EngineResult::Done("not json".into()), Some((0.4, 0.3))).unwrap();
        assert!(lib.engine_job(a, E).unwrap().is_some(), "waiting, and the query did not fail");
        let waiting = lib.waiting_for_engine(E, None, 10).unwrap();
        assert!(waiting.iter().any(|j| j.photo == a));
        assert!(waiting.iter().any(|j| j.photo == ids[1]), "other photos are still returned");
    }

    #[test]
    fn the_second_crash_marks_a_photo_failed() {
        let (lib, a, _, ids) = setup();
        assert!(!lib.engine_crashed(ids[0], E).unwrap(), "first crash: tried again");
        assert!(lib.engine_job(ids[0], E).unwrap().is_some());
        assert_eq!(lib.engine_result(ids[0], E).unwrap(), None);
        assert!(lib.engine_crashed(ids[0], E).unwrap(), "second crash: failed");
        assert!(lib.engine_job(ids[0], E).unwrap().is_none());
        assert!(matches!(lib.engine_result(ids[0], E).unwrap(), Some(EngineResult::Failed(_))));
        assert_eq!(lib.analysed(a, E).unwrap(), 1);
    }

    #[test]
    fn a_failed_photo_can_be_analysed_again() {
        let (lib, _, _, ids) = setup();
        lib.engine_crashed(ids[0], E).unwrap();
        lib.engine_crashed(ids[0], E).unwrap();
        assert_eq!(
            lib.engine_result(ids[0], E).unwrap(),
            Some(EngineResult::Failed(CRASHED.into())),
            "the crash says so"
        );
        assert!(lib.engine_retry(ids[0], E).unwrap());
        assert!(lib.engine_job(ids[0], E).unwrap().is_some(), "waiting again");
        // Its crash count starts again: one more crash doesn't fail it.
        assert!(!lib.engine_crashed(ids[0], E).unwrap());
        lib.save_engine_result(ids[1], E, &EngineResult::Done("{}".into()), None).unwrap();
        assert!(!lib.engine_retry(ids[1], E).unwrap(), "a done result stays");
        assert!(lib.engine_job(ids[1], E).unwrap().is_none());
    }

    #[test]
    fn failures_that_may_pass_wait_again_and_a_bad_file_stays_failed() {
        let (lib, _, _, ids) = setup();
        lib.engine_crashed(ids[0], E).unwrap();
        lib.engine_crashed(ids[0], E).unwrap();
        let away =
            EngineResult::Failed(r"reading \\nas\media\DSC1.ARW: The network path was not found. (os error 53)".into());
        lib.save_engine_result(ids[1], E, &away, None).unwrap();
        lib.save_engine_result(ids[2], E, &EngineResult::Failed("decoding D:\\x\\DSC2.ARW: not a raw".into()), None)
            .unwrap();
        lib.save_engine_result(ids[3], E, &EngineResult::Failed("reading x".into()), None).unwrap();
        assert_eq!(lib.retry_passing_failures("facts-0").unwrap(), 0, "another engine's rows are left alone");
        assert_eq!(lib.retry_passing_failures(E).unwrap(), 3);
        assert!(lib.engine_job(ids[0], E).unwrap().is_some(), "the worker stopped on it: tried again");
        assert!(lib.engine_job(ids[1], E).unwrap().is_some(), "the library was away: tried again");
        assert!(lib.engine_job(ids[2], E).unwrap().is_none(), "a file that doesn't decode stays failed");
    }

    /// An earlier version kept the error as "on this PC": those rows are in people's catalogs.
    #[test]
    fn a_heif_photo_without_a_decoder_waits_again_in_both_wordings() {
        let (lib, _, _, ids) = setup();
        for (id, on) in ids.iter().zip(["PC", "computer"]) {
            let failed = EngineResult::Failed(format!("decoding x.HIF: no HEIF decoder on this {on}"));
            lib.save_engine_result(*id, E, &failed, None).unwrap();
        }
        assert_eq!(lib.retry_passing_failures(E).unwrap(), 2);
    }

    #[test]
    fn a7r6_lossy_compressed_raws_an_older_decoder_refused_wait_again() {
        let (lib, _, _, ids) = setup();
        let refused = |mode: &str| {
            EngineResult::Failed(format!(
                "decoding D:\\x\\DSC1.ARW: rawler could not decode the file: Error: Unknown camera, model 'ILCE-7RM6', make: 'SONY', mode: '{mode}'"
            ))
        };
        lib.save_engine_result(ids[0], E, &refused("arw6"), None).unwrap();
        lib.save_engine_result(ids[1], E, &refused(""), None).unwrap();
        assert_eq!(lib.retry_passing_failures(E).unwrap(), 1);
        assert!(lib.engine_job(ids[0], E).unwrap().is_some(), "this build decodes the mode: tried again");
        assert!(lib.engine_job(ids[1], E).unwrap().is_none(), "a camera the decoder doesn't know stays failed");
    }
    #[test]
    fn a_raw_measured_on_its_jpeg_since_waits_again_once() {
        let (lib, _, _, ids) = setup();
        let old = [
            "Fujifilm X-T5: unsupported sensor layout GGRGGB with 1 values per pixel",
            "Sony DSC-RX1RM3: not a colour-filter-array image",
            "rawler could not decode the file: NEF compression Some(HighEfficency) is not supported",
        ];
        for (id, why) in ids.iter().zip(old) {
            lib.save_engine_result(*id, E, &EngineResult::Failed(format!(r"decoding D:\x\1.RAF: {why}")), None).unwrap();
        }
        let none = format!(r"decoding D:\x\2.RAF: no JPEG in it either: {}", old[0]);
        lib.save_engine_result(ids[3], E, &EngineResult::Failed(none), None).unwrap();
        assert_eq!(lib.retry_passing_failures(E).unwrap(), 3);
        assert!(lib.engine_job(ids[3], E).unwrap().is_none(), "nothing to measure it on: not tried at every start");
    }

}
