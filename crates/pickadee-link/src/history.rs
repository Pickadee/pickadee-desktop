//! When Training trained, from its `training\history.jsonl` (spec 4.6). The lines are Training's
//! (its own `history`); Desktop needs only their times, so a newer Training may add to them.

use std::path::Path;

use serde::Deserialize;

use crate::files::{HISTORY_FILE, training_dir};

#[derive(Deserialize)]
struct Line {
    at: String,
}

/// The time of every line that reads (RFC 3339, as written), oldest first.
pub fn times(data: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(training_dir(data).join(HISTORY_FILE)) else { return Vec::new() };
    text.lines().filter_map(|l| serde_json::from_str::<Line>(l).ok()).map(|l| l.at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_times_are_read_whatever_else_a_line_holds() {
        let dir = tempfile::tempdir().unwrap();
        assert!(times(dir.path()).is_empty());
        let text = "{\"at\":\"a\",\"outcome\":\"new to Desktop\"}\n{half a li\n{\"at\":\"b\"}\n";
        crate::files::write_whole(&training_dir(dir.path()).join(HISTORY_FILE), text.as_bytes()).unwrap();
        assert_eq!(times(dir.path()), ["a", "b"]);
    }
}
