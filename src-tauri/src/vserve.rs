//! A clip for the web view (video review design, §6): the original or the proxy by byte ranges,
//! read from the library as asked (a seek reads only what it shows; nothing is copied to this computer
//! or transcoded), and its thumbnail from the cache.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result};
use tauri::http::{Response, StatusCode, header};

use crate::protocol::{base, text};

/// The most one answer carries: the web view asks again for the rest.
pub const CHUNK: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// No range asked and the file fits in one answer.
    Whole,
    /// Bytes `start..=end`.
    Range(u64, u64),
    /// A range that starts past the end.
    Unsatisfiable,
}

/// What to answer for a `Range` header on a file of `len` bytes, at most `cap` bytes at a time.
/// `bytes=a-b`, `bytes=a-` and `bytes=-n` (the last n); anything else is read as no range. No
/// range on a file bigger than `cap` answers its first `cap` bytes as a range.
pub fn part(range: Option<&str>, len: u64, cap: u64) -> Part {
    let spec = range.and_then(|r| r.trim().strip_prefix("bytes=")).and_then(|s| s.split(',').next());
    let Some((a, b)) = spec.and_then(|s| s.split_once('-')) else {
        return if len <= cap { Part::Whole } else { Part::Range(0, cap - 1) };
    };
    let (start, end) = match (a.trim().parse::<u64>().ok(), b.trim().parse::<u64>().ok()) {
        (Some(s), Some(e)) => (s, e.min(len.saturating_sub(1))),
        (Some(s), None) => (s, len.saturating_sub(1)),
        (None, Some(n)) => (len.saturating_sub(n), len.saturating_sub(1)),
        (None, None) => return if len <= cap { Part::Whole } else { Part::Range(0, cap - 1) },
    };
    if len == 0 || start >= len || start > end {
        return Part::Unsatisfiable;
    }
    Part::Range(start, end.min(start + cap - 1))
}

/// The MIME type of a clip by its extension.
pub fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("mov") => "video/quicktime",
        _ => "video/mp4",
    }
}

/// The answer for `path` and a `Range` header.
pub fn serve(path: &Path, range: Option<&str>) -> Result<Response<Vec<u8>>> {
    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(text(StatusCode::NOT_FOUND, format!("{} is not there", path.display())));
        }
        Err(e) => return Err(e).with_context(|| format!("opening {}", path.display())),
    };
    let len = file.metadata()?.len();
    let ok = |status| base(status, mime(path)).header(header::ACCEPT_RANGES, "bytes");
    match part(range, len, CHUNK) {
        Part::Whole => {
            let mut body = Vec::with_capacity(len as usize);
            file.read_to_end(&mut body)?;
            Ok(ok(StatusCode::OK).header(header::CONTENT_LENGTH, len).body(body)?)
        }
        Part::Range(start, end) => {
            let n = end - start + 1;
            let mut body = vec![0; n as usize];
            file.seek(SeekFrom::Start(start))?;
            file.read_exact(&mut body).with_context(|| format!("reading {}", path.display()))?;
            Ok(ok(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"))
                .header(header::CONTENT_LENGTH, n)
                .body(body)?)
        }
        Part::Unsatisfiable => Ok(base(StatusCode::RANGE_NOT_SATISFIABLE, "text/plain; charset=utf-8")
            .header(header::CONTENT_RANGE, format!("bytes */{len}"))
            .body(Vec::new())?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(part(None, 10, 100), Part::Whole);
        assert_eq!(part(None, 1000, 100), Part::Range(0, 99), "a big file without a range: its start");
        assert_eq!(part(Some("bytes=0-"), 1000, 100), Part::Range(0, 99), "capped");
        assert_eq!(part(Some("bytes=10-19"), 1000, 100), Part::Range(10, 19));
        assert_eq!(part(Some("bytes=990-2000"), 1000, 100), Part::Range(990, 999), "clipped to the end");
        assert_eq!(part(Some("bytes=-5"), 1000, 100), Part::Range(995, 999), "the last bytes");
        assert_eq!(part(Some("bytes=1000-"), 1000, 100), Part::Unsatisfiable, "past the end");
        assert_eq!(part(Some("bytes=5-2"), 1000, 100), Part::Unsatisfiable);
        assert_eq!(part(Some("items=0-1"), 10, 100), Part::Whole, "not bytes: no range");
    }

    #[test]
    fn a_file_whole_in_part_and_missing() {
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("C1.MP4");
        std::fs::write(&clip, b"0123456789").unwrap();
        let whole = serve(&clip, None).unwrap();
        assert_eq!((whole.status(), whole.body().as_slice()), (StatusCode::OK, &b"0123456789"[..]));
        let r = serve(&clip, Some("bytes=2-4")).unwrap();
        assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(r.headers()[header::CONTENT_RANGE], "bytes 2-4/10");
        assert_eq!(r.body().as_slice(), b"234");
        assert_eq!(serve(&clip, Some("bytes=10-")).unwrap().status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(serve(&dir.path().join("gone.MP4"), None).unwrap().status(), StatusCode::NOT_FOUND);
        assert_eq!(mime(Path::new("a.MOV")), "video/quicktime");
    }
}
