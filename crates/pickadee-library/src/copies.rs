//! The index of the local copies (fast-newest-events spec §6 and §8): which small pictures Pickadee
//! keeps in the data folder's `cache`, for which event, and how much room they take. It holds them
//! under a size and leaves part of the disk free. The catalog knows nothing of it: every picture
//! can be made again from the library, so a lost index or a lost cache loses nothing.
//!
//! `take_out` is the one place a file leaves the cache. It takes only a file this index lists, in
//! one of the picture folders or `raws`. The caller gives the call that does it; without one nothing
//! is ever taken out, and new copies stop at the limit.
//!
//! Raws (spec §7, plan 2026-12-15-raw-read-ahead) are copies of the originals, byte for byte, in
//! `raws`, with the original's size and modified time beside them. They have a budget of their own;
//! the pictures have theirs.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

/// The only folders copies are listed in and taken from, under `cache`. `thumbs\videos` is not one:
/// the camera's thumbnails of clips exist nowhere else.
const FOLDERS: [(&str, Kind); 5] = [
    ("thumbs", Kind::Thumb),
    ("previews", Kind::Preview),
    ("thumbs/eyes", Kind::Eye),
    ("thumbs/portraits", Kind::Portrait),
    ("raws", Kind::Raw),
];

/// A `.part` younger than this may still be being written.
const PART_AGE: Duration = Duration::from_secs(3600);

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS files (
        path  TEXT PRIMARY KEY,  -- under `cache`, with /
        kind  INTEGER NOT NULL,
        photo INTEGER NOT NULL,
        event INTEGER,
        bytes INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE INDEX IF NOT EXISTS files_by_event ON files(event, kind);
    CREATE INDEX IF NOT EXISTS files_by_photo ON files(photo);
    CREATE TABLE IF NOT EXISTS opened (event INTEGER PRIMARY KEY, day TEXT NOT NULL);
    -- A raw copy's original as it was copied: a copy is used only while they still match.
    CREATE TABLE IF NOT EXISTS originals (
        photo    INTEGER PRIMARY KEY,
        size     INTEGER NOT NULL,
        modified INTEGER NOT NULL  -- nanoseconds since 1970
    );
";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Thumb = 0,
    Preview = 1,
    Eye = 2,
    Portrait = 3,
    /// What a stopped write left.
    Part = 4,
    /// A copy of a raw (or JPG) original.
    Raw = 5,
}

impl Kind {
    fn from_number(n: i64) -> Self {
        match n {
            0 => Self::Thumb,
            1 => Self::Preview,
            2 => Self::Eye,
            3 => Self::Portrait,
            5 => Self::Raw,
            _ => Self::Part,
        }
    }

    /// Thumbnails and portraits go last: they are small, and the grid needs them.
    fn light(self) -> bool {
        matches!(self, Self::Thumb | Self::Portrait)
    }

    /// Counted in the raws' budget.
    fn raw(self) -> bool {
        self == Self::Raw
    }
}

/// Takes one file off the disk.
pub type Remover = fn(&Path) -> io::Result<()>;

/// The app's `Remover` (agreed by the maintainer on 2026-12-15): the one call in Pickadee
/// that removes a file of the cache. Only `take_out` uses it, and only on a copy this index lists,
/// in the cache's picture or raw folders, checked there.
pub fn remove_copy(path: &Path) -> io::Result<()> {
    std::fs::remove_file(path)
}

/// What `sync` changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Synced {
    pub listed: usize,
    pub dropped: usize,
}

/// What `trim` took out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trimmed {
    pub files: usize,
    pub bytes: u64,
}

pub struct LocalCopies {
    cache: PathBuf,
    db: Connection,
    remove: Option<Remover>,
    budget: u64,
    /// What raw copies may take; 0 until set: none are kept.
    raw_budget: u64,
    floor: u64,
    /// Bytes per event and kind, so asking for room doesn't search the index.
    sums: HashMap<(Option<i64>, Kind), u64>,
    /// Each wanted event's place, 0 the best. None until the events were ranked once: nothing is
    /// taken out before.
    ranks: Option<HashMap<i64, usize>>,
    /// Each raw copy's place ahead of the photo on screen, 0 the nearest (`rank_raws`); a photo not
    /// in it (behind, or in another event) goes first.
    raw_ranks: HashMap<i64, usize>,
}

impl LocalCopies {
    /// The index of `cache`, from `cache.sqlite` there. One that can't be opened or is damaged is
    /// left alone, and the index is kept in memory for this run: `sync` finds the files again.
    pub fn open(cache: &Path, remove: Option<Remover>) -> Result<Self> {
        let db = match open_file(&cache.join("cache.sqlite")) {
            Ok(db) => db,
            Err(e) => {
                eprintln!("the index of local copies can't be used, one in memory stands in: {e:#}");
                let db = Connection::open_in_memory()?;
                db.execute_batch(SCHEMA)?;
                db
            }
        };
        let mut copies = Self {
            cache: cache.to_path_buf(),
            db,
            remove,
            budget: u64::MAX,
            raw_budget: 0,
            floor: 0,
            sums: HashMap::new(),
            ranks: None,
            raw_ranks: HashMap::new(),
        };
        copies.add_up()?;
        Ok(copies)
    }

    /// `budget`: how many bytes the copies may take. `floor`: how many stay free on the disk.
    pub fn set_limits(&mut self, budget: u64, floor: u64) {
        (self.budget, self.floor) = (budget, floor);
    }

    /// What raw copies may take, beside the pictures' `budget`.
    pub fn set_raw_budget(&mut self, bytes: u64) {
        self.raw_budget = bytes;
    }

    /// Bytes the copies take now.
    pub fn used(&self) -> u64 {
        self.sums.values().sum()
    }

    /// Bytes the raw copies (`raw`) or the pictures take now.
    pub fn used_by(&self, raw: bool) -> u64 {
        self.sums.iter().filter(|((_, k), _)| k.raw() == raw).map(|(_, b)| *b).sum()
    }

    /// The events whose copies are wanted, best first.
    pub fn rank(&mut self, events: &[i64]) {
        self.ranks = Some(events.iter().enumerate().map(|(n, e)| (*e, n)).collect());
    }

    /// The photos ahead of the user, nearest first (spec §7.4): their raw copies stay longest, the
    /// furthest going first; every other raw copy goes before them.
    pub fn rank_raws(&mut self, ahead: &[i64]) {
        self.raw_ranks = ahead.iter().enumerate().map(|(n, p)| (*p, n)).collect();
    }

    /// Whether a raw copy of `photo`, `bytes` long, may be kept, with `free` bytes free on the disk
    /// (None: not known). When the raws' limit is reached, copies further from the user than it are
    /// taken out for it, the furthest first: those not ahead, then the furthest ahead. None is taken
    /// out for a photo that isn't ahead, so the copies never go round in turn.
    pub fn raw_room(&mut self, photo: i64, bytes: u64, free: Option<u64>) -> Result<bool> {
        let (used, limit) = (self.used_by(true), self.limit(free, true));
        if used + bytes <= limit {
            return Ok(true);
        }
        let Some(&rank) = self.raw_ranks.get(&photo) else { return Ok(false) };
        if self.remove.is_none() {
            return Ok(false);
        }
        let need = used + bytes - limit;
        let out = self.raws_out(rank)?;
        if out.iter().map(|(_, b)| *b).sum::<u64>() < need {
            return Ok(false);
        }
        Ok(self.take_out_until(out, need)? >= need)
    }

    /// Raw copies ranked after `rank`, the first to go first: (path, bytes).
    fn raws_out(&self, rank: usize) -> Result<Vec<(String, u64)>> {
        let mut rows: Vec<(String, i64, u64)> = self
            .db
            .prepare_cached("SELECT path, photo, bytes FROM files WHERE kind = ?1")?
            .query_map([Kind::Raw as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64)))?
            .collect::<rusqlite::Result<_>>()?;
        let place = |photo: &i64| self.raw_ranks.get(photo).copied().unwrap_or(usize::MAX);
        rows.retain(|(_, photo, _)| place(photo) > rank);
        rows.sort_by_key(|(_, photo, _)| std::cmp::Reverse(place(photo)));
        Ok(rows.into_iter().map(|(path, _, bytes)| (path, bytes)).collect())
    }

    /// Takes out `files` in their order until `need` bytes are gone; the bytes gone.
    fn take_out_until(&mut self, files: Vec<(String, u64)>, need: u64) -> Result<u64> {
        let mut gone = 0;
        for (path, bytes) in files {
            if gone >= need {
                break;
            }
            let at = under(&self.cache, &path);
            if self.take_out(&at)? {
                gone += bytes;
            }
        }
        Ok(gone)
    }

    /// `event` is wanted as much as the best one, until the next `rank`: photos are just arriving in it.
    pub fn first(&mut self, event: i64) {
        if let Some(ranks) = &mut self.ranks {
            ranks.insert(event, 0);
        }
    }

    /// Makes the index match what `scan` found: files it doesn't list are listed, rows whose file is
    /// gone are dropped, and each is put under its photo's event, `event_of`.
    pub fn sync(&mut self, found: Found, event_of: &HashMap<i64, i64>) -> Result<Synced> {
        let Found(mut found) = found;
        let mut out = Synced::default();
        let cache = self.cache.clone();
        let tx = self.db.transaction()?;
        {
            let known: Vec<String> =
                tx.prepare("SELECT path FROM files")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            let mut drop = tx.prepare("DELETE FROM files WHERE path = ?1")?;
            for path in known {
                // One kept since the scan isn't in it: the file itself is asked.
                if found.remove(&path).is_none() && !cache.join(&path).exists() {
                    drop.execute([&path])?;
                    out.dropped += 1;
                }
            }
            let mut add = tx.prepare("INSERT INTO files (path, kind, photo, event, bytes) VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for (path, (kind, photo, bytes)) in found {
                let event = event_of.get(&photo).filter(|_| kind != Kind::Part);
                add.execute(params![path, kind as i64, photo, event, bytes as i64])?;
                out.listed += 1;
            }
        }
        tx.commit()?;
        self.place(event_of)?;
        Ok(out)
    }

    /// Puts every copy under its photo's event again: an event may have been split, merged or removed.
    pub fn place(&mut self, event_of: &HashMap<i64, i64>) -> Result<()> {
        let tx = self.db.transaction()?;
        {
            let listed: Vec<(i64, Option<i64>)> = tx
                .prepare("SELECT DISTINCT photo, event FROM files WHERE kind != ?1")?
                .query_map([Kind::Part as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut update = tx.prepare("UPDATE files SET event = ?2 WHERE photo = ?1 AND kind != ?3")?;
            for (photo, event) in listed {
                let now = event_of.get(&photo).copied();
                if now != event {
                    update.execute(params![photo, now, Kind::Part as i64])?;
                }
            }
        }
        tx.commit()?;
        self.add_up()
    }

    /// Whether `bytes` more of `kind` may be kept for `event`, with `free` bytes free on the disk
    /// now (None: not known). When the limit is reached, copies that go before this one in the order
    /// out are taken out for it; never one of its own standing, so nothing is made twice in turn.
    pub fn room(&mut self, kind: Kind, event: Option<i64>, bytes: u64, free: Option<u64>) -> Result<bool> {
        let raw = kind.raw();
        let (used, limit) = (self.used_by(raw), self.limit(free, raw));
        if used + bytes <= limit {
            return Ok(true);
        }
        // Raws make room by their place ahead of the user: `raw_room`.
        if self.remove.is_none() || self.ranks.is_none() || raw {
            return Ok(false);
        }
        let (need, below) = (used + bytes - limit, self.worth(event, kind));
        let can: u64 = self
            .sums
            .iter()
            .filter(|((e, k), _)| k.raw() == raw && self.worth(*e, *k) < below)
            .map(|(_, b)| *b)
            .sum();
        Ok(can >= need && self.make_room(need, below, raw)?.bytes >= need)
    }

    /// Takes copies out until they are under the limit, in the order out: those no event wants, then
    /// previews and insets from the last event in rank up, then thumbnails and portraits likewise.
    pub fn trim(&mut self, free: Option<u64>) -> Result<Trimmed> {
        let mut out = Trimmed::default();
        if self.remove.is_none() || self.ranks.is_none() {
            return Ok(out);
        }
        let (used, limit) = (self.used_by(true), self.limit(free, true));
        if used > limit {
            let files = self.raws_out(0)?;
            let before = self.used_by(true);
            self.take_out_until(files, used - limit)?;
            out.bytes += before - self.used_by(true);
        }
        let (used, limit) = (self.used_by(false), self.limit(free, false));
        if used > limit {
            let t = self.make_room(used - limit, u64::MAX, false)?;
            (out.files, out.bytes) = (out.files + t.files, out.bytes + t.bytes);
        }
        Ok(out)
    }

    /// Lists the raw copy at `path` of photo of `event`, made from an original of `size` bytes last
    /// modified at `modified` (nanoseconds since 1970).
    pub fn note_raw(&mut self, path: &Path, event: Option<i64>, size: u64, modified: i64) -> Result<()> {
        self.note(path, event)?;
        let relative = self.relative(path).context("a raw copy's place")?;
        let (_, photo) = read_name(&relative).context("a raw copy's name")?;
        self.db.execute(
            "INSERT INTO originals (photo, size, modified) VALUES (?1, ?2, ?3)
             ON CONFLICT(photo) DO UPDATE SET size = ?2, modified = ?3",
            params![photo, size as i64, modified],
        )?;
        Ok(())
    }

    /// The size and modified time of `photo`'s original when its raw copy was made; None without a
    /// listed copy.
    pub fn original(&self, photo: i64) -> Result<Option<(u64, i64)>> {
        let row = self
            .db
            .prepare_cached(
                "SELECT o.size, o.modified FROM originals o JOIN files f ON f.photo = o.photo AND f.kind = ?2
                 WHERE o.photo = ?1",
            )?
            .query_row(params![photo, Kind::Raw as i64], |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?)))
            .optional()?;
        Ok(row)
    }

    /// Stops listing `photo`'s raw copy at `path` as usable: its original changed. The file stays
    /// until it can be taken out.
    pub fn distrust(&mut self, photo: i64) -> Result<()> {
        self.db.execute("DELETE FROM originals WHERE photo = ?1", [photo])?;
        Ok(())
    }

    /// Lists the copy at `path`, written for a photo of `event`. One outside the picture folders is
    /// refused.
    pub fn note(&mut self, path: &Path, event: Option<i64>) -> Result<()> {
        let relative = self.relative(path).with_context(|| format!("{} isn't a local copy", path.display()))?;
        let (kind, photo) = read_name(&relative).with_context(|| format!("{relative} isn't a local copy's name"))?;
        let bytes = std::fs::symlink_metadata(path)?.len();
        self.unlist(&relative)?;
        self.db.execute(
            "INSERT INTO files (path, kind, photo, event, bytes) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![relative, kind as i64, photo, event, bytes as i64],
        )?;
        *self.sums.entry((event, kind)).or_default() += bytes;
        Ok(())
    }

    /// Every copy listed for `event`.
    pub fn of(&self, event: i64) -> Result<HashSet<PathBuf>> {
        let mut rows = self.db.prepare_cached("SELECT path FROM files WHERE event = ?1")?;
        let paths = rows.query_map([event], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(paths.iter().map(|p| under(&self.cache, p)).collect())
    }

    /// Whether the index lists `path`.
    pub fn lists(&self, path: &Path) -> Result<bool> {
        let Some(relative) = self.relative(path) else { return Ok(false) };
        Ok(self.db.query_row("SELECT 1 FROM files WHERE path = ?1", [relative], |_| Ok(())).optional()?.is_some())
    }

    /// Takes out the eye insets of `photo` other than `keep`: its eye point moved.
    pub fn forget_eyes(&mut self, photo: i64, keep: &Path) -> Result<()> {
        let keep = self.relative(keep);
        let old: Vec<String> = self
            .db
            .prepare_cached("SELECT path FROM files WHERE photo = ?1 AND kind = ?2")?
            .query_map(params![photo, Kind::Eye as i64], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for path in old.into_iter().filter(|p| Some(p) != keep.as_ref()) {
            let at = under(&self.cache, &path);
            self.take_out(&at)?;
        }
        Ok(())
    }

    /// Remembers that `event` was opened on `day` (YYYY-MM-DD).
    pub fn opened(&self, event: i64, day: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO opened (event, day) VALUES (?1, ?2) ON CONFLICT(event) DO UPDATE SET day = ?2",
            params![event, day],
        )?;
        Ok(())
    }

    /// The day each event was last opened.
    pub fn last_opened(&self) -> Result<HashMap<i64, String>> {
        let mut rows = self.db.prepare("SELECT event, day FROM opened")?;
        let out = rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(out)
    }

    /// Takes one copy out of the cache: the only function that does. It answers false, touching
    /// nothing, unless `path` is listed here, has a copy's name, is a plain file and lies in one of
    /// the picture folders of this cache, links followed. A file in use stays, and stays listed.
    pub fn take_out(&mut self, path: &Path) -> Result<bool> {
        let Some(remove) = self.remove else { return Ok(false) };
        let Some(relative) = self.relative(path) else { return Ok(false) };
        if !self.lists(path)? {
            return Ok(false);
        }
        let folder = relative.rsplit_once('/').map_or("", |(f, _)| f);
        let name = relative.rsplit('/').next().unwrap_or_default();
        // The file's true place, built from the folder's: never the path as given.
        let Some(at) = true_folder(&self.cache, folder).map(|f| f.join(name)) else { return Ok(false) };
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => return Ok(false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.unlist(&relative)?;
                return Ok(false);
            }
            Err(_) => return Ok(false),
        }
        if let Err(e) = remove(&at) {
            eprintln!("a local copy stays for now: {e}");
            return Ok(false);
        }
        self.unlist(&relative)?;
        Ok(true)
    }

    /// The most the raw copies (`raw`) or the pictures may take: their budget, or less when the disk
    /// would have less than the floor free.
    fn limit(&self, free: Option<u64>, raw: bool) -> u64 {
        let disk = free.map_or(u64::MAX, |free| self.used().saturating_add(free).saturating_sub(self.floor));
        let budget = if raw { self.raw_budget } else { self.budget };
        budget.min(disk.saturating_sub(self.used_by(!raw)))
    }

    /// A copy's standing: the lowest goes out first.
    fn worth(&self, event: Option<i64>, kind: Kind) -> u64 {
        const STEP: u64 = 1 << 32;
        let rank = event.and_then(|e| self.ranks.as_ref()?.get(&e).copied());
        match rank {
            Some(rank) if kind != Kind::Part => STEP * (1 + u64::from(kind.light())) - rank.min(1 << 31) as u64,
            _ => 0,
        }
    }

    /// Takes out pictures (or raw copies, `raw`) worth less than `below`, the least first, until
    /// `need` bytes are gone.
    fn make_room(&mut self, need: u64, below: u64, raw: bool) -> Result<Trimmed> {
        let mut groups: Vec<(u64, Option<i64>, Kind)> = self
            .sums
            .iter()
            .filter(|((_, kind), bytes)| **bytes > 0 && kind.raw() == raw)
            .map(|((event, kind), _)| (self.worth(*event, *kind), *event, *kind))
            .filter(|(worth, ..)| *worth < below)
            .collect();
        groups.sort_by_key(|(worth, event, kind)| (*worth, *event, *kind as i64));
        let mut out = Trimmed::default();
        for (_, event, kind) in groups {
            if out.bytes >= need {
                break;
            }
            let files: Vec<(String, i64)> = self
                .db
                .prepare_cached("SELECT path, bytes FROM files WHERE event IS ?1 AND kind = ?2 ORDER BY photo DESC")?
                .query_map(params![event, kind as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (path, bytes) in files {
                if out.bytes >= need {
                    break;
                }
                let at = under(&self.cache, &path);
                if self.take_out(&at)? {
                    out.files += 1;
                    out.bytes += bytes as u64;
                }
            }
        }
        Ok(out)
    }

    fn unlist(&mut self, relative: &str) -> Result<()> {
        let row: Option<(Option<i64>, i64, i64)> = self
            .db
            .query_row("SELECT event, kind, bytes FROM files WHERE path = ?1", [relative], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        if let Some((event, kind, bytes)) = row {
            self.db.execute("DELETE FROM files WHERE path = ?1", [relative])?;
            if Kind::from_number(kind).raw()
                && let Some((_, photo)) = read_name(relative)
            {
                self.db.execute("DELETE FROM originals WHERE photo = ?1", [photo])?;
            }
            if let Some(sum) = self.sums.get_mut(&(event, Kind::from_number(kind))) {
                *sum = sum.saturating_sub(bytes as u64);
            }
        }
        Ok(())
    }

    fn add_up(&mut self) -> Result<()> {
        let mut rows = self.db.prepare("SELECT event, kind, SUM(bytes) FROM files GROUP BY event, kind")?;
        self.sums = rows
            .query_map([], |r| {
                Ok(((r.get::<_, Option<i64>>(0)?, Kind::from_number(r.get(1)?)), r.get::<_, i64>(2)? as u64))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(())
    }

    /// `path` under the cache, with `/`, when it names a copy in one of the picture folders.
    fn relative(&self, path: &Path) -> Option<String> {
        let inside = path.strip_prefix(&self.cache).ok()?;
        let mut parts = Vec::new();
        for part in inside.components() {
            let std::path::Component::Normal(part) = part else { return None };
            parts.push(part.to_str()?);
        }
        let relative = parts.join("/");
        read_name(&relative).map(|_| relative)
    }
}

/// The copies in a cache's picture folders, as `scan` found them.
pub struct Found(HashMap<String, (Kind, i64, u64)>);

/// Looks through the picture folders of `cache`. It takes no index, so it holds nothing up while it
/// looks at tens of thousands of files.
pub fn scan(cache: &Path) -> Result<Found> {
    let mut found = HashMap::new();
    for (folder, _) in FOLDERS {
        let Some(dir) = true_folder(cache, folder) else { continue };
        for entry in std::fs::read_dir(&dir)?.flatten() {
            let Some(name) = entry.file_name().to_str().map(String::from) else { continue };
            let relative = format!("{folder}/{name}");
            let Some((kind, photo)) = read_name(&relative) else { continue };
            let Ok(meta) = entry.metadata() else { continue };
            let age = || SystemTime::now().duration_since(meta.modified().ok()?).ok();
            if !meta.is_file() || (kind == Kind::Part && age().is_none_or(|a| a < PART_AGE)) {
                continue;
            }
            found.insert(relative, (kind, photo, meta.len()));
        }
    }
    Ok(Found(found))
}

/// A picture folder's true path, when it is really there under `cache`: none for one that is a link
/// to somewhere else.
fn true_folder(cache: &Path, folder: &str) -> Option<PathBuf> {
    FOLDERS.iter().find(|(f, _)| *f == folder)?;
    let wanted = under(&cache.canonicalize().ok()?, folder);
    let real = wanted.canonicalize().ok()?;
    crate::fsops::same_path(&real, &wanted).then_some(real)
}

/// `relative`, as the index has it (with `/`), under `cache`.
fn under(cache: &Path, relative: &str) -> PathBuf {
    relative.split('/').fold(cache.to_path_buf(), |p, part| p.join(part))
}

/// The kind and the photo of a copy from its place under the cache; None for anything else. A name
/// starts with the photo's id and holds only what Pickadee puts in one.
fn read_name(relative: &str) -> Option<(Kind, i64)> {
    let (folder, name) = relative.rsplit_once('/')?;
    let kind = FOLDERS.iter().find(|(f, _)| *f == folder)?.1;
    if !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-') {
        return None;
    }
    let digits = name.bytes().take_while(u8::is_ascii_digit).count();
    let photo = name[..digits].parse().ok()?;
    match name.rsplit_once('.')?.1 {
        "part" => Some((Kind::Part, photo)),
        "jpg" => Some((kind, photo)),
        // A raw keeps its original's extension: `<id>.arw`, nothing between.
        ext if kind == Kind::Raw
            && name.len() == digits + 1 + ext.len()
            && (2..=5).contains(&ext.len())
            && ext.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) =>
        {
            Some((kind, photo))
        }
        _ => None,
    }
}

fn open_file(path: &Path) -> Result<Connection> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    db.execute_batch(SCHEMA)?;
    let sound: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    anyhow::ensure!(sound == "ok", "it is damaged: {sound}");
    Ok(db)
}
