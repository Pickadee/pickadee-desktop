//! An event's birds as a CSV in eBird's Record Format, for the user to upload under
//! My eBird > Import data. Nothing is sent. No header row, no quotation marks. One row per species
//! and day, counted "X" (present): bursts don't say how many birds there were.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use anyhow::{Context, bail};
use chrono::{NaiveDate, NaiveDateTime};
use pickadee_engine::lifelist::Dex;
use pickadee_library::{EventId, Library, PhotoId};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// How many of a day's photos are read for a GPS position before giving up.
// shortcut: a day whose first 12 photos have none goes without coordinates; read more if it happens.
const GPS_TRIES: usize = 12;

/// A photo with a species keyword.
pub struct Seen {
    pub photo: PhotoId,
    pub keyword: String,
    pub day: NaiveDate,
    pub captured: Option<NaiveDateTime>,
}

/// One day of the event: where and when its checklist is.
#[derive(Default)]
pub struct Day {
    pub time: Option<NaiveDateTime>,
    pub position: Option<(f64, f64)>,
}

/// A field as the import takes it: no commas, quotes or line breaks.
fn field(s: &str) -> String {
    s.replace([',', '"', '\r', '\n'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The CSV, how many species it names, and how many keywords are no bird the app knows (left out).
pub fn csv(
    seen: &[Seen],
    dex: &Dex,
    days: &BTreeMap<NaiveDate, Day>,
    location: &str,
    country: &str,
) -> (String, usize, usize) {
    let mut rows: BTreeMap<(NaiveDate, String), usize> = BTreeMap::new();
    let mut unknown = std::collections::BTreeSet::new();
    for s in seen {
        match dex.find(&s.keyword).filter(|&e| dex.entries[e].class == "Aves") {
            Some(e) => {
                rows.insert((s.day, dex.entries[e].name.to_lowercase()), e);
            }
            None => {
                unknown.insert(s.keyword.to_lowercase());
            }
        }
    }
    let mut out = String::new();
    let mut species = std::collections::BTreeSet::new();
    for ((day, _), e) in &rows {
        let entry = &dex.entries[*e];
        species.insert(*e);
        // An entry with no English name is named by its scientific one: eBird matches that by genus.
        let common = if entry.name == entry.scientific { "" } else { &entry.name };
        let (genus, epithet) = entry.scientific.split_once(' ').unwrap_or((&entry.scientific, ""));
        let d = days.get(day);
        let position = d.and_then(|d| d.position);
        let columns = [
            field(common),
            field(genus),
            field(epithet),
            "X".into(),
            String::new(), // species comments
            field(location),
            position.map_or_else(String::new, |p| format!("{:.6}", p.0)),
            position.map_or_else(String::new, |p| format!("{:.6}", p.1)),
            day.format("%m/%d/%Y").to_string(),
            d.and_then(|d| d.time).map_or_else(String::new, |t| t.format("%H:%M").to_string()),
            String::new(), // state or province
            field(country),
            "incidental".into(),
            "1".into(),     // observers
            String::new(),  // duration
            "N".into(),     // not every species seen is reported: photos aren't a full list
            String::new(),  // distance
            String::new(),  // area
            String::new(),  // checklist comments
        ];
        out.push_str(&columns.join(","));
        out.push_str("\r\n");
    }
    (out, species.len(), unknown.len())
}

/// The event's photos with a species keyword, and the name and country its checklists carry.
fn read(lib: &Library, event: EventId) -> anyhow::Result<(Vec<Seen>, HashMap<PhotoId, PathBuf>, String)> {
    let e = lib.event(event)?;
    let photos: HashMap<PhotoId, _> = lib.photos(event)?.into_iter().map(|p| (p.id, p)).collect();
    let mut seen: Vec<Seen> = lib
        .species_photos()?
        .into_iter()
        .filter(|s| s.event == event)
        .map(|s| {
            let captured = photos.get(&s.photo).and_then(|p| p.captured);
            let day = captured.map_or(e.first_day, |c| c.date());
            Seen { photo: s.photo, keyword: s.species, day, captured }
        })
        .collect();
    seen.sort_by_key(|s| (s.captured, s.photo.0));
    let name = match e.name.trim() {
        "" => e.folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        name => name.to_string(),
    };
    let paths = photos.into_iter().map(|(id, p)| (id, p.path)).collect();
    Ok((seen, paths, name))
}

/// What `export_ebird` did.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    pub species: usize,
    /// Species keywords that are no bird in the app's lists.
    pub left_out: usize,
    pub file: String,
}

/// Writes the event's checklist into `folder`, under a free name.
#[tauri::command]
pub async fn export_ebird(app: AppHandle, event: i64, folder: String) -> Result<Written, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let geo = state.geo();
        let (seen, paths, name, region) = {
            let lib = state.library.lock().unwrap();
            let (seen, paths, name) = read(&lib, EventId(event))?;
            (seen, paths, name, geo.event_region(&lib, EventId(event))?)
        };
        let dex = geo.dex().context("The species lists didn't load.")?;
        let used: Vec<PathBuf> = seen.iter().filter_map(|s| paths.get(&s.photo).cloned()).collect();
        crate::handoff::ensure_reachable(&state, &used).map_err(anyhow::Error::msg)?;
        let mut days: BTreeMap<NaiveDate, (Day, usize)> = BTreeMap::new();
        for s in &seen {
            let (day, tried) = days.entry(s.day).or_default();
            day.time = day.time.or(s.captured);
            if day.position.is_none() && *tried < GPS_TRIES {
                *tried += 1;
                day.position = paths.get(&s.photo).and_then(|p| crate::sightings::position(p));
            }
        }
        let days = days.into_iter().map(|(d, (day, _))| (d, day)).collect();
        // The country only when the event has just one.
        let country = if let [one] = region.codes.as_slice() { one.as_str() } else { "" };
        let (text, species, left_out) = csv(&seen, dex, &days, &name, country);
        if species == 0 {
            bail!("No bird species is named in this event yet.");
        }
        let first = seen.iter().map(|s| s.day).min().context("no day")?;
        let file = crate::export::write_free(folder.as_ref(), &format!("ebird-{first}"), "csv", text.as_bytes())?;
        Ok(Written { species, left_out, file: file.to_string_lossy().into_owned() })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e: anyhow::Error| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use pickadee_engine::region::{Country, Regions};

    use super::*;

    #[test]
    fn one_row_per_species_and_day_in_record_format() {
        let row = |class: &str, genus: &str, species: &str, common: &str| {
            ["Animalia", "Chordata", class, "o", "f", genus, species, common].map(String::from)
        };
        let taxa = vec![row("Aves", "Ardea", "alba", "Great egret"), row("Mammalia", "Panthera", "leo", "Lion")];
        let c = Country { code: "CN".into(), name: "China".into(), taxa: vec![0, 1], counts: vec![1, 1] };
        let dex = Dex::new(&Regions::new(taxa, vec![c]).unwrap());
        let day = NaiveDate::from_ymd_opt(2026, 5, 3).unwrap();
        let at = day.and_hms_opt(7, 5, 9);
        let seen = |n: i64, keyword: &str| Seen { photo: PhotoId(n), keyword: keyword.into(), day, captured: at };
        let all = [seen(1, "great egret"), seen(2, "Great egret"), seen(3, "Lion"), seen(4, "Nobody")];
        let days = BTreeMap::from([(day, Day { time: at, position: Some((-1.5, 103.75)) })]);
        let (text, species, left_out) = csv(&all, &dex, &days, "Pond, \"north\"", "CN");
        assert_eq!(
            text,
            "Great egret,Ardea,alba,X,,Pond north,-1.500000,103.750000,05/03/2026,07:05,,CN,incidental,1,,N,,,\r\n"
        );
        assert_eq!((species, left_out), (1, 2));
        assert_eq!(text.trim_end().split(',').count(), 19);
    }

    #[test]
    fn the_events_named_photos_come_from_the_catalog() {
        let lib = Library::open_in_memory().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 5, 3).unwrap();
        let event = lib.create_event("", std::path::Path::new("D:/x/Pond"), day, day).unwrap();
        let add = |name: &str| {
            let photo = pickadee_library::NewPhoto::new(event, PathBuf::from("D:/x/Pond").join(name), name, 1, 2);
            lib.add_photo(&photo).unwrap()
        };
        let (named, _unsure) = (add("A.ARW"), add("B.ARW"));
        let keyword = pickadee_library::Change::Species(Some("Great egret".into()));
        lib.decide(named, keyword, pickadee_library::Source::User).unwrap();
        let (seen, paths, location) = read(&lib, event).unwrap();
        assert_eq!(seen.iter().map(|s| (s.photo, s.day)).collect::<Vec<_>>(), [(named, day)]);
        assert_eq!((paths.len(), location.as_str()), (2, "Pond"), "no name: the folder's");
    }
}
