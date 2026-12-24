//! Hand-off as live lists (spec 2026-11-18): which keepers go to DxO, which DNG is a photo's, and
//! where each keeper stands. Nothing here touches files; `src-tauri/src/handoff.rs` walks folders
//! and reads Lightroom's library.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::NaiveDateTime;
use rusqlite::params;

use crate::library::{DATE_TIME, Library, now, path_text};

use crate::model::{DxoChoice, EventId, PhotoId};

/// A confirmed keeper, as the lists need it.
#[derive(Clone, Debug, PartialEq)]
pub struct Keeper {
    pub photo: PhotoId,
    pub event: EventId,
    pub path: PathBuf,
    /// The camera's file name, e.g. `DSC03933.ARW`.
    pub original_name: String,
    /// Camera local time.
    pub captured: Option<NaiveDateTime>,
    pub iso: Option<u32>,
    pub dxo: DxoChoice,
    pub stars: u8,
}

/// Where a confirmed keeper stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    WaitingDxo,
    WaitingLightroom,
    InLightroom,
}

/// Spec §3.1: the switch on wins; else ISO at or above the cut-off unless switched off.
pub fn needs_dxo(iso: Option<u32>, dxo: DxoChoice, cutoff: u32) -> bool {
    match dxo {
        DxoChoice::On => true,
        DxoChoice::Off => false,
        DxoChoice::Auto => iso.is_some_and(|i| i >= cutoff),
    }
}

/// The file name without its extension, lower-cased (Windows and the NAS ignore case).
pub fn stem(name: &str) -> String {
    let name = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let s = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    };
    s.to_lowercase()
}

/// Whether `dng` (a file name) is PureRAW's output of the photo at `photo_path`: its stem starts with
/// the photo's stem followed by `-` or `_` (`…_DSC03933-DxO_DeepPRIME XD3.dng`, `…_DSC03933_DxO.dng`),
/// so `DSC0393` never claims `DSC03933`'s DNG.
pub fn dng_of(dng: &str, photo_path: &Path) -> bool {
    if !dng.to_ascii_lowercase().ends_with(".dng") {
        return false;
    }
    let Some(photo) = photo_path.file_name().and_then(|n| n.to_str()) else { return false };
    let (d, p) = (stem(dng), stem(photo));
    d.strip_prefix(&p).is_some_and(|rest| rest.starts_with(['-', '_']))
}

/// The stage of `k`, given its DNG (if one was found) and whether Lightroom has it.
pub fn stage(k: &Keeper, dng: Option<&Path>, in_lightroom: bool, cutoff: u32) -> Stage {
    if in_lightroom {
        Stage::InLightroom
    } else if dng.is_none() && needs_dxo(k.iso, k.dxo, cutoff) {
        Stage::WaitingDxo
    } else {
        Stage::WaitingLightroom
    }
}

/// The `decision_log.source` values of the user's own hand (`Source::by_hand`).
pub(crate) const BY_HAND: &str = "'user', 'accepted-suggestion', 'accepted-burst', 'undo', 'redo'";

impl Library {
    /// The keepers the user confirmed (spec 2026-11-18 §2.1): verdict keep, and the last change of
    /// its verdict, stars or reasons came from the user's hand (the rule of `verdict_set_by_hand`):
    /// re-starring a keep a sidecar gave confirms it. A keep read from a sidecar already there
    /// (`found`) or given by a folder move, and left so, doesn't count. Photos in `_Rejects` or
    /// missing are left out. Ordered by event, then capture time.
    pub fn confirmed_keepers(&self) -> Result<Vec<Keeper>> {
        let sql = format!(
            "SELECT p.id, p.event_id, p.path, p.original_name, p.captured, p.iso, d.dxo, d.stars
             FROM photos p JOIN decisions d ON d.photo_id = p.id
             WHERE d.verdict = 'keep' AND p.location = 'event' AND p.missing = 0
               AND (SELECT l.source FROM decision_log l
                    WHERE l.photo_id = p.id AND l.field IN ('verdict', 'stars', 'reasons')
                    ORDER BY l.id DESC LIMIT 1) IN ({BY_HAND})
             ORDER BY p.event_id, p.captured_ms IS NULL, p.captured_ms, p.id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], |r| {
            let captured: Option<String> = r.get(4)?;
            Ok(Keeper {
                photo: PhotoId(r.get(0)?),
                event: EventId(r.get(1)?),
                path: PathBuf::from(r.get::<_, String>(2)?),
                original_name: r.get(3)?,
                captured: captured.and_then(|c| NaiveDateTime::parse_from_str(&c, DATE_TIME).ok()),
                iso: r.get::<_, Option<i64>>(5)?.map(|i| i as u32),
                dxo: DxoChoice::parse(&r.get::<_, String>(6)?).unwrap_or(DxoChoice::Auto),
                stars: r.get::<_, i64>(7)? as u8,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Replaces the event's DNGs with `found` (photo, path, the DNG file's modified time as RFC 3339
    /// in UTC), as one walk of its folder saw them: every DNG of the event not in `found` is
    /// forgotten. So call it only after a complete, successful walk of the event's folder; a walk
    /// cut short would forget DNGs still there. A new DNG's `found_at` is its file time (so DNGs
    /// written long ago aren't "back from DxO today" on the first walk); one seen before keeps the
    /// time first stored.
    pub fn set_event_dngs(&self, event: EventId, found: &[(PhotoId, PathBuf, String)]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let keep: Vec<String> =
            found.iter().map(|(_, p, _)| path_text(p).map(str::to_string)).collect::<Result<_>>()?;
        {
            let mut stale = tx.prepare(
                "SELECT f.path FROM dng_files f JOIN photos p ON p.id = f.photo_id WHERE p.event_id = ?1",
            )?;
            let known: Vec<String> = stale.query_map([event.0], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            for path in known.iter().filter(|k| !keep.contains(k)) {
                tx.execute("DELETE FROM dng_files WHERE path = ?1", [path])?;
            }
        }
        for ((photo, _, modified), path) in found.iter().zip(&keep) {
            tx.execute(
                "INSERT INTO dng_files (path, photo_id, found_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(path) DO UPDATE SET photo_id = excluded.photo_id",
                params![path, photo.0, modified],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Every photo's DNG and when it was found (RFC 3339, UTC: the strings sort by time). A photo
    /// with several keeps the newest one, the last stored on a tie.
    pub fn dngs(&self) -> Result<HashMap<PhotoId, (PathBuf, String)>> {
        let mut stmt =
            self.conn.prepare("SELECT photo_id, path, found_at FROM dng_files ORDER BY found_at, rowid")?;
        let rows = stmt.query_map([], |r| {
            Ok((PhotoId(r.get(0)?), (PathBuf::from(r.get::<_, String>(1)?), r.get::<_, String>(2)?)))
        })?;
        Ok(rows.collect::<rusqlite::Result<HashMap<_, _>>>()?)
    }

    /// Records that `photos` were sent to `program` (its display name) with Export to, now. A photo
    /// sent before keeps its first time and gets the new last time and program.
    pub fn record_exported(&self, photos: &[PhotoId], program: &str) -> Result<()> {
        let at = now();
        let tx = self.conn.unchecked_transaction()?;
        for p in photos {
            tx.execute(
                "INSERT INTO photo_exports (photo_id, first_at, last_at, program) VALUES (?1, ?2, ?2, ?3)
                 ON CONFLICT(photo_id) DO UPDATE SET last_at = excluded.last_at, program = excluded.program",
                params![p.0, at, program],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Every photo sent with Export to at least once, by id.
    pub fn exported_photos(&self) -> Result<Vec<PhotoId>> {
        let mut stmt = self.conn.prepare("SELECT photo_id FROM photo_exports ORDER BY photo_id")?;
        let rows = stmt.query_map([], |r| Ok(PhotoId(r.get(0)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keeper(iso: u32, dxo: DxoChoice) -> Keeper {
        Keeper {
            photo: PhotoId(1),
            event: EventId(1),
            path: PathBuf::from(r"\\nas\events\2026-05-23\2026-05-23_094305_DSC03933.ARW"),
            original_name: "DSC03933.ARW".into(),
            captured: None,
            iso: Some(iso),
            dxo,
            stars: 0,
        }
    }

    #[test]
    fn the_dxo_rule() {
        assert!(needs_dxo(Some(1600), DxoChoice::Auto, 1600), "at the cut-off");
        assert!(!needs_dxo(Some(1250), DxoChoice::Auto, 1600));
        assert!(!needs_dxo(Some(6400), DxoChoice::Off, 1600), "switched off");
        assert!(needs_dxo(Some(100), DxoChoice::On, 1600), "switched on, whatever the ISO");
        assert!(!needs_dxo(None, DxoChoice::Auto, 1600), "no ISO: not by the rule");
    }

    #[test]
    fn a_dng_is_a_photos_by_name() {
        let photo = Path::new(r"\\nas\e\2026-05-23_094305_DSC03933.ARW");
        assert!(dng_of("2026-05-23_094305_DSC03933-DxO_DeepPRIME XD3.dng", photo));
        assert!(dng_of("2026-05-23_094305_dsc03933_DxO.DNG", photo), "case is ignored");
        assert!(!dng_of("2026-05-23_094305_DSC039330-DxO_DeepPRIME XD3.dng", photo), "another frame");
        assert!(!dng_of("2026-05-23_094305_DSC03933.ARW", photo), "not a DNG");
        assert!(!dng_of("2026-05-23_094305_DSC03933.dng", photo), "no suffix: not PureRAW's");
    }

    #[test]
    fn stages() {
        let hot = keeper(3200, DxoChoice::Auto);
        let dng = Path::new(r"\\nas\e\denoised\2026-05-23_094305_DSC03933-DxO_DeepPRIME XD3.dng");
        assert_eq!(stage(&hot, None, false, 1600), Stage::WaitingDxo);
        assert_eq!(stage(&hot, Some(dng), false, 1600), Stage::WaitingLightroom, "DNG back");
        assert_eq!(stage(&hot, Some(dng), true, 1600), Stage::InLightroom);
        // Already in Lightroom without a DNG (added as the ARW before Pickadee): done, not waiting for DxO.
        assert_eq!(stage(&hot, None, true, 1600), Stage::InLightroom);
        let cool = keeper(400, DxoChoice::Auto);
        assert_eq!(stage(&cool, None, false, 1600), Stage::WaitingLightroom);
        let off = keeper(6400, DxoChoice::Off);
        assert_eq!(stage(&off, None, false, 1600), Stage::WaitingLightroom, "skip DxO");
    }

    use crate::Change;
    use crate::model::{Source, Verdict};
    use crate::testutil::{add, library_with_event};

    #[test]
    fn a_photo_sent_on_is_a_confirmed_keeper() {
        let dir = PathBuf::from(r"C:\nowhere\2026-05-23");
        let (lib, event) = library_with_event(&dir);
        let undecided = add(&lib, event, &dir, "DSC00001.ARW", Some(1), None);
        let rejected = add(&lib, event, &dir, "DSC00002.ARW", Some(2), None);
        let found = add(&lib, event, &dir, "DSC00003.ARW", Some(3), None);
        lib.decide(rejected, Change::Reasons(vec![crate::model::Reason::Soft]), Source::User).unwrap();
        lib.decide(found, Change::Verdict(Verdict::Keep), Source::Found).unwrap();
        assert!(lib.confirmed_keepers().unwrap().is_empty());
        let action = lib.send(&[(undecided, Some(DxoChoice::On)), (rejected, None), (found, Some(DxoChoice::Off))]).unwrap().unwrap();
        let ks = lib.confirmed_keepers().unwrap();
        let got: Vec<(PhotoId, DxoChoice)> = ks.iter().map(|k| (k.photo, k.dxo)).collect();
        assert_eq!(got, vec![(undecided, DxoChoice::On), (rejected, DxoChoice::Auto), (found, DxoChoice::Off)], "the sidecar's keep too");
        assert!(lib.decision(rejected).unwrap().reasons.is_empty());
        assert_eq!(lib.action_photos(action).unwrap(), vec![undecided, rejected, found], "one action");
        // Once undone the verdicts are back; the sidecar's keep stays a keep.
        lib.undo(action).unwrap();
        assert_eq!(lib.decision(undecided).unwrap().verdict, Verdict::Undecided);
        assert_eq!(lib.decision(rejected).unwrap().verdict, Verdict::Reject);
        assert_eq!(lib.decision(found).unwrap().dxo, DxoChoice::Auto);
        // Sending a confirmed keeper with nothing to change is no action.
        let k = add(&lib, event, &dir, "DSC00004.ARW", Some(4), None);
        lib.decide(k, Change::Verdict(Verdict::Keep), Source::User).unwrap();
        assert_eq!(lib.send(&[(k, None)]).unwrap(), None);
    }

    #[test]
    fn confirmed_keepers_are_kept_by_hand() {
        let dir = PathBuf::from(r"C:\nowhere\2026-05-23");
        let (lib, event) = library_with_event(&dir);
        let by_key = add(&lib, event, &dir, "DSC00001.ARW", Some(1), None);
        let accepted = add(&lib, event, &dir, "DSC00002.ARW", Some(2), None);
        let found = add(&lib, event, &dir, "DSC00003.ARW", Some(3), None);
        let rejected = add(&lib, event, &dir, "DSC00004.ARW", Some(4), None);
        let undone = add(&lib, event, &dir, "DSC00005.ARW", Some(5), None);
        lib.decide(by_key, Change::Verdict(Verdict::Keep), Source::User).unwrap();
        lib.decide(accepted, Change::Verdict(Verdict::Keep), Source::AcceptedSuggestion).unwrap();
        lib.decide(found, Change::Verdict(Verdict::Keep), Source::Found).unwrap();
        lib.decide(rejected, Change::Verdict(Verdict::Reject), Source::User).unwrap();
        let a = lib.decide(undone, Change::Verdict(Verdict::Keep), Source::User).unwrap().unwrap();
        lib.undo(a).unwrap();
        let ids: Vec<PhotoId> = lib.confirmed_keepers().unwrap().iter().map(|k| k.photo).collect();
        assert_eq!(ids, vec![by_key, accepted], "a sidecar's keep and an undone keep don't count");
        let k = &lib.confirmed_keepers().unwrap()[0];
        assert_eq!((k.event, k.original_name.as_str(), k.dxo), (event, "DSC00001.ARW", DxoChoice::Auto));
    }

    #[test]
    fn a_sidecars_keep_the_user_re_stars_is_confirmed() {
        let dir = PathBuf::from(r"C:\nowhere\2026-05-23");
        let (lib, event) = library_with_event(&dir);
        let restarred = add(&lib, event, &dir, "DSC00001.ARW", Some(1), None);
        let found = add(&lib, event, &dir, "DSC00002.ARW", Some(2), None);
        lib.decide(restarred, Change::Verdict(Verdict::Keep), Source::Found).unwrap();
        lib.decide(found, Change::Verdict(Verdict::Keep), Source::Found).unwrap();
        // Re-starring a keeper logs only a `stars` row: the user has still looked at it and kept it.
        lib.decide(restarred, Change::Stars(5), Source::User).unwrap();
        let ids: Vec<PhotoId> = lib.confirmed_keepers().unwrap().iter().map(|k| k.photo).collect();
        assert_eq!(ids, vec![restarred], "the sidecar's keep alone doesn't count");
    }

    #[test]
    fn dngs_are_cached_per_photo_and_forgotten_when_gone() {
        let dir = PathBuf::from(r"C:\nowhere\2026-05-23");
        let (lib, event) = library_with_event(&dir);
        let p = add(&lib, event, &dir, "DSC00001.ARW", Some(1), None);
        let dng = dir.join("denoised").join("2026-05-23_DSC00001-DxO_DeepPRIME XD3.dng");
        // found_at is the DNG file's own time (UTC), not the walk's: a DNG PureRAW wrote months ago
        // isn't "back from DxO today" on the first walk.
        let written = "2026-05-24T02:00:00+00:00".to_string();
        lib.set_event_dngs(event, &[(p, dng.clone(), written.clone())]).unwrap();
        let all = lib.dngs().unwrap();
        assert_eq!(all.get(&p).map(|d| d.0.clone()), Some(dng.clone()));
        assert_eq!(all[&p].1, written);
        // Seen again (even touched since): found_at stays the first one stored.
        lib.set_event_dngs(event, &[(p, dng.clone(), "2026-11-18T02:00:00+00:00".to_string())]).unwrap();
        assert_eq!(lib.dngs().unwrap()[&p].1, written);
        // Two for one photo: the newer one, the later stored on a tie.
        let again = dir.join("denoised").join("2026-05-23_DSC00001-DxO_DeepPRIME XD3 (2).dng");
        let newer = "2026-06-01T00:00:00+00:00".to_string();
        lib.set_event_dngs(event, &[(p, again.clone(), newer.clone()), (p, dng.clone(), written.clone())]).unwrap();
        assert_eq!(lib.dngs().unwrap()[&p].0, again);
        let third = dir.join("denoised").join("2026-05-23_DSC00001-DxO_DeepPRIME XD3 (3).dng");
        lib.set_event_dngs(event, &[(p, again.clone(), newer.clone()), (p, third.clone(), newer.clone())]).unwrap();
        assert_eq!(lib.dngs().unwrap()[&p].0, third);
        // Gone from the folder: forgotten.
        lib.set_event_dngs(event, &[]).unwrap();
        assert!(lib.dngs().unwrap().is_empty());
    }

    #[test]
    fn exported_photos_are_remembered_with_first_and_last_time() {
        let dir = PathBuf::from(r"C:\nowhere\2026-05-23");
        let (lib, event) = library_with_event(&dir);
        let a = add(&lib, event, &dir, "DSC00001.ARW", Some(1), None);
        let b = add(&lib, event, &dir, "DSC00002.ARW", Some(2), None);
        let c = add(&lib, event, &dir, "DSC00003.ARW", Some(3), None);
        assert!(lib.exported_photos().unwrap().is_empty());
        lib.record_exported(&[b, a], "Editor").unwrap();
        assert_eq!(lib.exported_photos().unwrap(), vec![a, b], "by id; `c` was never sent");
        lib.conn.execute("UPDATE photo_exports SET first_at = 'first', last_at = 'first'", []).unwrap();
        lib.record_exported(&[a, c], "Other").unwrap();
        assert_eq!(lib.exported_photos().unwrap(), vec![a, b, c]);
        let row = |p: PhotoId| -> (String, String, String) {
            lib.conn
                .query_row("SELECT first_at, last_at, program FROM photo_exports WHERE photo_id = ?1", [p.0], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .unwrap()
        };
        let (first, last, program) = row(a);
        assert_eq!((first.as_str(), program.as_str()), ("first", "Other"), "first time kept, program replaced");
        assert_ne!(last, "first");
        assert_eq!(row(b), ("first".into(), "first".into(), "Editor".into()), "not sent again: untouched");
        lib.record_exported(&[], "Other").unwrap();
    }
}
