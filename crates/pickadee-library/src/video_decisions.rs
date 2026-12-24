//! A clip's verdict and stars (video review design, §4), in the catalog only: no file is written
//! beside a video. Every change is logged in `video_log`, grouped into actions that undo and redo
//! as a whole, apart from photo actions.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{OptionalExtension, params};

use crate::library::{Library, now};
use crate::model::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoChange {
    Verdict(Verdict),
    Stars(u8),
    /// Back to undecided, no stars.
    Clear,
}

/// The decision after `change`. Stars mark a clip kept; rejecting keeps its stars (unlike a
/// photo, spec §4); undecided and Clear take the stars away.
pub fn apply_video(d: VideoDecision, change: VideoChange) -> VideoDecision {
    match change {
        VideoChange::Verdict(Verdict::Undecided) | VideoChange::Clear => VideoDecision::default(),
        VideoChange::Verdict(v) => VideoDecision { verdict: v, ..d },
        VideoChange::Stars(s) => {
            let stars = s.min(5);
            VideoDecision { verdict: if stars > 0 { Verdict::Keep } else { d.verdict }, stars }
        }
    }
}

fn field(d: VideoDecision, name: &str) -> String {
    match name {
        "verdict" => d.verdict.as_str().to_string(),
        _ => d.stars.to_string(),
    }
}

fn set_field(d: &mut VideoDecision, name: &str, value: &str) {
    match name {
        "verdict" => d.verdict = Verdict::parse(value).unwrap_or(Verdict::Undecided),
        _ => d.stars = value.parse().unwrap_or(0),
    }
}

impl Library {
    /// A clip's decision; undecided with no stars when it was never decided. An id that is no
    /// clip reads as undecided too (a write for it is refused by the foreign key).
    pub fn video_decision(&self, video: VideoId) -> Result<VideoDecision> {
        let row = self
            .conn
            .query_row("SELECT verdict, stars FROM video_decisions WHERE video_id = ?1", [video.0], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })
            .optional()?;
        Ok(row.map_or_else(VideoDecision::default, |(v, s)| VideoDecision {
            verdict: Verdict::parse(&v).unwrap_or(Verdict::Undecided),
            stars: s as u8,
        }))
    }

    /// Every decided clip of the event (the others are undecided, no stars).
    pub fn video_decisions(&self, event: EventId) -> Result<HashMap<VideoId, VideoDecision>> {
        let mut stmt = self.conn.prepare(
            "SELECT d.video_id, d.verdict, d.stars FROM video_decisions d JOIN videos v ON v.id = d.video_id
             WHERE v.event_id = ?1",
        )?;
        let rows = stmt
            .query_map([event.0], |r| {
                Ok((
                    VideoId(r.get(0)?),
                    VideoDecision {
                        verdict: Verdict::parse(&r.get::<_, String>(1)?).unwrap_or(Verdict::Undecided),
                        stars: r.get::<_, i64>(2)? as u8,
                    },
                ))
            })?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(rows)
    }

    /// Applies `change` and logs it as one action; None when nothing changed.
    pub fn decide_video(&self, video: VideoId, change: VideoChange, source: Source) -> Result<Option<VideoActionId>> {
        let before = self.video_decision(video)?;
        let after = apply_video(before, change);
        let tx = self.conn.unchecked_transaction()?;
        let action = write_video_decision(&tx, video, before, after, source, None)?;
        tx.commit()?;
        Ok(action)
    }

    pub fn undo_video(&self, action: VideoActionId) -> Result<Option<VideoActionId>> {
        self.replay_video(action, true)
    }

    pub fn redo_video(&self, action: VideoActionId) -> Result<Option<VideoActionId>> {
        self.replay_video(action, false)
    }

    /// Every clip an action changed, in the order it changed them.
    pub fn video_action_videos(&self, action: VideoActionId) -> Result<Vec<VideoId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT video_id FROM video_log WHERE action_id = ?1 GROUP BY video_id ORDER BY MIN(id)")?;
        let rows = stmt.query_map([action.0], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().map(VideoId).collect())
    }

    fn replay_video(&self, action: VideoActionId, backwards: bool) -> Result<Option<VideoActionId>> {
        let rows: Vec<(i64, String, String, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT video_id, field, before, after FROM video_log WHERE action_id = ?1 ORDER BY id")?;
            stmt.query_map([action.0], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut videos: Vec<i64> = Vec::new();
        for r in &rows {
            if !videos.contains(&r.0) {
                videos.push(r.0);
            }
        }
        let source = if backwards { Source::Undo } else { Source::Redo };
        let tx = self.conn.unchecked_transaction()?;
        let mut out = None;
        for v in videos {
            let before = self.video_decision(VideoId(v))?;
            let mut after = before;
            let mut mine: Vec<_> = rows.iter().filter(|r| r.0 == v).collect();
            if backwards {
                mine.reverse();
            }
            for (_, name, old, new) in mine {
                set_field(&mut after, name, if backwards { old } else { new });
            }
            out = write_video_decision(&tx, VideoId(v), before, after, source, out)?.or(out);
        }
        tx.commit()?;
        Ok(out)
    }
}

/// Stores `after` and logs what changed from `before`, under `action` (None: the next free id).
fn write_video_decision(
    conn: &rusqlite::Connection,
    video: VideoId,
    before: VideoDecision,
    after: VideoDecision,
    source: Source,
    action: Option<VideoActionId>,
) -> Result<Option<VideoActionId>> {
    let changed: Vec<(&str, String, String)> = ["verdict", "stars"]
        .iter()
        .map(|n| (*n, field(before, n), field(after, n)))
        .filter(|(_, b, a)| b != a)
        .collect();
    if changed.is_empty() {
        return Ok(None);
    }
    let action = match action {
        Some(a) => a.0,
        None => conn.query_row("SELECT COALESCE(MAX(action_id), 0) + 1 FROM video_log", [], |r| r.get(0))?,
    };
    let at = now();
    for (name, b, a) in &changed {
        conn.execute(
            "INSERT INTO video_log (action_id, at, video_id, field, before, after, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![action, at, video.0, name, b, a, source.as_str()],
        )?;
    }
    conn.execute(
        "INSERT INTO video_decisions (video_id, verdict, stars, updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(video_id) DO UPDATE SET verdict = excluded.verdict, stars = excluded.stars,
                                             updated_at = excluded.updated_at",
        params![video.0, after.verdict.as_str(), after.stars, at],
    )?;
    Ok(Some(VideoActionId(action)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use std::path::Path;

    fn two_clips() -> (Library, EventId, VideoId, VideoId) {
        let lib = Library::open_in_memory().unwrap();
        let d = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
        let event = lib.create_event("Bay", Path::new(r"D:\e"), d, d).unwrap();
        let clip = |name: &str, ms: i64| NewVideo {
            event,
            path: Path::new(r"D:\e\camera\Video").join(name),
            original_name: name.into(),
            captured: None,
            captured_ms: Some(ms),
            camera: None,
            lens: None,
            duration_ms: None,
            size: 10,
            xxh64: 1,
            proxy: None,
            sidecar: None,
        };
        let a = lib.add_video(&clip("C1.MP4", 1)).unwrap();
        let b = lib.add_video(&clip("C2.MP4", 2)).unwrap();
        (lib, event, a, b)
    }

    #[test]
    fn the_rules() {
        let u = VideoDecision::default();
        let kept3 = apply_video(u, VideoChange::Stars(3));
        assert_eq!(kept3, VideoDecision { verdict: Verdict::Keep, stars: 3 }, "stars mark it kept");
        assert_eq!(
            apply_video(kept3, VideoChange::Verdict(Verdict::Reject)),
            VideoDecision { verdict: Verdict::Reject, stars: 3 },
            "rejecting keeps its stars"
        );
        assert_eq!(apply_video(kept3, VideoChange::Stars(0)), VideoDecision { verdict: Verdict::Keep, stars: 0 });
        assert_eq!(apply_video(kept3, VideoChange::Clear), u);
        assert_eq!(apply_video(u, VideoChange::Stars(9)).stars, 5);
    }

    #[test]
    fn decisions_are_logged_undone_and_redone() {
        let (lib, event, a, b) = two_clips();
        assert_eq!(lib.video_decision(a).unwrap(), VideoDecision::default(), "never decided");
        let one = lib.decide_video(a, VideoChange::Stars(4), Source::User).unwrap().unwrap();
        let two = lib.decide_video(b, VideoChange::Verdict(Verdict::Reject), Source::User).unwrap().unwrap();
        assert_ne!(one, two);
        assert_eq!(lib.decide_video(b, VideoChange::Verdict(Verdict::Reject), Source::User).unwrap(), None);
        assert_eq!(lib.video_decisions(event).unwrap().len(), 2);

        lib.undo_video(one).unwrap();
        assert_eq!(lib.video_decision(a).unwrap(), VideoDecision::default());
        lib.redo_video(one).unwrap();
        assert_eq!(lib.video_decision(a).unwrap(), VideoDecision { verdict: Verdict::Keep, stars: 4 });
        assert_eq!(lib.video_action_videos(two).unwrap(), vec![b]);
    }

    #[test]
    fn clips_never_touch_photo_decisions() {
        let (lib, _event, a, _b) = two_clips();
        lib.decide_video(a, VideoChange::Stars(5), Source::User).unwrap();
        let n: i64 = lib.conn.query_row("SELECT COUNT(*) FROM decision_log", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "the photo log is untouched");
    }
}
