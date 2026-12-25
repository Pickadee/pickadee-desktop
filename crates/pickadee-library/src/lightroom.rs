//! Lightroom (cloud)'s library as the desktop app keeps it on this computer (spec 2026-11-18 §3.3):
//! `%LOCALAPPDATA%\Adobe\Lightroom CC\Data\<account>\Managed Catalog.wfindex`, SQLite. Read only,
//! never written. Its `assets` table lists the whole cloud library, the phone's photos too, once
//! the desktop app has synced.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{NaiveDateTime, Timelike};
use rusqlite::{Connection, OpenFlags};

use crate::handoff::{Keeper, stem};

pub const FILE_NAME: &str = "Managed Catalog.wfindex";

/// The newest `Managed Catalog.wfindex` under `data` (`…\Adobe\Lightroom CC\Data`), one per
/// signed-in account; None when there is none.
pub fn find(data: &Path) -> Option<PathBuf> {
    std::fs::read_dir(data)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path().join(FILE_NAME))
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f)))
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, f)| f)
}

/// Lightroom's photos by file stem (lower-cased): the capture times (to the second, local wall
/// time) of the assets with that stem.
#[derive(Debug, Default)]
pub struct Index {
    /// Sorted, so the names starting with a camera stem are one range.
    by_stem: BTreeMap<String, HashSet<Option<NaiveDateTime>>>,
    pub assets: usize,
}

/// `2026-11-14T16:50:02.892+08:00` → 2026-11-14 16:50:02 (the wall time, offset dropped).
pub fn wall_second(capture: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(capture.get(..19)?, "%Y-%m-%dT%H:%M:%S").ok()
}

/// `path` as an SQLite `file:` URI, without a query: `C:\a b\x.db` → `file:///C:/a%20b/x.db`.
/// Forward slashes; `%`, space, `#`, `?` (and other bytes outside a safe set) percent-encoded.
fn file_uri(path: &Path) -> String {
    let text = path.to_string_lossy();
    // `\\?\C:\…` (a verbatim path) is `C:\…`; `\\?\UNC\server\share` is `\\server\share`.
    let text = match text.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(unc) => format!(r"\\{unc}"),
            None => rest.to_string(),
        },
        None => text.to_string(),
    };
    let slashed = text.replace('\\', "/");
    // `C:/…` → `file:///C:/…`; `/x` → `file:///x`; a UNC `//server/share/…` → `file:////server/share/…`.
    let mut out = String::from(if slashed.starts_with('/') { "file://" } else { "file:///" });
    for b in slashed.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `Index::read`'s error when the file opens but its `assets` table lacks `filename` or
/// `captureDate`: Lightroom changed how it stores its library (not a passing lock, so reading it
/// again won't help). Its columns as found.
#[derive(Debug)]
pub struct SchemaChanged(pub Vec<String>);

impl std::fmt::Display for SchemaChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Lightroom changed how it stores its library: `assets` has {:?}", self.0)
    }
}

impl std::error::Error for SchemaChanged {}

fn to_second(t: NaiveDateTime) -> NaiveDateTime {
    t.with_nanosecond(0).unwrap_or(t)
}

impl Index {
    pub fn from_rows(rows: impl IntoIterator<Item = (String, Option<String>)>) -> Index {
        let mut ix = Index::default();
        for (name, capture) in rows {
            ix.assets += 1;
            ix.by_stem.entry(stem(&name)).or_default().insert(capture.as_deref().and_then(wall_second));
        }
        ix
    }

    /// Reads `file`. Refuses a file whose `assets` table lacks `filename` or `captureDate`
    /// (Lightroom changed how it stores its library).
    ///
    /// Nothing is ever written beside Lightroom's file. The file is in WAL mode, and a read-only
    /// open of a WAL database still makes (or updates) `-wal` and `-shm` files next to it. So when
    /// there's no `-wal`, or an empty one (Lightroom closed, its WAL checkpointed away), the file is opened as
    /// `immutable`, which touches nothing; when there is one (Lightroom running) it is read through
    /// the WAL Lightroom keeps, so its newest imports are seen, waiting up to 2 s for its locks.
    pub fn read(file: &Path) -> Result<Index> {
        let mut wal = file.as_os_str().to_owned();
        wal.push("-wal");
        // An empty -wal holds nothing the file lacks (an earlier read-only open left it, or a
        // checkpoint emptied it): the file alone is the whole library.
        let running = std::fs::metadata(&wal).is_ok_and(|m| m.len() > 0);
        let query = if running { "?mode=ro" } else { "?mode=ro&immutable=1" };
        let uri = format!("{}{query}", file_uri(file));
        let c = Connection::open_with_flags(
            &uri,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("opening {}", file.display()))?;
        if running {
            c.busy_timeout(std::time::Duration::from_secs(2))?;
        }
        let columns: Vec<String> = c
            .prepare("SELECT name FROM pragma_table_info('assets')")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if !(columns.iter().any(|c| c == "filename") && columns.iter().any(|c| c == "captureDate")) {
            return Err(SchemaChanged(columns).into());
        }
        let mut stmt = c.prepare("SELECT filename, captureDate FROM assets WHERE filename IS NOT NULL")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Index::from_rows(rows))
    }

    /// Whether Lightroom has `k` (or its DNG `dng`).
    ///
    /// A keeper Pickadee renamed (its file's stem isn't the camera's) matches an asset named like its
    /// file or its DNG, by name alone: the library name already holds the capture time.
    ///
    /// Any keeper (renamed or not: it may have gone to Lightroom from the card before Pickadee renamed
    /// it) matches an asset named like the camera's file, or that name followed by `-` or `_`
    /// (PureRAW's DNG from before Pickadee, `DSC00015-DxO_DeepPRIME XD3.dng`), with the same capture
    /// second on both sides: camera names repeat every 10,000 frames.
    pub fn has(&self, k: &Keeper, dng: Option<&Path>) -> bool {
        let named = |p: &Path| p.file_name().and_then(|n| n.to_str()).map(stem);
        let camera = stem(&k.original_name);
        if named(&k.path).is_some_and(|s| s != camera)
            && [Some(k.path.as_path()), dng]
                .into_iter()
                .flatten()
                .filter_map(named)
                .any(|s| self.by_stem.contains_key(&s))
        {
            return true;
        }
        let Some(second) = k.captured.map(to_second) else { return false };
        self.by_stem
            .range::<str, _>((std::ops::Bound::Included(camera.as_str()), std::ops::Bound::Unbounded))
            .take_while(|(s, _)| s.starts_with(camera.as_str()))
            .any(|(s, times)| {
                let rest = &s[camera.len()..];
                (rest.is_empty() || rest.starts_with(['-', '_'])) && times.contains(&Some(second))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DxoChoice, EventId, PhotoId};

    fn at(s: &str) -> Option<NaiveDateTime> {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f").ok()
    }

    fn keeper(captured: Option<&str>) -> Keeper {
        Keeper {
            photo: PhotoId(1),
            event: EventId(1),
            path: PathBuf::from(r"\\nas\e\2026-11-14_165002_DSC00003.ARW"),
            original_name: "DSC00003.ARW".into(),
            captured: captured.and_then(at),
            iso: Some(3200),
            dxo: DxoChoice::Auto,
            stars: 0,
        }
    }

    #[test]
    fn capture_dates_are_read_to_the_second_in_wall_time() {
        assert_eq!(wall_second("2026-11-14T16:50:02.892+08:00"), at("2026-11-14 16:50:02"));
        assert_eq!(wall_second("2026-11-14T16:50:02Z"), at("2026-11-14 16:50:02"));
        assert_eq!(wall_second(""), None);
    }

    #[test]
    fn matching() {
        let lr = Index::from_rows([
            ("2026-11-14_165002_DSC00003.ARW".to_string(), Some("2026-11-14T16:50:02.892+08:00".to_string())),
            ("DSC00007.ARW".to_string(), Some("2026-11-14T17:00:00.100+08:00".to_string())),
            ("2026-11-14_170500_DSC00009-DxO_DeepPRIME XD3.dng".to_string(), None),
        ]);
        assert_eq!(lr.assets, 3);
        assert!(lr.has(&keeper(Some("2026-11-14 16:50:02.892")), None), "by library name and second");
        assert!(lr.has(&keeper(None), None), "library names are unique: the name is enough");
        // The library name already holds the time: an asset whose capture second differs (Lightroom
        // read another field, or a time zone) is still the same photo.
        assert!(lr.has(&keeper(Some("2026-11-14 16:50:03.000")), None), "Pickadee's name alone");
        // Added from the card before Pickadee (a found event keeps camera names): the camera's name,
        // and the second must match on both sides.
        let card = Keeper {
            path: PathBuf::from(r"\\nas\e\DSC00007.ARW"),
            original_name: "DSC00007.ARW".into(),
            ..keeper(Some("2026-11-14 17:00:00.100"))
        };
        assert!(lr.has(&card, None));
        assert!(!lr.has(&Keeper { captured: None, ..card.clone() }, None), "a camera name alone repeats");
        assert!(!lr.has(&Keeper { captured: at("2026-11-14 17:00:01"), ..card.clone() }, None), "another second");
        // A renamed keeper that went to Lightroom from the card before Pickadee renamed it: the camera
        // name, with the same second on both sides.
        let renamed = Keeper { path: PathBuf::from(r"\\nas\e\2026-11-14_170000_DSC00007.ARW"), ..card.clone() };
        assert!(lr.has(&renamed, None), "camera name and same second");
        assert!(!lr.has(&Keeper { captured: at("2026-11-14 17:00:01"), ..renamed.clone() }, None), "one second off");
        assert!(!lr.has(&Keeper { captured: None, ..renamed.clone() }, None), "no capture time");
        // Through its DNG.
        let hot = Keeper {
            path: PathBuf::from(r"\\nas\e\2026-11-14_170500_DSC00009.ARW"),
            original_name: "DSC00009.ARW".into(),
            ..keeper(Some("2026-11-14 17:05:00"))
        };
        let dng = Path::new(r"\\nas\e\denoised\2026-11-14_170500_DSC00009-DxO_DeepPRIME XD3.dng");
        assert!(lr.has(&hot, Some(dng)));
        assert!(!lr.has(&hot, None));
    }

    #[test]
    fn a_pureraw_dng_from_before_pickadee_matches_a_camera_named_keeper_by_second() {
        let lr = Index::from_rows([
            ("DSC00009-DxO_DeepPRIME XD3.dng".to_string(), Some("2026-11-14T17:05:00.300+08:00".to_string())),
            ("DSC000090-DxO_DeepPRIME XD3.dng".to_string(), Some("2026-11-14T17:06:00+08:00".to_string())),
        ]);
        let card = Keeper {
            path: PathBuf::from(r"\\nas\e\DSC00009.ARW"),
            original_name: "DSC00009.ARW".into(),
            ..keeper(Some("2026-11-14 17:05:00.300"))
        };
        assert!(lr.has(&card, None));
        assert!(!lr.has(&Keeper { captured: at("2026-11-14 17:05:01"), ..card.clone() }, None), "another second");
        assert!(!lr.has(&Keeper { captured: None, ..card.clone() }, None));
        // `DSC0000` is not `DSC00009`'s prefix-with-separator.
        let other = Keeper {
            path: PathBuf::from(r"\\nas\e\DSC0000.ARW"),
            original_name: "DSC0000.ARW".into(),
            ..keeper(Some("2026-11-14 17:05:00"))
        };
        assert!(!lr.has(&other, None));
    }

    /// Lightroom's library file sits in Adobe's folder: reading it must leave nothing beside it.
    #[test]
    fn reading_leaves_no_wal_or_shm_beside_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let account = dir.path().join("an account with spaces #1 100%");
        std::fs::create_dir_all(&account).unwrap();
        let file = account.join(FILE_NAME);
        let c = Connection::open(&file).unwrap();
        let mode: String = c.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0)).unwrap();
        assert_eq!(mode, "wal");
        c.execute_batch(
            "CREATE TABLE assets (docId INTEGER PRIMARY KEY, captureDate, filename);
             INSERT INTO assets (captureDate, filename) VALUES ('2026-11-14T16:50:02.892+08:00', 'DSC00003.ARW');",
        )
        .unwrap();
        drop(c);
        let beside = |ext: &str| account.join(format!("{FILE_NAME}-{ext}"));
        assert!(!beside("wal").exists() && !beside("shm").exists(), "closed cleanly");
        let lr = Index::read(&file).unwrap();
        assert_eq!(lr.assets, 1);
        assert!(!beside("wal").exists(), "a -wal was left beside Lightroom's file");
        assert!(!beside("shm").exists(), "a -shm was left beside Lightroom's file");

        // An empty -wal (left by an earlier read-only open, Lightroom closed) holds nothing to read:
        // still read as immutable, so no -shm appears and the -wal stays as it is.
        std::fs::write(beside("wal"), b"").unwrap();
        assert_eq!(Index::read(&file).unwrap().assets, 1);
        assert!(!beside("shm").exists(), "an empty -wal made the read touch a -shm");
        assert_eq!(std::fs::metadata(beside("wal")).unwrap().len(), 0);

        // Lightroom running: its newest rows are still in the -wal, and are seen.
        let lightroom = Connection::open(&file).unwrap();
        lightroom.execute_batch("PRAGMA wal_autocheckpoint=0; INSERT INTO assets (filename) VALUES ('DSC00004.ARW');").unwrap();
        assert!(beside("wal").exists());
        assert_eq!(Index::read(&file).unwrap().assets, 2);
    }

    #[test]
    fn file_uris() {
        assert_eq!(
            file_uri(Path::new(r"C:\Users\me\AppData\Local\Adobe\Lightroom CC\Data\x\Managed Catalog.wfindex")),
            "file:///C:/Users/me/AppData/Local/Adobe/Lightroom%20CC/Data/x/Managed%20Catalog.wfindex"
        );
        assert_eq!(file_uri(Path::new(r"D:\a#b?c%d\f")), "file:///D:/a%23b%3Fc%25d/f");
        assert_eq!(file_uri(Path::new(r"\\?\D:\x y\f")), "file:///D:/x%20y/f");
        assert_eq!(file_uri(Path::new(r"\\nas\share\f")), "file:////nas/share/f");
    }

    #[test]
    fn reads_a_library_file_and_refuses_another_schema() {
        let dir = tempfile::tempdir().unwrap();
        let account = dir.path().join("38aae2984dea4f949f178b84fe07d41e");
        std::fs::create_dir_all(&account).unwrap();
        let file = account.join(FILE_NAME);
        let c = Connection::open(&file).unwrap();
        c.execute_batch(
            "CREATE TABLE assets (docId INTEGER PRIMARY KEY, captureDate, filename, filenameLC);
             INSERT INTO assets (captureDate, filename) VALUES ('2026-11-14T16:50:02.892+08:00', 'DSC00003.ARW');
             INSERT INTO assets (captureDate, filename) VALUES (NULL, 'mmexport1.jpg');",
        )
        .unwrap();
        drop(c);
        std::fs::create_dir_all(dir.path().join("big_table_cache")).unwrap();
        assert_eq!(find(dir.path()), Some(file.clone()));
        let lr = Index::read(&file).unwrap();
        assert_eq!(lr.assets, 2);

        let other = dir.path().join("other.wfindex");
        Connection::open(&other).unwrap().execute_batch("CREATE TABLE assets (docId INTEGER PRIMARY KEY, name);").unwrap();
        let e = Index::read(&other).unwrap_err();
        assert!(format!("{e:#}").contains("changed how it stores"), "{e:#}");
        assert!(e.downcast_ref::<SchemaChanged>().is_some(), "a typed error, told apart from a lock: {e:#}");
        // A file that won't open (a lock, or not SQLite) is another error.
        let junk = dir.path().join("junk.wfindex");
        std::fs::write(&junk, b"not a database at all, just some bytes that are long enough").unwrap();
        let e = Index::read(&junk).unwrap_err();
        assert!(e.downcast_ref::<SchemaChanged>().is_none(), "{e:#}");
    }

    /// Reads the real file on this computer and prints what it holds (manual check; run with --ignored).
    #[test]
    #[ignore]
    fn the_real_library_on_this_pc() {
        let data = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join(r"Adobe\Lightroom CC\Data");
        let file = find(&data).expect("no Lightroom library on this computer");
        let lr = Index::read(&file).unwrap();
        println!("{}: {} assets, {} names", file.display(), lr.assets, lr.by_stem.len());
        assert!(lr.assets > 0);
    }
}
