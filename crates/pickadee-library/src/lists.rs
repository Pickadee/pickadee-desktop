//! The lists the screens read, one statement each (fast-events stage A §5.1): an event's photos
//! with their decisions, its engine results, and what every event's card counts. Each returns
//! exactly what the per-photo and per-event reads return; the tests hold them to it.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::params;

use crate::decisions::decision_row;
use crate::engine::{EngineResult, SHOWN, result_of};
use crate::library::{EventCounts, Library, photo_column_count, photo_columns_of, photo_row};
use crate::model::*;

// Home's statements (`all_card_facts`), each read by an index of V16 rather than over every photo
// with its decision. A photo has its decision row from the moment it is added (`add_photo`,
// `add_found_photo`), so what counts photos alone needs no join.

/// The event's photos and those in `_Rejects`, from `photos_in_events` alone.
const PHOTO_COUNTS: &str = "SELECT event_id, COUNT(*), SUM(location = 'rejects') FROM photos
     WHERE missing = 0 GROUP BY event_id";

/// An undecided photo without a star counts nothing of the decisions, so only the decided and
/// starred photos are read, by the partial index `decisions_decided`: the `WHERE` repeats its
/// condition for SQLite to use it, and `CROSS JOIN` reads them before their photos.
const DECIDED_COUNTS: &str = "SELECT p.event_id, SUM(d.verdict <> 'undecided'), SUM(d.verdict = 'keep'),
         SUM(d.verdict = 'keep' AND d.stars = 5), SUM(d.verdict = 'reject' AND p.location = 'event')
     FROM decisions d CROSS JOIN photos p ON p.id = d.photo_id
     WHERE (d.verdict <> 'undecided' OR d.stars > 0) AND p.missing = 0 GROUP BY p.event_id";

/// The cover in `Library::cover`'s order (the highest-rated keeper, the earliest on a tie): a keeper
/// or a starred photo comes before every other, so an event with one has its cover among them,
/// read as `DECIDED_COUNTS` reads them.
const RANKED_COVERS: &str = "SELECT event_id, id, orientation FROM (
         SELECT p.event_id, p.id, p.orientation, ROW_NUMBER() OVER (PARTITION BY p.event_id
             ORDER BY (d.verdict = 'keep') DESC, d.stars DESC, p.captured_ms IS NULL, p.captured_ms, p.id) AS n
         FROM decisions d CROSS JOIN photos p ON p.id = d.photo_id
         WHERE (d.verdict <> 'undecided' OR d.stars > 0) AND (d.verdict = 'keep' OR d.stars > 0) AND p.missing = 0)
     WHERE n = 1";

/// The cover of an event without one: the rest are alike, so its first photo, the earliest
/// captured (the lowest id on a tie), else the first without a capture time, each found in
/// `photos_by_event`.
const FIRST_PHOTOS: &str = "SELECT f.event_id, p.id, p.orientation FROM (
         SELECT e.id AS event_id, COALESCE(
             (SELECT id FROM photos WHERE event_id = e.id AND missing = 0 AND captured_ms IS NOT NULL
              ORDER BY captured_ms, id LIMIT 1),
             (SELECT id FROM photos WHERE event_id = e.id AND missing = 0 AND captured_ms IS NULL
              ORDER BY id LIMIT 1)) AS photo
         FROM events e) f
     JOIN photos p ON p.id = f.photo";

/// The engine's done and failed results by `results_by_engine`, each with its photo's event.
const ANALYSED: &str = "SELECT p.event_id, COUNT(*) FROM engine_results r CROSS JOIN photos p ON p.id = r.photo_id
     WHERE r.engine = ?1 AND r.status IN ('done', 'failed') AND p.missing = 0 GROUP BY p.event_id";

/// What an event's card counts and shows (Home, the open events, the event header).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardFacts {
    pub counts: EventCounts,
    /// The cover (`Library::cover`) and its EXIF orientation.
    pub cover: Option<(PhotoId, u16)>,
    /// Photos with a result for the engine asked for (`Library::analysed`).
    pub analysed: usize,
    /// The steps marked done, in flow order (`Library::steps_done`).
    pub steps: Vec<Step>,
}

impl Library {
    /// The event's photos in capture order, each with its decision: `photos` and `decision` in one
    /// statement.
    pub fn photos_with_decisions(&self, event: EventId) -> Result<Vec<(Photo, Decision)>> {
        let at = photo_column_count();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {}, d.verdict, d.stars, d.reasons, d.dxo, d.eye_x, d.eye_y, d.species
             FROM photos p JOIN decisions d ON d.photo_id = p.id
             WHERE p.event_id = ?1 AND p.missing = 0
             ORDER BY p.captured_ms IS NULL, p.captured_ms, p.id",
            photo_columns_of("p")
        ))?;
        let rows = stmt.query_map([event.0], |r| Ok((photo_row(r)?, decision_row(r, at)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The results to show of the event's photos (not the missing ones), by photo: `shown_result` of
    /// each in one statement. A photo waiting for its first has none.
    pub fn engine_results(&self, event: EventId, engine: &str) -> Result<HashMap<PhotoId, EngineResult>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT r.photo_id, r.status, r.facts, r.error FROM photos p JOIN engine_results r ON r.rowid = ({SHOWN})
             WHERE p.event_id = ?1 AND p.missing = 0"
        ))?;
        let rows = stmt.query_map(params![event.0, engine], |r| {
            Ok((
                PhotoId(r.get(0)?),
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (photo, status, facts, error) = row?;
            if let Some(result) = result_of(&status, facts, error) {
                out.insert(photo, result);
            }
        }
        Ok(out)
    }

    /// The facts to show (`shown_result`) of every photo with a species keyword (`species_photos`), in one
    /// statement: the life list reads them all each time it opens.
    pub fn species_facts(&self, engine: &str) -> Result<HashMap<PhotoId, String>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT p.id, r.facts FROM decisions d JOIN photos p ON p.id = d.photo_id
                 JOIN engine_results r ON r.rowid = ({SHOWN})
             WHERE d.species IS NOT NULL AND trim(d.species) != '' AND p.missing = ?1
                 AND r.status = 'done' AND r.facts IS NOT NULL"
        ))?;
        let rows = stmt.query_map(params![0, engine], |r| Ok((PhotoId(r.get(0)?), r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// One event's card facts, from its own queries (the event header, the open events).
    pub fn card_facts(&self, event: EventId, engine: &str) -> Result<CardFacts> {
        let cover = match self.cover(event)? {
            Some(photo) => Some((photo, self.photo(photo)?.orientation)),
            None => None,
        };
        Ok(CardFacts {
            counts: self.event_counts(event)?,
            cover,
            analysed: self.analysed(event, engine)?,
            steps: self.steps_done(event)?,
        })
    }

    /// Every event's card facts, removed ones too, in grouped statements read by index
    /// (Home): what `card_facts` gives each. They read in one read transaction, so a commit between
    /// two of them can't mix two moments of the catalog within a card.
    pub fn all_card_facts(&self, engine: &str) -> Result<HashMap<EventId, CardFacts>> {
        let tx = self.conn.unchecked_transaction()?;
        let out = self.all_card_facts_read(engine)?;
        tx.commit()?;
        Ok(out)
    }

    fn all_card_facts_read(&self, engine: &str) -> Result<HashMap<EventId, CardFacts>> {
        let mut out: HashMap<EventId, CardFacts> = HashMap::new();
        let mut stmt = self.conn.prepare("SELECT id FROM events")?;
        for id in stmt.query_map([], |r| r.get::<_, i64>(0))? {
            out.insert(EventId(id?), CardFacts::default());
        }
        let count = |r: &rusqlite::Row, i: usize| -> rusqlite::Result<usize> { Ok(r.get::<_, i64>(i)? as usize) };
        let mut stmt = self.conn.prepare(PHOTO_COUNTS)?;
        for row in stmt.query_map([], |r| Ok((EventId(r.get(0)?), count(r, 1)?, count(r, 2)?)))? {
            let (event, photos, rejects_moved) = row?;
            if let Some(f) = out.get_mut(&event) {
                (f.counts.photos, f.counts.rejects_moved) = (photos, rejects_moved);
            }
        }
        let mut stmt = self.conn.prepare(DECIDED_COUNTS)?;
        for row in
            stmt.query_map([], |r| Ok((EventId(r.get(0)?), [count(r, 1)?, count(r, 2)?, count(r, 3)?, count(r, 4)?])))?
        {
            let (event, [decided, keepers, five_star, rejects_marked]) = row?;
            if let Some(f) = out.get_mut(&event) {
                let c = &mut f.counts;
                (c.decided, c.keepers, c.five_star, c.rejects_marked) = (decided, keepers, five_star, rejects_marked);
            }
        }
        // The first photos, then the keepers and starred photos where an event has one.
        for sql in [FIRST_PHOTOS, RANKED_COVERS] {
            let mut stmt = self.conn.prepare(sql)?;
            for row in
                stmt.query_map([], |r| Ok((EventId(r.get(0)?), PhotoId(r.get(1)?), r.get::<_, i64>(2)? as u16)))?
            {
                let (event, photo, orientation) = row?;
                if let Some(f) = out.get_mut(&event) {
                    f.cover = Some((photo, orientation));
                }
            }
        }
        let mut stmt = self.conn.prepare(ANALYSED)?;
        for row in stmt.query_map([engine], |r| Ok((EventId(r.get(0)?), count(r, 1)?)))? {
            let (event, n) = row?;
            if let Some(f) = out.get_mut(&event) {
                f.analysed = n;
            }
        }
        let mut stmt = self.conn.prepare("SELECT event_id, step FROM event_steps")?;
        for row in stmt.query_map([], |r| Ok((EventId(r.get(0)?), r.get::<_, String>(1)?)))? {
            let (event, step) = row?;
            if let (Some(f), Some(step)) = (out.get_mut(&event), Step::parse(&step)) {
                f.steps.push(step);
            }
        }
        for f in out.values_mut() {
            f.steps.sort();
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;

    use super::*;
    use crate::Change;
    use crate::testutil::{add, day};

    const E: &str = "facts-1";

    /// Egrets: two bursts and two photos with no capture time (one missing, one never decided);
    /// decisions of every kind (stars, reasons, the DxO switch, an eye mark, a keyword), one photo
    /// decided several times (the last wins), two five-star keepers (the earliest is the cover);
    /// results done, failed, crashed, of another engine and of the missing photo; a reject in
    /// `_Rejects`, steps done (and an old step no longer one). Kites: removed from Pickadee. An
    /// event with no photo.
    fn fixture() -> (Library, Vec<EventId>, Vec<PhotoId>) {
        let lib = Library::open_in_memory().unwrap();
        let (fa, fb) = (Path::new(r"D:\a"), Path::new(r"D:\b"));
        let a = lib.create_event("Egrets", fa, day(), day()).unwrap();
        let b = lib.create_event("Kites", fb, day(), day()).unwrap();
        let p: Vec<PhotoId> = [
            (a, fa, "DSC00001.ARW", Some(1_000)),
            (a, fa, "DSC00002.ARW", Some(1_100)),
            (a, fa, "DSC00003.ARW", Some(1_200)),
            (a, fa, "DSC00010.ARW", Some(90_000)),
            (a, fa, "DSC00011.ARW", None),
            (b, fb, "DSC00020.ARW", Some(5_000)),
            (a, fa, "DSC00012.ARW", None),
        ]
        .into_iter()
        .map(|(e, f, name, ms)| add(&lib, e, f, name, ms, Some(600.0)))
        .collect();
        lib.regroup_bursts(a).unwrap();
        lib.regroup_bursts(b).unwrap();
        lib.decide(p[0], Change::Stars(3), Source::User).unwrap();
        lib.decide(p[0], Change::Reasons(vec![Reason::Soft]), Source::User).unwrap();
        lib.decide(p[0], Change::Stars(5), Source::User).unwrap();
        lib.decide(p[1], Change::Reasons(vec![Reason::Soft, Reason::CutOff]), Source::User).unwrap();
        lib.relocate_photo(p[1], Path::new(r"D:\a\_Rejects\DSC00002.ARW"), Location::Rejects).unwrap();
        lib.decide(p[2], Change::Dxo(DxoChoice::On), Source::User).unwrap();
        lib.decide(p[2], Change::Stars(5), Source::User).unwrap();
        lib.decide(p[3], Change::Eye(Some((0.4, 0.3))), Source::User).unwrap();
        lib.decide(p[3], Change::Species(Some("Little egret".into())), Source::User).unwrap();
        lib.save_engine_result(p[0], E, &EngineResult::Done("{\"lap_af\":3}".into()), None).unwrap();
        lib.save_engine_result(p[1], E, &EngineResult::Failed("not a raw".into()), None).unwrap();
        lib.engine_crashed(p[2], E).unwrap();
        lib.save_engine_result(p[2], "facts-0", &EngineResult::Done("{}".into()), None).unwrap();
        lib.save_engine_result(p[4], E, &EngineResult::Done("{}".into()), None).unwrap();
        lib.set_photo_missing(p[4], true).unwrap();
        lib.mark_step_done(a, Step::Cull).unwrap();
        lib.mark_step_done(a, Step::Import).unwrap();
        lib.conn
            .execute("INSERT INTO event_steps (event_id, step, done_at) VALUES (?1, 'lightroom', 'then')", [a.0])
            .unwrap();
        lib.decide(p[5], Change::Verdict(Verdict::Keep), Source::User).unwrap();
        lib.hide_event(b).unwrap();
        let empty = lib.create_event("Birding day", Path::new(r"D:\p"), day(), day()).unwrap();
        (lib, vec![a, b, empty], p)
    }

    #[test]
    fn photos_come_with_their_decisions_in_one_read() {
        let (lib, events, p) = fixture();
        for e in &events {
            let one_by_one: Vec<(Photo, Decision)> = lib
                .photos(*e)
                .unwrap()
                .into_iter()
                .map(|p| {
                    let d = lib.decision(p.id).unwrap();
                    (p, d)
                })
                .collect();
            assert_eq!(lib.photos_with_decisions(*e).unwrap(), one_by_one, "event {}", e.0);
        }
        let a = lib.photos_with_decisions(events[0]).unwrap();
        assert_eq!(
            a.iter().map(|(photo, _)| photo.id).collect::<Vec<_>>(),
            vec![p[0], p[1], p[2], p[3], p[6]],
            "capture order, no capture time last; the missing photo is left out"
        );
        let d = &a[0].1;
        assert_eq!((d.verdict, d.stars, d.reasons.len()), (Verdict::Keep, 5, 0), "the last decision wins");
        assert_eq!(a[3].1.eye, Some((0.4, 0.3)));
        assert_eq!(a[4].1, Decision::default(), "never decided");
        assert!(lib.photos_with_decisions(events[2]).unwrap().is_empty(), "it has no photo");
    }

    #[test]
    fn an_events_engine_results_come_in_one_read() {
        let (lib, events, p) = fixture();
        for e in &events {
            let one_by_one: HashMap<PhotoId, EngineResult> = lib
                .photos(*e)
                .unwrap()
                .iter()
                .filter_map(|p| lib.shown_result(p.id, E).unwrap().map(|r| (p.id, r)))
                .collect();
            assert_eq!(lib.engine_results(*e, E).unwrap(), one_by_one, "event {}", e.0);
        }
        let a = lib.engine_results(events[0], E).unwrap();
        assert_eq!(
            a,
            HashMap::from([
                (p[0], EngineResult::Done("{\"lap_af\":3}".into())),
                (p[1], EngineResult::Failed("not a raw".into())),
                (p[2], EngineResult::Done("{}".into())),
            ]),
            "done and failed; a crash waits, another engine's result shown meanwhile; not the missing photo's"
        );
        assert!(lib.engine_results(events[2], E).unwrap().is_empty());
    }

    #[test]
    fn the_facts_of_the_photos_with_a_species_come_in_one_read() {
        let (lib, _, p) = fixture();
        for photo in &p {
            lib.decide(*photo, Change::Species(Some("Black kite".into())), Source::User).unwrap();
        }
        lib.decide(p[2], Change::Species(None), Source::User).unwrap();
        let one_by_one: HashMap<PhotoId, String> = lib
            .species_photos()
            .unwrap()
            .iter()
            .filter_map(|p| match lib.shown_result(p.photo, E).unwrap() {
                Some(EngineResult::Done(facts)) => Some((p.photo, facts)),
                _ => None,
            })
            .collect();
        assert!(one_by_one.contains_key(&p[0]) && !one_by_one.contains_key(&p[2]));
        assert_eq!(lib.species_facts(E).unwrap(), one_by_one);
    }

    #[test]
    fn every_events_card_facts_come_in_one_pass() {
        let (lib, events, p) = fixture();
        let all = lib.all_card_facts(E).unwrap();
        assert_eq!(all.len(), 3, "removed and empty events too");
        for e in &events {
            assert_eq!(all[e], lib.card_facts(*e, E).unwrap(), "event {}", e.0);
        }
        let a = &all[&events[0]];
        assert_eq!(
            (
                a.counts.photos,
                a.counts.decided,
                a.counts.keepers,
                a.counts.five_star,
                a.counts.rejects_moved,
                a.analysed
            ),
            (5, 3, 2, 2, 1, 2)
        );
        assert_eq!(a.cover, Some((p[0], 1)), "of two five-star keepers, the earliest");
        assert_eq!(a.steps, vec![Step::Import, Step::Cull], "an old step is no step");
        assert_eq!(all[&events[1]].cover, Some((p[5], 1)));
        assert_eq!(all[&events[2]].cover, None, "no photo, no cover");
        assert_eq!(all[&events[2]].counts, EventCounts::default());
    }

    /// Home's card facts on the read-only connection (fast-events stage A §5.1): its statements in
    /// one read transaction, ended once read, with what the catalog wrote.
    #[test]
    fn every_events_card_facts_read_in_one_transaction_on_the_reader() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        let lib = Library::open(&path).unwrap();
        let reader = Library::open_reader(&path).unwrap();
        let folder = Path::new(r"D:\a");
        let e = lib.create_event("Egrets", folder, day(), day()).unwrap();
        let p = add(&lib, e, folder, "DSC00001.ARW", Some(1_000), None);
        lib.decide(p, Change::Stars(5), Source::User).unwrap();
        let all = reader.all_card_facts(E).unwrap();
        assert_eq!(all[&e], lib.card_facts(e, E).unwrap());
        assert_eq!((all[&e].counts.photos, all[&e].counts.keepers, all[&e].cover), (1, 1, Some((p, 1))));
        assert!(reader.conn.is_autocommit(), "no transaction left open");
        // The next read sees the next commit.
        add(&lib, e, folder, "DSC00002.ARW", Some(2_000), None);
        assert_eq!(reader.all_card_facts(E).unwrap()[&e].counts.photos, 2);
    }

    /// The covers of events without a keeper, each held to `card_facts`: a reject without stars is
    /// like any other photo (the earliest is the cover, a missing one is not), a starred photo still
    /// undecided comes first, a tie in capture time goes to the lowest id, and with no capture time
    /// the lowest id that isn't missing.
    #[test]
    fn an_event_without_a_keeper_has_its_first_photo_for_cover() {
        let lib = Library::open_in_memory().unwrap();
        let mut covers = Vec::new();
        let event = |name: &str| {
            let folder = Path::new(r"D:\").join(name);
            (lib.create_event(name, &folder, day(), day()).unwrap(), folder)
        };
        let (e, f) = event("Rejected");
        let gone = add(&lib, e, &f, "DSC00001.ARW", Some(1_000), None);
        lib.set_photo_missing(gone, true).unwrap();
        add(&lib, e, &f, "DSC00003.ARW", Some(3_000), None);
        let rejected = add(&lib, e, &f, "DSC00002.ARW", Some(2_000), None);
        lib.decide(rejected, Change::Verdict(Verdict::Reject), Source::User).unwrap();
        let later = add(&lib, e, &f, "DSC00005.ARW", Some(5_000), None);
        lib.decide(later, Change::Verdict(Verdict::Reject), Source::User).unwrap();
        add(&lib, e, &f, "DSC00004.ARW", None, None);
        covers.push((e, rejected, "the earliest photo there, a reject"));
        let (e, f) = event("Starred");
        add(&lib, e, &f, "DSC00001.ARW", Some(1_000), None);
        let starred = add(&lib, e, &f, "DSC00002.ARW", Some(2_000), None);
        lib.conn.execute("UPDATE decisions SET stars = 2 WHERE photo_id = ?1", [starred.0]).unwrap();
        covers.push((e, starred, "two stars before none, undecided"));
        let (e, f) = event("Tied");
        let tied = add(&lib, e, &f, "DSC00002.ARW", Some(5_000), None);
        add(&lib, e, &f, "DSC00001.ARW", Some(5_000), None);
        add(&lib, e, &f, "DSC00003.ARW", Some(6_000), None);
        covers.push((e, tied, "the lowest id of the two taken at once"));
        let (e, f) = event("Untimed");
        let gone = add(&lib, e, &f, "DSC00001.ARW", None, None);
        lib.set_photo_missing(gone, true).unwrap();
        let untimed = add(&lib, e, &f, "DSC00002.ARW", None, None);
        add(&lib, e, &f, "DSC00003.ARW", None, None);
        covers.push((e, untimed, "the lowest id still there"));
        let (e, f) = event("Gone");
        let gone = add(&lib, e, &f, "DSC00001.ARW", Some(1_000), None);
        lib.set_photo_missing(gone, true).unwrap();
        let all = lib.all_card_facts(E).unwrap();
        assert_eq!(all[&e], lib.card_facts(e, E).unwrap());
        assert_eq!(all[&e].cover, None, "every photo missing");
        for (e, cover, why) in covers {
            assert_eq!(all[&e], lib.card_facts(e, E).unwrap(), "{why}");
            assert_eq!(all[&e].cover, Some((cover, 1)), "{why}");
        }
        let rejected_event = &all[&lib.photo(rejected).unwrap().event];
        assert_eq!((rejected_event.counts.photos, rejected_event.counts.decided), (4, 2));
    }

    /// Home's statements and an event's bursts read by the indexes of V16, not over every photo.
    #[test]
    fn homes_reads_and_an_events_bursts_go_by_index() {
        let (lib, _, _) = fixture();
        for (sql, index) in [
            (PHOTO_COUNTS, "COVERING INDEX photos_in_events"),
            (DECIDED_COUNTS, "COVERING INDEX decisions_decided"),
            (RANKED_COVERS, "COVERING INDEX decisions_decided"),
            (FIRST_PHOTOS, "INDEX photos_by_event"),
            (ANALYSED, "COVERING INDEX results_by_engine"),
            (crate::library::BURSTS, "COVERING INDEX bursts_by_event"),
        ] {
            let mut stmt = lib.conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let args = rusqlite::params_from_iter(std::iter::repeat_n(1, stmt.parameter_count()));
            let plan: Vec<String> =
                stmt.query_map(args, |r| r.get(3)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
            assert!(plan.iter().any(|line| line.contains(index)), "{index} in {plan:?}");
            assert!(
                plan.iter().all(|line| !line.starts_with("SCAN")
                    || line.contains("COVERING INDEX")
                    || line.starts_with("SCAN (")),
                "no table read whole: {plan:?}"
            );
        }
    }
}
