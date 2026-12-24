//! Scene search vectors (`pickadee_engine::scene`): per photo, the scene model's embedding of the whole
//! frame and of the subject's square, as little-endian float16 blobs. Only a few frames per burst
//! have them.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::{OptionalExtension, params};

use crate::library::{Library, now};
use crate::model::{EventId, PhotoId};

/// One embedded photo, where it is, and its vectors.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneRow {
    pub photo: PhotoId,
    pub event: EventId,
    /// The photo's burst now; None for a photo not in one.
    pub burst: Option<i64>,
    pub frame: Vec<u8>,
    pub subject: Option<Vec<u8>>,
}

/// A photo found by a search: where it is, and how to show it upright.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneFound {
    pub event: EventId,
    pub event_name: String,
    /// EXIF orientation, 1 to 8.
    pub orientation: u16,
    pub burst: Option<i64>,
}

/// The user's correction of a photo's scene (schema V15): its burst goes to the scene of another
/// photo, or out into a scene of its own, numbered per event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneMove {
    To(PhotoId),
    Made(i64),
}

impl Library {
    /// The event's scene moves, by photo.
    pub fn scene_moves(&self, event: EventId) -> Result<HashMap<PhotoId, SceneMove>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.photo_id, m.target_photo, m.made FROM scene_moves m JOIN photos p ON p.id = m.photo_id
             WHERE p.event_id = ?1",
        )?;
        let rows = stmt.query_map([event.0], |r| {
            Ok((PhotoId(r.get(0)?), r.get::<_, Option<i64>>(1)?, r.get::<_, Option<i64>>(2)?))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            match row? {
                (p, Some(t), _) => out.insert(p, SceneMove::To(PhotoId(t))),
                (p, None, Some(m)) => out.insert(p, SceneMove::Made(m)),
                _ => None,
            };
        }
        Ok(out)
    }

    /// Moves the bursts of `photos` (every photo of each, so the move holds whatever frame stood
    /// for it) to the scene of `target`, or out into a new scene of their own (None). Returns the
    /// new scene's number, if one was made.
    pub fn move_to_scene(&self, photos: &[PhotoId], target: Option<PhotoId>) -> Result<Option<i64>> {
        let Some(first) = photos.first() else { return Ok(None) };
        let event = self.photo(*first)?.event;
        let tx = self.conn.unchecked_transaction()?;
        let made = match target {
            Some(_) => None,
            None => Some(tx.query_row(
                "SELECT COALESCE(MAX(m.made), 0) + 1 FROM scene_moves m JOIN photos p ON p.id = m.photo_id WHERE p.event_id = ?1",
                [event.0],
                |r| r.get::<_, i64>(0),
            )?),
        };
        let mut all = Vec::new();
        for p in photos {
            let burst: Option<i64> =
                tx.query_row("SELECT burst_id FROM photos WHERE id = ?1", [p.0], |r| r.get(0)).optional()?.flatten();
            match burst {
                Some(b) => all.extend(self.burst_photos(b)?),
                None => all.push(*p),
            }
        }
        let at = now();
        for p in all {
            tx.execute(
                "INSERT INTO scene_moves (photo_id, target_photo, made, at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (photo_id) DO UPDATE SET target_photo = excluded.target_photo, made = excluded.made, at = excluded.at",
                params![p.0, target.map(|t| t.0), made, at],
            )?;
        }
        tx.commit()?;
        Ok(made)
    }

    /// Stores the photo's vectors from `model`, replacing any it had.
    pub fn save_scene_vector(&self, photo: PhotoId, model: &str, frame: &[u8], subject: Option<&[u8]>) -> Result<()> {
        self.conn.execute(
            "INSERT INTO scene_vectors (photo_id, model, frame, subject, at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (photo_id) DO UPDATE
             SET model = excluded.model, frame = excluded.frame, subject = excluded.subject, at = excluded.at",
            params![photo.0, model, frame, subject, now()],
        )?;
        Ok(())
    }

    /// Which of `photos` have vectors from `model`.
    pub fn scene_embedded(&self, photos: &[PhotoId], model: &str) -> Result<HashSet<PhotoId>> {
        let mut stmt = self.conn.prepare_cached("SELECT 1 FROM scene_vectors WHERE photo_id = ?1 AND model = ?2")?;
        let mut out = HashSet::new();
        for &p in photos {
            if stmt.exists(params![p.0, model])? {
                out.insert(p);
            }
        }
        Ok(out)
    }

    /// Every vector from `model` of photos whose file is there, of `event` or of every event.
    pub fn scene_vectors(&self, model: &str, event: Option<EventId>) -> Result<Vec<SceneRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.event_id, p.burst_id, v.frame, v.subject FROM scene_vectors v
             JOIN photos p ON p.id = v.photo_id
             WHERE v.model = ?1 AND p.missing = 0 AND (?2 IS NULL OR p.event_id = ?2)",
        )?;
        let rows = stmt.query_map(params![model, event.map(|e| e.0)], |r| {
            Ok(SceneRow {
                photo: PhotoId(r.get(0)?),
                event: EventId(r.get(1)?),
                burst: r.get(2)?,
                frame: r.get(3)?,
                subject: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Gives `each` every photo whose file is there with its vectors from `model` (the frame's, the
    /// subject's), one row at a time: the search's index is made of tens of thousands of them.
    pub fn each_scene_vector(
        &self,
        model: &str,
        mut each: impl FnMut(PhotoId, EventId, &[u8], Option<&[u8]>),
    ) -> Result<()> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.event_id, v.frame, v.subject FROM scene_vectors v
             JOIN photos p ON p.id = v.photo_id
             WHERE v.model = ?1 AND p.missing = 0",
        )?;
        let mut rows = stmt.query([model])?;
        while let Some(r) = rows.next()? {
            each(PhotoId(r.get(0)?), EventId(r.get(1)?), r.get_ref(2)?.as_blob()?, r.get_ref(3)?.as_blob_or_null()?);
        }
        Ok(())
    }

    /// The vectors from `model` of the photos in `photo`'s burst (of `photo` alone when it is in none).
    pub fn burst_scene_vectors(&self, photo: PhotoId, model: &str) -> Result<Vec<SceneRow>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT p.id, p.event_id, p.burst_id, v.frame, v.subject FROM photos p
             JOIN scene_vectors v ON v.photo_id = p.id AND v.model = ?2
             WHERE p.missing = 0
               AND (p.id = ?1 OR p.burst_id = (SELECT burst_id FROM photos WHERE id = ?1))",
        )?;
        let rows = stmt.query_map(params![photo.0, model], |r| {
            Ok(SceneRow {
                photo: PhotoId(r.get(0)?),
                event: EventId(r.get(1)?),
                burst: r.get(2)?,
                frame: r.get(3)?,
                subject: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// What a search result shows of a photo; None once its file is gone, or it left the catalog.
    pub fn scene_found(&self, photo: PhotoId) -> Result<Option<SceneFound>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT p.event_id, e.name, p.orientation, p.burst_id
             FROM photos p JOIN events e ON e.id = p.event_id
             WHERE p.id = ?1 AND p.missing = 0",
        )?;
        let found = stmt.query_row([photo.0], |r| {
            Ok(SceneFound {
                event: EventId(r.get(0)?),
                event_name: r.get(1)?,
                orientation: r.get(2)?,
                burst: r.get(3)?,
            })
        });
        Ok(found.optional()?)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use chrono::NaiveDate;

    use super::*;
    use crate::model::NewPhoto;

    #[test]
    fn vectors_are_stored_per_photo_and_listed_by_event() {
        let lib = Library::open_in_memory().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 11, 15).unwrap();
        let a = lib.create_event("Cormorants", Path::new(r"D:\a"), day, day).unwrap();
        let b = lib.create_event("Swans", Path::new(r"D:\b"), day, day).unwrap();
        let ids: Vec<PhotoId> = [(a, 0), (a, 1), (b, 2)]
            .into_iter()
            .map(|(e, i)| lib.add_photo(&NewPhoto::new(e, format!(r"D:\x\DSC{i}.ARW").into(), &format!("DSC{i}.ARW"), 1, i)).unwrap())
            .collect();
        lib.save_scene_vector(ids[0], "m", &[1, 2], Some(&[3, 4])).unwrap();
        lib.save_scene_vector(ids[2], "m", &[5, 6], None).unwrap();
        lib.save_scene_vector(ids[0], "m", &[7, 8], None).unwrap();
        assert_eq!(lib.scene_embedded(&ids, "m").unwrap(), HashSet::from([ids[0], ids[2]]));
        assert!(lib.scene_embedded(&ids, "other").unwrap().is_empty(), "another model's vectors don't count");
        let rows = lib.scene_vectors("m", Some(a)).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].photo, rows[0].event, rows[0].frame.as_slice(), rows[0].subject.as_ref()), (ids[0], a, &[7u8, 8][..], None));
        assert_eq!(lib.scene_vectors("m", None).unwrap().len(), 2);
        let mut seen = vec![];
        lib.each_scene_vector("m", |p, e, frame, subject| seen.push((p, e, frame.to_vec(), subject.map(<[u8]>::to_vec))))
            .unwrap();
        seen.sort_by_key(|s| s.0.0);
        assert_eq!(seen, vec![(ids[0], a, vec![7, 8], None), (ids[2], b, vec![5, 6], None)], "the same, row by row");
        assert_eq!(lib.burst_scene_vectors(ids[2], "m").unwrap().len(), 1, "in no burst: its own");
        assert!(lib.burst_scene_vectors(ids[1], "m").unwrap().is_empty());
        let found = lib.scene_found(ids[2]).unwrap().unwrap();
        assert_eq!((found.event, found.event_name.as_str(), found.orientation, found.burst), (b, "Swans", 1, None));
        assert_eq!(lib.scene_found(PhotoId(999)).unwrap(), None, "not in the catalog");
        assert_eq!(lib.events_with_photos().unwrap(), HashSet::from([a, b]));
        lib.set_photo_missing(ids[2], true).unwrap();
        assert_eq!(lib.scene_vectors("m", None).unwrap().len(), 1, "a photo whose file is gone isn't searched");
    }

    #[test]
    fn a_scene_move_takes_the_whole_burst() {
        let lib = Library::open_in_memory().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 11, 21).unwrap();
        let e = lib.create_event("Kingfisher", Path::new(r"D:\k"), day, day).unwrap();
        let ids: Vec<PhotoId> = (0..4)
            .map(|i| lib.add_photo(&NewPhoto::new(e, format!(r"D:\k\DSC{i}.ARW").into(), &format!("DSC{i}.ARW"), 1, i)).unwrap())
            .collect();
        // Two bursts: 0 and 1, then 2 and 3.
        for (pos, pair) in [[ids[0], ids[1]], [ids[2], ids[3]]].iter().enumerate() {
            lib.conn.execute("INSERT INTO bursts (event_id, position) VALUES (?1, ?2)", params![e.0, pos as i64]).unwrap();
            let b = lib.conn.last_insert_rowid();
            for p in pair {
                lib.conn.execute("UPDATE photos SET burst_id = ?1 WHERE id = ?2", params![b, p.0]).unwrap();
            }
        }
        assert!(lib.scene_moves(e).unwrap().is_empty());
        assert_eq!(lib.move_to_scene(&[ids[1]], Some(ids[2])).unwrap(), None);
        let m = lib.scene_moves(e).unwrap();
        assert_eq!((m[&ids[0]], m[&ids[1]]), (SceneMove::To(ids[2]), SceneMove::To(ids[2])), "the whole burst");
        assert!(!m.contains_key(&ids[2]));
        // Out on its own: a new scene, numbered per event; moved again, the last move counts.
        assert_eq!(lib.move_to_scene(&[ids[3]], None).unwrap(), Some(1));
        assert_eq!(lib.move_to_scene(&[ids[0]], None).unwrap(), Some(2));
        let m = lib.scene_moves(e).unwrap();
        assert_eq!((m[&ids[2]], m[&ids[1]]), (SceneMove::Made(1), SceneMove::Made(2)));
    }
}
