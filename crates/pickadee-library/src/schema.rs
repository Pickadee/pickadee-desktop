//! The catalog's tables. Each migration runs once, in order, tracked by `PRAGMA user_version`.

use anyhow::{Context, Result, bail};
use rusqlite::Connection;

pub(crate) const MIGRATIONS: &[&str] = &[V1, V2, V3, V4, V5, V6, V7, V8, V9, V10, V11, V12, V13, V14, V15, V16, V17, V18, V19, V20, V21, V22, V23, V24, V25];

/// The schema this build writes: the number of migrations. A catalog whose `user_version` is
/// another number was made by another version of Pickadee.
pub fn schema_version() -> usize {
    MIGRATIONS.len()
}

/// Files Pickadee can't read, with why: a `.jpg` that isn't a JPEG, a raw it can't decode.
/// `app` is the version that said so: another one may read the file, so only its own are believed.
const V25: &str = "
CREATE TABLE unreadable (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    reason TEXT NOT NULL,
    app TEXT NOT NULL
);";

/// Photos found by file name, camera and lens (names.rs). `photo_names` is SQLite's full-text
/// index of the camera's file names, by every three letters so that a part of one finds it; it keeps no
/// copy of them, and the triggers keep it in step. Cameras and lenses are few: an index lists them.
const V24: &str = "
CREATE VIRTUAL TABLE photo_names USING fts5(original_name, content = 'photos', content_rowid = 'id', tokenize = 'trigram');
CREATE TRIGGER photo_named AFTER INSERT ON photos BEGIN
    INSERT INTO photo_names(rowid, original_name) VALUES (new.id, new.original_name);
END;
CREATE TRIGGER photo_unnamed AFTER DELETE ON photos BEGIN
    INSERT INTO photo_names(photo_names, rowid, original_name) VALUES ('delete', old.id, old.original_name);
END;
CREATE TRIGGER photo_renamed AFTER UPDATE OF original_name ON photos BEGIN
    INSERT INTO photo_names(photo_names, rowid, original_name) VALUES ('delete', old.id, old.original_name);
    INSERT INTO photo_names(rowid, original_name) VALUES (new.id, new.original_name);
END;
INSERT INTO photo_names(photo_names) VALUES ('rebuild');
CREATE INDEX photos_by_gear ON photos(camera, lens);";

/// Events renamed in the app. `folder_moves` has a row only while an event's folder is being
/// renamed on disk: a crash in between is settled from it (`recover_folder_moves`). `named`: the user
/// named this found event, so it doesn't take its folder's name again.
const V23: &str = "
CREATE TABLE folder_moves (
    event_id INTEGER PRIMARY KEY REFERENCES events(id),
    from_folder TEXT NOT NULL,
    to_folder TEXT NOT NULL,
    name TEXT NOT NULL,
    at TEXT NOT NULL
);
ALTER TABLE events ADD COLUMN named INTEGER NOT NULL DEFAULT 0;";

/// The birding day planner is gone: its plans and saved forecasts (V7, V10) go. An event whose
/// species were named in its plan's country keeps that country, unless the user had chosen one.
/// Every event stays, a day planned without a photo too: its folder may hold photos not read yet.
const V22: &str = "
UPDATE events SET region = (SELECT country FROM plans WHERE event_id = events.id)
    WHERE region IS NULL AND id IN (SELECT event_id FROM plans WHERE country <> '');
DELETE FROM checkpoints WHERE step = 'plan';
DELETE FROM event_steps WHERE step = 'plan';
DROP TABLE forecasts;
DROP TABLE plans;";

/// Events whose folder moved outside the app: each relink offered, done, undone or refused,
/// from which folder to which, with how many of the event's files were found there. `inside` lists the
/// events inside its folder that moved along (ids, comma-separated), so an undo takes back those and
/// not the events that were already in the new folder. The ids are never given twice: a screen may
/// still hold the id of an offer replaced since. `photos_by_size` finds a photo again by its file's
/// size, `moves_by_photo` its moves when two rows of one photo are merged.
const V21: &str = "
CREATE TABLE relinks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id INTEGER NOT NULL REFERENCES events(id),
    from_folder TEXT NOT NULL,
    to_folder TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('offered', 'done', 'undone', 'refused')),
    automatic INTEGER NOT NULL DEFAULT 0,
    matched INTEGER NOT NULL,
    total INTEGER NOT NULL,
    inside TEXT NOT NULL DEFAULT '',
    at TEXT NOT NULL
);
CREATE INDEX relinks_by_event ON relinks(event_id, status);
CREATE INDEX photos_by_size ON photos(size);
CREATE INDEX moves_by_photo ON moves(photo_id);";

/// Which photos Pickadee sent to a program with Export to (the grid's Exported filter): one row per
/// photo, when it first and last went, and the display name of the last program. Not a cache:
/// nothing else knows it, but losing a row only moves the photo back to Unexported.
const V20: &str = "
CREATE TABLE photo_exports (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id),
    first_at TEXT NOT NULL,
    last_at TEXT NOT NULL,
    program TEXT NOT NULL
);";

/// The word stored for what Pickadee made (an import) is `imported`; earlier builds stored
/// another. `found` stays. A CHECK can't be changed in place, so the column is made again: added,
/// filled, the old one dropped, the new one given its name.
const V19: &str = "
ALTER TABLE events ADD COLUMN made TEXT NOT NULL DEFAULT 'imported' CHECK (made IN ('imported', 'found'));
UPDATE events SET made = 'found' WHERE origin = 'found';
ALTER TABLE events DROP COLUMN origin;
ALTER TABLE events RENAME COLUMN made TO origin;
ALTER TABLE videos ADD COLUMN made TEXT NOT NULL DEFAULT 'imported' CHECK (made IN ('imported', 'found'));
UPDATE videos SET made = 'found' WHERE origin = 'found';
ALTER TABLE videos DROP COLUMN origin;
ALTER TABLE videos RENAME COLUMN made TO origin;
";

/// Video review (video review design, §7). A clip's `origin`: `imported`, or `found` in an
/// event folder (the background read and Rescan); `missing`, its file gone at the last read;
/// `thumb_path`, the camera's thumbnail on the NAS for a found clip (an imported clip's is in the
/// thumbnail cache); `location`, whether it was moved into `_Rejects`. Verdict and stars are in
/// `video_decisions` (no row: undecided, no stars), every change in `video_log`, grouped into
/// actions that undo as a whole, as photo decisions are. `video_moves` journals a clip's files
/// (the clip, its sidecar, its proxy) moved into `_Rejects\Video` and back.
const V18: &str = "
ALTER TABLE videos ADD COLUMN origin TEXT NOT NULL DEFAULT 'imported' CHECK (origin IN ('imported', 'found'));
ALTER TABLE videos ADD COLUMN missing INTEGER NOT NULL DEFAULT 0;
ALTER TABLE videos ADD COLUMN thumb_path TEXT;
ALTER TABLE videos ADD COLUMN location TEXT NOT NULL DEFAULT 'event' CHECK (location IN ('event', 'rejects'));
CREATE TABLE video_decisions (
    video_id INTEGER PRIMARY KEY REFERENCES videos(id),
    verdict TEXT NOT NULL DEFAULT 'undecided' CHECK (verdict IN ('undecided', 'keep', 'reject')),
    stars INTEGER NOT NULL DEFAULT 0 CHECK (stars BETWEEN 0 AND 5),
    updated_at TEXT NOT NULL
);
CREATE TABLE video_log (
    id INTEGER PRIMARY KEY,
    action_id INTEGER NOT NULL,
    at TEXT NOT NULL,
    video_id INTEGER NOT NULL REFERENCES videos(id),
    field TEXT NOT NULL,
    before TEXT NOT NULL,
    after TEXT NOT NULL,
    source TEXT NOT NULL
);
CREATE INDEX video_log_by_action ON video_log(action_id);
CREATE INDEX video_log_by_video ON video_log(video_id);
CREATE TABLE video_moves (
    id INTEGER PRIMARY KEY,
    batch INTEGER NOT NULL,
    video_id INTEGER NOT NULL REFERENCES videos(id),
    from_path TEXT NOT NULL,
    to_path TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('clip', 'sidecar', 'proxy')),
    status TEXT NOT NULL CHECK (status IN ('planned', 'done', 'failed')),
    error TEXT,
    at TEXT NOT NULL
);";

/// Videos (video import design, §7): one row per clip, apart from `photos`, so Cull, bursts, the
/// engine and search never see one. `path` is the original in a device folder's `Video` folder;
/// `proxy_path` and `sidecar_path` are NULL when the clip came without one.
const V17: &str = "
CREATE TABLE videos (
    id INTEGER PRIMARY KEY,
    event_id INTEGER NOT NULL REFERENCES events(id),
    path TEXT NOT NULL UNIQUE,
    original_name TEXT NOT NULL,
    captured TEXT,
    captured_ms INTEGER,
    camera TEXT,
    lens TEXT,
    duration_ms INTEGER,
    size INTEGER NOT NULL,
    xxh64 TEXT NOT NULL,
    proxy_path TEXT,
    sidecar_path TEXT
);
CREATE INDEX videos_by_event ON videos(event_id, captured_ms);
CREATE INDEX videos_by_name ON videos(original_name, size, captured_ms);";

/// Home's card facts and an event's bursts without reading every photo (fast-events stage A): each
/// of Home's statements read all 62,000 photos of the user's catalog with their decision, and an
/// event's bursts read the whole `photos_by_burst` to find the event's. What they read instead:
/// - `photos_in_events`: an event's photos counted, and those in `_Rejects`, from the index alone.
/// - `decisions_decided`: only the decided or starred photos (a partial index: an import's
///   undecided photos add nothing to it), for what the cards count of decisions and the cover.
/// - `results_by_engine`: an engine's done and failed results, without its results' facts.
/// - `bursts_by_event`: an event's bursts in order.
const V16: &str = "
CREATE INDEX IF NOT EXISTS photos_in_events ON photos(event_id, missing, location);
CREATE INDEX IF NOT EXISTS decisions_decided ON decisions(verdict, stars) WHERE verdict <> 'undecided' OR stars > 0;
CREATE INDEX IF NOT EXISTS results_by_engine ON engine_results(engine, status, photo_id);
CREATE INDEX IF NOT EXISTS bursts_by_event ON bursts(event_id, position);";

/// Scenes (Cull's grid, Group by Scenes): the user's corrections to the bursts the engine grouped
/// by how alike they look. Per photo, as the scene vectors are (bursts are regrouped with new ids):
/// its burst moved to the scene of `target_photo`, or out into a scene of its own, `made` (a number
/// per event). Scenes themselves are worked out again each time; only these are kept.
const V15: &str = "
CREATE TABLE scene_moves (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id),
    target_photo INTEGER,
    made INTEGER,
    at TEXT NOT NULL
);";

/// Hand-off as live lists (spec 2026-11-18): the DNGs PureRAW wrote for photos, found by walking
/// event folders. A cache of the NAS: a DNG gone at the next walk is removed, and deleting the
/// table loses nothing.
const V14: &str = "
CREATE TABLE dng_files (
    path TEXT PRIMARY KEY,
    photo_id INTEGER NOT NULL REFERENCES photos(id),
    found_at TEXT NOT NULL
);
CREATE INDEX dng_by_photo ON dng_files(photo_id);";

/// Scene search: a few frames per burst embedded by the scene model, the whole frame and the
/// subject's square (no subject: none), each a vector of little-endian float16. Keyed by photo, not
/// burst: bursts are regrouped with new ids, and a burst's vectors are its photos'.
const V13: &str = "
CREATE TABLE scene_vectors (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id),
    model TEXT NOT NULL,
    frame BLOB NOT NULL,
    subject BLOB,
    at TEXT NOT NULL
);";

/// Cull two piles: what each finished Cull said about the piles, one row per Done. `frames`,
/// `rescued` and `demoted` are snapshots of the whole event at that Done (use the latest row);
/// `looked` counts the photos shown in that session (sum across rows).
const V12: &str = "
CREATE TABLE cull_stats (
    id INTEGER PRIMARY KEY,
    event_id INTEGER NOT NULL REFERENCES events(id),
    at TEXT NOT NULL,
    frames INTEGER NOT NULL,
    looked INTEGER NOT NULL,
    rescued INTEGER NOT NULL,
    demoted INTEGER NOT NULL
);";

/// Cull two piles: the engine measures the eye where the user marked it. Results of photos marked
/// before that (the E key is older) were measured at the model's eye, so they are cleared and
/// the engine measures those photos again, once, at the mark. Unmarked photos keep their results.
const V11: &str = "
DELETE FROM engine_results WHERE photo_id IN (SELECT photo_id FROM decisions WHERE eye_x IS NOT NULL);";

/// The species guide (plan species-guide). `species_notes` keeps what Wikipedia (and Wikidata's
/// IUCN status) said about a species, by its casefolded "genus species": the note's JSON, or
/// `{"missing":true}` when English Wikipedia has no article. `forecasts` also keeps what is likely
/// at a planned pin that month (`likely`, from iNaturalist): SQLite can't change a CHECK, so the
/// table is made again with its rows.
const V10: &str = "
CREATE TABLE species_notes (
    scientific TEXT PRIMARY KEY,
    body TEXT NOT NULL,
    fetched_at TEXT NOT NULL
);
CREATE TABLE forecasts_v10 (
    event_id INTEGER NOT NULL REFERENCES events(id),
    kind TEXT NOT NULL CHECK (kind IN ('weather', 'tides', 'likely')),
    fetched_at TEXT NOT NULL,
    body TEXT NOT NULL,
    PRIMARY KEY (event_id, kind)
);
INSERT INTO forecasts_v10 (event_id, kind, fetched_at, body) SELECT event_id, kind, fetched_at, body FROM forecasts;
DROP TABLE forecasts;
ALTER TABLE forecasts_v10 RENAME TO forecasts;";

/// Lookups by burst and by photo's log (plan nas-events): with the NAS's tens of thousands of found
/// photos, a burst's photos and a photo's log rows were found by reading the whole table.
const V9: &str = "
CREATE INDEX photos_by_burst ON photos(burst_id);
CREATE INDEX log_by_photo ON decision_log(photo_id);";

/// Events found on the NAS (plan nas-events): folders Pickadee didn't create. A found event writes
/// nothing into its folder until the user switches `writes` on, and is analysed only once opened
/// (`analyse`). `read_at` is when its photos were last read, `missing_at` when its folder was last
/// seen gone. A photo whose file vanished stays in the catalog, `missing`.
const V8: &str = "
ALTER TABLE events ADD COLUMN origin TEXT NOT NULL DEFAULT 'imported' CHECK (origin IN ('imported', 'found'));
ALTER TABLE events ADD COLUMN writes INTEGER NOT NULL DEFAULT 1;
ALTER TABLE events ADD COLUMN analyse INTEGER NOT NULL DEFAULT 1;
ALTER TABLE events ADD COLUMN read_at TEXT;
ALTER TABLE events ADD COLUMN missing_at TEXT;
ALTER TABLE photos ADD COLUMN missing INTEGER NOT NULL DEFAULT 0;";

/// Birding day plans (plan birding-day-planner): where the user means to go, and the last weather
/// and tides fetched for it. A planned event has no photos until its card is imported.
const V7: &str = "
CREATE TABLE plans (
    event_id INTEGER PRIMARY KEY REFERENCES events(id),
    place TEXT NOT NULL,
    lat REAL NOT NULL,
    lon REAL NOT NULL,
    timezone TEXT NOT NULL,
    country TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE forecasts (
    event_id INTEGER NOT NULL REFERENCES events(id),
    kind TEXT NOT NULL CHECK (kind IN ('weather', 'tides')),
    fetched_at TEXT NOT NULL,
    body TEXT NOT NULL,
    PRIMARY KEY (event_id, kind)
);";

/// The event tabs open in the app, left to right, and the one on screen (plan event-tabs).
const V6: &str = "
CREATE TABLE open_tabs (
    event_id INTEGER PRIMARY KEY REFERENCES events(id),
    position INTEGER NOT NULL,
    active INTEGER NOT NULL DEFAULT 0
);";

/// The countries an event was shot in (stage 2g), for the species region filter: NULL until the
/// user sets them (then they are guessed from the name), '' for none, else ISO 3166 alpha-2
/// codes separated by commas.
const V5: &str = "ALTER TABLE events ADD COLUMN region TEXT;";

/// The species keyword (stage 2f): the English name, written to the sidecar as a keyword.
const V4: &str = "ALTER TABLE decisions ADD COLUMN species TEXT;";

/// Engine results (stage 2): one row per photo and engine version. `crashed` means the worker
/// died on the photo and it will be tried again; after two crashes it is `failed`.
const V3: &str = "
CREATE TABLE engine_results (
    photo_id INTEGER NOT NULL REFERENCES photos(id),
    engine TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('done', 'failed', 'crashed')),
    facts TEXT,
    error TEXT,
    crashes INTEGER NOT NULL DEFAULT 0,
    at TEXT NOT NULL,
    PRIMARY KEY (photo_id, engine)
);";

/// Orientation, read back for display (lens, exposure and aperture were stored from V1).
const V2: &str = "ALTER TABLE photos ADD COLUMN orientation INTEGER NOT NULL DEFAULT 1;";

const V1: &str = "
CREATE TABLE events (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL DEFAULT '',
    folder TEXT NOT NULL UNIQUE,
    first_day TEXT NOT NULL,
    last_day TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE bursts (
    id INTEGER PRIMARY KEY,
    event_id INTEGER NOT NULL REFERENCES events(id),
    position INTEGER NOT NULL
);
CREATE TABLE photos (
    id INTEGER PRIMARY KEY,
    event_id INTEGER NOT NULL REFERENCES events(id),
    path TEXT NOT NULL UNIQUE,
    original_name TEXT NOT NULL,
    captured TEXT,
    captured_ms INTEGER,
    camera TEXT,
    lens TEXT,
    focal_mm REAL,
    iso INTEGER,
    exposure TEXT,
    f_number REAL,
    size INTEGER NOT NULL,
    xxh64 TEXT NOT NULL,
    af_x REAL,
    af_y REAL,
    location TEXT NOT NULL DEFAULT 'event' CHECK (location IN ('event', 'rejects')),
    burst_id INTEGER REFERENCES bursts(id)
);
CREATE INDEX photos_by_event ON photos(event_id, captured_ms);
CREATE TABLE decisions (
    photo_id INTEGER PRIMARY KEY REFERENCES photos(id),
    verdict TEXT NOT NULL DEFAULT 'undecided' CHECK (verdict IN ('undecided', 'keep', 'reject')),
    stars INTEGER NOT NULL DEFAULT 0 CHECK (stars BETWEEN 0 AND 5),
    reasons TEXT NOT NULL DEFAULT '',
    dxo TEXT NOT NULL DEFAULT 'auto' CHECK (dxo IN ('auto', 'on', 'off')),
    eye_x REAL,
    eye_y REAL,
    sidecar_dirty INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);
CREATE TABLE decision_log (
    id INTEGER PRIMARY KEY,
    action_id INTEGER NOT NULL,
    at TEXT NOT NULL,
    photo_id INTEGER NOT NULL REFERENCES photos(id),
    field TEXT NOT NULL,
    before TEXT NOT NULL,
    after TEXT NOT NULL,
    source TEXT NOT NULL
);
CREATE INDEX log_by_action ON decision_log(action_id);
CREATE TABLE checkpoints (
    event_id INTEGER PRIMARY KEY REFERENCES events(id),
    step TEXT NOT NULL,
    photo_id INTEGER,
    filter TEXT NOT NULL,
    zoom TEXT NOT NULL,
    compare_pin INTEGER,
    updated_at TEXT NOT NULL
);
CREATE TABLE event_steps (
    event_id INTEGER NOT NULL REFERENCES events(id),
    step TEXT NOT NULL,
    done_at TEXT NOT NULL,
    PRIMARY KEY (event_id, step)
);
CREATE TABLE moves (
    id INTEGER PRIMARY KEY,
    batch INTEGER NOT NULL,
    photo_id INTEGER NOT NULL REFERENCES photos(id),
    from_path TEXT NOT NULL,
    to_path TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('photo', 'sidecar', 'companion')),
    status TEXT NOT NULL CHECK (status IN ('planned', 'done', 'failed')),
    error TEXT,
    at TEXT NOT NULL
);
";

pub fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version as usize > MIGRATIONS.len() {
        // A newer Pickadee made this catalog: go on, but say so.
        eprintln!(
            "pickadee: the catalog is at version {version}, newer than this build's {}; opening it as it is",
            MIGRATIONS.len()
        );
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    for (table, column, sql) in COLUMNS {
        if !has_column(conn, table, column)? {
            conn.execute_batch(sql)?;
        }
    }
    conn.execute_batch(TABLES)?;
    // Not done (another app writing to the catalog, say): the catalog opens as it was, and it is
    // tried again at the next open.
    if let Err(e) = never_reuse_ids(conn) {
        eprintln!("pickadee: the catalog may still give an id twice: {e:#}");
    }
    Ok(())
}

/// Tables whose ids are never given twice. Thumbnails, eye crops, portraits and clip
/// thumbnails are cached under an id, and rows of these tables are deleted (an event found again
/// at the library's new address is dropped, root.rs). An `INTEGER PRIMARY KEY` gives the highest
/// id again once the rows above it are gone: the next import's photos then showed the dropped
/// photos' thumbnails. AUTOINCREMENT never gives an id twice. A table made without it is rebuilt
/// with it once, by name, as `COLUMNS` are added: its rows and ids kept, its indexes made again.
const NEVER_REUSED: &[&str] = &["events", "photos", "videos"];

fn never_reuse_ids(conn: &Connection) -> Result<()> {
    let mut todo = Vec::new();
    for table in NEVER_REUSED {
        let sql: String =
            conn.query_row("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1", [table], |r| r.get(0))?;
        if !sql.to_ascii_uppercase().contains("AUTOINCREMENT") {
            todo.push((*table, sql));
        }
    }
    if todo.is_empty() {
        return Ok(());
    }
    // A table is dropped and made again: the other tables' references to it would stop that, and
    // `foreign_keys` can't change inside a transaction. They are checked before the commit.
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    let rebuilt = (|| {
        let broken = |c: &Connection| c.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0));
        let tx = conn.unchecked_transaction()?;
        let before = broken(&tx)?;
        for (table, sql) in &todo {
            rebuild_with_autoincrement(&tx, table, sql)?;
        }
        let after = broken(&tx)?;
        if after != before {
            bail!("making ids unique would break {} references between tables: the catalog was left as it was", after - before);
        }
        tx.commit()?;
        Ok(())
    })();
    conn.pragma_update(None, "foreign_keys", "ON")?;
    rebuilt
}

/// `table`, made by `sql`, made again with `id INTEGER PRIMARY KEY AUTOINCREMENT`: the same
/// columns, rows, indexes and triggers. The ids next given start above the highest one it has now.
fn rebuild_with_autoincrement(tx: &Connection, table: &str, sql: &str) -> Result<()> {
    const KEY: &str = "id INTEGER PRIMARY KEY";
    let body = sql
        .strip_prefix(&format!("CREATE TABLE {table} ("))
        .filter(|body| body.contains(KEY))
        .with_context(|| format!("the {table} table isn't made as Pickadee makes it: `{sql}`"))?;
    let new = format!("{table}_unique_ids");
    // `body` runs from after the table's opening parenthesis to its closing one.
    let create = format!("CREATE TABLE {new} ({}", body.replacen(KEY, &format!("{KEY} AUTOINCREMENT"), 1));
    let indexes: Vec<String> = tx
        .prepare("SELECT sql FROM sqlite_master WHERE type IN ('index', 'trigger') AND tbl_name = ?1 AND sql IS NOT NULL")?
        .query_map([table], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let columns: Vec<String> = tx
        .prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")?
        .query_map([table], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let columns = columns.join(", ");
    tx.execute_batch(&format!(
        "{create};
         INSERT INTO {new} ({columns}) SELECT {columns} FROM {table};
         DROP TABLE {table};
         ALTER TABLE {new} RENAME TO {table};"
    ))?;
    for index in indexes {
        tx.execute_batch(&index)?;
    }
    Ok(())
}

/// Tables made when missing, as `COLUMNS` are, rather than by a numbered migration.
/// - `catalog_info`: facts about the catalog itself. `library_root` is the library folder its
///   event folders and file paths were written under (root.rs): when Settings points Pickadee at
///   another one (the NAS at a new address), every stored path follows it.
const TABLES: &str = "CREATE TABLE IF NOT EXISTS catalog_info (key TEXT PRIMARY KEY, value TEXT NOT NULL);";

/// Columns added when missing rather than by a numbered migration: two branches were adding the
/// next number at once (the hand-off's V14), and a catalog both apps open must get each change
/// whatever order they run in. Each is added once, by name.
/// - `events.hidden_at`: when the user removed the event from Pickadee (it leaves every list; its
///   photos, decisions and files stay; Settings brings it back). NULL while it shows.
/// - `dng_files.size`: the DNG's bytes, read after the walk that found it (sizes.rs). NULL until then.
const COLUMNS: &[(&str, &str, &str)] = &[
    ("events", "hidden_at", "ALTER TABLE events ADD COLUMN hidden_at TEXT;"),
    ("dng_files", "size", "ALTER TABLE dng_files ADD COLUMN size INTEGER;"),
];

fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1"))?;
    Ok(stmt.exists([column])?)
}
