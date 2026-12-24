//! The life list's data (plan life-list): the photos with a species keyword and the events, read
//! from the catalog and set against the country lists by `pickadee_engine::lifelist`. An event's
//! countries are `Geo::event_regions` (the user's, or the guess from the name). Events with photos
//! are visits.

use std::collections::HashMap;

use anyhow::Context;
use pickadee_engine::facts::Facts;
use pickadee_engine::lifelist::{Detail, LifeList, PackCards, PackView, Page, Query, Sighting, Summary, Visit};
use pickadee_library::{EngineResult, EventId, Library, PhotoId};

use crate::geo::Geo;
use crate::state::AppState;

/// The photo's facts to show (`Library::shown_result`); None before its first, failed, or unparsable.
pub fn facts(lib: &Library, photo: PhotoId) -> anyhow::Result<Option<Facts>> {
    Ok(match lib.shown_result(photo, pickadee_engine::ENGINE)? {
        Some(EngineResult::Done(json)) => serde_json::from_str::<Facts>(&json).ok(),
        _ => None,
    })
}

/// The life list of the catalog against `geo`'s country lists.
pub fn life_list<'a>(lib: &Library, geo: &'a Geo) -> anyhow::Result<LifeList<'a>> {
    life_list_of(life_rows(lib, geo)?, geo)
}

/// What the life list reads of the catalog: the visits, and the sightings with their facts as
/// saved (parsed in `life_list_of`).
pub struct LifeRows {
    visits: Vec<Visit>,
    sightings: Vec<(Sighting, Option<String>)>,
}

/// The life list's rows, read now. The commands hold the read-only catalog only for this.
pub fn life_rows(lib: &Library, geo: &Geo) -> anyhow::Result<LifeRows> {
    let regions = geo.event_regions(lib)?;
    let codes = |e: EventId| regions.get(&e).map(|r| r.codes.clone()).unwrap_or_default();
    let mut names: HashMap<EventId, (String, String)> = HashMap::new();
    let mut visits = Vec::new();
    let with_photos = lib.events_with_photos()?;
    // Events removed from Pickadee count no visit and no sighting.
    for e in lib.shown_events()? {
        let day = e.first_day.to_string();
        let name = if e.name.trim().is_empty() { day.clone() } else { e.name.clone() };
        if with_photos.contains(&e.id) {
            visits.push(Visit { event: e.id.0, name: name.clone(), day: day.clone(), codes: codes(e.id) });
        }
        names.insert(e.id, (name, day));
    }
    let mut shown = lib.species_facts(pickadee_engine::ENGINE)?;
    let mut sightings = Vec::new();
    for p in lib.species_photos()? {
        if !names.contains_key(&p.event) {
            continue;
        }
        let json = shown.remove(&p.photo);
        let sighting = Sighting {
            photo: p.photo.0,
            event: p.event.0,
            event_name: names.get(&p.event).map(|n| n.0.clone()).unwrap_or_default(),
            day: p.day,
            codes: codes(p.event),
            keyword: p.species,
            verdict: p.verdict.as_str().to_string(),
            stars: p.stars,
            in_rejects: p.in_rejects,
            by_hand: p.by_hand,
            subject_area: None,
            cut_off: false,
        };
        sightings.push((sighting, json));
    }
    Ok(LifeRows { visits, sightings })
}

/// What the life list reads of a photo's `Facts`. Parsing them whole took seconds over a library.
#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct CardFacts {
    subject_area: Option<f64>,
    edges: Vec<String>,
}

/// The life list built from its rows, with no catalog: each sighting's facts parsed (those that
/// don't parse count as none), then set against `geo`'s country lists.
pub fn life_list_of(rows: LifeRows, geo: &Geo) -> anyhow::Result<LifeList<'_>> {
    let dex = geo.dex().with_context(|| format!("The country lists didn't load: {}", geo.errors.join("; ")))?;
    let sightings = rows
        .sightings
        .into_iter()
        .map(|(mut s, json)| {
            let f = json.and_then(|json| serde_json::from_str::<CardFacts>(&json).ok()).unwrap_or_default();
            s.subject_area = f.subject_area;
            s.cut_off = !f.edges.is_empty();
            s
        })
        .collect();
    Ok(LifeList::new(dex, geo.names.as_ref(), sightings, rows.visits))
}

/// The tallies: the world, the user's places and "No country". Off the main thread: the sidebar
/// asks for it at start and after each visit to the life list, and building the list reads every
/// species keyword.
#[tauri::command]
pub async fn life_list_summary(app: tauri::AppHandle) -> Result<Summary, String> {
    crate::commands::off_main(app, |state| with_list(state, |list| list.summary())).await
}

/// `f` of the life list as the commands build it: `geo` loaded and the list built without the
/// read-only catalog, which is held only to read its rows.
fn with_list<T>(state: &AppState, f: impl FnOnce(&LifeList<'_>) -> T) -> anyhow::Result<T> {
    let geo = state.geo();
    let rows = life_rows(&state.reader.lock().unwrap(), &geo)?;
    Ok(f(&life_list_of(rows, &geo)?))
}

/// One page of species in a scope.
#[tauri::command]
pub async fn life_list_page(app: tauri::AppHandle, query: Query) -> Result<Page, String> {
    crate::commands::off_main(app, move |state| with_list(state, |list| list.page(&query))).await
}

/// One species in detail; None for a key that is neither seen nor in the guide. `scope` ("world",
/// "none" or a country code; the world when absent) picks its guide's look-alikes.
#[tauri::command]
pub async fn life_list_entry(
    app: tauri::AppHandle,
    key: String,
    scope: Option<String>,
) -> Result<Option<Detail>, String> {
    crate::commands::off_main(app, move |state| {
        with_list(state, |list| list.detail(&key, scope.as_deref().unwrap_or("world")))
    })
    .await
}

/// The packs of "world" or a country, with what is collected of each there.
#[tauri::command]
pub async fn life_list_packs(app: tauri::AppHandle, scope: String) -> Result<Vec<PackView>, String> {
    crate::commands::off_main(app, move |state| with_list(state, |list| list.packs(&scope))).await
}

/// One pack's cards; None when it doesn't show in the scope.
#[tauri::command]
pub async fn life_list_pack(app: tauri::AppHandle, scope: String, id: String) -> Result<Option<PackCards>, String> {
    crate::commands::off_main(app, move |state| with_list(state, |list| list.pack(&scope, &id))).await
}

/// The subject box of the photo's latest facts, for its portrait; None without one.
pub fn subject_box(lib: &Library, photo: PhotoId) -> anyhow::Result<Option<[f64; 4]>> {
    Ok(facts(lib, photo)?.and_then(|f| f.subject).map(|s| s.bbox))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use pickadee_engine::lifelist::{Show, Sort};
    use pickadee_engine::region::{Country, Regions};
    use pickadee_engine::subject::{Rule, Subject};
    use pickadee_library::{Change, NewPhoto, Source};

    use super::*;

    fn geo() -> Geo {
        let row = |genus: &str, species: &str, common: &str| {
            ["Animalia", "Chordata", "Aves", "Pelecaniformes", "Ardeidae", genus, species, common].map(String::from)
        };
        let taxa = vec![row("Ardea", "alba", "Great egret"), row("Egretta", "garzetta", "Little egret")];
        let c = |code: &str, name: &str, taxa: &[u32], counts: &[u32]| Country {
            code: code.into(),
            name: name.into(),
            taxa: taxa.to_vec(),
            counts: counts.to_vec(),
        };
        let regions = Regions::new(taxa, vec![c("FR", "France", &[0, 1], &[500, 700]), c("CN", "China", &[0], &[40])]);
        Geo { regions: Some(regions.unwrap()), ..Geo::none() }
    }

    /// `cargo test -p pickadee-app --release lifelist:: -- --ignored --nocapture`, with
    /// `PICKADEE_TEST_CATALOG` a copy of a real catalog and `PICKADEE_MODELS` the models folder.
    #[test]
    #[ignore = "a measurement"]
    fn a_real_life_list_is_quick() {
        let path = PathBuf::from(std::env::var_os("PICKADEE_TEST_CATALOG").unwrap());
        let (lib, geo) = (Library::open_reader(&path).unwrap(), Geo::load());
        for _ in 0..3 {
            let start = std::time::Instant::now();
            let rows = life_rows(&lib, &geo).unwrap();
            let read = start.elapsed();
            let photos = life_list_of(rows, &geo).unwrap().summary().photos;
            println!("{photos} photos: read in {read:?}, all in {:?}", start.elapsed());
        }
    }

    #[test]
    fn sightings_and_visits_come_from_the_catalog() {
        let lib = Library::open_in_memory().unwrap();
        let day = |d: u32| chrono::NaiveDate::from_ymd_opt(2026, 5, d).unwrap();
        let egrets = lib.create_event("Egrets", Path::new(r"D:\e"), day(23), day(23)).unwrap();
        let unnamed = lib.create_event("", Path::new(r"D:\u"), day(1), day(1)).unwrap();
        lib.create_event("Nothing yet", Path::new(r"D:\n"), day(2), day(2)).unwrap();
        lib.set_event_region(egrets, Some(&["FR".to_string()])).unwrap();
        let add = |event: EventId, name: &str| {
            lib.add_photo(&NewPhoto::new(event, PathBuf::from(format!(r"D:\e\{name}")), name, 1, 2)).unwrap()
        };
        let (a, b, c) = (add(egrets, "A.ARW"), add(egrets, "B.ARW"), add(unnamed, "C.ARW"));
        lib.decide(a, Change::Species(Some("Great egret".into())), Source::Engine).unwrap();
        lib.decide(b, Change::Species(Some("great EGRET".into())), Source::User).unwrap();
        lib.decide(c, Change::Species(Some("Little egret".into())), Source::Engine).unwrap();
        let subject = Subject { bbox: [0.2, 0.2, 0.6, 0.6], score: 0.9, class: "bird".into(), rule: Rule::Af };
        let facts = Facts { subject: Some(subject), subject_area: Some(0.16), ..Facts::default() };
        lib.save_engine_result(
            b,
            pickadee_engine::ENGINE,
            &EngineResult::Done(serde_json::to_string(&facts).unwrap()),
            None,
        )
        .unwrap();
        assert_eq!(subject_box(&lib, b).unwrap(), Some([0.2, 0.2, 0.6, 0.6]));
        assert_eq!(subject_box(&lib, a).unwrap(), None, "no facts yet");
        // A bigger egret, cut off by the top edge: B's whole one makes the card.
        let cut = Facts { subject_area: Some(0.5), edges: vec!["top".into()], ..Facts::default() };
        lib.save_engine_result(a, pickadee_engine::ENGINE, &EngineResult::Done(serde_json::to_string(&cut).unwrap()), None)
            .unwrap();

        let geo = geo();
        let list = life_list(&lib, &geo).unwrap();
        let sum = list.summary();
        assert_eq!((sum.photos, sum.world.seen), (3, 2));
        let fr = &sum.places[0];
        assert_eq!((fr.code.as_str(), fr.events, fr.tally.seen), ("FR", 1, 1));
        assert_eq!(sum.places.len(), 1, "the event with no photos is no visit");
        let unplaced = sum.unplaced.unwrap();
        assert_eq!((unplaced.events, unplaced.tally.seen), (1, 1), "the unnamed event has no country");
        let q = Query {
            scope: "FR".into(),
            show: Show::Seen,
            group: None,
            text: String::new(),
            confirmed_only: false,
            new_only: false,
            sort: Sort::Number,
            offset: 0,
            limit: 10,
        };
        let row = &list.page(&q).rows[0];
        assert_eq!((row.key.as_str(), row.photos, row.best, row.confirmed), ("great egret", 2, Some(b.0), true));
        let d = list.detail("little egret", "FR").unwrap();
        assert_eq!(d.sightings[0].event_name, "2026-05-01", "no name: the day");
        assert_eq!(d.seen_in.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["No country"]);

        let err = life_list(&lib, &Geo { errors: vec!["no regions file".into()], ..Geo::none() }).err().unwrap();
        assert_eq!(err.to_string(), "The country lists didn't load: no regions file");
    }
}
