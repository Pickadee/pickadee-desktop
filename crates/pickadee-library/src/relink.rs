//! Following what the user moved outside the app (spec 2026-12-14): which folder an event's
//! files are in now, one row made of two that are the same photo, and an event's paths moved to its
//! new folder and back. Only the catalog changes here: nothing on disk is read or written.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, Transaction, params};

use crate::decisions::{DECISION_COLUMNS, decision_row};
use crate::handoff::BY_HAND;
use crate::library::{DATE_TIME, Library, now, path_text};
use crate::model::*;
use crate::root::{PATH_COLUMNS, drop_event, rebased, trimmed, under};
use crate::xmp::Fields;

/// Both shares of a `Fit` from which an event is taken to be in the folder. The most alike different
/// events measured share 49.5% (spec §5).
pub const CERTAIN: f64 = 0.90;
/// The share of the event in the folder from which the folder is suggested.
pub const LIKELY: f64 = 0.50;

/// A file as a listing and the catalog both know it: its name in lower case, and its size.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileKey {
    pub name: String,
    pub size: u64,
}

impl FileKey {
    pub fn of(path: &Path, size: u64) -> Self {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        Self { name, size }
    }
}

/// How well a folder fits an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fit {
    pub folder: PathBuf,
    /// The event's files found in the folder.
    pub matched: usize,
    pub event_total: usize,
    pub folder_total: usize,
}

impl Fit {
    /// How much of the event is in the folder, 0 to 1.
    pub fn of_event(&self) -> f64 {
        share(self.matched, self.event_total)
    }

    /// How much of the folder is the event's, 0 to 1.
    pub fn of_folder(&self) -> f64 {
        share(self.matched, self.folder_total)
    }

    pub fn certain(&self) -> bool {
        self.of_event() >= CERTAIN && self.of_folder() >= CERTAIN
    }

    pub fn likely(&self) -> bool {
        self.of_event() >= LIKELY
    }
}

fn share(part: usize, whole: usize) -> f64 {
    if whole == 0 { 0.0 } else { part as f64 / whole as f64 }
}

/// The folder of `listing` (photos and clips under a new top-level folder `top`, with their paths)
/// that fits `event` best: of `top` and every folder below it, the deepest among those with the most
/// matches. Files are counted one for one: two files of one name and size need two in the folder.
/// When two folders side by side hold as many (the event is there twice), it is the one holding both:
/// neither can be told to be the event's. None when nothing matches.
pub fn best_folder(top: &Path, event: &[FileKey], listing: &[(PathBuf, FileKey)]) -> Option<Fit> {
    #[derive(Default)]
    struct Tally<'a> {
        total: usize,
        matched: usize,
        seen: HashMap<&'a FileKey, usize>,
    }
    let mut wanted: HashMap<&FileKey, usize> = HashMap::new();
    for key in event {
        *wanted.entry(key).or_default() += 1;
    }
    let mut folders: BTreeMap<&Path, Tally> = BTreeMap::new();
    for (path, key) in listing {
        for dir in path.ancestors().skip(1).take_while(|d| d.starts_with(top)) {
            let tally = folders.entry(dir).or_default();
            tally.total += 1;
            if let Some(&n) = wanted.get(key) {
                let seen = tally.seen.entry(key).or_default();
                *seen += 1;
                tally.matched += usize::from(*seen <= n);
            }
        }
    }
    let most = folders.values().map(|t| t.matched).max().filter(|&m| m > 0)?;
    let best: Vec<(&Path, &Tally)> = folders.iter().filter(|(_, t)| t.matched == most).map(|(d, t)| (*d, t)).collect();
    let (folder, tally) = best
        .iter()
        .filter(|(d, _)| best.iter().all(|(other, _)| d.starts_with(other) || other.starts_with(d)))
        .max_by_key(|(d, _)| d.components().count())?;
    Some(Fit { folder: folder.to_path_buf(), matched: most, event_total: event.len(), folder_total: tally.total })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileKind {
    Photo,
    Clip,
}

/// A photo or a clip of an event, as finding the event again needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct EventFile {
    /// A `PhotoId`'s number or a `VideoId`'s, by `kind`.
    pub id: i64,
    pub kind: FileKind,
    pub path: PathBuf,
    pub size: u64,
    pub captured_ms: Option<i64>,
}

impl EventFile {
    pub fn key(&self) -> FileKey {
        FileKey::of(&self.path, self.size)
    }
}

/// A photo the catalog has, as recognising a file needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct KnownPhoto {
    pub id: PhotoId,
    pub event: EventId,
    pub path: PathBuf,
    pub size: u64,
    pub captured_ms: Option<i64>,
    pub camera: Option<String>,
    pub missing: bool,
    pub location: Location,
}

const KNOWN_COLUMNS: &str = "id, event_id, path, size, captured_ms, camera, missing, location";

fn known_row(r: &Row) -> rusqlite::Result<KnownPhoto> {
    Ok(KnownPhoto {
        id: PhotoId(r.get(0)?),
        event: EventId(r.get(1)?),
        path: PathBuf::from(r.get::<_, String>(2)?),
        size: r.get::<_, i64>(3)? as u64,
        captured_ms: r.get(4)?,
        camera: r.get(5)?,
        missing: r.get(6)?,
        location: Location::parse(&r.get::<_, String>(7)?).unwrap_or(Location::Event),
    })
}

/// A row of `relinks`: an event's move to another folder, made or suggested.
#[derive(Clone, Debug, PartialEq)]
pub struct Relink {
    pub id: i64,
    pub event: EventId,
    pub from: PathBuf,
    pub to: PathBuf,
    pub status: RelinkStatus,
    pub automatic: bool,
    pub matched: usize,
    pub total: usize,
    /// The events inside the event's folder that moved along.
    pub inside: Vec<EventId>,
    /// RFC 3339.
    pub at: String,
}

const RELINK_COLUMNS: &str =
    "id, event_id, from_folder, to_folder, status, automatic, matched, total, inside, at";

fn relink_row(r: &Row) -> rusqlite::Result<Relink> {
    Ok(Relink {
        id: r.get(0)?,
        event: EventId(r.get(1)?),
        from: PathBuf::from(r.get::<_, String>(2)?),
        to: PathBuf::from(r.get::<_, String>(3)?),
        status: RelinkStatus::parse(&r.get::<_, String>(4)?).unwrap_or(RelinkStatus::Refused),
        automatic: r.get(5)?,
        matched: r.get::<_, i64>(6)? as usize,
        total: r.get::<_, i64>(7)? as usize,
        inside: r.get::<_, String>(8)?.split(',').filter_map(|id| Some(EventId(id.parse().ok()?))).collect(),
        at: r.get(9)?,
    })
}

/// Ids or sizes per query, well under SQLite's limit on parameters.
const CHUNK: usize = 500;

/// A folder as folders are compared: any case, with or without its last separator.
fn folder_key(folder: &str) -> String {
    trimmed(folder).to_lowercase()
}

/// A path to write: its table, its column, its row, and the path.
type PathRow = (&'static str, &'static str, i64, String);

/// A photo or a clip of an event being joined to another.
struct Media {
    id: i64,
    path: String,
    size: i64,
    captured_ms: Option<i64>,
    missing: bool,
    /// Its camera is known, so its time is the camera's and not its file's.
    timed: bool,
}

impl Media {
    /// Of two rows of one path: whether the file there can be both. Another size at another time is
    /// another photo, and so is the one size every uncompressed raw has at another camera's time.
    fn can_be(&self, other: &Media) -> bool {
        let same_time = self.captured_ms.is_some() && self.captured_ms == other.captured_ms;
        same_time || (self.size == other.size && !(self.timed && other.timed))
    }
}

/// Which of `ours` (once moved from under `from` to under `to`) and `theirs` are one file: the same
/// path, else the same name, size and capture time when only one of each has them. Then those of `ours`
/// whose new path is that of another photo of `theirs`, with that path.
fn same_files(ours: &[Media], theirs: &[Media], from: &str, to: &str) -> (Vec<(i64, i64)>, Vec<(i64, String)>) {
    let by_path: HashMap<String, &Media> = theirs.iter().map(|t| (t.path.to_lowercase(), t)).collect();
    let mut pairs = Vec::new();
    let mut displaced = Vec::new();
    let mut taken = HashSet::new();
    let mut ours_left = Vec::new();
    for o in ours {
        let moved = rebased(&o.path, from, to).unwrap_or_else(|| o.path.clone());
        match by_path.get(&moved.to_lowercase()) {
            Some(t) if o.can_be(t) && taken.insert(t.id) => pairs.push((o.id, t.id)),
            Some(_) => {
                displaced.push((o.id, moved));
                ours_left.push(o);
            }
            None => ours_left.push(o),
        }
    }
    // A file whose capture time isn't known is never recognised this way.
    let key = |m: &Media| Some((FileKey::of(Path::new(&m.path), m.size as u64), m.captured_ms?));
    let mut fits: HashMap<_, (Vec<i64>, Vec<i64>)> = HashMap::new();
    for o in ours_left {
        if let Some(k) = key(o) {
            fits.entry(k).or_default().0.push(o.id);
        }
    }
    for t in theirs.iter().filter(|t| !t.missing && !taken.contains(&t.id)) {
        if let Some(k) = key(t) {
            fits.entry(k).or_default().1.push(t.id);
        }
    }
    pairs.extend(fits.values().filter_map(|(o, t)| match (o.as_slice(), t.as_slice()) {
        ([o], [t]) => Some((*o, *t)),
        _ => None,
    }));
    pairs.sort();
    displaced.retain(|(id, _)| !pairs.iter().any(|(o, _)| o == id));
    (pairs, displaced)
}

/// `path` in a folder of the row's own beside it: `camera\.replaced-12\DSC1.ARW`. No read looks into a folder
/// whose name starts with a dot, so no file is ever taken for the one there; the name is kept, by which the
/// file is found again.
fn replaced_path(path: &str, id: i64) -> String {
    let at = path.rfind(['\\', '/']).map_or(0, |i| i + 1);
    let sep = if at > 0 { &path[at - 1..at] } else { "\\" };
    format!("{}.replaced-{id}{sep}{}", &path[..at], &path[at..])
}

/// A time of the log as an instant: the offsets may differ.
fn instant(at: Option<String>) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    chrono::DateTime::parse_from_rfc3339(&at?).ok()
}

/// Fields of the log, for `last_by_hand`: all of them, and those that say what the photo is worth.
const ANY: &str = "'verdict', 'stars', 'reasons', 'dxo', 'eye', 'species'";
const VERDICT: &str = "'verdict', 'stars', 'reasons'";

/// When one of these `fields` of a photo (`decision_log`, `photo_id`) or of a clip (`video_log`, `video_id`)
/// was last set by hand.
fn last_by_hand(tx: &Transaction, log: &str, column: &str, id: i64, fields: &str) -> Result<Option<String>> {
    Ok(tx
        .query_row(
            &format!(
                "SELECT at FROM {log} WHERE {column} = ?1 AND field IN ({fields}) AND source IN ({BY_HAND})
                 ORDER BY id DESC LIMIT 1"
            ),
            [id],
            |r| r.get(0),
        )
        .optional()?)
}

/// Whether what the row that goes says (its verdict, stars and reasons, or its eye mark, or its species)
/// replaces what the row kept says: the one set by hand stands, the later of two set by hand; with none,
/// one that says something over one that doesn't.
fn others_stands(
    kept_by_hand: Option<String>,
    other_by_hand: Option<String>,
    kept_untouched: bool,
    other_untouched: bool,
) -> bool {
    match (kept_by_hand, other_by_hand) {
        (Some(k), Some(o)) => instant(Some(o)) > instant(Some(k)),
        (Some(_), None) => false,
        (None, Some(_)) => true,
        (None, None) => kept_untouched && !other_untouched,
    }
}

/// Undecided, no stars, no reasons.
fn undecided(d: &Decision) -> bool {
    d.verdict == Verdict::Undecided && d.stars == 0 && d.reasons.is_empty()
}

/// The last change of a photo's verdict, stars or reasons: (row, source, at).
fn last_verdict_row(tx: &Transaction, photo: i64) -> Result<Option<(i64, Option<Source>, String)>> {
    Ok(tx
        .query_row(
            "SELECT id, source, at FROM decision_log
             WHERE photo_id = ?1 AND field IN ('verdict', 'stars', 'reasons') ORDER BY id DESC LIMIT 1",
            [photo],
            |r| Ok((r.get(0)?, Source::parse(&r.get::<_, String>(1)?), r.get(2)?)),
        )
        .optional()?)
}

/// Makes one row of the photos `a` and `b`, which are the same photo, and returns its id. The row
/// kept takes its path, location, event and burst from `place` (one of the two), whose file is the
/// one there. The verdict, the stars and the reasons are one row's; the eye mark, the species and the DxO
/// choice are each of the row that set them by hand last, which may be the other.
fn merge_photo_rows(tx: &Transaction, a: i64, b: i64, place: i64) -> Result<i64> {
    let decision = |id: i64| -> Result<Option<(Decision, bool)>> {
        Ok(tx
            .query_row(
                &format!("SELECT {DECISION_COLUMNS}, sidecar_dirty FROM decisions WHERE photo_id = ?1"),
                [id],
                |r| Ok((decision_row(r, 0)?, r.get(7)?)),
            )
            .optional()?)
    };
    let analysed = |id: i64| -> Result<bool> {
        Ok(tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM engine_results WHERE photo_id = ?1 AND status = 'done')",
            [id],
            |r| r.get(0),
        )?)
    };
    let hand = |id: i64, fields: &str| last_by_hand(tx, "decision_log", "photo_id", id, fields);
    let rank = |id: i64| -> Result<_> { Ok((hand(id, ANY)?.is_none(), !analysed(id)?, id)) };
    let (kept, other) = if rank(a)? <= rank(b)? { (a, b) } else { (b, a) };

    let (kept_decision, other_decision) = (decision(kept)?, decision(other)?);
    let said = |d: &Option<(Decision, bool)>| d.as_ref().map(|(d, _)| d.clone()).unwrap_or_default();
    let (kept_said, other_said) = (said(&kept_decision), said(&other_decision));
    let others = |fields: &str, nothing: &dyn Fn(&Decision) -> bool| -> Result<bool> {
        Ok(others_stands(hand(kept, fields)?, hand(other, fields)?, nothing(&kept_said), nothing(&other_said)))
    };
    let take_other = other_decision.is_some() && (kept_decision.is_none() || others(VERDICT, &undecided)?);
    let (stands, mut now_said) = if take_other { (other, other_said.clone()) } else { (kept, kept_said.clone()) };
    let of = |others: bool| if others { &other_said } else { &kept_said };
    now_said.eye = of(others("'eye'", &|d| d.eye.is_none())?).eye;
    now_said.dxo = of(others("'dxo'", &|d| d.dxo == DxoChoice::Auto)?).dxo;
    let others_species = others("'species'", &|d| d.species.is_none())?;
    now_said.species = of(others_species).species.clone();
    // The sidecar beside the file is the live row's: when something the user set comes from the other row
    // and the live one says something else, it is still to be written there.
    let names_it = if others_species { other } else { kept };
    let brought = (stands != place && hand(stands, VERDICT)?.is_some())
        || (names_it != place && hand(names_it, "'species'")?.is_some());
    let place_said = if place == kept { &kept_said } else { &other_said };
    let dirty = [&kept_decision, &other_decision].iter().any(|d| d.as_ref().is_some_and(|(_, dirty)| *dirty))
        || (brought && Fields::of(&now_said) != Fields::of(place_said));
    let confirmed = last_verdict_row(tx, stands)?.filter(|(_, source, _)| source.is_some_and(Source::by_hand));

    // The decision and its history.
    if take_other {
        tx.execute("DELETE FROM decisions WHERE photo_id = ?1", [kept])?;
        tx.execute("UPDATE decisions SET photo_id = ?1 WHERE photo_id = ?2", [kept, other])?;
    } else {
        tx.execute("DELETE FROM decisions WHERE photo_id = ?1", [other])?;
    }
    let (eye, dxo) = (now_said.eye, now_said.dxo.as_str());
    tx.execute(
        "UPDATE decisions SET dxo = ?2, eye_x = ?3, eye_y = ?4, species = ?5, sidecar_dirty = ?6 WHERE photo_id = ?1",
        params![kept, dxo, eye.map(|e| e.0), eye.map(|e| e.1), now_said.species, dirty],
    )?;
    for table in ["decision_log", "moves", "dng_files"] {
        tx.execute(&format!("UPDATE {table} SET photo_id = ?1 WHERE photo_id = ?2"), [kept, other])?;
    }
    // Who decided is read from the last row of the log. Two histories in one may end on the other
    // row's (a sidecar read, a folder move): the user's decision is said again after it, as `send`
    // confirms a keep, or a folder move would take it back and Export wouldn't list it.
    if let Some((_, Some(source), at)) = confirmed {
        let last = last_verdict_row(tx, kept)?.and_then(|(_, source, _)| source);
        if !last.is_some_and(Source::by_hand) {
            tx.execute(
                "INSERT INTO decision_log (action_id, at, photo_id, field, before, after, source)
                 SELECT (SELECT COALESCE(MAX(action_id), 0) + 1 FROM decision_log), ?2, photo_id, 'verdict',
                        verdict, verdict, ?3 FROM decisions WHERE photo_id = ?1",
                params![kept, at, source.as_str()],
            )?;
        }
    }

    // Its analysis. A result measured at another eye than the decision's is dropped, as a new eye mark
    // drops them (`write_decision`); one that is done goes before one that failed.
    for (id, d) in [(kept, &kept_said), (other, &other_said)] {
        if d.eye != eye {
            tx.execute("DELETE FROM engine_results WHERE photo_id = ?1", [id])?;
        }
    }
    tx.execute(
        "DELETE FROM engine_results WHERE photo_id = ?1 AND status <> 'done'
           AND engine IN (SELECT engine FROM engine_results WHERE photo_id = ?2 AND status = 'done')",
        [kept, other],
    )?;
    for table in ["engine_results", "scene_vectors", "scene_moves", "photo_exports", "unreadable"] {
        tx.execute(&format!("UPDATE OR IGNORE {table} SET photo_id = ?1 WHERE photo_id = ?2"), [kept, other])?;
        tx.execute(&format!("DELETE FROM {table} WHERE photo_id = ?1"), [other])?;
    }
    let named = [("scene_moves", "target_photo"), ("checkpoints", "photo_id"), ("checkpoints", "compare_pin")];
    for (table, column) in named {
        tx.execute(&format!("UPDATE {table} SET {column} = ?1 WHERE {column} = ?2"), [kept, other])?;
    }

    // The row itself: the other goes before its path is taken, a path being in the catalog once.
    let hash_of = |id: i64| -> Result<String> {
        Ok(tx.query_row("SELECT xxh64 FROM photos WHERE id = ?1", [id], |r| r.get(0))?)
    };
    let (hash, other_hash) = (hash_of(kept)?, hash_of(other)?);
    let hash = if hash.trim_matches('0').is_empty() { other_hash } else { hash };
    let (path, location, event, missing, burst): (String, String, i64, bool, Option<i64>) = tx.query_row(
        "SELECT path, location, event_id, missing, burst_id FROM photos WHERE id = ?1",
        [place],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    tx.execute("DELETE FROM photos WHERE id = ?1", [other])?;
    tx.execute(
        "UPDATE photos SET path = ?2, location = ?3, event_id = ?4, missing = ?5, burst_id = ?6, xxh64 = ?7
         WHERE id = ?1",
        params![kept, path, location, event, missing, burst, hash],
    )?;
    Ok(kept)
}

/// `merge_photo_rows` for two rows of one clip: the one decided by hand is kept, else the older. Its
/// proxy, sidecar and thumbnail are those of `place`, or its own (moved to under `to`) where that has none.
fn merge_video_rows(tx: &Transaction, a: i64, b: i64, place: i64, from: &str, to: &str) -> Result<i64> {
    let by_hand = |id: i64| last_by_hand(tx, "video_log", "video_id", id, VERDICT);
    let (kept, other) = if (by_hand(a)?.is_none(), a) <= (by_hand(b)?.is_none(), b) { (a, b) } else { (b, a) };
    let untouched = |id: i64| -> Result<bool> {
        Ok(tx.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM video_decisions
                               WHERE video_id = ?1 AND (verdict <> 'undecided' OR stars > 0))",
            [id],
            |r| r.get(0),
        )?)
    };
    let take_other = others_stands(by_hand(kept)?, by_hand(other)?, untouched(kept)?, untouched(other)?);
    let gone = if take_other { kept } else { other };
    tx.execute("DELETE FROM video_decisions WHERE video_id = ?1", [gone])?;
    for table in ["video_decisions", "video_log", "video_moves"] {
        tx.execute(&format!("UPDATE {table} SET video_id = ?1 WHERE video_id = ?2"), [kept, other])?;
    }
    type Files = (String, String, bool, i64, [Option<String>; 3], String);
    let files = |id: i64| -> Result<Files> {
        Ok(tx.query_row(
            "SELECT path, location, missing, event_id, proxy_path, sidecar_path, thumb_path, xxh64
             FROM videos WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, [r.get(4)?, r.get(5)?, r.get(6)?], r.get(7)?)),
        )?)
    };
    let (ours, theirs) = (files(kept)?, files(other)?);
    let hash = if ours.5.trim_matches('0').is_empty() { theirs.5.clone() } else { ours.5.clone() };
    let (there, before) = if place == kept { (ours, theirs) } else { (theirs, ours) };
    let mut beside = there.4;
    for (file, old) in beside.iter_mut().zip(before.4) {
        if file.is_none() {
            *file = old.map(|old| rebased(&old, from, to).unwrap_or(old));
        }
    }
    let [proxy, sidecar, thumb] = beside;
    tx.execute("DELETE FROM videos WHERE id = ?1", [other])?;
    tx.execute(
        "UPDATE videos SET path = ?2, location = ?3, missing = ?4, event_id = ?5, proxy_path = ?6, sidecar_path = ?7,
                           thumb_path = ?8, xxh64 = ?9 WHERE id = ?1",
        params![kept, there.0, there.1, there.2, there.3, proxy, sidecar, thumb, hash],
    )?;
    Ok(kept)
}

/// The catalog's paths under `from`, as they are under `to`, leaving out the rows of the events in
/// `stay`. In the order they can be written one by one: when one folder is inside the other, a path
/// may be another row's until that one has moved.
fn paths_moved(tx: &Transaction, from: &str, to: &str, stay: &HashSet<i64>) -> Result<Vec<PathRow>> {
    let mut out: Vec<PathRow> = Vec::new();
    for (table, column) in PATH_COLUMNS.iter().copied() {
        let event = match table {
            "events" => "t.id",
            "photos" | "videos" => "t.event_id",
            "video_moves" => "(SELECT event_id FROM videos WHERE id = t.video_id)",
            _ => "(SELECT event_id FROM photos WHERE id = t.photo_id)",
        };
        let mut stmt =
            tx.prepare(&format!("SELECT t.rowid, t.{column}, {event} FROM {table} t WHERE t.{column} IS NOT NULL"))?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let Some(new) = rebased(r.get_ref(1)?.as_str()?, from, to) else { continue };
            if !stay.contains(&r.get(2)?) {
                out.push((table, column, r.get(0)?, new));
            }
        }
    }
    out.sort_by_key(|(_, _, _, new)| if to.len() > from.len() { -(new.len() as i64) } else { new.len() as i64 });
    Ok(out)
}

fn write_paths(tx: &Transaction, rows: &[PathRow]) -> Result<()> {
    for (table, column, rowid, new) in rows {
        // The DNGs are a cache of the walks: one seen again at the new path gives way.
        let or = if *table == "dng_files" { " OR REPLACE" } else { "" };
        tx.prepare_cached(&format!("UPDATE{or} {table} SET {column} = ?1 WHERE rowid = ?2"))?
            .execute(params![new, rowid])
            .with_context(|| format!("moving {new} in the catalog, which may have it already"))?;
    }
    Ok(())
}

/// Writes a copy of the catalog at `from` to `to`, a name nothing has: SQLite's own copy, whole and
/// consistent while the app goes on writing. It has a connection of its own, so the app's isn't held.
pub fn copy_catalog(from: &Path, to: &Path) -> Result<()> {
    // SQLite would take an empty file of that name for a free one.
    if to.try_exists().with_context(|| format!("looking for {}", to.display()))? {
        bail!("{} is there already", to.display());
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(from, flags).with_context(|| format!("opening {}", from.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.execute("VACUUM INTO ?1", [path_text(to)?])
        .with_context(|| format!("copying the catalog to {}", to.display()))?;
    Ok(())
}

impl Library {
    /// The event's photos and clips whose files are there, or all of them when none is.
    pub fn event_files(&self, event: EventId) -> Result<Vec<EventFile>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, 0, path, size, captured_ms, missing FROM photos WHERE event_id = ?1
             UNION ALL SELECT id, 1, path, size, captured_ms, missing FROM videos WHERE event_id = ?1 ORDER BY 2, 5, 1",
        )?;
        let rows: Vec<(EventFile, bool)> = stmt
            .query_map([event.0], |r| {
                let file = EventFile {
                    id: r.get(0)?,
                    kind: if r.get::<_, i64>(1)? == 0 { FileKind::Photo } else { FileKind::Clip },
                    path: PathBuf::from(r.get::<_, String>(2)?),
                    size: r.get::<_, i64>(3)? as u64,
                    captured_ms: r.get(4)?,
                };
                Ok((file, r.get(5)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let none_live = rows.iter().all(|(_, missing)| *missing);
        Ok(rows.into_iter().filter(|(_, missing)| none_live || !missing).map(|(file, _)| file).collect())
    }

    /// Every photo of any event, missing or not, whose file has one of these sizes, by id.
    pub fn photos_of_sizes(&self, sizes: &HashSet<u64>) -> Result<Vec<KnownPhoto>> {
        let sizes: Vec<i64> = sizes.iter().map(|&s| s as i64).collect();
        let mut out = Vec::new();
        for chunk in sizes.chunks(CHUNK) {
            let marks = vec!["?"; chunk.len()].join(", ");
            let mut stmt =
                self.conn.prepare(&format!("SELECT {KNOWN_COLUMNS} FROM photos WHERE size IN ({marks})"))?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk), known_row)?;
            out.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
        }
        out.sort_by_key(|p| p.id);
        Ok(out)
    }

    /// Every photo of the event, missing or not, by id.
    pub fn known_photos(&self, event: EventId) -> Result<Vec<KnownPhoto>> {
        let mut stmt =
            self.conn.prepare(&format!("SELECT {KNOWN_COLUMNS} FROM photos WHERE event_id = ?1 ORDER BY id"))?;
        Ok(stmt.query_map([event.0], known_row)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The photo as it is now; None once its row went into another.
    pub fn known_photo(&self, id: PhotoId) -> Result<Option<KnownPhoto>> {
        let mut stmt = self.conn.prepare_cached(&format!("SELECT {KNOWN_COLUMNS} FROM photos WHERE id = ?1"))?;
        Ok(stmt.query_row([id.0], known_row).optional()?)
    }

    /// Whether a photo of any event has this path: a path is in the catalog once.
    pub fn has_photo_at(&self, path: &Path) -> Result<bool> {
        let mut stmt = self.conn.prepare_cached("SELECT EXISTS(SELECT 1 FROM photos WHERE path = ?1)")?;
        Ok(stmt.query_row([path_text(path)?], |r| r.get(0))?)
    }

    /// The photo of any event with this path.
    pub fn photo_at(&self, path: &Path) -> Result<Option<KnownPhoto>> {
        let mut stmt = self.conn.prepare_cached(&format!("SELECT {KNOWN_COLUMNS} FROM photos WHERE path = ?1"))?;
        Ok(stmt.query_row([path_text(path)?], known_row).optional()?)
    }

    /// The photo's file isn't the size the catalog has (it was still being copied when it was first
    /// seen): `now` is what it says today. Its metadata is taken when `metadata` is, else only its
    /// size. The hash taken of the old file goes, and so do results that aren't done, so the engine
    /// tries again.
    pub fn photo_changed(&self, photo: PhotoId, now: &NewPhoto, metadata: bool) -> Result<()> {
        let tx = self.nested()?;
        let n = tx.execute("UPDATE photos SET size = ?2, xxh64 = '' WHERE id = ?1", params![photo.0, now.size as i64])?;
        if n != 1 {
            bail!("photo {} not found", photo.0);
        }
        if metadata {
            tx.execute(
                "UPDATE photos SET captured = ?2, captured_ms = ?3, camera = ?4, lens = ?5, focal_mm = ?6, iso = ?7,
                                   exposure = ?8, f_number = ?9, af_x = ?10, af_y = ?11, orientation = ?12
                 WHERE id = ?1",
                params![
                    photo.0,
                    now.captured.map(|c| c.format(DATE_TIME).to_string()),
                    now.captured_ms,
                    now.camera,
                    now.lens,
                    now.focal_mm,
                    now.iso,
                    now.exposure,
                    now.f_number,
                    now.af.map(|a| a.0),
                    now.af.map(|a| a.1),
                    now.orientation
                ],
            )?;
        }
        tx.execute("DELETE FROM engine_results WHERE photo_id = ?1 AND status <> 'done'", [photo.0])?;
        tx.commit()?;
        Ok(())
    }

    /// The catalog's own file; None for one in memory.
    pub fn file(&self) -> Option<PathBuf> {
        self.conn.path().filter(|p| !p.is_empty()).map(PathBuf::from)
    }

    /// Whether the user ever decided anything of the photo by hand (`Source::by_hand`).
    pub fn decided_by_hand(&self, photo: PhotoId) -> Result<bool> {
        Ok(self.conn.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM decision_log WHERE photo_id = ?1 AND source IN ({BY_HAND}))"),
            [photo.0],
            |r| r.get(0),
        )?)
    }

    /// The same of any photo or clip of the event.
    pub fn event_decided_by_hand(&self, event: EventId) -> Result<bool> {
        Ok(self.conn.query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM photos p JOIN decision_log l ON l.photo_id = p.id
                               WHERE p.event_id = ?1 AND l.source IN ({BY_HAND}))
                     OR EXISTS(SELECT 1 FROM videos v JOIN video_log l ON l.video_id = v.id
                               WHERE v.event_id = ?1 AND l.source IN ({BY_HAND}))"
            ),
            [event.0],
            |r| r.get(0),
        )?)
    }

    /// Makes one row of two that are the same photo, one missing and the other there (spec §8), and
    /// returns the id kept: the row decided by hand, else the one analysed, else the older. It is where
    /// the live one was, in its event and burst, with the decision that stands, both histories, and
    /// whatever it lacked of the other's analysis. The caller regroups the events' bursts.
    pub fn merge_photos(&self, a: PhotoId, b: PhotoId) -> Result<PhotoId> {
        let missing = |p: PhotoId| -> Result<bool> {
            self.conn
                .query_row("SELECT missing FROM photos WHERE id = ?1", [p.0], |r| r.get(0))
                .with_context(|| format!("photo {} not found", p.0))
        };
        let live = match (missing(a)?, missing(b)?) {
            (true, false) => b,
            (false, true) => a,
            _ => bail!("photos {} and {} can't be one: one must be missing and the other there", a.0, b.0),
        };
        let tx = self.conn.unchecked_transaction()?;
        let kept = merge_photo_rows(&tx, a.0, b.0, live.0)?;
        tx.commit()?;
        Ok(PhotoId(kept))
    }

    /// A photo whose path holds another photo's file now: it is missing, and its path, which is free for that
    /// photo, says where it was (`replaced_path`). `relocate_photo` and `move_photo_here` give it its own again.
    pub fn displace_photo(&self, photo: PhotoId) -> Result<()> {
        let was = self.known_photo(photo)?.with_context(|| format!("photo {} not found", photo.0))?.path;
        let path = replaced_path(path_text(&was)?, photo.0);
        self.conn.execute("UPDATE photos SET path = ?2, missing = 1 WHERE id = ?1", params![photo.0, path])?;
        Ok(())
    }

    /// A photo whose file is now in another event: it goes there with its id and everything it has.
    /// It is in no burst until the caller regroups both events.
    pub fn move_photo_here(&self, photo: PhotoId, to: EventId, path: &Path, location: Location) -> Result<()> {
        let tx = self.nested()?;
        // Scenes the user made are numbered per event: its scene takes a number free there, which the photos
        // of it that follow one by one share. They were put in it in one go, so at one instant.
        tx.execute(
            "UPDATE scene_moves SET made = COALESCE(
                 (SELECT m.made FROM scene_moves m JOIN photos p ON p.id = m.photo_id
                  WHERE p.event_id = ?2 AND m.made IS NOT NULL AND m.at = scene_moves.at LIMIT 1),
                 (SELECT COALESCE(MAX(m.made), 0) + 1 FROM scene_moves m JOIN photos p ON p.id = m.photo_id
                  WHERE p.event_id = ?2))
             WHERE photo_id = ?1 AND made IS NOT NULL
               AND (SELECT event_id FROM photos WHERE id = ?1) <> ?2",
            [photo.0, to.0],
        )?;
        let n = tx.execute(
            "UPDATE photos SET event_id = ?2, path = ?3, location = ?4, missing = 0, burst_id = NULL WHERE id = ?1",
            params![photo.0, to.0, path_text(path)?, location.as_str()],
        )?;
        if n != 1 {
            bail!("photo {} not found", photo.0);
        }
        tx.commit()
    }

    /// The same for a clip. Its proxy and sidecar follow when given, as in `relocate_video`.
    pub fn move_video_here(
        &self,
        video: VideoId,
        to: EventId,
        path: &Path,
        location: Location,
        proxy: Option<&Path>,
        sidecar: Option<&Path>,
    ) -> Result<()> {
        let tx = self.nested()?;
        self.relocate_video(video, path, location, proxy, sidecar)?;
        if tx.execute("UPDATE videos SET event_id = ?2 WHERE id = ?1", [video.0, to.0])? != 1 {
            bail!("video {} not found", video.0);
        }
        tx.commit()?;
        Ok(())
    }

    /// The event's folder is now `to` (spec §6): every path under the old one moves under it, the
    /// events inside following. The event keeps its id, and all it has. A found event already at `to`
    /// (or where an event inside goes) is the same folder seen again: its photos and clips join this one
    /// and it goes. Returns the relink's id, for `undo_relink`. The caller reads the folder next.
    pub fn relink_event(
        &self,
        event: EventId,
        to: &Path,
        automatic: bool,
        matched: usize,
        total: usize,
    ) -> Result<i64> {
        let from = trimmed(path_text(&self.event(event)?.folder)?).to_owned();
        let to = trimmed(path_text(to)?).to_owned();
        if folder_key(&from) == folder_key(&to) {
            bail!("the event is in {to} already");
        }
        // Its files were moved inside its own folder: reading the event follows them.
        if under(&to, &from).is_some() {
            bail!("{to} is inside the event's own folder");
        }
        let tx = self.conn.unchecked_transaction()?;
        let events: Vec<(i64, String, String)> = tx
            .prepare("SELECT id, folder, origin FROM events ORDER BY id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        // The events that move, and the found ones already where they go: (stays, joins it).
        let mut moving = Vec::new();
        let mut joins: Vec<(i64, i64)> = Vec::new();
        for (id, folder, _) in &events {
            let Some(target) = rebased(folder, &from, &to) else { continue };
            moving.push(*id);
            let target = folder_key(&target);
            let there = events.iter().find(|(o, f, _)| o != id && folder_key(f) == target && under(f, &from).is_none());
            if let Some((found, folder, origin)) = there {
                if origin != Origin::Found.as_str() {
                    bail!("{folder} is another event's folder");
                }
                joins.push((*id, *found));
            }
        }
        self.move_paths(&tx, &from, &to, &joins, HashSet::new())?;
        for id in &moving {
            tx.execute("UPDATE events SET missing_at = NULL WHERE id = ?1", [id])?;
            tx.execute("DELETE FROM relinks WHERE event_id = ?1 AND status = 'offered'", [id])?;
        }
        // Nor is the folder on offer to another event any more: accepting that would join the two.
        for offer in self.relink_offers()? {
            if folder_key(path_text(&offer.to)?) == folder_key(&to) {
                tx.execute("DELETE FROM relinks WHERE id = ?1", [offer.id])?;
            }
        }
        let inside: Vec<String> = moving.iter().filter(|&&id| id != event.0).map(|id| id.to_string()).collect();
        tx.execute(
            "INSERT INTO relinks (event_id, from_folder, to_folder, status, automatic, matched, total, inside, at)
             VALUES (?1, ?2, ?3, 'done', ?4, ?5, ?6, ?7, ?8)",
            params![event.0, from, to, automatic, matched as i64, total as i64, inside.join(","), now()],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }

    /// Every path under `from` moves under `to`, but those of the events in `stay`; of each of `joins`, the
    /// second event goes into the first (`join_found`).
    pub(crate) fn move_paths(
        &self,
        tx: &Transaction,
        from: &str,
        to: &str,
        joins: &[(i64, i64)],
        mut stay: HashSet<i64>,
    ) -> Result<()> {
        stay.extend(joins.iter().map(|j| j.1));
        let mut paths = paths_moved(tx, from, to, &stay)?;
        let mut placed = HashSet::new();
        for (into, found) in joins {
            self.join_found(tx, *into, *found, from, to, &mut placed)?;
        }
        paths.retain(|(table, _, rowid, _)| !placed.contains(&(*table, *rowid)));
        write_paths(tx, &paths)?;
        for (into, _) in joins {
            self.regroup_in(tx, EventId(*into))?;
            self.update_event_days(EventId(*into))?;
        }
        Ok(())
    }

    /// The photos and clips of the event `found` join `into`, whose files are the same once moved from
    /// under `from` to under `to`; then `found` goes. One of `into` whose path is another photo's there is
    /// missing beside it (`replaced_path`). The rows whose path is settled here are added to `placed`.
    fn join_found(
        &self,
        tx: &Transaction,
        into: i64,
        found: i64,
        from: &str,
        to: &str,
        placed: &mut HashSet<(&'static str, i64)>,
    ) -> Result<()> {
        // Scenes the user made are numbered per event: the found event's go after this one's.
        let made: i64 = tx.query_row(
            "SELECT COALESCE(MAX(m.made), 0) FROM scene_moves m JOIN photos p ON p.id = m.photo_id
             WHERE p.event_id = ?1",
            [into],
            |r| r.get(0),
        )?;
        tx.execute(
            "UPDATE scene_moves SET made = made + ?2
             WHERE made IS NOT NULL AND photo_id IN (SELECT id FROM photos WHERE event_id = ?1)",
            [found, made],
        )?;
        for table in ["photos", "videos"] {
            let media = |event: i64| -> Result<Vec<Media>> {
                let sql = format!(
                    "SELECT id, path, size, captured_ms, missing, camera IS NOT NULL FROM {table} WHERE event_id = ?1"
                );
                let mut stmt = tx.prepare(&sql)?;
                let rows = stmt.query_map([event], |r| {
                    let (id, path, size) = (r.get(0)?, r.get(1)?, r.get(2)?);
                    Ok(Media { id, path, size, captured_ms: r.get(3)?, missing: r.get(4)?, timed: r.get(5)? })
                })?;
                Ok(rows.collect::<rusqlite::Result<_>>()?)
            };
            let (pairs, displaced) = same_files(&media(into)?, &media(found)?, from, to);
            for (id, path) in displaced {
                tx.execute(
                    &format!("UPDATE {table} SET path = ?2, missing = 1 WHERE id = ?1"),
                    params![id, replaced_path(&path, id)],
                )?;
                placed.insert((table, id));
            }
            for (ours, theirs) in pairs {
                let kept = if table == "photos" {
                    merge_photo_rows(tx, ours, theirs, theirs)?
                } else {
                    merge_video_rows(tx, ours, theirs, theirs, from, to)?
                };
                placed.insert((table, kept));
            }
        }
        tx.execute("UPDATE photos SET event_id = ?1, burst_id = NULL WHERE event_id = ?2", [into, found])?;
        tx.execute("UPDATE videos SET event_id = ?1 WHERE event_id = ?2", [into, found])?;
        drop_event(tx, found, into)
    }

    /// Takes a relink back: the event's paths, and those of the events that moved with it, are under
    /// the old folder again, and this folder is never taken for the event's by itself
    /// (`relink_refused`). An event that went into this one doesn't come back: its folder is found
    /// again at the next look. A found event that has taken the old folder meanwhile (it was only away for
    /// a moment) joins this one. An error when the event has moved again since, or when the event in the old
    /// folder is one the app made or one the user decided something in by hand.
    pub fn undo_relink(&self, id: i64) -> Result<()> {
        let relink = self.relink(id)?;
        if relink.status != RelinkStatus::Done {
            bail!("relink {id} isn't one to undo: it is {}", relink.status.as_str());
        }
        let (old, new) = (trimmed(path_text(&relink.from)?), trimmed(path_text(&relink.to)?));
        let events = self.events()?;
        let moves = |e: &Event| e.id == relink.event || relink.inside.contains(&e.id);
        let mut stay = HashSet::new();
        let mut joins = Vec::new();
        for e in &events {
            let folder = path_text(&e.folder)?;
            if e.id == relink.event && folder_key(folder) != folder_key(new) {
                bail!("the event has moved again since, to {folder}");
            }
            let Some(target) = rebased(folder, new, old) else { continue };
            if !moves(e) {
                stay.insert(e.id.0);
                continue;
            }
            for o in events.iter().filter(|o| !moves(o)) {
                let taken = path_text(&o.folder)?;
                if folder_key(taken) != folder_key(&target) {
                    continue;
                }
                if o.origin != Origin::Found || self.event_decided_by_hand(o.id)? {
                    bail!("{taken} is another event's folder now");
                }
                joins.push((e.id.0, o.id.0));
            }
        }
        let tx = self.conn.unchecked_transaction()?;
        self.move_paths(&tx, new, old, &joins, stay)?;
        // Nor is the old folder on offer to another event any more, as in `relink_event`.
        for offer in self.relink_offers()?.iter().filter(|o| folder_key(&o.to.to_string_lossy()) == folder_key(old)) {
            tx.execute("DELETE FROM relinks WHERE id = ?1", [offer.id])?;
        }
        tx.execute("DELETE FROM relinks WHERE event_id = ?1 AND status = 'offered'", [relink.event.0])?;
        tx.execute("UPDATE relinks SET status = 'undone', at = ?2 WHERE id = ?1", params![id, now()])?;
        tx.commit()?;
        Ok(())
    }

    /// Suggests `to` as the event's folder, in place of what was suggested before; the offer's id,
    /// which stays the same while the folder does.
    pub fn offer_relink(&self, event: EventId, to: &Path, matched: usize, total: usize) -> Result<i64> {
        let from = self.event(event)?.folder;
        let to = trimmed(path_text(to)?);
        let tx = self.conn.unchecked_transaction()?;
        let mut same = None;
        for offer in self.relink_offers()?.into_iter().filter(|o| o.event == event) {
            if same.is_none() && offer.from == from && folder_key(path_text(&offer.to)?) == folder_key(to) {
                same = Some(offer.id);
            } else {
                tx.execute("DELETE FROM relinks WHERE id = ?1", [offer.id])?;
            }
        }
        let id = match same {
            Some(id) => {
                tx.execute(
                    "UPDATE relinks SET matched = ?2, total = ?3 WHERE id = ?1",
                    params![id, matched as i64, total as i64],
                )?;
                id
            }
            None => {
                tx.execute(
                    "INSERT INTO relinks (event_id, from_folder, to_folder, status, matched, total, at)
                     VALUES (?1, ?2, ?3, 'offered', ?4, ?5, ?6)",
                    params![event.0, path_text(&from)?, to, matched as i64, total as i64, now()],
                )?;
                tx.last_insert_rowid()
            }
        };
        tx.commit()?;
        Ok(id)
    }

    /// The user turned a suggestion down: that folder isn't the event's.
    pub fn refuse_relink(&self, id: i64) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE relinks SET status = 'refused', at = ?2 WHERE id = ?1 AND status = 'offered'",
            params![id, now()],
        )?;
        if n != 1 {
            bail!("relink {id} isn't on offer any more");
        }
        Ok(())
    }

    /// The suggestions waiting for the user, oldest first.
    pub fn relink_offers(&self) -> Result<Vec<Relink>> {
        let mut stmt =
            self.conn.prepare(&format!("SELECT {RELINK_COLUMNS} FROM relinks WHERE status = 'offered' ORDER BY id"))?;
        let rows = stmt.query_map([], relink_row)?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// The relinks the app made by itself after the one numbered `after` and that weren't undone, newest
    /// first.
    pub fn relinks_followed(&self, after: i64) -> Result<Vec<Relink>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {RELINK_COLUMNS} FROM relinks WHERE status = 'done' AND automatic = 1 AND id > ?1 ORDER BY id DESC"
        ))?;
        Ok(stmt.query_map([after], relink_row)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Takes back what was suggested for the event, without the user having said no: its folder is where
    /// it was again, or the one suggested isn't there any more.
    pub fn withdraw_offers(&self, event: EventId) -> Result<()> {
        self.conn.execute("DELETE FROM relinks WHERE event_id = ?1 AND status = 'offered'", [event.0])?;
        Ok(())
    }

    /// Whether the catalog has a photo or clip of the event, missing or not.
    pub fn has_files(&self, event: EventId) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM photos WHERE event_id = ?1)
                 OR EXISTS(SELECT 1 FROM videos WHERE event_id = ?1)",
            [event.0],
            |r| r.get(0),
        )?)
    }

    /// The events with a move into or out of `_Rejects` that isn't settled (`recover_moves`): where those
    /// files are isn't known.
    pub fn events_being_moved(&self) -> Result<HashSet<EventId>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.event_id FROM moves m JOIN photos p ON p.id = m.photo_id WHERE m.status = 'planned'
             UNION SELECT v.event_id FROM video_moves m JOIN videos v ON v.id = m.video_id WHERE m.status = 'planned'",
        )?;
        Ok(stmt.query_map([], |r| Ok(EventId(r.get(0)?)))?.collect::<rusqlite::Result<_>>()?)
    }

    /// The event's folder is known again: its photos that failed the analysis because their file couldn't
    /// be read (it was gone, and the app didn't know yet) wait for it again. How many.
    pub fn forget_failed_reads(&self, event: EventId) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM engine_results WHERE status = 'failed' AND error LIKE 'reading %'
               AND photo_id IN (SELECT id FROM photos WHERE event_id = ?1)",
            [event.0],
        )?)
    }

    pub fn relink(&self, id: i64) -> Result<Relink> {
        self.conn
            .query_row(&format!("SELECT {RELINK_COLUMNS} FROM relinks WHERE id = ?1"), [id], relink_row)
            .with_context(|| format!("relink {id} not found"))
    }

    /// Whether the user said `to` isn't the event's folder: turned down, or taken back once relinked.
    pub fn relink_refused(&self, event: EventId, to: &Path) -> Result<bool> {
        let to = folder_key(path_text(to)?);
        let mut stmt = self
            .conn
            .prepare("SELECT to_folder FROM relinks WHERE event_id = ?1 AND status IN ('refused', 'undone')")?;
        let said = stmt.query_map([event.0], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(said.iter().any(|folder| folder_key(folder) == to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decisions::Change;
    use crate::video_decisions::VideoChange;
    use crate::{EngineResult, schema};
    use chrono::NaiveDate;

    const LIB: &str = r"\\nas\media\events";

    fn at(rest: &str) -> PathBuf {
        PathBuf::from(format!(r"{LIB}\{rest}"))
    }

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 2, 19).unwrap()
    }

    fn own(lib: &Library, folder: &str) -> EventId {
        lib.create_event(folder, &at(folder), day(), day()).unwrap()
    }

    fn found(lib: &Library, folder: &str) -> EventId {
        lib.create_found_event(&at(folder), folder, day(), day()).unwrap()
    }

    fn put(lib: &Library, event: EventId, path: &str, size: u64, ms: i64) -> PhotoId {
        let path = at(path);
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        let mut p = NewPhoto::new(event, path, &name, size, 0);
        p.captured_ms = Some(ms);
        p.captured = chrono::DateTime::from_timestamp_millis(ms).map(|t| t.naive_utc());
        p.camera = Some("ILCE-6700".into());
        lib.add_found_photo(&p, Location::Event, None).unwrap()
    }

    fn clip(lib: &Library, event: EventId, path: &str, size: u64, ms: i64) -> VideoId {
        let path = at(path);
        let v = NewVideo {
            event,
            original_name: path.file_name().unwrap().to_str().unwrap().into(),
            proxy: Some(path.with_extension("proxy.MP4")),
            sidecar: Some(path.with_extension("XML")),
            path,
            captured: None,
            captured_ms: Some(ms),
            camera: None,
            lens: None,
            duration_ms: None,
            size,
            xxh64: 7,
        };
        lib.add_video(&v).unwrap()
    }

    fn done(lib: &Library, photo: PhotoId, facts: &str) {
        let eye = lib.decision(photo).unwrap().eye;
        lib.save_engine_result(photo, "e1", &EngineResult::Done(facts.into()), eye).unwrap();
    }

    fn number(lib: &Library, sql: &str) -> i64 {
        lib.conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn dirty(lib: &Library, photo: PhotoId) -> bool {
        number(lib, &format!("SELECT sidecar_dirty FROM decisions WHERE photo_id = {}", photo.0)) == 1
    }

    fn sound(lib: &Library) {
        assert_eq!(number(lib, "SELECT count(*) FROM pragma_foreign_key_check"), 0);
    }

    /// Every path of the catalog: its column, its row, the path.
    fn all_paths(lib: &Library) -> Vec<(String, i64, String)> {
        let mut out = Vec::new();
        for (table, column) in PATH_COLUMNS {
            let mut stmt = lib
                .conn
                .prepare(&format!("SELECT rowid, {column} FROM {table} WHERE {column} IS NOT NULL ORDER BY rowid"))
                .unwrap();
            let rows = stmt.query_map([], |r| Ok((format!("{table}.{column}"), r.get(0)?, r.get(1)?))).unwrap();
            out.extend(rows.map(|r| r.unwrap()));
        }
        out
    }

    // The folder that fits an event.

    fn key(name: &str, size: u64) -> FileKey {
        FileKey { name: name.into(), size }
    }

    fn event_of(n: usize) -> Vec<FileKey> {
        (0..n).map(|i| key(&format!("dsc{i}.arw"), 100 + i as u64)).collect()
    }

    fn others(n: usize) -> Vec<FileKey> {
        (0..n).map(|i| key(&format!("img{i}.arw"), i as u64)).collect()
    }

    fn listed(dir: &str, files: &[FileKey]) -> Vec<(PathBuf, FileKey)> {
        files.iter().map(|k| (at(dir).join(k.name.to_uppercase()), k.clone())).collect()
    }

    #[test]
    fn a_file_is_known_by_its_name_in_any_case_and_its_size() {
        assert_eq!(FileKey::of(&at(r"X\DSC1.ARW"), 5), key("dsc1.arw", 5));
    }

    #[test]
    fn a_renamed_folder_is_the_events() {
        let event = event_of(10);
        let listing = [listed(r"T2\camera", &event[..6]), listed(r"T2\camera-2", &event[6..])].concat();
        let fit = best_folder(&at("T2"), &event, &listing).unwrap();
        assert_eq!(fit, Fit { folder: at("T2"), matched: 10, event_total: 10, folder_total: 10 });
        assert!(fit.certain() && fit.likely());
    }

    #[test]
    fn the_parent_wins_only_when_it_holds_one_more() {
        let event = event_of(10);
        let mut listing = listed(r"T2\camera", &event[..9]);
        assert_eq!(best_folder(&at("T2"), &event, &listing).unwrap().folder, at(r"T2\camera"));
        listing.extend(listed("T2", &event[9..]));
        assert_eq!(best_folder(&at("T2"), &event, &listing).unwrap().folder, at("T2"));
    }

    #[test]
    fn an_event_in_a_year_folder_with_another_is_found_in_its_own_folder() {
        let event = event_of(10);
        let listing = [listed(r"2026\Tanzania", &event), listed(r"2026\Coast", &others(30))].concat();
        let fit = best_folder(&at("2026"), &event, &listing).unwrap();
        assert_eq!((fit.folder.clone(), fit.folder_total), (at(r"2026\Tanzania"), 10));
        assert!(fit.certain());
    }

    #[test]
    fn a_folder_holding_the_event_and_as_many_other_files_isnt_certain() {
        let event = event_of(10);
        let listing = [listed("Backup", &event), listed("Backup", &others(10))].concat();
        let fit = best_folder(&at("Backup"), &event, &listing).unwrap();
        assert_eq!((fit.of_event(), fit.of_folder()), (1.0, 0.5));
        assert!(fit.likely() && !fit.certain());
    }

    #[test]
    fn doubled_files_are_counted_one_for_one() {
        let twice = [key("a.arw", 1), key("a.arw", 1)];
        let one = best_folder(&at("T"), &twice, &listed("T", &twice[..1])).unwrap();
        assert_eq!((one.matched, one.event_total), (1, 2));
        let more = [listed(r"T\1", &twice[..1]), listed(r"T\2", &twice[..1]), listed(r"T\3", &twice[..1])].concat();
        let both = best_folder(&at("T"), &twice, &more).unwrap();
        assert_eq!((both.folder, both.matched, both.folder_total), (at("T"), 2, 3));
    }

    #[test]
    fn an_event_there_twice_side_by_side_is_in_neither_for_certain() {
        let event = event_of(4);
        let listing = [listed(r"T\one", &event), listed(r"T\two\deep", &event)].concat();
        let fit = best_folder(&at("T"), &event, &listing).unwrap();
        assert_eq!((fit.folder.clone(), fit.matched), (at("T"), 4));
        assert!(!fit.certain());
    }

    #[test]
    fn nothing_alike_is_no_folder_and_the_shares_have_their_limits() {
        let event = event_of(4);
        assert_eq!(best_folder(&at("T"), &event, &listed("T", &[key("dsc0.arw", 1)])), None, "another size");
        assert_eq!(best_folder(&at("T"), &event, &[]), None);
        assert_eq!(best_folder(&at("T"), &[], &listed("T", &event)), None);
        let fit = |matched, event_total, folder_total| Fit { folder: at("T"), matched, event_total, folder_total };
        assert!(fit(90, 100, 100).certain() && !fit(89, 100, 89).certain() && !fit(89, 89, 100).certain());
        assert!(fit(50, 100, 100).likely() && !fit(49, 100, 49).likely());
    }

    // What the catalog knows.

    #[test]
    fn an_events_files_are_the_live_ones_or_all_when_none_is() {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, "T");
        let a = put(&lib, e, r"T\DSC1.ARW", 10, 1);
        let b = put(&lib, e, r"T\DSC2.ARW", 20, 2);
        let v = clip(&lib, e, r"T\C1.MP4", 30, 3);
        lib.set_photo_missing(a, true).unwrap();
        let files = lib.event_files(e).unwrap();
        let ids: Vec<_> = files.iter().map(|f| (f.kind, f.id)).collect();
        assert_eq!(ids, [(FileKind::Photo, b.0), (FileKind::Clip, v.0)]);
        assert_eq!((files[0].key(), files[0].captured_ms), (key("dsc2.arw", 20), Some(2)));
        lib.set_photo_missing(b, true).unwrap();
        lib.set_video_missing(v, true).unwrap();
        assert_eq!(lib.event_files(e).unwrap().len(), 3);
    }

    #[test]
    fn photos_are_found_by_size_from_the_index() {
        let lib = Library::open_in_memory().unwrap();
        let (e, f) = (own(&lib, "T"), own(&lib, "U"));
        let a = put(&lib, e, r"T\DSC1.ARW", 10, 1);
        let b = put(&lib, f, r"U\DSC2.ARW", 20, 2);
        put(&lib, f, r"U\DSC3.ARW", 30, 3);
        lib.set_photo_missing(b, true).unwrap();
        // More sizes than one query takes.
        let sizes: HashSet<u64> = (1000..2200).chain([10, 20]).collect();
        let known = lib.photos_of_sizes(&sizes).unwrap();
        assert_eq!(known.iter().map(|p| (p.id, p.event, p.missing)).collect::<Vec<_>>(), [(a, e, false), (b, f, true)]);
        assert_eq!((known[0].camera.as_deref(), known[0].path.clone()), (Some("ILCE-6700"), at(r"T\DSC1.ARW")));
        assert!(lib.photos_of_sizes(&HashSet::new()).unwrap().is_empty());
        let plan: String = lib
            .conn
            .query_row("EXPLAIN QUERY PLAN SELECT id FROM photos WHERE size IN (?1, ?2)", [1, 2], |r| r.get(3))
            .unwrap();
        assert!(plan.contains("photos_by_size"), "{plan}");
    }

    #[test]
    fn only_the_users_hand_counts_as_decided_by_hand() {
        for source in Source::ALL {
            let lib = Library::open_in_memory().unwrap();
            let e = own(&lib, "T");
            let p = put(&lib, e, r"T\DSC1.ARW", 10, 1);
            assert!(!lib.decided_by_hand(p).unwrap() && !lib.event_decided_by_hand(e).unwrap());
            lib.decide(p, Change::Stars(3), *source).unwrap();
            assert_eq!(lib.decided_by_hand(p).unwrap(), source.by_hand(), "{source:?}");
            assert_eq!(lib.event_decided_by_hand(e).unwrap(), source.by_hand(), "{source:?}");
        }
        let lib = Library::open_in_memory().unwrap();
        let (e, f) = (own(&lib, "T"), own(&lib, "U"));
        let v = clip(&lib, e, r"T\C1.MP4", 1, 1);
        lib.decide_video(v, VideoChange::Stars(2), Source::User).unwrap();
        assert!(lib.event_decided_by_hand(e).unwrap() && !lib.event_decided_by_hand(f).unwrap(), "a clip counts");
    }

    // Two rows of one photo.

    /// An event with one photo twice: missing under `others`, there under `_Rejects`.
    fn doubled() -> (Library, EventId, PhotoId, PhotoId) {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, "T");
        let gone = put(&lib, e, r"T\others\DSC1.ARW", 10, 1);
        let live = put(&lib, e, r"T\_Rejects\DSC1.ARW", 10, 1);
        lib.relocate_photo(live, &at(r"T\_Rejects\DSC1.ARW"), Location::Rejects).unwrap();
        lib.set_photo_missing(gone, true).unwrap();
        lib.regroup_bursts(e).unwrap();
        (lib, e, gone, live)
    }

    #[test]
    fn the_older_row_is_kept_where_the_live_one_was() {
        let (lib, e, gone, live) = doubled();
        let burst = lib.photo(live).unwrap().burst;
        assert_eq!(lib.merge_photos(live, gone).unwrap(), gone);
        let p = lib.photo(gone).unwrap();
        assert_eq!((p.path, p.location, p.event), (at(r"T\_Rejects\DSC1.ARW"), Location::Rejects, e));
        assert!(burst.is_some() && p.burst == burst);
        assert!(lib.photo(live).is_err());
        assert_eq!(lib.photos(e).unwrap().len(), 1, "it isn't missing any more");
        assert!(!dirty(&lib, gone));
        sound(&lib);
    }

    #[test]
    fn the_live_rows_event_is_the_one_kept() {
        let (lib, _, gone, _) = doubled();
        let other = own(&lib, "U");
        let live = put(&lib, other, r"U\DSC1.ARW", 10, 1);
        assert_eq!(lib.merge_photos(gone, live).unwrap(), gone);
        assert_eq!(lib.photo(gone).unwrap().event, other);
    }

    #[test]
    fn the_analysed_row_goes_before_the_older_and_the_one_decided_by_hand_before_both() {
        let (lib, _, gone, live) = doubled();
        done(&lib, live, "{}");
        assert_eq!(lib.merge_photos(gone, live).unwrap(), live);

        let (lib, _, gone, live) = doubled();
        done(&lib, live, r#"{"a":1}"#);
        lib.decide(gone, Change::Stars(4), Source::User).unwrap();
        assert_eq!(lib.merge_photos(gone, live).unwrap(), gone);
        assert_eq!(lib.decision(gone).unwrap().stars, 4);
        assert_eq!(lib.engine_result(gone, "e1").unwrap(), Some(EngineResult::Done(r#"{"a":1}"#.into())), "taken over");
    }

    #[test]
    fn a_row_with_a_failed_analysis_takes_the_done_one() {
        let (lib, _, gone, live) = doubled();
        lib.decide(gone, Change::Stars(4), Source::User).unwrap();
        lib.save_engine_result(gone, "e1", &EngineResult::Failed("reading it".into()), None).unwrap();
        done(&lib, live, "{}");
        lib.merge_photos(gone, live).unwrap();
        assert_eq!(lib.engine_result(gone, "e1").unwrap(), Some(EngineResult::Done("{}".into())));
    }

    #[test]
    fn a_result_measured_at_another_eye_isnt_kept() {
        let (lib, _, gone, live) = doubled();
        done(&lib, gone, r#"{"at":"none"}"#);
        lib.decide(live, Change::Eye(Some((0.2, 0.3))), Source::Found).unwrap();
        // Neither by hand: the analysed row is kept, and takes the mark of the other.
        assert_eq!(lib.merge_photos(gone, live).unwrap(), gone);
        assert_eq!(lib.decision(gone).unwrap().eye, Some((0.2, 0.3)));
        assert_eq!(lib.engine_result(gone, "e1").unwrap(), None);
    }

    #[test]
    fn a_decision_not_by_hand_is_taken_only_by_an_untouched_row() {
        let (lib, _, gone, live) = doubled();
        lib.decide(live, Change::Verdict(Verdict::Reject), Source::Folder).unwrap();
        assert_eq!(lib.merge_photos(gone, live).unwrap(), gone);
        assert_eq!(lib.decision(gone).unwrap().verdict, Verdict::Reject);
        assert_eq!(lib.last_verdict_change(gone).unwrap().map(|c| c.1), Some(Source::Folder), "still the folder's");

        let (lib, _, gone, live) = doubled();
        lib.decide(gone, Change::Stars(2), Source::Found).unwrap();
        lib.decide(live, Change::Verdict(Verdict::Reject), Source::Folder).unwrap();
        lib.merge_photos(gone, live).unwrap();
        assert_eq!(lib.decision(gone).unwrap().stars, 2);
    }

    #[test]
    fn a_decision_by_hand_stands_and_stays_the_users_after_a_later_one_that_isnt() {
        let (lib, _, gone, live) = doubled();
        lib.decide(gone, Change::Stars(5), Source::User).unwrap();
        lib.conn.execute("UPDATE decision_log SET at = '2026-11-01T08:00:00+08:00'", []).unwrap();
        lib.decide(live, Change::Verdict(Verdict::Reject), Source::Folder).unwrap();
        lib.conn.execute("UPDATE decisions SET sidecar_dirty = 0", []).unwrap();
        assert_eq!(lib.merge_photos(gone, live).unwrap(), gone);
        let d = lib.decision(gone).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Keep, 5));
        assert!(lib.verdict_set_by_hand(gone).unwrap(), "Export lists it, and no folder move takes it back");
        assert!(dirty(&lib, gone), "the sidecar beside the live file didn't say it");
        let last: String =
            lib.conn.query_row("SELECT at FROM decision_log ORDER BY id DESC LIMIT 1", [], |r| r.get(0)).unwrap();
        assert_eq!(last, "2026-11-01T08:00:00+08:00", "decided when it was");
    }

    #[test]
    fn of_two_decisions_by_hand_the_later_stands_and_both_are_in_the_history() {
        // As instants: 10:00 at +08:00 is before 09:00 at +00:00.
        for (gone_at, live_at, stars) in [
            ("2026-11-01T10:00:00+08:00", "2026-11-01T09:00:00+00:00", 2),
            ("2026-11-01T09:00:00+00:00", "2026-11-01T10:00:00+08:00", 5),
        ] {
            let (lib, _, gone, live) = doubled();
            lib.decide(gone, Change::Stars(5), Source::User).unwrap();
            lib.decide(live, Change::Stars(2), Source::User).unwrap();
            for (p, at) in [(gone, gone_at), (live, live_at)] {
                lib.conn.execute("UPDATE decision_log SET at = ?1 WHERE photo_id = ?2", params![at, p.0]).unwrap();
            }
            // The engine naming the species later is no decision of the user's.
            lib.decide(gone, Change::Species(Some("Grey Heron".into())), Source::Engine).unwrap();
            assert_eq!(lib.merge_photos(gone, live).unwrap(), gone);
            assert_eq!(lib.decision(gone).unwrap().stars, stars);
            assert_eq!(number(&lib, "SELECT count(*) FROM decision_log WHERE field = 'stars'"), 2);
        }
    }

    #[test]
    fn a_sidecar_waiting_on_either_row_still_waits() {
        for waiting in [0, 1] {
            let (lib, _, gone, live) = doubled();
            let p = [gone, live][waiting];
            lib.conn.execute("UPDATE decisions SET sidecar_dirty = 1 WHERE photo_id = ?1", [p.0]).unwrap();
            let kept = lib.merge_photos(gone, live).unwrap();
            assert!(dirty(&lib, kept));
        }
    }

    /// Sets when the changes of a photo's `field` were made.
    fn logged(lib: &Library, photo: PhotoId, field: &str, hour: u32) {
        let sql = "UPDATE decision_log SET at = ?3 WHERE photo_id = ?1 AND field = ?2";
        let at = format!("2026-11-01T{hour:02}:00:00+00:00");
        assert!(lib.conn.execute(sql, params![photo.0, field, at]).unwrap() > 0);
    }

    #[test]
    fn an_eye_or_a_species_set_later_leaves_the_other_rows_keep_and_stars() {
        let (lib, _, gone, live) = doubled();
        lib.decide(gone, Change::Stars(5), Source::User).unwrap();
        lib.decide(gone, Change::Eye(Some((0.1, 0.1))), Source::User).unwrap();
        lib.decide(live, Change::Eye(Some((0.2, 0.3))), Source::User).unwrap();
        lib.decide(live, Change::Species(Some("Grey Heron".into())), Source::User).unwrap();
        for (p, field, hour) in
            [(gone, "verdict", 8), (gone, "stars", 8), (gone, "eye", 8), (live, "eye", 9), (live, "species", 9)]
        {
            logged(&lib, p, field, hour);
        }
        done(&lib, gone, "{}");
        assert_eq!(lib.merge_photos(gone, live).unwrap(), gone);
        let d = lib.decision(gone).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Keep, 5));
        assert_eq!((d.eye, d.species.as_deref()), (Some((0.2, 0.3)), Some("Grey Heron")));
        assert_eq!(lib.engine_result(gone, "e1").unwrap(), None, "measured at the eye that went");
        assert!(lib.verdict_set_by_hand(gone).unwrap());
    }

    #[test]
    fn what_was_set_last_on_the_row_that_doesnt_stand_is_kept() {
        let (lib, _, gone, live) = doubled();
        lib.decide(gone, Change::Stars(5), Source::User).unwrap();
        lib.decide(gone, Change::Eye(Some((0.1, 0.1))), Source::User).unwrap();
        lib.decide(gone, Change::Species(Some("Grey Heron".into())), Source::User).unwrap();
        lib.decide(live, Change::Verdict(Verdict::Reject), Source::User).unwrap();
        lib.decide(live, Change::Eye(Some((0.2, 0.3))), Source::User).unwrap();
        lib.decide(live, Change::Species(Some("Little Egret".into())), Source::Engine).unwrap();
        for (p, field, hour) in
            [(gone, "verdict", 8), (gone, "stars", 8), (gone, "eye", 8), (live, "verdict", 9), (live, "eye", 7)]
        {
            logged(&lib, p, field, hour);
        }
        lib.conn.execute("UPDATE decisions SET sidecar_dirty = 0", []).unwrap();
        assert_eq!(lib.merge_photos(gone, live).unwrap(), gone);
        let d = lib.decision(gone).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Reject, 0), "the later one");
        assert_eq!((d.eye, d.species.as_deref()), (Some((0.1, 0.1)), Some("Grey Heron")));
        assert!(dirty(&lib, gone), "the sidecar beside the live file doesn't say the species");

        // A mark taken off by hand later stays off.
        let (lib, _, gone, live) = doubled();
        lib.decide(gone, Change::Stars(5), Source::User).unwrap();
        lib.decide(gone, Change::Eye(Some((0.1, 0.1))), Source::User).unwrap();
        logged(&lib, gone, "eye", 8);
        lib.decide(live, Change::Eye(Some((0.2, 0.3))), Source::User).unwrap();
        lib.decide(live, Change::Eye(None), Source::User).unwrap();
        lib.merge_photos(gone, live).unwrap();
        let d = lib.decision(gone).unwrap();
        assert_eq!((d.stars, d.eye), (5, None));
    }

    #[test]
    fn a_hash_the_kept_row_lacks_is_taken() {
        let (lib, _, gone, live) = doubled();
        lib.conn.execute("UPDATE photos SET xxh64 = '00000000000000ab' WHERE id = ?1", [live.0]).unwrap();
        lib.merge_photos(gone, live).unwrap();
        assert_eq!(lib.photo(gone).unwrap().xxh64, 0xab);
    }

    #[test]
    fn photos_both_there_or_both_missing_are_not_merged() {
        let (lib, _, gone, live) = doubled();
        lib.set_photo_missing(live, true).unwrap();
        assert!(lib.merge_photos(gone, live).is_err());
        lib.set_photo_missing(live, false).unwrap();
        lib.set_photo_missing(gone, false).unwrap();
        assert!(lib.merge_photos(gone, live).is_err());
        assert!(lib.merge_photos(gone, gone).is_err() && lib.merge_photos(gone, PhotoId(999)).is_err());
        assert_eq!(number(&lib, "SELECT count(*) FROM photos"), 2);
    }

    /// The columns of every table that hold the id of a `what` ("photo" or "video"), read from the
    /// schema itself: by reference, or by name for those without one.
    fn id_columns(lib: &Library, what: &str) -> Vec<(String, String)> {
        let mut stmt = lib
            .conn
            .prepare(
                "SELECT DISTINCT m.name, c.name FROM sqlite_master m JOIN pragma_table_info(m.name) c
                 LEFT JOIN pragma_foreign_key_list(m.name) f ON f.\"from\" = c.name
                 WHERE m.type = 'table' AND (f.\"table\" = ?1 || 's' OR c.name LIKE '%' || ?1 || '%'
                                             OR (?1 = 'photo' AND c.name LIKE '%pin'))
                 ORDER BY 1, 2",
            )
            .unwrap();
        stmt.query_map([what], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }

    fn naming(lib: &Library, columns: &[(String, String)], id: i64) -> Vec<String> {
        let named = |(t, c): &&(String, String)| number(lib, &format!("SELECT count(*) FROM {t} WHERE {c} = {id}")) > 0;
        columns.iter().filter(named).map(|(t, c)| format!("{t}.{c}")).collect()
    }

    /// A table added later that names photos fails here until the merge handles it.
    #[test]
    fn no_table_names_the_photo_that_went() {
        let (lib, e, gone, live) = doubled();
        let third = put(&lib, e, r"T\DSC9.ARW", 9, 9);
        lib.decide(live, Change::Verdict(Verdict::Reject), Source::Folder).unwrap();
        done(&lib, gone, "{}");
        done(&lib, live, "{}");
        lib.save_scene_vector(live, "m", &[1, 2], None).unwrap();
        let (l, t, e) = (live.0, third.0, e.0);
        lib.conn
            .execute_batch(&format!(
                "INSERT INTO scene_moves (photo_id, target_photo, made, at)
                     VALUES ({l}, NULL, 1, 'x'), ({t}, {l}, NULL, 'x');
                 INSERT INTO moves (batch, photo_id, from_path, to_path, role, status, at)
                     VALUES (1, {l}, 'a', 'b', 'photo', 'done', 'x');
                 INSERT INTO dng_files (path, photo_id, found_at) VALUES ('d.dng', {l}, 'x');
                 INSERT INTO unreadable (photo_id, reason, app) VALUES ({l}, 'x', 'x');
                 INSERT INTO photo_exports (photo_id, first_at, last_at, program) VALUES ({l}, 'x', 'y', 'Editor');
                 INSERT INTO checkpoints (event_id, step, photo_id, filter, zoom, compare_pin, updated_at)
                     VALUES ({e}, 'cull', {l}, 'all', 'fit', {l}, 'x');"
            ))
            .unwrap();
        let columns = id_columns(&lib, "photo");
        let all: Vec<String> = columns.iter().map(|(t, c)| format!("{t}.{c}")).collect();
        assert!(all.len() >= 11, "{all:?}");
        assert!(crate::root::PHOTO_TABLES.iter().all(|t| all.contains(&format!("{t}.photo_id"))), "{all:?}");
        assert_eq!(naming(&lib, &columns, live.0), all, "every one of them names the photo that goes");

        assert_eq!(lib.merge_photos(gone, live).unwrap(), gone);
        assert_eq!(naming(&lib, &columns, live.0), Vec::<String>::new());
        assert_eq!(naming(&lib, &columns, gone.0), all, "and the one kept after");
        sound(&lib);
    }

    // A photo or a clip now in another event.

    #[test]
    fn a_photo_moves_to_another_event_with_everything_it_has() {
        let lib = Library::open_in_memory().unwrap();
        let (e, f) = (own(&lib, "T"), own(&lib, "U"));
        let p = put(&lib, e, r"T\DSC1.ARW", 10, 1);
        lib.decide(p, Change::Stars(4), Source::User).unwrap();
        done(&lib, p, "{}");
        lib.regroup_bursts(e).unwrap();
        lib.set_photo_missing(p, true).unwrap();
        let to = at(r"U\_Rejects\DSC1.ARW");
        lib.move_photo_here(p, f, &to, Location::Rejects).unwrap();
        let now = lib.photos(f).unwrap().remove(0);
        assert_eq!((now.id, now.path, now.location, now.burst), (p, to, Location::Rejects, None));
        assert_eq!(lib.decision(p).unwrap().stars, 4);
        assert!(lib.engine_result(p, "e1").unwrap().is_some());
        assert!(lib.photos(e).unwrap().is_empty());
        assert!(lib.move_photo_here(PhotoId(999), f, &at("x"), Location::Event).is_err());
    }

    #[test]
    fn a_scene_the_user_made_stays_one_and_apart_from_the_new_events() {
        let lib = Library::open_in_memory().unwrap();
        let (e, f) = (own(&lib, "T"), own(&lib, "U"));
        let [a, b, c] = [1, 2, 3].map(|n| put(&lib, e, &format!(r"T\DSC{n}.ARW"), n, 60_000 * n as i64));
        let theirs = put(&lib, f, r"U\DSC9.ARW", 9, 9);
        lib.move_to_scene(&[a, b], None).unwrap();
        // Two scenes are never made by hand in one instant.
        std::thread::sleep(std::time::Duration::from_millis(5));
        lib.move_to_scene(&[c], None).unwrap();
        lib.move_to_scene(&[theirs], None).unwrap();
        for (p, n) in [(a, 1), (c, 3), (b, 2)] {
            lib.move_photo_here(p, f, &at(&format!(r"U\DSC{n}.ARW")), Location::Event).unwrap();
        }
        let scenes = lib.scene_moves(f).unwrap();
        assert_eq!(scenes.len(), 4);
        assert_eq!(scenes[&a], scenes[&b], "one scene, moved photo by photo");
        assert_eq!(scenes.values().map(|s| format!("{s:?}")).collect::<HashSet<_>>().len(), 3, "{scenes:?}");
    }

    #[test]
    fn a_photo_whose_path_is_anothers_is_missing_beside_it_and_a_chain_is_all_or_nothing() {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, "T");
        let a = put(&lib, e, r"T\a\DSC1.ARW", 10, 1);
        let b = put(&lib, e, r"T\b\DSC1.ARW", 20, 2);
        let before = all_paths(&lib);
        let chain = |fail: bool| {
            lib.in_one(|| {
                lib.displace_photo(a)?;
                lib.relocate_photo(b, &at(r"T\a\DSC1.ARW"), Location::Rejects)?;
                lib.decide(b, Change::Verdict(Verdict::Reject), Source::Folder)?;
                if fail { bail!("stopped on the way") } else { Ok(()) }
            })
        };
        assert!(chain(true).is_err());
        assert_eq!((all_paths(&lib), lib.photos(e).unwrap().len()), (before, 2), "as it was");
        assert_eq!(lib.decision(b).unwrap().verdict, Verdict::Undecided);
        chain(false).unwrap();
        assert_eq!(lib.photo(b).unwrap().path, at(r"T\a\DSC1.ARW"));
        assert_eq!(lib.photo(a).unwrap().path, at(&format!(r"T\a\.replaced-{}\DSC1.ARW", a.0)));
        assert_eq!(lib.photos(e).unwrap().iter().map(|p| p.id).collect::<Vec<_>>(), [b], "the other is missing");
        assert_eq!(lib.decision(b).unwrap().verdict, Verdict::Reject);
        assert!(lib.displace_photo(PhotoId(999)).is_err());
    }

    #[test]
    fn a_clip_moves_to_another_event_with_its_decision() {
        let lib = Library::open_in_memory().unwrap();
        let (e, f) = (own(&lib, "T"), own(&lib, "U"));
        let v = clip(&lib, e, r"T\C1.MP4", 10, 1);
        lib.decide_video(v, VideoChange::Stars(3), Source::User).unwrap();
        lib.set_video_missing(v, true).unwrap();
        lib.move_video_here(v, f, &at(r"U\C1.MP4"), Location::Event, Some(&at(r"U\P.MP4")), None).unwrap();
        let now = lib.shown_videos(f).unwrap().remove(0);
        assert_eq!((now.id, now.path, now.proxy), (v, at(r"U\C1.MP4"), Some(at(r"U\P.MP4"))));
        assert_eq!(lib.video_decision(v).unwrap().stars, 3);
        assert!(lib.move_video_here(VideoId(999), f, &at("x"), Location::Event, None, None).is_err());
    }

    // Relinking an event.

    /// An event with a row in each column of paths, an event inside its folder, and one whose folder's
    /// name only starts alike.
    fn full() -> (Library, EventId, EventId, PhotoId) {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, "T");
        let inside = found(&lib, r"T\Sub");
        let p = put(&lib, e, r"T\camera\DSC1.ARW", 10, 1);
        put(&lib, inside, r"T\Sub\DSC5.ARW", 50, 5);
        let other = own(&lib, "T2");
        put(&lib, other, r"T2\DSC7.ARW", 70, 7);
        let v = clip(&lib, e, r"T\camera\Video\C1.MP4", 30, 3);
        let path = |rest: &str| at(rest).display().to_string();
        lib.conn
            .execute_batch(&format!(
                "UPDATE videos SET thumb_path = '{thumb}';
                 INSERT INTO moves (batch, photo_id, from_path, to_path, role, status, at)
                     VALUES (1, {p}, '{from}', '{to}', 'photo', 'done', 'x');
                 INSERT INTO video_moves (batch, video_id, from_path, to_path, role, status, at)
                     VALUES (1, {v}, '{from}', '{to}', 'clip', 'done', 'x');
                 INSERT INTO dng_files (path, photo_id, found_at) VALUES ('{dng}', {p}, 'x');",
                thumb = path(r"T\THMBNL\C1.JPG"),
                from = path(r"T\a"),
                to = path(r"T\_Rejects\a"),
                dng = path(r"T\DxO\DSC1.dng"),
                p = p.0,
                v = v.0,
            ))
            .unwrap();
        (lib, e, inside, p)
    }

    #[test]
    fn every_path_of_the_event_follows_and_an_undo_gives_each_back() {
        let (lib, e, inside, p) = full();
        lib.decide(p, Change::Stars(4), Source::User).unwrap();
        lib.set_event_missing(e, true).unwrap();
        lib.offer_relink(e, &at("Elsewhere"), 1, 2).unwrap();
        let before = all_paths(&lib);
        let columns: HashSet<&str> = before.iter().map(|b| b.0.as_str()).collect();
        assert_eq!(columns.len(), PATH_COLUMNS.len(), "a row in each");

        let id = lib.relink_event(e, &at(r"2026\Tanzania\"), true, 9, 10).unwrap();
        let after = all_paths(&lib);
        let (old, new) = (at("T").display().to_string(), at(r"2026\Tanzania").display().to_string());
        for (b, a) in before.iter().zip(&after) {
            let expected = match b.2.strip_prefix(&old) {
                Some(rest) if rest.is_empty() || rest.starts_with('\\') => format!("{new}{rest}"),
                _ => b.2.clone(),
            };
            assert_eq!(a.2, expected, "{}", b.0);
        }
        assert_eq!(lib.event(inside).unwrap().folder, at(r"2026\Tanzania\Sub"), "an event inside follows");
        assert_eq!(lib.event(e).unwrap().missing_at, None);
        assert!(lib.relink_offers().unwrap().is_empty());
        let r = lib.relink(id).unwrap();
        assert_eq!((r.from, r.to), (at("T"), at(r"2026\Tanzania")));
        assert_eq!((r.status, r.automatic, r.matched, r.total), (RelinkStatus::Done, true, 9, 10));
        assert_eq!(r.inside, [inside]);
        assert!(!lib.relink_refused(e, &at(r"2026\Tanzania")).unwrap());

        lib.undo_relink(id).unwrap();
        assert_eq!(all_paths(&lib), before);
        assert_eq!(lib.decision(p).unwrap().stars, 4);
        assert_eq!(lib.relink(id).unwrap().status, RelinkStatus::Undone);
        assert!(lib.relink_refused(e, &at(r"2026\TANZANIA")).unwrap(), "remembered, in any case");
        assert!(lib.undo_relink(id).is_err(), "once");
    }

    #[test]
    fn a_path_written_in_another_case_follows() {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, "Tanzania");
        let p = put(&lib, e, r"TANZANIA\camera\DSC1.ARW", 10, 1);
        lib.relink_event(e, &at("T2"), false, 1, 1).unwrap();
        assert_eq!(lib.photo(p).unwrap().path, at(r"T2\camera\DSC1.ARW"));
    }

    #[test]
    fn an_undo_leaves_the_events_that_were_in_the_new_folder() {
        let lib = Library::open_in_memory().unwrap();
        // The event moves up into the folder that held it, beside another event.
        let e = own(&lib, r"2026\T");
        let deep = put(&lib, e, r"2026\T\T\DSC1.ARW", 11, 2);
        let p = put(&lib, e, r"2026\T\DSC1.ARW", 10, 1);
        let other = own(&lib, r"2026\Coast");
        let q = put(&lib, other, r"2026\Coast\DSC2.ARW", 20, 2);
        let before = all_paths(&lib);
        let id = lib.relink_event(e, &at("2026"), false, 1, 1).unwrap();
        assert_eq!(lib.photo(p).unwrap().path, at(r"2026\DSC1.ARW"));
        assert_eq!(lib.photo(deep).unwrap().path, at(r"2026\T\DSC1.ARW"), "a path another row had until it moved");
        assert_eq!(lib.photo(q).unwrap().path, at(r"2026\Coast\DSC2.ARW"));
        lib.undo_relink(id).unwrap();
        assert_eq!(all_paths(&lib), before);
    }

    #[test]
    fn an_undo_is_refused_once_the_event_moved_again_or_its_old_folder_is_taken() {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, "A");
        put(&lib, e, r"A\DSC1.ARW", 10, 1);
        let first = lib.relink_event(e, &at("B"), true, 1, 1).unwrap();
        let second = lib.relink_event(e, &at("C"), true, 1, 1).unwrap();
        assert!(lib.undo_relink(first).is_err());
        assert_eq!(lib.event(e).unwrap().folder, at("C"));
        lib.undo_relink(second).unwrap();
        own(&lib, "a");
        assert!(lib.undo_relink(first).is_err());
        assert_eq!((lib.event(e).unwrap().folder, lib.relink(first).unwrap().status), (at("B"), RelinkStatus::Done));
    }

    #[test]
    fn an_undo_takes_in_the_event_found_in_the_old_folder_unless_the_user_decided_in_it() {
        for by_hand in [false, true] {
            let (lib, e, inside, p) = full();
            lib.decide(p, Change::Stars(4), Source::User).unwrap();
            let id = lib.relink_event(e, &at("N"), true, 9, 10).unwrap();
            // The old folder was only away: it was found as an event, and so was the one in it.
            let (f, g) = (found(&lib, "t"), found(&lib, r"t\sub"));
            let again = put(&lib, f, r"t\camera\DSC1.ARW", 10, 1);
            let new = put(&lib, f, r"t\DSC8.ARW", 80, 8);
            let below = put(&lib, g, r"t\sub\DSC5.ARW", 50, 5);
            if by_hand {
                lib.decide(below, Change::Stars(1), Source::User).unwrap();
                let before = all_paths(&lib);
                assert!(lib.undo_relink(id).unwrap_err().to_string().contains("another event's folder"));
                assert_eq!((all_paths(&lib), lib.relink(id).unwrap().status), (before, RelinkStatus::Done));
                continue;
            }
            lib.undo_relink(id).unwrap();
            assert!(lib.event(f).is_err() && lib.event(g).is_err());
            assert!(lib.photo(again).is_err() && lib.photo(below).is_err(), "each is one with the row it was");
            assert_eq!((lib.event(e).unwrap().folder, lib.event(inside).unwrap().folder), (at("T"), at(r"T\Sub")));
            assert_eq!(lib.photo(p).unwrap().path, at(r"t\camera\DSC1.ARW"));
            assert_eq!((lib.photo(new).unwrap().event, lib.decision(p).unwrap().stars), (e, 4));
            assert_eq!(lib.photos(inside).unwrap().len(), 1);
            assert!(lib.photos(e).unwrap().iter().all(|p| p.burst.is_some()));
            assert_eq!(lib.relink(id).unwrap().status, RelinkStatus::Undone);
            assert!(lib.relink_refused(e, &at("N")).unwrap());
            sound(&lib);
        }
    }

    #[test]
    fn another_photo_at_the_same_place_of_the_folder_found_again_keeps_its_own_decision() {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, "T");
        let f = found(&lib, "N");
        let ours = put(&lib, e, r"T\DSC1.ARW", 10, 1);
        let theirs = put(&lib, f, r"N\DSC1.ARW", 20, 2);
        lib.decide(ours, Change::Stars(5), Source::User).unwrap();
        let (our_clip, their_clip) = (clip(&lib, e, r"T\C1.MP4", 40, 4), clip(&lib, f, r"N\C1.MP4", 41, 5));
        lib.decide_video(our_clip, VideoChange::Stars(3), Source::User).unwrap();
        lib.relink_event(e, &at("N"), false, 1, 1).unwrap();
        assert_eq!(lib.photos(e).unwrap().iter().map(|p| p.id).collect::<Vec<_>>(), [theirs]);
        assert_eq!((lib.decision(theirs).unwrap().stars, lib.decision(ours).unwrap().stars), (0, 5));
        assert_eq!(lib.photo(ours).unwrap().path, at(&format!(r"N\.replaced-{}\DSC1.ARW", ours.0)));
        assert_eq!(lib.shown_videos(e).unwrap().iter().map(|v| v.id).collect::<Vec<_>>(), [their_clip]);
        assert_eq!([their_clip, our_clip].map(|c| lib.video_decision(c).unwrap().stars), [0, 3]);
        sound(&lib);
    }

    #[test]
    fn a_folder_found_again_joins_the_event_photo_by_photo() {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, "T");
        let same = put(&lib, e, r"T\camera\DSC1.ARW", 10, 1);
        let moved = put(&lib, e, r"T\others\DSC2.ARW", 20, 2);
        let gone = put(&lib, e, r"T\DSC3.ARW", 30, 3);
        let v = clip(&lib, e, r"T\Video\C1.MP4", 40, 4);
        lib.decide(same, Change::Stars(5), Source::User).unwrap();
        lib.decide_video(v, VideoChange::Stars(3), Source::User).unwrap();
        done(&lib, moved, "{}");
        lib.move_to_scene(&[same], None).unwrap();
        lib.regroup_bursts(e).unwrap();
        lib.set_event_missing(e, true).unwrap();

        // The new folder, found before the move was seen: a subfolder renamed too, and photos never seen.
        let f = found(&lib, "T-new");
        let f_same = put(&lib, f, r"T-new\Camera\DSC1.ARW", 10, 1);
        let f_moved = put(&lib, f, r"T-new\_Rejects\DSC2.ARW", 20, 2);
        lib.relocate_photo(f_moved, &at(r"T-new\_Rejects\DSC2.ARW"), Location::Rejects).unwrap();
        let extra = put(&lib, f, r"T-new\DSC9.ARW", 90, 86_400_000 * 9);
        let f_clip = clip(&lib, f, r"T-new\Video\C1.MP4", 40, 4);
        let f_extra = clip(&lib, f, r"T-new\Video\C2.MP4", 41, 5);
        lib.decide(extra, Change::Stars(2), Source::User).unwrap();
        lib.move_to_scene(&[extra], None).unwrap();
        lib.regroup_bursts(f).unwrap();
        lib.save_open_tabs(&OpenTabs { events: vec![f], active: Some(f) }).unwrap();
        // The same DNG, known under both folders.
        for (path, photo) in [(at(r"T\DSC1.dng"), same), (at(r"T-new\DSC1.dng"), f_same)] {
            lib.conn
                .execute(
                    "INSERT INTO dng_files (path, photo_id, found_at) VALUES (?1, ?2, 'x')",
                    params![path.to_str(), photo.0],
                )
                .unwrap();
        }

        lib.relink_event(e, &at("T-new"), true, 3, 4).unwrap();
        assert!(lib.event(f).is_err());
        assert_eq!(lib.event(e).unwrap().name, "T", "its name is not touched here");
        let photos = lib.photos(e).unwrap();
        assert!(photos.iter().all(|p| p.burst.is_some()), "in bursts again");
        let paths: HashMap<PhotoId, PathBuf> = photos.into_iter().map(|p| (p.id, p.path)).collect();
        let expected = HashMap::from([
            (same, at(r"T-new\Camera\DSC1.ARW")),
            (moved, at(r"T-new\_Rejects\DSC2.ARW")),
            (gone, at(r"T-new\DSC3.ARW")),
            (extra, at(r"T-new\DSC9.ARW")),
        ]);
        assert_eq!(paths, expected);
        assert_eq!(lib.photo(moved).unwrap().location, Location::Rejects);
        assert_eq!((lib.decision(same).unwrap().stars, lib.decision(extra).unwrap().stars), (5, 2));
        assert!(lib.engine_result(moved, "e1").unwrap().is_some());
        assert_eq!(lib.event(e).unwrap().last_day, NaiveDate::from_ymd_opt(1970, 1, 9).unwrap(), "its days follow");
        let scenes = lib.scene_moves(e).unwrap();
        assert_ne!(scenes[&same], scenes[&extra], "two scenes the user made stay two");
        let clips = lib.videos(e).unwrap();
        assert_eq!(clips.iter().map(|c| c.id).collect::<Vec<_>>(), [v, f_extra]);
        assert_eq!(clips[0].path, at(r"T-new\Video\C1.MP4"));
        assert_eq!(lib.video_decision(v).unwrap().stars, 3);
        assert!(lib.video(f_clip).is_err());
        assert_eq!(lib.open_tabs().unwrap(), OpenTabs { events: vec![e], active: Some(e) });
        assert_eq!(number(&lib, "SELECT count(*) FROM dng_files"), 1);
        sound(&lib);
    }

    #[test]
    fn a_photo_decided_by_hand_in_both_folders_keeps_the_later_decision() {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, "T");
        let f = found(&lib, "N");
        let ours = put(&lib, e, r"T\DSC1.ARW", 10, 1);
        let theirs = put(&lib, f, r"N\DSC1.ARW", 10, 1);
        lib.decide(ours, Change::Stars(5), Source::User).unwrap();
        lib.decide(theirs, Change::Verdict(Verdict::Reject), Source::User).unwrap();
        let earlier = "UPDATE decision_log SET at = '2026-01-01T00:00:00+00:00' WHERE photo_id = ?1";
        lib.conn.execute(earlier, [ours.0]).unwrap();
        lib.relink_event(e, &at("N"), false, 1, 1).unwrap();
        assert_eq!(lib.photos(e).unwrap().len(), 1);
        assert_eq!(lib.decision(ours).unwrap().verdict, Verdict::Reject);
        assert_eq!(number(&lib, "SELECT count(*) FROM decision_log WHERE field = 'stars' AND after = '5'"), 1);
    }

    #[test]
    fn a_clip_twice_keeps_the_decision_by_hand_and_the_files_beside_it() {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, "T");
        let old = clip(&lib, e, r"T\C1.MP4", 40, 4);
        let f = found(&lib, "N");
        let new = clip(&lib, f, r"N\C1.MP4", 40, 4);
        lib.conn
            .execute("UPDATE videos SET proxy_path = NULL, xxh64 = '0000000000000000' WHERE id = ?1", [new.0])
            .unwrap();
        lib.decide_video(old, VideoChange::Stars(1), Source::Found).unwrap();
        lib.decide_video(new, VideoChange::Stars(4), Source::User).unwrap();
        lib.conn
            .execute(
                "INSERT INTO video_moves (batch, video_id, from_path, to_path, role, status, at)
                 VALUES (1, ?1, 'a', 'b', 'clip', 'done', 'x')",
                [old.0],
            )
            .unwrap();
        let columns = id_columns(&lib, "video");
        assert!(columns.len() >= 3);
        assert_eq!(naming(&lib, &columns, old.0).len(), columns.len(), "every table that names clips names it");
        lib.relink_event(e, &at("N"), false, 1, 1).unwrap();
        assert_eq!(naming(&lib, &columns, old.0), Vec::<String>::new());
        let now = lib.videos(e).unwrap().remove(0);
        assert_eq!((now.id, now.xxh64, lib.video_decision(new).unwrap().stars), (new, 7, 4));
        assert_eq!((now.proxy, now.sidecar), (Some(at(r"N\C1.proxy.MP4")), Some(at(r"N\C1.XML"))));
        let logged = number(&lib, &format!("SELECT count(*) FROM video_log WHERE video_id = {}", new.0));
        assert_eq!(logged, 4, "both histories");
        sound(&lib);
    }

    #[test]
    fn photos_that_can_be_two_files_are_not_made_one() {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, "T");
        let f = found(&lib, "N");
        // Two that fit, another time, and no time at all.
        put(&lib, e, r"T\a\DSC1.ARW", 10, 1);
        put(&lib, f, r"N\1\DSC1.ARW", 10, 1);
        put(&lib, f, r"N\2\DSC1.ARW", 10, 1);
        put(&lib, e, r"T\a\DSC2.ARW", 20, 2);
        put(&lib, f, r"N\b\DSC2.ARW", 20, 3);
        for p in [put(&lib, e, r"T\a\DSC3.ARW", 30, 0), put(&lib, f, r"N\b\DSC3.ARW", 30, 0)] {
            lib.conn.execute("UPDATE photos SET captured_ms = NULL WHERE id = ?1", [p.0]).unwrap();
        }
        lib.relink_event(e, &at("N"), false, 1, 1).unwrap();
        assert_eq!(lib.photos(e).unwrap().len(), 7);
    }

    #[test]
    fn an_event_inside_joins_its_own_folder_found_again() {
        let (lib, e, inside, _) = full();
        let f = found(&lib, "N");
        let g = found(&lib, r"N\sub");
        let again = put(&lib, g, r"N\sub\DSC5.ARW", 50, 5);
        lib.relink_event(e, &at("N"), true, 1, 1).unwrap();
        assert!(lib.event(f).is_err() && lib.event(g).is_err() && lib.photo(again).is_err());
        assert_eq!(lib.photos(inside).unwrap().len(), 1);
        assert_eq!(lib.event(inside).unwrap().folder, at(r"N\Sub"));
        sound(&lib);
    }

    #[test]
    fn what_the_found_event_has_stays_where_it_was_found() {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, r"2026\T");
        let p = put(&lib, e, r"2026\T\DSC1.ARW", 10, 1);
        // The folder that held the event's has a photo of its own under that folder's name.
        let f = found(&lib, "2026");
        let q = put(&lib, f, r"2026\T\DSC2.ARW", 20, 2);
        lib.relink_event(e, &at("2026"), false, 1, 1).unwrap();
        assert_eq!(lib.photo(q).unwrap().path, at(r"2026\T\DSC2.ARW"));
        assert_eq!(lib.photo(p).unwrap().path, at(r"2026\DSC1.ARW"));
        assert_eq!(lib.photos(e).unwrap().len(), 2);
    }

    #[test]
    fn a_relink_that_cant_be_made_changes_nothing() {
        let (lib, e, _, _) = full();
        assert!(lib.relink_event(e, &at("t2"), false, 1, 1).is_err(), "an event of the app's is there");
        assert!(lib.relink_event(e, &at("t"), false, 1, 1).is_err(), "where it is already");
        assert!(lib.relink_event(e, &at(r"T\camera"), false, 1, 1).is_err(), "inside its own folder");
        // A path another event's photo has: what was written before it is taken back.
        let f = found(&lib, "Z");
        put(&lib, f, r"N\camera\DSC1.ARW", 1, 1);
        let g = found(&lib, "N");
        put(&lib, g, r"N\DSC8.ARW", 8, 8);
        let before = all_paths(&lib);
        assert!(lib.relink_event(e, &at("N"), false, 1, 1).is_err());
        assert_eq!(all_paths(&lib), before);
        assert_eq!(number(&lib, "SELECT count(*) FROM relinks"), 0);
        assert_eq!(lib.photos(g).unwrap().len(), 1);
    }

    // Suggestions.

    #[test]
    fn an_event_has_one_offer_and_a_refused_folder_is_remembered() {
        let lib = Library::open_in_memory().unwrap();
        let (e, f) = (own(&lib, "T"), own(&lib, "U"));
        let first = lib.offer_relink(e, &at("A"), 5, 10).unwrap();
        assert_eq!(lib.offer_relink(e, &at("a"), 6, 10).unwrap(), first, "the same folder again: the same offer");
        assert_eq!(lib.relink(first).unwrap().matched, 6);
        let others = lib.offer_relink(f, &at("B"), 8, 10).unwrap();
        let second = lib.offer_relink(e, &at("B"), 7, 10).unwrap();
        let waiting: Vec<_> = lib.relink_offers().unwrap().iter().map(|o| (o.id, o.event)).collect();
        assert_eq!(waiting, [(others, f), (second, e)]);
        assert!(lib.refuse_relink(first).is_err(), "replaced since");
        lib.refuse_relink(second).unwrap();
        assert!(lib.refuse_relink(second).is_err() && lib.undo_relink(second).is_err());
        assert!(lib.relink_refused(e, &at(r"b\")).unwrap());
        assert!(!lib.relink_refused(e, &at("A")).unwrap() && !lib.relink_refused(f, &at("B")).unwrap());

        // The last offer replaced: its id isn't given to the next.
        let third = lib.offer_relink(e, &at("C"), 7, 10).unwrap();
        assert!(lib.offer_relink(e, &at("D"), 7, 10).unwrap() > third);
        // Once an event is there, the folder is on offer to no other.
        lib.relink_event(e, &at("B"), false, 7, 10).unwrap();
        assert!(lib.relink_offers().unwrap().is_empty());
    }

    #[test]
    fn a_withdrawn_offer_isnt_a_refusal() {
        let lib = Library::open_in_memory().unwrap();
        let (e, other) = (own(&lib, "Bay"), own(&lib, "Bali"));
        lib.offer_relink(e, &at("Bay 2"), 1, 2).unwrap();
        let kept = lib.offer_relink(other, &at("Bali 2"), 1, 2).unwrap();
        lib.withdraw_offers(e).unwrap();
        assert_eq!(lib.relink_offers().unwrap().iter().map(|o| o.id).collect::<Vec<_>>(), [kept]);
        assert!(!lib.relink_refused(e, &at("Bay 2")).unwrap());
    }

    #[test]
    fn events_with_files_and_with_an_unsettled_move_are_told() {
        let lib = Library::open_in_memory().unwrap();
        let (a, b, none) = (own(&lib, "A"), own(&lib, "B"), own(&lib, "C"));
        let photo = put(&lib, a, r"A\1.ARW", 1, 1);
        let video = clip(&lib, b, r"B\1.MP4", 1, 1);
        assert_eq!([a, b, none].map(|e| lib.has_files(e).unwrap()), [true, true, false]);
        assert!(lib.events_being_moved().unwrap().is_empty());
        let (from, to) = (at(r"A\1.ARW"), at(r"A\_Rejects\1.ARW"));
        lib.plan_moves(photo, &[crate::moves::FileMove { role: "photo", from: from.clone(), to: to.clone() }]).unwrap();
        assert_eq!(lib.events_being_moved().unwrap(), HashSet::from([a]));
        lib.plan_video_moves(video, &[crate::video_moves::VideoFileMove { role: "clip", from, to }]).unwrap();
        assert_eq!(lib.events_being_moved().unwrap(), HashSet::from([a, b]));
    }

    #[test]
    fn only_failures_to_read_the_file_are_forgotten() {
        let lib = Library::open_in_memory().unwrap();
        let (a, b) = (own(&lib, "A"), own(&lib, "B"));
        let ids = [1, 2, 3].map(|n| put(&lib, a, &format!(r"A\{n}.ARW"), n, 1));
        let other = put(&lib, b, r"B\1.ARW", 1, 1);
        let failed = |id, why: &str| lib.save_engine_result(id, "e1", &EngineResult::Failed(why.into()), None).unwrap();
        failed(ids[0], "reading A: not found");
        failed(ids[1], "not a raw");
        done(&lib, ids[2], "{}");
        failed(other, "reading B: not found");
        assert_eq!(lib.forget_failed_reads(a).unwrap(), 1);
        assert_eq!(ids.map(|id| lib.engine_result(id, "e1").unwrap().is_some()), [false, true, true]);
        assert!(lib.engine_result(other, "e1").unwrap().is_some());
    }

    #[test]
    fn the_relinks_follow_a_new_library_folder() {
        let lib = Library::open_in_memory().unwrap();
        lib.follow_root(Path::new(LIB)).unwrap();
        let (e, f) = (own(&lib, "T"), own(&lib, "U"));
        put(&lib, e, r"T\DSC1.ARW", 10, 1);
        let id = lib.relink_event(e, &at("T2"), true, 1, 1).unwrap();
        lib.refuse_relink(lib.offer_relink(f, &at("A"), 5, 10).unwrap()).unwrap();
        lib.follow_root(Path::new(r"D:\photos")).unwrap();
        assert!(lib.relink_refused(f, Path::new(r"D:\photos\A")).unwrap());
        lib.undo_relink(id).unwrap();
        assert_eq!(lib.event(e).unwrap().folder, Path::new(r"D:\photos\T"));
    }

    #[test]
    fn a_version_20_catalog_gains_the_relinks_and_keeps_its_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        {
            let conn = Connection::open(&path).unwrap();
            for sql in &schema::MIGRATIONS[..20] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 20).unwrap();
            conn.execute_batch(
                "INSERT INTO events (name, folder, first_day, last_day, created_at)
                     VALUES ('Tanzania', 'D:\\t', '2026-02-19', '2026-02-24', 'x');
                 INSERT INTO photos (event_id, path, original_name, size, xxh64)
                     VALUES (1, 'D:\\t\\a.ARW', 'a.ARW', 12, '0');
                 INSERT INTO decisions (photo_id, verdict, stars, updated_at) VALUES (1, 'keep', 4, 'x');",
            )
            .unwrap();
        }
        let lib = Library::open(&path).unwrap();
        assert_eq!(lib.catalog_version().unwrap() as usize, schema::schema_version());
        assert_eq!((lib.events().unwrap().len(), lib.decision(PhotoId(1)).unwrap().stars), (1, 4));
        assert_eq!(lib.photos_of_sizes(&HashSet::from([12])).unwrap().len(), 1);
        let indexes = "SELECT count(*) FROM sqlite_master WHERE type = 'index'
                       AND name IN ('relinks_by_event', 'photos_by_size', 'moves_by_photo')";
        assert_eq!(number(&lib, indexes), 3);
        let id = lib.offer_relink(EventId(1), Path::new(r"D:\u"), 1, 1).unwrap();
        assert_eq!(lib.relink(id).unwrap().status, RelinkStatus::Offered);
        assert!(lib.conn.execute("UPDATE relinks SET status = 'other'", []).is_err(), "checked");
    }

    #[test]
    fn a_photo_whose_file_grew_takes_what_it_says_now_and_is_analysed_again_unless_it_was() {
        let lib = Library::open_in_memory().unwrap();
        let e = own(&lib, "Tanzania");
        let (half, seen) = (put(&lib, e, r"Tanzania\a.ARW", 10, 1_000), put(&lib, e, r"Tanzania\b.ARW", 10, 2_000));
        lib.save_engine_result(half, "e1", &EngineResult::Failed("cut short".into()), None).unwrap();
        done(&lib, seen, "{}");
        lib.decide(half, Change::Stars(4), Source::User).unwrap();
        let mut now = NewPhoto::new(e, at(r"Tanzania\a.ARW"), "a.ARW", 99, 0);
        now.captured_ms = Some(5_000);
        now.camera = Some("ILCE-1".into());
        lib.photo_changed(half, &now, true).unwrap();
        lib.photo_changed(seen, &now, false).unwrap();
        let p = lib.known_photo(half).unwrap().unwrap();
        assert_eq!((p.size, p.captured_ms, p.camera.as_deref()), (99, Some(5_000), Some("ILCE-1")));
        assert_eq!((lib.engine_result(half, "e1").unwrap(), lib.decision(half).unwrap().stars), (None, 4));
        let p = lib.known_photo(seen).unwrap().unwrap();
        assert_eq!((p.size, p.captured_ms, p.camera.as_deref()), (99, Some(2_000), Some("ILCE-6700")), "the size alone");
        assert!(lib.engine_result(seen, "e1").unwrap().is_some(), "its result stays");
        assert!(lib.photo_changed(PhotoId(999), &now, true).is_err());
    }

    #[test]
    fn the_catalog_is_copied_whole_to_a_free_name_only() {
        let dir = tempfile::tempdir().unwrap();
        let (file, copy) = (dir.path().join("catalog.sqlite"), dir.path().join("copy.sqlite"));
        let lib = Library::open(&file).unwrap();
        assert_eq!(lib.file(), Some(file.clone()));
        assert_eq!(Library::open_in_memory().unwrap().file(), None);
        let e = own(&lib, "Tanzania");
        let p = put(&lib, e, r"Tanzania\a.ARW", 10, 1_000);
        lib.decide(p, Change::Stars(4), Source::User).unwrap();
        copy_catalog(&file, &copy).unwrap();
        let same = Library::open(&copy).unwrap();
        assert_eq!((same.decision(p).unwrap().stars, same.known_photos(e).unwrap()), (4, lib.known_photos(e).unwrap()));
        drop(same);
        let before = std::fs::read(&copy).unwrap();
        assert!(copy_catalog(&file, &copy).is_err());
        assert_eq!(std::fs::read(&copy).unwrap(), before, "never written over");
        let empty = dir.path().join("empty.sqlite");
        std::fs::write(&empty, b"").unwrap();
        assert!(copy_catalog(&file, &empty).is_err(), "nor an empty file");
    }
}
