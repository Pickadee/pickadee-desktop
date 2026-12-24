//! The files the species region filter needs (plan 2g), from `models\species`: the country lists
//! (`bioclip-2.regions.json`) and the place names (`places.json`). An event's region is the
//! user's, or else the guess from its name, learning from the other events. Also the species
//! names in French and Chinese (`names.json`, plan 2h), shown with the guesses, and the life
//! list's field guide built from the country lists (plan life-list).

use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::Context;
use pickadee_engine::lifelist::Dex;
use pickadee_engine::names::NameTable;
use pickadee_engine::places::Places;
use pickadee_engine::region::{Prior, Regions};
use pickadee_library::{EventId, Library};
use serde::Serialize;

pub struct Geo {
    pub regions: Option<Regions>,
    pub places: Option<Places>,
    /// The species names in French and Chinese, with pinyin.
    pub names: Option<NameTable>,
    /// Why a file didn't load, one line each.
    pub errors: Vec<String>,
    /// The files of `models\species` as they were when loaded: each one's name, size and time.
    /// The same line means the same lists and names (the engine's start passes).
    pub stamp: String,
    /// The life list's field guide, built from `regions` on first use (`dex()`).
    pub(crate) dex: OnceLock<Option<Dex>>,
}

/// An event's countries for the species region filter, and where they come from.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventRegion {
    /// ISO 3166 alpha-2.
    pub codes: Vec<String>,
    /// "you" (set in the app; no codes means none by choice), "name" (guessed) or "none".
    pub source: String,
    /// For a guess: `"Tanzania" in the name`.
    pub why: Option<String>,
    /// For a guess, the rule that made it: "country", "place", "words" or "town".
    pub rule: Option<String>,
}

impl Geo {
    pub fn none() -> Geo {
        Geo { regions: None, places: None, names: None, errors: vec![], stamp: String::new(), dex: OnceLock::new() }
    }

    /// `dir`'s files, each with its size and the time it was written, in name order. A folder
    /// that can't be listed has an empty line.
    fn stamp_of(dir: &std::path::Path) -> String {
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| {
                let m = f.metadata().ok().filter(|m| m.is_file())?;
                let at = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
                Some(format!("{}:{}:{}", f.file_name().to_string_lossy(), m.len(), at))
            })
            .collect();
        files.sort();
        files.join(";")
    }

    pub fn load() -> Geo {
        let Some(dir) = pickadee_engine::models::dir().map(|d| d.join("species")) else {
            return Geo { errors: vec!["no models folder".into()], ..Geo::none() };
        };
        let mut errors = Vec::new();
        let regions = Regions::load(&dir).map_err(|e| errors.push(format!("{e:#}"))).ok();
        let places = Places::load(&dir).map_err(|e| errors.push(format!("{e:#}"))).ok();
        let names = NameTable::load(&dir).map_err(|e| errors.push(format!("{e:#}"))).ok();
        Geo { regions, places, names, errors, stamp: Geo::stamp_of(&dir), dex: OnceLock::new() }
    }

    /// The life list's field guide; None without country lists.
    pub fn dex(&self) -> Option<&Dex> {
        self.dex.get_or_init(|| self.regions.as_ref().map(Dex::new)).as_ref()
    }

    /// Every event's region: the user's; else the guess from the name.
    pub fn event_regions(&self, lib: &Library) -> anyhow::Result<HashMap<EventId, EventRegion>> {
        let events = lib.events()?;
        let input: Vec<(&str, Option<&[String]>)> =
            events.iter().map(|e| (e.name.as_str(), e.region.as_deref())).collect();
        let guesses = match &self.places {
            Some(p) => p.guess_all(&input),
            None => vec![None; events.len()],
        };
        Ok(events
            .iter()
            .zip(guesses)
            .map(|(e, g)| {
                let r = match (&e.region, g) {
                    (Some(codes), _) => {
                        EventRegion { codes: codes.clone(), source: "you".into(), why: None, rule: None }
                    }
                    (None, Some(f)) => EventRegion {
                        codes: f.codes,
                        source: "name".into(),
                        why: Some(f.why),
                        rule: Some(f.rule.to_string()),
                    },
                    (None, None) => EventRegion { codes: vec![], source: "none".into(), why: None, rule: None },
                };
                (e.id, r)
            })
            .collect())
    }

    pub fn event_region(&self, lib: &Library, event: EventId) -> anyhow::Result<EventRegion> {
        self.event_regions(lib)?.remove(&event).with_context(|| format!("event {} not found", event.0))
    }

    /// The species prior for the event; None without a region or without country lists.
    pub fn prior(&self, lib: &Library, event: EventId) -> anyhow::Result<Option<Prior<'_>>> {
        let Some(regions) = &self.regions else { return Ok(None) };
        Ok(regions.prior(&self.event_region(lib, event)?.codes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pickadee_engine::places::Places;
    use std::path::Path;

    #[test]
    fn the_users_countries_come_before_the_guess_from_the_name() {
        // "Tanzania" in a name means Tanzania.
        let places =
            Places::new([("tanzania".to_string(), "TZ".to_string())].into_iter().collect(), HashMap::new(), vec![]);
        let geo = Geo { places: Some(places), ..Geo::none() };
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 2, 19).unwrap();
        let e = lib.create_event("Tanzania", Path::new(r"D:\t"), day, day).unwrap();
        let sea = lib.create_event("Open sea", Path::new(r"D:\s"), day, day).unwrap();
        assert_eq!(
            geo.event_region(&lib, e).unwrap(),
            EventRegion {
                codes: vec!["TZ".into()],
                source: "name".into(),
                why: Some("\"Tanzania\" in the name".into()),
                rule: Some("country".into())
            }
        );
        assert_eq!(geo.event_region(&lib, sea).unwrap().source, "none");
        lib.set_event_region(e, Some(&["ES".to_string()])).unwrap();
        let mine = geo.event_region(&lib, e).unwrap();
        assert_eq!((mine.codes, mine.source.as_str()), (vec!["ES".to_string()], "you"), "the user's choice wins");
    }
}
