//! `pickadee-cli region --names <file>` (plan 2g): guesses each event's countries from its name, one name
//! per line, with `models\species\places.json`, as the app does for events nobody set. Prints one
//! line per name (the name, the codes or "-", why) and a count by rule.

use std::path::Path;

use anyhow::{Context, Result};
use pickadee_engine::places::Places;

/// The rules in order, and "none".
const RULES: [(&str, &str); 5] =
    [("country", "country"), ("place", "place"), ("words", "your words"), ("town", "town"), ("none", "none")];

/// The name without a leading date ("2026-02_Tanzania": "Tanzania"), as the prototype prints it.
fn strip_date(name: &str) -> &str {
    name.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_' || c == '-')
}

pub fn run(names: &Path) -> Result<()> {
    let dir = pickadee_engine::models::dir().context("no models folder")?.join("species");
    let places = Places::load(&dir)?;
    let text = std::fs::read_to_string(names).with_context(|| format!("reading {}", names.display()))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let names: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(strip_date).collect();
    let events: Vec<(&str, Option<&[String]>)> = names.iter().map(|n| (*n, None)).collect();
    let mut counts = [0usize; RULES.len()];
    for (name, found) in names.iter().zip(places.guess_all(&events)) {
        let rule = found.as_ref().map_or("none", |f| f.rule);
        if let Some(i) = RULES.iter().position(|(r, _)| *r == rule) {
            counts[i] += 1;
        }
        match found {
            Some(f) => println!("{name:45} {} {}", f.codes.join(","), f.why),
            None => println!("{name:45} -"),
        }
    }
    let by_rule: Vec<String> = RULES.iter().zip(counts).map(|((_, label), n)| format!("{label} {n}")).collect();
    println!("{} names; by rule: {}", names.len(), by_rule.join(", "));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_a_leading_date_only() {
        assert_eq!(strip_date("2026-02_Tanzania"), "Tanzania");
        assert_eq!(strip_date("2025-09-14_Korea-Seychelles"), "Korea-Seychelles");
        assert_eq!(strip_date("Bali-2026"), "Bali-2026");
    }
}
