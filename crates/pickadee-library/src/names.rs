//! Photos by file name, camera and lens, for the search bar. SQLite's full-text search holds the
//! file names, every three letters of them, kept in step by triggers (schema V24). Cameras and lenses are a
//! few dozen pairs over the whole catalog: they are compared here and their photos read from an index. In
//! the full-text search too, a name would be sought through every photo of a camera whose number it holds
//! (DSC06700 among an ILCE-6700's), which took 70 ms and more.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::types::Value;
use rusqlite::{Row, params_from_iter};

use crate::Library;
use crate::model::{EventId, PhotoId};

#[derive(Clone, Debug, PartialEq)]
pub struct NamedPhoto {
    pub photo: PhotoId,
    pub event: EventId,
    pub event_name: String,
    /// EXIF orientation, 1 to 8.
    pub orientation: u16,
    /// The file's name as the camera gave it.
    pub name: String,
    pub camera: Option<String>,
    pub lens: Option<String>,
}

/// The full-text search finds nothing shorter.
const GRAM: usize = 3;

const FOUND: &str = "SELECT p.id, p.event_id, e.name, p.orientation, p.original_name, p.camera, p.lens";
const SHOWN: &str = "p.missing = 0 AND e.hidden_at IS NULL";
const HAS_WORD: &str = " AND instr(lower(p.original_name), ?) > 0";
/// So few photos can each be read at once.
const FEW: i64 = 5_000;
const SOME: i64 = 10_000;

fn found(r: &Row) -> rusqlite::Result<NamedPhoto> {
    Ok(NamedPhoto {
        photo: PhotoId(r.get(0)?),
        event: EventId(r.get(1)?),
        event_name: r.get(2)?,
        orientation: r.get(3)?,
        name: r.get(4)?,
        camera: r.get(5)?,
        lens: r.get(6)?,
    })
}

/// The full-text search's question for the names with every one of `words` it can find, if any.
fn matching(words: &[String]) -> Option<String> {
    let long = words.iter().filter(|w| w.chars().count() >= GRAM);
    let quoted: Vec<String> = long.map(|w| format!("\"{}\"", w.replace('"', "\"\""))).collect();
    (!quoted.is_empty()).then(|| quoted.join(" AND "))
}

type Gear = (Option<String>, Option<String>);

impl Library {
    /// The photos with every word of `text` in their file name, camera or lens, in `event` or in every
    /// event: `limit` at most, those with all of it in the name first, then the last added.
    ///
    /// shortcut: over every event, a word of one or two letters is sought in cameras and lenses, and in
    /// the last `SOME` names the longer words found; alone it finds no name. An index of every two letters
    /// if that is ever missed.
    pub fn photos_named(&self, text: &str, event: Option<EventId>, limit: usize) -> Result<Vec<NamedPhoto>> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        // "in" or "fe" alone is the start of a sentence, not a lens; "R5" is a camera.
        if !words.iter().any(|w| w.chars().count() >= GRAM || w.contains(|c: char| c.is_ascii_digit())) {
            return Ok(vec![]);
        }
        let mut out = match event {
            Some(event) => self.named_in(event, &words)?,
            None => self.named_anywhere(&words, limit)?,
        };
        let in_name = |p: &NamedPhoto| words.iter().all(|w| p.name.to_lowercase().contains(w));
        out.sort_by_key(|p| (!in_name(p), std::cmp::Reverse(p.photo.0)));
        out.dedup_by_key(|p| p.photo);
        out.truncate(limit);
        Ok(out)
    }

    fn named_in(&self, event: EventId, words: &[String]) -> Result<Vec<NamedPhoto>> {
        let sql = format!("{FOUND} FROM photos p JOIN events e ON e.id = p.event_id WHERE p.event_id = ?1 AND {SHOWN}");
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let mut out: Vec<NamedPhoto> = stmt.query_map([event.0], found)?.collect::<rusqlite::Result<_>>()?;
        out.retain(|p| {
            let has = |s: &str, w: &String| s.to_lowercase().contains(w);
            let gear = |w| [&p.camera, &p.lens].into_iter().flatten().any(|g| has(g, w));
            words.iter().all(|w| has(&p.name, w) || gear(w))
        });
        Ok(out)
    }

    fn named_anywhere(&self, words: &[String], limit: usize) -> Result<Vec<NamedPhoto>> {
        let mut out = self.by_name(words, None, limit)?;
        // The words a camera and lens don't have are in the name: each set of them once, with its gear.
        let mut left: HashMap<Vec<String>, Vec<Gear>> = HashMap::new();
        for gear in self.gear()? {
            let lower = [&gear.0, &gear.1].map(|g| g.as_deref().unwrap_or_default().to_lowercase());
            let rest: Vec<String> = words.iter().filter(|w| !lower.iter().any(|g| g.contains(*w))).cloned().collect();
            // None of the words is in it: the names alone, done above.
            if rest.len() < words.len() {
                left.entry(rest).or_default().push(gear);
            }
        }
        for (rest, gear) in left {
            // The names are looked through when they are few, or when the gear's photos aren't: some are
            // soon met among them then.
            let names = !rest.is_empty() && self.few_named(&rest)?;
            let mut many = vec![];
            for g in gear {
                if names || (!rest.is_empty() && !self.few_with(&g)?) {
                    many.push(g);
                } else {
                    out.extend(self.by_gear(&g, &rest, limit)?);
                }
            }
            if !many.is_empty() {
                out.extend(self.by_name(&rest, Some(&many), limit)?);
            }
        }
        Ok(out)
    }

    /// Whether few names have every one of `words`, as far as the full-text search tells.
    fn few_named(&self, words: &[String]) -> Result<bool> {
        let Some(text) = matching(words) else { return Ok(true) };
        let sql = "SELECT count(*) FROM (SELECT 1 FROM photo_names WHERE photo_names MATCH ?1 LIMIT ?2)";
        let n: i64 = self.conn.prepare_cached(sql)?.query_row((text, FEW), |r| r.get(0))?;
        Ok(n < FEW)
    }

    fn few_with(&self, (camera, lens): &Gear) -> Result<bool> {
        let sql = "SELECT count(*) FROM (SELECT 1 FROM photos WHERE camera IS ?1 AND lens IS ?2 LIMIT ?3)";
        let n: i64 = self.conn.prepare_cached(sql)?.query_row((camera, lens, FEW), |r| r.get(0))?;
        Ok(n < FEW)
    }

    /// The last added photos taken with `gear`, with every one of `words` in their name.
    fn by_gear(&self, (camera, lens): &Gear, words: &[String], limit: usize) -> Result<Vec<NamedPhoto>> {
        let sql = format!(
            "{FOUND} FROM photos p JOIN events e ON e.id = p.event_id
             WHERE p.camera IS ? AND p.lens IS ? AND {SHOWN}{} ORDER BY p.id DESC LIMIT ?",
            HAS_WORD.repeat(words.len())
        );
        let mut args = vec![Value::from(camera.clone()), Value::from(lens.clone())];
        args.extend(words.iter().cloned().map(Value::from));
        args.push(Value::from(limit as i64));
        let mut stmt = self.conn.prepare_cached(&sql)?;
        Ok(stmt.query_map(params_from_iter(args), found)?.collect::<rusqlite::Result<_>>()?)
    }

    /// The last added photos with every one of `words` in their name, taken with one of `gear`.
    fn by_name(&self, words: &[String], gear: Option<&[Gear]>, limit: usize) -> Result<Vec<NamedPhoto>> {
        let Some(text) = matching(words) else { return Ok(vec![]) };
        let short: Vec<&String> = words.iter().filter(|w| w.chars().count() < GRAM).collect();
        let last = if short.is_empty() { "" } else { "ORDER BY rowid DESC LIMIT ?" };
        let mut args = vec![Value::from(text)];
        args.extend((!short.is_empty()).then_some(Value::from(SOME)));
        let mut sql = format!(
            "{FOUND} FROM (SELECT rowid AS id FROM photo_names WHERE photo_names MATCH ? {last}) n
             CROSS JOIN photos p ON p.id = n.id JOIN events e ON e.id = p.event_id WHERE {SHOWN}"
        );
        for w in short {
            sql += HAS_WORD;
            args.push(Value::from(w.clone()));
        }
        if let Some(gear) = gear {
            sql += &format!(" AND ({})", vec!["(p.camera IS ? AND p.lens IS ?)"; gear.len()].join(" OR "));
            args.extend(gear.iter().flat_map(|(camera, lens)| [Value::from(camera.clone()), Value::from(lens.clone())]));
        }
        sql += " ORDER BY n.id DESC LIMIT ?";
        args.push(Value::from(limit as i64));
        let mut stmt = self.conn.prepare_cached(&sql)?;
        Ok(stmt.query_map(params_from_iter(args), found)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Every camera with every lens it was used with, hopping from one to the next in their index (a
    /// `DISTINCT` reads the whole of it). A camera's row without a lens may stand for no photo.
    fn gear(&self) -> Result<Vec<Gear>> {
        let mut stmt = self.conn.prepare_cached(
            "WITH RECURSIVE
             cameras(c) AS (
                 SELECT (SELECT min(camera) FROM photos)
                 UNION ALL SELECT (SELECT min(camera) FROM photos WHERE camera > c) FROM cameras WHERE c IS NOT NULL),
             gear(c, l) AS (
                 SELECT c, (SELECT min(lens) FROM photos WHERE camera IS c) FROM cameras
                 UNION ALL SELECT c, (SELECT min(lens) FROM photos WHERE camera IS c AND lens > l) FROM gear
                 WHERE l IS NOT NULL)
             SELECT c, l FROM gear",
        )?;
        Ok(stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Instant;

    use chrono::NaiveDate;

    use super::*;
    use crate::model::NewPhoto;

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 5, 23).unwrap()
    }

    fn add(lib: &Library, event: EventId, folder: &str, name: &str, camera: Option<&str>, lens: Option<&str>) -> PhotoId {
        let mut p = NewPhoto::new(event, Path::new(folder).join(name), name, 1, 1);
        (p.camera, p.lens) = (camera.map(Into::into), lens.map(Into::into));
        lib.add_photo(&p).unwrap()
    }

    fn names(lib: &Library, text: &str) -> Vec<String> {
        lib.photos_named(text, None, 50).unwrap().into_iter().map(|p| p.name).collect()
    }

    const LONG: Option<&str> = Some("FE 200-600mm F5.6-6.3 G OSS");

    fn catalog() -> (Library, EventId, EventId) {
        let lib = Library::open_in_memory().unwrap();
        let a = lib.create_event("Egrets", Path::new(r"D:\lib\a"), day(), day()).unwrap();
        let b = lib.create_event("Terns", Path::new(r"D:\lib\b"), day(), day()).unwrap();
        add(&lib, a, r"D:\lib\a", "DSC06700.ARW", Some("ILCE-7RM5"), LONG);
        add(&lib, a, r"D:\lib\a", "DSC04812.ARW", Some("ILCE-6700"), LONG);
        add(&lib, b, r"D:\lib\b", "DSC04813.ARW", Some("ILCE-6700"), Some("FE 90mm F2.8 Macro G OSS"));
        add(&lib, b, r"D:\lib\b", "3J2A0481.CR3", Some("Canon EOS R5"), None);
        add(&lib, b, r"D:\lib\b", "scan_1.jpg", None, None);
        (lib, a, b)
    }

    #[test]
    fn part_of_a_name_a_camera_or_a_lens_finds_its_photos() {
        let (lib, a, b) = catalog();
        assert_eq!(names(&lib, "0481"), ["3J2A0481.CR3", "DSC04813.ARW", "DSC04812.ARW"]);
        assert_eq!(names(&lib, "dsc04812"), ["DSC04812.ARW"]);
        // The name before the camera.
        assert_eq!(names(&lib, "6700"), ["DSC06700.ARW", "DSC04813.ARW", "DSC04812.ARW"]);
        assert_eq!(names(&lib, "200-600"), ["DSC04812.ARW", "DSC06700.ARW"]);
        assert_eq!(names(&lib, "r5"), ["3J2A0481.CR3"]);
        // Each word anywhere, and short ones in a name too.
        assert_eq!(names(&lib, "ilce-6700 macro"), ["DSC04813.ARW"]);
        assert_eq!(names(&lib, "6700 4812"), ["DSC04812.ARW"]);
        assert_eq!(names(&lib, "dsc 12"), ["DSC04812.ARW"]);
        assert_eq!(names(&lib, "canon 048"), ["3J2A0481.CR3"]);
        assert_eq!(names(&lib, "scan_1"), ["scan_1.jpg"]);
        for nothing in ["", "fe", "in", "zzzz", "dsc r5", "\"", "\" OR \"dsc", "original_name:dsc", "DSC*"] {
            assert_eq!(names(&lib, nothing), [""; 0], "{nothing}");
        }
        let of = |event, text| lib.photos_named(text, Some(event), 50).unwrap().len();
        assert_eq!((of(a, "6700"), of(b, "6700"), of(b, "r5"), of(b, "13")), (2, 1, 1, 1));
        assert_eq!(lib.photos_named("0481", None, 1).unwrap()[0].event_name, "Terns");
    }

    #[test]
    fn what_changes_in_the_catalog_changes_what_is_found() {
        let (lib, a, b) = catalog();
        let run = |sql: &str| lib.conn.execute_batch(sql).unwrap();
        run("UPDATE photos SET original_name = 'DSC09999.ARW' WHERE original_name = 'DSC04812.ARW'");
        assert_eq!((names(&lib, "4812").len(), names(&lib, "9999").len()), (0, 1));
        run("UPDATE photos SET missing = 1 WHERE original_name = 'DSC09999.ARW'");
        assert_eq!(names(&lib, "9999").len(), 0);
        run("UPDATE photos SET missing = 0, path = 'D:\\elsewhere\\DSC09999.ARW' WHERE original_name = 'DSC09999.ARW'");
        assert_eq!(names(&lib, "9999").len(), 1);
        lib.hide_event(b).unwrap();
        assert_eq!((names(&lib, "4813").len(), names(&lib, "canon").len()), (0, 0));
        run("DELETE FROM decisions WHERE photo_id = 2; DELETE FROM photos WHERE id = 2;");
        assert_eq!(names(&lib, "9999").len(), 0);
        add(&lib, a, r"D:\lib\a", "DSC07777.ARW", None, LONG);
        assert_eq!(names(&lib, "7777"), ["DSC07777.ARW"]);
        run("INSERT INTO photo_names(photo_names, rank) VALUES ('integrity-check', 1)");
    }

    /// `cargo test -p pickadee-library --release names:: -- --ignored --nocapture`: the catalog of a hundred
    /// thousand photos the task asks for, brought to V24 as an existing one is.
    #[test]
    #[ignore = "a measurement"]
    fn a_hundred_thousand_photos_answer_as_you_type() {
        const PHOTOS: usize = 100_000;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.db");
        let lib = Library::open(&path).unwrap();
        for i in 0..120 {
            lib.create_event(&format!("Event {i}"), Path::new(&format!(r"D:\lib\{i}")), day(), day()).unwrap();
        }
        let undo = "DROP TRIGGER photo_named; DROP TRIGGER photo_unnamed; DROP TRIGGER photo_renamed;
                    DROP TABLE photo_names; DROP INDEX photos_by_gear; DROP TABLE unreadable; PRAGMA user_version = 23;";
        lib.conn.execute_batch(undo).unwrap();
        lib.conn
            .execute_batch(&format!(
                "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < {PHOTOS} - 1)
                 INSERT INTO photos (event_id, path, original_name, camera, lens, size, xxh64, missing)
                 SELECT 1 + i * 120 / {PHOTOS}, printf('D:\\lib\\%d\\%d\\DSC%05d.ARW', i * 120 / {PHOTOS}, i, i % 100000),
                        printf('DSC%05d.ARW', i % 100000),
                        CASE WHEN i % 11 < 7 THEN 'ILCE-6700' WHEN i % 11 < 10 THEN 'ILCE-7RM5' ELSE 'Canon EOS R5' END,
                        CASE WHEN i % 13 < 8 THEN 'FE 200-600mm F5.6-6.3 G OSS' WHEN i % 13 < 12
                             THEN 'E 70-350mm F4.5-6.3 G OSS' ELSE 'FE 90mm F2.8 Macro G OSS' END, 1, '', i % 97 = 0
                 FROM n"
            ))
            .unwrap();
        drop(lib);
        let start = Instant::now();
        let lib = Library::open(&path).unwrap();
        println!("the migration over {PHOTOS} photos: {:?}", start.elapsed());
        drop(lib);
        measured(&path);
    }

    /// The same on a copy of a real catalog (`PICKADEE_CATALOG_COPY`, a file that may be changed).
    #[test]
    #[ignore = "a measurement"]
    fn a_real_catalog_copy_answers_as_you_type() {
        let Some(path) = std::env::var_os("PICKADEE_CATALOG_COPY") else { return };
        let start = Instant::now();
        let lib = Library::open(Path::new(&path)).unwrap();
        let count = |sql: &str| -> i64 { lib.conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        println!("opened in {:?}: {} photos", start.elapsed(), count("SELECT count(*) FROM photos"));
        lib.conn.execute("INSERT INTO photo_names(photo_names, rank) VALUES ('integrity-check', 1)", []).unwrap();
        println!("{} cameras with a lens", lib.gear().unwrap().len());
        measured(Path::new(&path));
    }

    /// Prints how long searches of the catalog at `path` take.
    fn measured(path: &Path) {
        let lib = Library::open_reader(path).unwrap();
        let texts = [
            "DSC04812", "0481", "6700", "ILCE", "ILCE-6700", "200-600", "macro", "DSC", ".arw", "r5", "zzzz", "dsc r5",
            "0481 6700", "dsc 6700 200-600", "4812 oss", "dsc r5 macro", "0481 r5",
        ];
        for text in texts {
            let mut times: Vec<_> = (0..20)
                .map(|_| {
                    let start = Instant::now();
                    let n = lib.photos_named(text, None, 201).unwrap().len();
                    (start.elapsed(), n)
                })
                .collect();
            let first = times[0].0;
            times.sort();
            println!("{text:18} {:4} found, first {first:?}, median {:?}, longest {:?}", times[0].1, times[10].0, times[19].0);
        }
        let start = Instant::now();
        let n = lib.photos_named("6700", Some(EventId(3)), 201).unwrap().len();
        println!("one event's: {n} found, {:?}", start.elapsed());
    }
}
