//! Keep, reject, stars and reasons (spec §7.2), the DxO choice, the eye mark and the species
//! keyword. Every change is written to the decision log, grouped into actions that undo and redo
//! as a whole. The log is never rewritten.

use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, Row, params};

use crate::library::{Library, now};
use crate::model::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Verdict(Verdict),
    Stars(u8),
    Reasons(Vec<Reason>),
    Dxo(DxoChoice),
    Eye(Option<(f64, f64)>),
    /// The species keyword (the English name), or none.
    Species(Option<String>),
    /// Back to undecided, no stars, no reasons.
    Clear,
}

/// The decision after `change`. Stars on an undecided or rejected photo make it a keeper;
/// rejecting or giving reasons clears the stars; keeping clears the reasons. The DxO choice,
/// the eye mark and the species keyword change only through their own changes.
pub fn apply(d: &Decision, change: &Change) -> Decision {
    let mut n = d.clone();
    match change {
        Change::Verdict(Verdict::Keep) => {
            n.verdict = Verdict::Keep;
            n.reasons.clear();
        }
        Change::Verdict(Verdict::Reject) => {
            n.verdict = Verdict::Reject;
            n.stars = 0;
        }
        Change::Verdict(Verdict::Undecided) | Change::Clear => {
            n.verdict = Verdict::Undecided;
            n.stars = 0;
            n.reasons.clear();
        }
        Change::Stars(stars) => {
            n.stars = (*stars).min(5);
            if n.stars > 0 && n.verdict != Verdict::Keep {
                n.verdict = Verdict::Keep;
                n.reasons.clear();
            }
        }
        Change::Reasons(reasons) => {
            n.verdict = Verdict::Reject;
            n.stars = 0;
            n.reasons = reasons.clone();
            n.reasons.sort();
            n.reasons.dedup();
        }
        Change::Dxo(choice) => n.dxo = *choice,
        Change::Eye(eye) => n.eye = *eye,
        Change::Species(s) => n.species = s.clone(),
    }
    n
}

const FIELDS: [&str; 6] = ["verdict", "stars", "reasons", "dxo", "eye", "species"];

/// A decision's columns, in `decision_row`'s order.
pub(crate) const DECISION_COLUMNS: &str = "verdict, stars, reasons, dxo, eye_x, eye_y, species";

/// A decision from its seven columns, from column `at` (0 alone, after the photo's in a join).
pub(crate) fn decision_row(r: &Row, at: usize) -> rusqlite::Result<Decision> {
    let eye = match (r.get::<_, Option<f64>>(at + 4)?, r.get::<_, Option<f64>>(at + 5)?) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => None,
    };
    Ok(Decision {
        verdict: Verdict::parse(&r.get::<_, String>(at)?).unwrap_or(Verdict::Undecided),
        stars: r.get::<_, i64>(at + 1)? as u8,
        reasons: r.get::<_, String>(at + 2)?.split('+').filter_map(Reason::parse).collect(),
        dxo: DxoChoice::parse(&r.get::<_, String>(at + 3)?).unwrap_or(DxoChoice::Auto),
        eye,
        species: r.get::<_, Option<String>>(at + 6)?.filter(|s| !s.is_empty()),
    })
}

pub(crate) fn reasons_text(reasons: &[Reason]) -> String {
    reasons.iter().map(|r| r.as_str()).collect::<Vec<_>>().join("+")
}

fn field(d: &Decision, name: &str) -> String {
    match name {
        "verdict" => d.verdict.as_str().to_string(),
        "stars" => d.stars.to_string(),
        "reasons" => reasons_text(&d.reasons),
        "dxo" => d.dxo.as_str().to_string(),
        "eye" => d.eye.map_or(String::new(), |(x, y)| format!("{x},{y}")),
        "species" => d.species.clone().unwrap_or_default(),
        _ => unreachable!("unknown decision field {name}"),
    }
}

fn set_field(d: &mut Decision, name: &str, value: &str) {
    match name {
        "verdict" => d.verdict = Verdict::parse(value).unwrap_or(Verdict::Undecided),
        "stars" => d.stars = value.parse().unwrap_or(0),
        "reasons" => d.reasons = value.split('+').filter_map(Reason::parse).collect(),
        "dxo" => d.dxo = DxoChoice::parse(value).unwrap_or(DxoChoice::Auto),
        "eye" => d.eye = value.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))),
        "species" => d.species = (!value.is_empty()).then(|| value.to_string()),
        _ => {}
    }
}

impl Library {
    pub fn decision(&self, photo: PhotoId) -> Result<Decision> {
        let found = self
            .conn
            .query_row(&format!("SELECT {DECISION_COLUMNS} FROM decisions WHERE photo_id = ?1"), [photo.0], |r| {
                decision_row(r, 0)
            })
            .optional()?;
        found.with_context(|| format!("photo {} has no decision", photo.0))
    }

    /// Applies `change` and logs it as one action; None when nothing changed.
    pub fn decide(&self, photo: PhotoId, change: Change, source: Source) -> Result<Option<ActionId>> {
        let before = self.decision(photo)?;
        let after = apply(&before, &change);
        self.record(photo, &before, &after, source)
    }

    /// Stores `after` (the whole decision) and logs what changed as one action; None when nothing
    /// changed. A rescan uses it to put a photo moved out of a rejects folder back at its start.
    pub fn set_decision(&self, photo: PhotoId, after: &Decision, source: Source) -> Result<Option<ActionId>> {
        let before = self.decision(photo)?;
        self.record(photo, &before, after, source)
    }

    /// The last action that changed the photo's verdict, stars or reasons, and who made it; None
    /// for a photo never decided.
    pub fn last_verdict_change(&self, photo: PhotoId) -> Result<Option<(ActionId, Source)>> {
        let row: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT action_id, source FROM decision_log
                 WHERE photo_id = ?1 AND field IN ('verdict', 'stars', 'reasons')
                 ORDER BY id DESC LIMIT 1",
                [photo.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.and_then(|(a, s)| Some((ActionId(a), Source::parse(&s)?))))
    }

    /// Who made the last change of the photo's verdict itself (undecided, keep, reject), leaving
    /// out stars and reasons: re-rating a keeper or changing a reject's reasons is not a move
    /// between piles. None for a photo whose verdict was never changed.
    pub fn last_verdict_row_source(&self, photo: PhotoId) -> Result<Option<Source>> {
        let source: Option<String> = self
            .conn
            .query_row(
                "SELECT source FROM decision_log WHERE photo_id = ?1 AND field = 'verdict' ORDER BY id DESC LIMIT 1",
                [photo.0],
                |r| r.get(0),
            )
            .optional()?;
        Ok(source.as_deref().and_then(Source::parse))
    }

    /// Whether the photo's verdict, stars and reasons are the user's: the last action that changed
    /// any of them came from the user's hand (`Source::by_hand`). A photo never decided, or decided
    /// last by a sidecar already there or by a folder move, is not.
    pub fn verdict_set_by_hand(&self, photo: PhotoId) -> Result<bool> {
        Ok(self.last_verdict_change(photo)?.is_some_and(|(_, s)| s.by_hand()))
    }

    /// Reverts an action as `source` (an undo that isn't the user's: a photo moved back out of a
    /// rejects folder takes back the reject the folder gave it). Logged as a new action. It reverts the whole action,
    /// every photo of it; the rescans rely on a `Source::Folder` action being a single photo's.
    pub fn revert(&self, action: ActionId, source: Source) -> Result<Option<ActionId>> {
        self.replay_as(action, true, source)
    }

    /// Who made an action (the user, an accepted suggestion, an undo or a redo); None for an
    /// unknown action.
    pub fn action_source(&self, action: ActionId) -> Result<Option<Source>> {
        let source: Option<String> = self
            .conn
            .query_row("SELECT source FROM decision_log WHERE action_id = ?1 LIMIT 1", [action.0], |r| r.get(0))
            .optional()?;
        Ok(source.as_deref().and_then(Source::parse))
    }

    /// True when the species was ever set by anything but the engine (the user, Accept, undo or
    /// redo): the engine then leaves it alone.
    pub fn species_set_by_hand(&self, photo: PhotoId) -> Result<bool> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM decision_log WHERE photo_id = ?1 AND field = 'species' AND source != 'engine'",
            [photo.0],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    /// Every photo with a species keyword, by id: for the life list (plan life-list). Rejected
    /// photos and photos in `_Rejects` count too; photos whose file is gone don't (plan
    /// nas-events). `by_hand` is `species_set_by_hand`.
    pub fn species_photos(&self) -> Result<Vec<SpeciesPhoto>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.event_id, d.species, d.verdict, d.stars, p.location = 'rejects',
                    COALESCE(substr(p.captured, 1, 10), e.first_day),
                    EXISTS (SELECT 1 FROM decision_log l
                            WHERE l.photo_id = p.id AND l.field = 'species' AND l.source != 'engine')
             FROM decisions d
             JOIN photos p ON p.id = d.photo_id
             JOIN events e ON e.id = p.event_id
             WHERE d.species IS NOT NULL AND trim(d.species) != '' AND p.missing = 0
             ORDER BY p.id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SpeciesPhoto {
                    photo: PhotoId(r.get(0)?),
                    event: EventId(r.get(1)?),
                    species: r.get(2)?,
                    verdict: Verdict::parse(&r.get::<_, String>(3)?).unwrap_or(Verdict::Undecided),
                    stars: r.get::<_, i64>(4)? as u8,
                    in_rejects: r.get(5)?,
                    day: r.get(6)?,
                    by_hand: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Reverts an action. The revert is logged as a new action, which is returned.
    pub fn undo(&self, action: ActionId) -> Result<Option<ActionId>> {
        self.replay(action, true)
    }

    /// Applies an action's changes again.
    pub fn redo(&self, action: ActionId) -> Result<Option<ActionId>> {
        self.replay(action, false)
    }

    fn replay(&self, action: ActionId, backwards: bool) -> Result<Option<ActionId>> {
        self.replay_as(action, backwards, if backwards { Source::Undo } else { Source::Redo })
    }

    /// Replays every photo of an action inside one transaction; the result is one new action.
    fn replay_as(&self, action: ActionId, backwards: bool, source: Source) -> Result<Option<ActionId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT photo_id, field, before, after FROM decision_log WHERE action_id = ?1 ORDER BY id")?;
        let rows = stmt
            .query_map([action.0], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut photos: Vec<i64> = Vec::new();
        for r in &rows {
            if !photos.contains(&r.0) {
                photos.push(r.0);
            }
        }
        let tx = self.nested()?;
        let mut out = None;
        for p in photos {
            let photo = PhotoId(p);
            let before = self.decision(photo)?;
            let mut after = before.clone();
            // Undo takes the changes back last first, so a field changed twice ends at its start.
            let mut mine: Vec<_> = rows.iter().filter(|r| r.0 == p).collect();
            if backwards {
                mine.reverse();
            }
            for (_, name, old, new) in mine {
                set_field(&mut after, name, if backwards { old } else { new });
            }
            out = write_decision(&tx, photo, &before, &after, source, true, out)?.or(out);
        }
        tx.commit()?;
        Ok(out)
    }

    /// Applies each change and logs them all as one action (Enter on a Cull burst); None when
    /// nothing changed.
    pub fn decide_many(&self, changes: &[(PhotoId, Change)], source: Source) -> Result<Option<ActionId>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut action = None;
        for (photo, change) in changes {
            let before = self.decision(*photo)?;
            let after = apply(&before, change);
            action = write_decision(&tx, *photo, &before, &after, source, true, action)?.or(action);
        }
        tx.commit()?;
        Ok(action)
    }

    /// Sent to the denoiser or the editor from Cull's grid, undecided or not: each photo is kept by
    /// the user's hand, with its DxO choice when given, all as one action. A keep that wasn't the
    /// user's (read from a sidecar, or given by a folder move) is confirmed with a row of its own
    /// (keep to keep), so the hand-off lists take it. None when nothing changed.
    pub fn send(&self, photos: &[(PhotoId, Option<DxoChoice>)]) -> Result<Option<ActionId>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut action = None;
        for (photo, dxo) in photos {
            let before = self.decision(*photo)?;
            let mut after = apply(&before, &Change::Verdict(Verdict::Keep));
            if let Some(d) = dxo {
                after.dxo = *d;
            }
            let unconfirmed = before.verdict == Verdict::Keep && !self.verdict_set_by_hand(*photo)?;
            action = write_decision(&tx, *photo, &before, &after, Source::User, true, action)?.or(action);
            if unconfirmed {
                let id: i64 = match action {
                    Some(a) => a.0,
                    None => {
                        tx.query_row("SELECT COALESCE(MAX(action_id), 0) + 1 FROM decision_log", [], |r| r.get(0))?
                    }
                };
                tx.execute(
                    "INSERT INTO decision_log (action_id, at, photo_id, field, before, after, source)
                     VALUES (?1, ?2, ?3, 'verdict', 'keep', 'keep', ?4)",
                    params![id, now(), photo.0, Source::User.as_str()],
                )?;
                action = Some(ActionId(id));
            }
        }
        tx.commit()?;
        Ok(action)
    }

    /// Every photo an action changed, in the order it changed them.
    pub fn action_photos(&self, action: ActionId) -> Result<Vec<PhotoId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT photo_id FROM decision_log WHERE action_id = ?1 GROUP BY photo_id ORDER BY MIN(id)")?;
        let rows = stmt.query_map([action.0], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().map(PhotoId).collect())
    }

    fn record(&self, photo: PhotoId, before: &Decision, after: &Decision, source: Source) -> Result<Option<ActionId>> {
        let tx = self.nested()?;
        let action = write_decision(&tx, photo, before, after, source, true, None)?;
        tx.commit()?;
        Ok(action)
    }
}

/// Stores `after` as the photo's decision and logs what changed from `before` as one action;
/// None when nothing changed. `dirty`: its sidecar is to be written (a starting decision read from
/// a sidecar is already in it). `action`: the id to log under (several photos in one action); None
/// takes the next free id. When the eye mark changes, the photo's engine results are cleared too
/// (crash counts with them: the user asked for a new measurement), so the engine measures it again.
pub(crate) fn write_decision(
    conn: &rusqlite::Connection,
    photo: PhotoId,
    before: &Decision,
    after: &Decision,
    source: Source,
    dirty: bool,
    action: Option<ActionId>,
) -> Result<Option<ActionId>> {
    let changed: Vec<(&str, String, String)> =
        FIELDS.iter().map(|name| (*name, field(before, name), field(after, name))).filter(|(_, b, a)| b != a).collect();
    if changed.is_empty() {
        return Ok(None);
    }
    let action: i64 = match action {
        Some(a) => a.0,
        None => conn.query_row("SELECT COALESCE(MAX(action_id), 0) + 1 FROM decision_log", [], |r| r.get(0))?,
    };
    let at = now();
    for (name, b, a) in &changed {
        conn.execute(
            "INSERT INTO decision_log (action_id, at, photo_id, field, before, after, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![action, at, photo.0, name, b, a, source.as_str()],
        )?;
    }
    conn.execute(
        "UPDATE decisions SET verdict = ?2, stars = ?3, reasons = ?4, dxo = ?5, eye_x = ?6, eye_y = ?7,
             species = ?9, sidecar_dirty = ?10, updated_at = ?8 WHERE photo_id = ?1",
        params![
            photo.0,
            after.verdict.as_str(),
            after.stars,
            reasons_text(&after.reasons),
            after.dxo.as_str(),
            after.eye.map(|e| e.0),
            after.eye.map(|e| e.1),
            at,
            after.species,
            dirty
        ],
    )?;
    if before.eye != after.eye {
        // A new eye mark is measured again (spec: Cull two piles §4): the photo waits for the engine.
        conn.execute("DELETE FROM engine_results WHERE photo_id = ?1", [photo.0])?;
    }
    Ok(Some(ActionId(action)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{add, library_with_event};
    use std::path::Path;

    fn one_photo() -> (Library, PhotoId) {
        let folder = Path::new(r"D:\e");
        let (lib, event) = library_with_event(folder);
        let photo = add(&lib, event, folder, "DSC03933.ARW", Some(0), None);
        (lib, photo)
    }

    fn three_photos() -> (Library, [PhotoId; 3]) {
        let folder = Path::new(r"D:\e");
        let (lib, event) = library_with_event(folder);
        let ids = ["DSC1.ARW", "DSC2.ARW", "DSC3.ARW"].map(|n| add(&lib, event, folder, n, Some(0), None));
        (lib, ids)
    }

    #[test]
    fn several_photos_in_one_action_undo_together() {
        let (lib, [a, b, c]) = three_photos();
        let action = lib
            .decide_many(
                &[(a, Change::Stars(4)), (b, Change::Reasons(vec![Reason::NotPicked])), (c, Change::Clear)],
                Source::AcceptedSuggestion,
            )
            .unwrap()
            .expect("two photos changed");
        assert_eq!(lib.action_photos(action).unwrap(), vec![a, b], "c was undecided already: no row");
        assert_eq!(lib.decision(a).unwrap().stars, 4);
        assert_eq!(lib.decision(b).unwrap().verdict, Verdict::Reject);
        let undone = lib.undo(action).unwrap().unwrap();
        assert_eq!(lib.decision(a).unwrap().verdict, Verdict::Undecided);
        assert_eq!(lib.decision(b).unwrap().verdict, Verdict::Undecided);
        assert_eq!(lib.action_photos(undone).unwrap(), vec![a, b], "the undo is one action too");
        lib.redo(action).unwrap();
        assert_eq!(
            (lib.decision(a).unwrap().stars, lib.decision(b).unwrap().reasons.clone()),
            (4, vec![Reason::NotPicked])
        );
    }

    #[test]
    fn a_field_changed_twice_in_one_action_undoes_to_its_start() {
        let (lib, [a, _, _]) = three_photos();
        let action = lib.decide_many(&[(a, Change::Stars(3)), (a, Change::Stars(5))], Source::User).unwrap().unwrap();
        assert_eq!(lib.decision(a).unwrap().stars, 5);
        lib.undo(action).unwrap();
        let d = lib.decision(a).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Undecided, 0));
        lib.redo(action).unwrap();
        assert_eq!(lib.decision(a).unwrap().stars, 5);
    }

    #[test]
    fn an_unchanged_first_photo_still_leaves_one_action_for_the_rest() {
        let (lib, [a, b, c]) = three_photos();
        let action = lib
            .decide_many(&[(a, Change::Clear), (b, Change::Stars(2)), (c, Change::Stars(1))], Source::User)
            .unwrap()
            .expect("b and c changed");
        assert_eq!(lib.action_photos(action).unwrap(), vec![b, c]);
        let undone = lib.undo(action).unwrap().unwrap();
        assert_eq!(lib.action_source(undone).unwrap(), Some(Source::Undo));
        assert_eq!(lib.action_photos(ActionId(9999)).unwrap(), Vec::<PhotoId>::new());
    }

    #[test]
    fn a_group_action_undoes_in_turn_with_single_ones() {
        let (lib, [a, b, c]) = three_photos();
        let first = lib.decide(a, Change::Stars(3), Source::User).unwrap().unwrap();
        let group = lib
            .decide_many(
                &[
                    (a, Change::Reasons(vec![Reason::NotPicked])),
                    (b, Change::Verdict(Verdict::Keep)),
                    (c, Change::Stars(2)),
                ],
                Source::User,
            )
            .unwrap()
            .unwrap();
        let last = lib.decide(b, Change::Stars(5), Source::User).unwrap().unwrap();
        assert_eq!(lib.action_photos(group).unwrap(), vec![a, b, c], "one action for the three");
        let state = |lib: &Library| [a, b, c].map(|p| lib.decision(p).unwrap()).map(|d| (d.verdict, d.stars));
        // Last in, first out: the single after the group, the group as a whole, the single before it.
        lib.undo(last).unwrap();
        assert_eq!(state(&lib), [(Verdict::Reject, 0), (Verdict::Keep, 0), (Verdict::Keep, 2)]);
        lib.undo(group).unwrap();
        assert_eq!(state(&lib), [(Verdict::Keep, 3), (Verdict::Undecided, 0), (Verdict::Undecided, 0)]);
        lib.undo(first).unwrap();
        assert_eq!(state(&lib), [(Verdict::Undecided, 0); 3]);
        lib.redo(first).unwrap();
        lib.redo(group).unwrap();
        assert_eq!(state(&lib), [(Verdict::Reject, 0), (Verdict::Keep, 0), (Verdict::Keep, 2)], "the three again");
        assert_eq!(lib.decision(a).unwrap().reasons, vec![Reason::NotPicked]);
        lib.redo(last).unwrap();
        assert_eq!(state(&lib)[1], (Verdict::Keep, 5));
    }

    #[test]
    fn a_group_that_fails_part_way_writes_nothing() {
        let (lib, [a, b, _]) = three_photos();
        lib.decide(b, Change::Stars(4), Source::User).unwrap();
        let rows = |lib: &Library| -> i64 {
            lib.conn.query_row("SELECT COUNT(*) FROM decision_log", [], |r| r.get(0)).unwrap()
        };
        let before = rows(&lib);
        let e = lib
            .decide_many(
                &[(a, Change::Verdict(Verdict::Reject)), (PhotoId(9999), Change::Clear), (b, Change::Clear)],
                Source::User,
            )
            .unwrap_err();
        assert!(e.to_string().contains("photo 9999 has no decision"), "{e}");
        assert_eq!(rows(&lib), before, "no row logged, not even the first photo's");
        assert_eq!(lib.decision(a).unwrap().verdict, Verdict::Undecided);
        assert_eq!(lib.decision(b).unwrap().stars, 4);
        let dirty: i64 =
            lib.conn.query_row("SELECT sidecar_dirty FROM decisions WHERE photo_id = ?1", [a.0], |r| r.get(0)).unwrap();
        assert_eq!(dirty, 0, "a's sidecar isn't marked either");
    }

    #[test]
    fn nothing_changed_is_no_action() {
        let (lib, [a, _, _]) = three_photos();
        assert_eq!(lib.decide_many(&[(a, Change::Clear)], Source::User).unwrap(), None);
        assert_eq!(lib.decide_many(&[], Source::User).unwrap(), None);
    }

    #[test]
    fn rules() {
        let d = Decision::default();
        let five = apply(&d, &Change::Stars(5));
        assert_eq!((five.verdict, five.stars), (Verdict::Keep, 5));
        let rejected = apply(&five, &Change::Verdict(Verdict::Reject));
        assert_eq!((rejected.verdict, rejected.stars), (Verdict::Reject, 0));
        let reasons = apply(&d, &Change::Reasons(vec![Reason::SoftEye, Reason::Soft, Reason::SoftEye]));
        assert_eq!((reasons.verdict, reasons.reasons.clone()), (Verdict::Reject, vec![Reason::Soft, Reason::SoftEye]));
        let kept = apply(&reasons, &Change::Verdict(Verdict::Keep));
        assert!(kept.reasons.is_empty());
        let starred_reject = apply(&reasons, &Change::Stars(3));
        assert_eq!((starred_reject.verdict, starred_reject.stars, starred_reject.reasons.len()), (Verdict::Keep, 3, 0));
        assert_eq!(apply(&five, &Change::Stars(0)).verdict, Verdict::Keep);
        assert_eq!(apply(&d, &Change::Stars(9)).stars, 5);
        let marked = apply(&apply(&five, &Change::Dxo(DxoChoice::On)), &Change::Eye(Some((0.4, 0.3))));
        let cleared = apply(&marked, &Change::Clear);
        assert_eq!(
            (cleared.verdict, cleared.stars, cleared.dxo, cleared.eye),
            (Verdict::Undecided, 0, DxoChoice::On, Some((0.4, 0.3)))
        );
    }

    #[test]
    fn decisions_are_logged_as_actions() {
        let (lib, photo) = one_photo();
        let action = lib.decide(photo, Change::Stars(4), Source::User).unwrap().unwrap();
        let rows: Vec<(String, String, String)> = lib
            .conn
            .prepare("SELECT field, before, after FROM decision_log WHERE action_id = ?1 ORDER BY id")
            .unwrap()
            .query_map([action.0], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![("verdict".into(), "undecided".into(), "keep".into()), ("stars".into(), "0".into(), "4".into())]
        );
        assert_eq!(lib.decide(photo, Change::Stars(4), Source::User).unwrap(), None, "no change, no action");
        let dirty: i64 = lib
            .conn
            .query_row("SELECT sidecar_dirty FROM decisions WHERE photo_id = ?1", [photo.0], |r| r.get(0))
            .unwrap();
        assert_eq!(dirty, 1);
    }

    #[test]
    fn undo_and_redo_whole_actions() {
        let (lib, photo) = one_photo();
        lib.decide(photo, Change::Stars(5), Source::User).unwrap();
        let reject = lib.decide(photo, Change::Reasons(vec![Reason::MissedFocus]), Source::User).unwrap().unwrap();
        let undo = lib.undo(reject).unwrap().unwrap();
        let d = lib.decision(photo).unwrap();
        assert_eq!((d.verdict, d.stars, d.reasons.len()), (Verdict::Keep, 5, 0));
        lib.redo(reject).unwrap();
        let d = lib.decision(photo).unwrap();
        assert_eq!((d.verdict, d.stars, d.reasons.clone()), (Verdict::Reject, 0, vec![Reason::MissedFocus]));
        lib.undo(undo).unwrap(); // undoing the undo also redoes
        assert_eq!(lib.decision(photo).unwrap().verdict, Verdict::Reject);
        let sources: Vec<String> = lib
            .conn
            .prepare("SELECT DISTINCT source FROM decision_log ORDER BY source")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(sources, vec!["redo", "undo", "user"]);
    }

    #[test]
    fn an_action_knows_its_source() {
        let (lib, photo) = one_photo();
        let action = lib.decide(photo, Change::Stars(2), Source::User).unwrap().unwrap();
        assert_eq!(lib.action_photos(action).unwrap(), vec![photo]);
        assert_eq!(lib.action_photos(ActionId(999)).unwrap(), vec![]);
        assert_eq!(lib.action_source(action).unwrap(), Some(Source::User));
        let accepted = lib.decide(photo, Change::Stars(4), Source::AcceptedSuggestion).unwrap().unwrap();
        assert_eq!(lib.action_source(accepted).unwrap(), Some(Source::AcceptedSuggestion));
        assert_eq!(lib.action_source(ActionId(999)).unwrap(), None);
    }

    #[test]
    fn enter_on_a_burst_is_the_users_own_hand() {
        assert_eq!(Source::parse("accepted-burst"), Some(Source::AcceptedBurst));
        assert_eq!(Source::AcceptedBurst.as_str(), "accepted-burst");
        assert!(Source::AcceptedBurst.by_hand());
        let (lib, photo) = one_photo();
        lib.decide(photo, Change::Stars(4), Source::AcceptedBurst).unwrap();
        assert!(lib.verdict_set_by_hand(photo).unwrap());
        lib.decide(photo, Change::Species(Some("Little egret".into())), Source::AcceptedBurst).unwrap();
        assert!(lib.species_set_by_hand(photo).unwrap());
    }

    #[test]
    fn the_species_keyword_is_a_logged_change_of_its_own() {
        let (lib, photo) = one_photo();
        lib.decide(photo, Change::Reasons(vec![Reason::Soft]), Source::User).unwrap();
        let before = lib.decision(photo).unwrap();
        let action = lib.decide(photo, Change::Species(Some("Black kite".into())), Source::User).unwrap().unwrap();
        let d = lib.decision(photo).unwrap();
        assert_eq!(d.species.as_deref(), Some("Black kite"));
        assert_eq!((d.verdict, d.stars, d.reasons.clone()), (before.verdict, before.stars, before.reasons.clone()));
        let rows: Vec<(String, String, String)> = lib
            .conn
            .prepare("SELECT field, before, after FROM decision_log WHERE action_id = ?1")
            .unwrap()
            .query_map([action.0], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(rows, vec![("species".into(), String::new(), "Black kite".into())]);
        lib.undo(action).unwrap();
        assert_eq!(lib.decision(photo).unwrap().species, None);
    }

    #[test]
    fn only_the_engine_leaves_the_species_unclaimed() {
        let (lib, photo) = one_photo();
        assert!(!lib.species_set_by_hand(photo).unwrap());
        lib.decide(photo, Change::Species(Some("Little egret".into())), Source::Engine).unwrap();
        assert!(!lib.species_set_by_hand(photo).unwrap(), "the engine wrote it by itself");
        assert_eq!(lib.decision(photo).unwrap().species.as_deref(), Some("Little egret"));
        lib.decide(photo, Change::Species(Some("Great Egret".into())), Source::User).unwrap();
        assert!(lib.species_set_by_hand(photo).unwrap());
    }

    #[test]
    fn the_photos_with_a_species_and_who_named_them() {
        let folder = Path::new(r"D:\e");
        let (lib, event) = library_with_event(folder);
        let by_engine = add(&lib, event, folder, "DSC00001.ARW", Some(0), None);
        let by_hand = add(&lib, event, folder, "DSC00002.ARW", Some(1), None);
        let none = add(&lib, event, folder, "DSC00003.ARW", Some(2), None);
        lib.conn
            .execute(
                "UPDATE photos SET captured = '2026-05-24T06:12:30.000', location = 'rejects' WHERE id = ?1",
                [by_hand.0],
            )
            .unwrap();
        lib.decide(by_engine, Change::Species(Some("Black kite".into())), Source::Engine).unwrap();
        lib.decide(by_engine, Change::Stars(3), Source::User).unwrap();
        lib.decide(by_hand, Change::Species(Some("Little egret".into())), Source::Engine).unwrap();
        lib.decide(by_hand, Change::Species(Some("Great egret".into())), Source::User).unwrap();
        lib.decide(by_hand, Change::Reasons(vec![Reason::Soft]), Source::User).unwrap();
        lib.decide(none, Change::Species(Some("  ".into())), Source::User).unwrap();
        let got = lib.species_photos().unwrap();
        assert_eq!(
            got,
            vec![
                SpeciesPhoto {
                    photo: by_engine,
                    event,
                    species: "Black kite".into(),
                    verdict: Verdict::Keep,
                    stars: 3,
                    in_rejects: false,
                    day: "2026-05-23".into(),
                    by_hand: false,
                },
                SpeciesPhoto {
                    photo: by_hand,
                    event,
                    species: "Great egret".into(),
                    verdict: Verdict::Reject,
                    stars: 0,
                    in_rejects: true,
                    day: "2026-05-24".into(),
                    by_hand: true,
                },
            ],
            "no capture time: the event's first day; a blank keyword is none"
        );
    }

    #[test]
    fn a_verdict_is_the_users_when_their_hand_changed_it_last() {
        let (lib, photo) = one_photo();
        assert!(!lib.verdict_set_by_hand(photo).unwrap(), "never decided");
        lib.decide(photo, Change::Species(Some("Little egret".into())), Source::User).unwrap();
        assert!(!lib.verdict_set_by_hand(photo).unwrap(), "a keyword is no verdict");
        let rejected = lib.decide(photo, Change::Verdict(Verdict::Reject), Source::Folder).unwrap().unwrap();
        assert!(!lib.verdict_set_by_hand(photo).unwrap(), "a folder move");
        assert_eq!(lib.last_verdict_change(photo).unwrap(), Some((rejected, Source::Folder)));
        let back = lib.revert(rejected, Source::Folder).unwrap().unwrap();
        assert_eq!(lib.decision(photo).unwrap().verdict, Verdict::Undecided, "the folder's reject taken back");
        assert_eq!(lib.last_verdict_change(photo).unwrap(), Some((back, Source::Folder)));
        assert_eq!(lib.decision(photo).unwrap().species.as_deref(), Some("Little egret"), "the rest stays");
        let keep = lib.decide(photo, Change::Stars(3), Source::User).unwrap().unwrap();
        assert!(lib.verdict_set_by_hand(photo).unwrap());
        lib.undo(keep).unwrap();
        assert!(lib.verdict_set_by_hand(photo).unwrap(), "an undo is the user's too");
        // A whole decision set at once keeps what it doesn't change, and logs the rest.
        let start = Decision { verdict: Verdict::Keep, stars: 4, ..Decision::default() };
        let action = lib.set_decision(photo, &start, Source::Folder).unwrap().unwrap();
        let d = lib.decision(photo).unwrap();
        assert_eq!((d.verdict, d.stars, d.species), (Verdict::Keep, 4, None), "the whole decision, keyword too");
        assert_eq!(lib.action_source(action).unwrap(), Some(Source::Folder));
        assert!(!lib.verdict_set_by_hand(photo).unwrap());
        assert_eq!(lib.set_decision(photo, &start, Source::Folder).unwrap(), None, "no change, no action");
    }

    #[test]
    fn eye_marks_round_trip() {
        let (lib, photo) = one_photo();
        lib.decide(photo, Change::Eye(Some((0.468, 0.461))), Source::User).unwrap();
        assert_eq!(lib.decision(photo).unwrap().eye, Some((0.468, 0.461)));
    }
}
