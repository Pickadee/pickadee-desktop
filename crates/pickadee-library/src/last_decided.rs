//! When the user last decided a photo by hand: Pickadee asks Training for a new model when the one it
//! follows is older. The decision log says whose a decision is; nothing here writes.

use anyhow::Result;
use rusqlite::params;

use crate::library::Library;
use crate::model::EventId;

impl Library {
    /// When the user last decided a photo of `event` by hand (RFC 3339): the last change of a photo's
    /// verdict, stars or reasons decides, and it counts unless it came from the engine or a folder
    /// move. None when no photo of it counts.
    pub fn last_decided_at_in(&self, event: EventId) -> Result<Option<String>> {
        self.last_decided_at_of(Some(event))
    }

    /// The same over the whole catalog.
    pub fn last_decided_at(&self) -> Result<Option<String>> {
        self.last_decided_at_of(None)
    }

    fn last_decided_at_of(&self, event: Option<EventId>) -> Result<Option<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT l.at FROM decision_log l
             JOIN (SELECT photo_id, MAX(id) AS id FROM decision_log
                   WHERE field IN ('verdict', 'stars', 'reasons') GROUP BY photo_id) last ON last.id = l.id
             JOIN photos p ON p.id = l.photo_id
             WHERE p.missing = 0 AND l.source NOT IN ('engine', 'folder')
               AND (?1 IS NULL OR p.event_id = ?1)",
        )?;
        let times = stmt.query_map(params![event.map(|e| e.0)], |r| r.get::<_, String>(0))?;
        // Compared as times: the offsets may differ.
        let mut last: Option<(chrono::DateTime<chrono::FixedOffset>, String)> = None;
        for at in times {
            let at = at?;
            let Ok(t) = chrono::DateTime::parse_from_rfc3339(&at) else { continue };
            if last.as_ref().is_none_or(|(l, _)| t > *l) {
                last = Some((t, at));
            }
        }
        Ok(last.map(|(_, at)| at))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::decisions::Change;
    use crate::model::{PhotoId, Source, Verdict};
    use crate::testutil::{add, library_with_event};

    /// A three-frame burst (A, B, C), then a single, then a two-frame burst nobody decided.
    fn setup() -> (Library, EventId, Vec<PhotoId>) {
        let folder = Path::new(r"D:\lib\2026-05-23");
        let (lib, event) = library_with_event(folder);
        let ids = [("DSC00010.ARW", 0), ("DSC00011.ARW", 100), ("DSC00012.ARW", 200), ("DSC00020.ARW", 9_000)]
            .into_iter()
            .chain([("DSC00030.ARW", 20_000), ("DSC00031.ARW", 20_100)])
            .map(|(name, ms)| add(&lib, event, folder, name, Some(ms), Some(600.0)))
            .collect();
        lib.regroup_bursts(event).unwrap();
        (lib, event, ids)
    }

    /// Sets when every log row of `photo` was written.
    fn at(lib: &Library, photo: PhotoId, at: &str) {
        lib.conn.execute("UPDATE decision_log SET at = ?1 WHERE photo_id = ?2", params![at, photo.0]).unwrap();
    }

    #[test]
    fn the_last_hand_decision_is_the_users_last_change_of_a_photo() {
        let (lib, event, ids) = setup();
        let other = lib.create_event("Herons", Path::new(r"D:\lib\h"), crate::testutil::day(), crate::testutil::day());
        let other = other.unwrap();
        let o = add(&lib, other, Path::new(r"D:\lib\h"), "DSC00090.ARW", Some(0), None);
        assert_eq!(lib.last_decided_at().unwrap(), None, "nothing decided");
        assert_eq!(lib.last_decided_at_in(event).unwrap(), None);

        lib.decide(ids[0], Change::Verdict(Verdict::Keep), Source::User).unwrap();
        at(&lib, ids[0], "2026-12-01T10:00:00+08:00");
        // Later in time though earlier as text: another offset.
        lib.decide(ids[1], Change::Stars(2), Source::User).unwrap();
        at(&lib, ids[1], "2026-12-01T03:30:00+00:00");
        lib.decide(o, Change::Verdict(Verdict::Reject), Source::User).unwrap();
        at(&lib, o, "2026-12-02T09:00:00+08:00");
        assert_eq!(lib.last_decided_at_in(event).unwrap().as_deref(), Some("2026-12-01T03:30:00+00:00"));
        assert_eq!(lib.last_decided_at().unwrap().as_deref(), Some("2026-12-02T09:00:00+08:00"));

        // The engine's or a folder's last word on a photo takes it out; a species keyword doesn't.
        lib.decide(ids[1], Change::Verdict(Verdict::Reject), Source::Folder).unwrap();
        at(&lib, ids[1], "2026-12-03T10:00:00+08:00");
        lib.decide(ids[0], Change::Species(Some("Little egret".into())), Source::Engine).unwrap();
        at(&lib, ids[0], "2026-12-01T10:00:00+08:00");
        assert_eq!(lib.last_decided_at_in(event).unwrap().as_deref(), Some("2026-12-01T10:00:00+08:00"));
        lib.decide(ids[2], Change::Verdict(Verdict::Keep), Source::Engine).unwrap();
        assert_eq!(lib.last_decided_at_in(event).unwrap().as_deref(), Some("2026-12-01T10:00:00+08:00"));

        // A photo whose file is gone doesn't count.
        lib.set_photo_missing(o, true).unwrap();
        assert_eq!(lib.last_decided_at().unwrap().as_deref(), Some("2026-12-01T10:00:00+08:00"));
    }
}
