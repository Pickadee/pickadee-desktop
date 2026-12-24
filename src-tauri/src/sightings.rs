//! Sightings worth reporting: which species are threatened, from the IUCN status in the
//! species notes the catalog already keeps, and where photos were taken, from their GPS. Nothing
//! here contacts any site.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use pickadee_engine::lifelist::Dex;
use pickadee_library::PhotoId;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// The IUCN categories that are "threatened": Vulnerable, Endangered, Critically Endangered.
const THREATENED: [&str; 3] = ["VU", "EN", "CR"];

/// The status of each threatened species, by every name a keyword may have, in lower case: the
/// English name and the scientific one. A species with no note kept yet is not in it.
fn threatened(notes: &[(String, String)], dex: Option<&Dex>) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = notes
        .iter()
        .filter_map(|(scientific, body)| {
            let v: serde_json::Value = serde_json::from_str(body).ok()?;
            let status = v.get("iucn")?.as_str()?;
            THREATENED.contains(&status).then(|| (scientific.clone(), status.to_string()))
        })
        .collect();
    // The keyword is the English name: the entry whose own scientific name has the status.
    for e in dex.iter().flat_map(|d| &d.entries) {
        if let Some(status) = out.get(&e.scientific.to_lowercase()).cloned() {
            out.insert(e.name.to_lowercase(), status);
        }
    }
    out
}

/// The threatened species the catalog knows of (`threatened`).
#[tauri::command]
pub async fn threatened_species(app: AppHandle) -> Result<BTreeMap<String, String>, String> {
    crate::commands::off_main(app, |state| {
        let geo = state.geo();
        let notes = state.reader.lock().unwrap().species_notes()?;
        Ok(threatened(&notes, geo.dex()))
    })
    .await
}

/// Where a file says it was taken; None when it has no GPS or can't be read.
pub fn position(path: &Path) -> Option<(f64, f64)> {
    pickadee_raw::read_gps(&pickadee_raw::read_head(path).ok()?)
}

/// Each photo's GPS position, for those that have one. Reads the start of each file.
#[tauri::command]
pub async fn photo_places(app: AppHandle, photos: Vec<i64>) -> Result<HashMap<i64, (f64, f64)>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let paths: Vec<(i64, PathBuf)> = {
            let lib = state.library.lock().unwrap();
            photos.iter().filter_map(|&p| Some((p, lib.photo(PhotoId(p)).ok()?.path))).collect()
        };
        let all: Vec<PathBuf> = paths.iter().map(|(_, p)| p.clone()).collect();
        crate::handoff::ensure_reachable(&state, &all)?;
        Ok(paths.iter().filter_map(|(id, path)| Some((*id, position(path)?))).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_threatened_statuses_count() {
        let note = |sci: &str, iucn: &str| (sci.to_string(), format!(r#"{{"title":"x","iucn":{iucn}}}"#));
        let notes = [
            note("egretta eulophotes", r#""VU""#),
            note("platalea minor", r#""EN""#),
            note("ardea alba", r#""LC""#),
            note("gorsachius goisagi", r#""NT""#),
            note("unchecked one", "null"),
            ("missing one".to_string(), r#"{"missing":true}"#.to_string()),
        ];
        let got = threatened(&notes, None);
        let got: Vec<_> = got.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        assert_eq!(got, [("egretta eulophotes", "VU"), ("platalea minor", "EN")]);
    }
}
