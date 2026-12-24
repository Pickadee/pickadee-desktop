//! Sample labels (spec §14): `<verdict>__<original>` or `<verdict>__<reasons>__<original>`.
//! Read by the eval tool.

use pickadee_library::Reason;
use serde::Serialize;

pub const VERDICTS: &[&str] = &["best", "keep", "reject"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Label {
    pub verdict: String,
    pub reasons: Vec<String>,
    pub original: String,
}

impl Label {
    /// Keepers are `best` and `keep`.
    pub fn is_keeper(&self) -> bool {
        self.verdict != "reject"
    }
}

/// A sample's label from its file name; None when the name doesn't follow the rule.
pub fn parse_label(file_name: &str) -> Option<Label> {
    let parts: Vec<&str> = file_name.split("__").collect();
    let (verdict, reasons, original): (&str, Vec<String>, &str) = match parts.as_slice() {
        [v, o] => (v, Vec::new(), o),
        [v, r, o] => (v, r.split('+').map(String::from).collect(), o),
        _ => return None,
    };
    let valid = VERDICTS.contains(&verdict)
        && !original.is_empty()
        && reasons.iter().all(|r| Reason::parse(r).is_some())
        && (verdict == "reject") == !reasons.is_empty();
    valid.then(|| Label { verdict: verdict.to_string(), reasons, original: original.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_follow_the_naming_rule() {
        assert_eq!(parse_label("best__DSC03743.ARW").unwrap().verdict, "best");
        let r = parse_label("reject__soft-eye+overexposed__DSC07711.ARW").unwrap();
        assert_eq!((r.reasons.len(), r.original.as_str()), (2, "DSC07711.ARW"));
        assert!(parse_label("keep__2026-05-23_094305_DSC03933.ARW").is_some());
        assert!(parse_label("reject__DSC1.ARW").is_none(), "a reject needs a reason");
        assert!(parse_label("keep__soft__DSC1.ARW").is_none(), "only rejects have reasons");
        assert!(parse_label("reject__blurry__DSC1.ARW").is_none(), "unknown reason");
        assert!(parse_label("maybe__DSC1.ARW").is_none());
        assert!(parse_label("DSC1.ARW").is_none());
    }

    #[test]
    fn keepers_are_best_and_keep() {
        assert!(parse_label("best__A.ARW").unwrap().is_keeper());
        assert!(!parse_label("reject__soft__A.ARW").unwrap().is_keeper());
    }
}
