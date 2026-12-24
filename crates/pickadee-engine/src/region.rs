//! The species region filter (plan 2g). An event names the countries it was shot in. The taxa
//! recorded there (GBIF's openly licensed records, tools/export_species_regions_gbif.py) keep their
//! probability, and others keep `OUTSIDE` of it. A photo that leaves no doubt (a zoo animal, a
//! vagrant, a wrong region) still names its species; a close call goes to the local one. Taxa
//! that no country lists (no open record of them) count as local everywhere, except the
//! extinct ones, which are local nowhere.

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::facts::Facts;
use crate::species::{Candidate, Guess, TOP, group};

pub const FILE: &str = "bioclip-2.regions.json";
const TAXA_SIDECAR: &str = "bioclip-2.json";
/// What a taxon from outside the event's countries keeps of its probability.
pub const OUTSIDE: f64 = 0.05;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Country {
    /// ISO 3166 alpha-2.
    pub code: String,
    pub name: String,
    /// Rows of the taxa file seen there.
    pub taxa: Vec<u32>,
    /// Records of each taxon there, parallel to `taxa` (plan life-list);
    /// empty in files from before the life list.
    #[serde(default)]
    pub counts: Vec<u32>,
}

#[derive(Deserialize)]
struct RegionsFile {
    taxa: usize,
    countries: Vec<Country>,
    /// Rows of the taxa file no longer alive anywhere; none in files from before.
    #[serde(default)]
    extinct: Vec<u32>,
}

#[derive(Deserialize)]
struct TaxaSidecar {
    taxa: Vec<[String; 8]>,
}

pub struct Regions {
    taxa: Vec<[String; 8]>,
    /// By name.
    countries: Vec<Country>,
    /// Some country lists the taxon, or it is extinct: its range is known.
    ranged: Vec<bool>,
}

impl Regions {
    pub fn new(taxa: Vec<[String; 8]>, mut countries: Vec<Country>) -> Result<Regions> {
        let mut ranged = vec![false; taxa.len()];
        for c in &countries {
            if !c.counts.is_empty() && c.counts.len() != c.taxa.len() {
                bail!("{}: {} observation counts for {} taxa", c.code, c.counts.len(), c.taxa.len());
            }
            for &i in &c.taxa {
                *ranged.get_mut(i as usize).with_context(|| format!("{}: taxon {i} is past the list", c.code))? = true;
            }
        }
        countries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Regions { taxa, countries, ranged })
    }

    /// From `dir` (`models\species`): the country lists and the species model's taxa.
    pub fn load(dir: &Path) -> Result<Regions> {
        let read = |name: &str| {
            let path = dir.join(name);
            std::fs::read(&path).with_context(|| format!("reading {}", path.display()))
        };
        let file: RegionsFile = serde_json::from_slice(&read(FILE)?).with_context(|| format!("reading {FILE}"))?;
        let sidecar: TaxaSidecar =
            serde_json::from_slice(&read(TAXA_SIDECAR)?).with_context(|| format!("reading {TAXA_SIDECAR}"))?;
        if file.taxa != sidecar.taxa.len() {
            bail!("{FILE} was made for {} taxa, the species model has {}", file.taxa, sidecar.taxa.len());
        }
        let mut regions = Regions::new(sidecar.taxa, file.countries)?;
        for i in file.extinct {
            *regions.ranged.get_mut(i as usize).with_context(|| format!("extinct taxon {i} is past the list"))? = true;
        }
        Ok(regions)
    }

    pub fn countries(&self) -> &[Country] {
        &self.countries
    }

    /// The species model's taxa: kingdom, phylum, class, order, family, genus, species (epithet),
    /// common name.
    pub fn taxa(&self) -> &[[String; 8]] {
        &self.taxa
    }

    pub fn country(&self, code: &str) -> Option<&Country> {
        self.countries.iter().find(|c| c.code.eq_ignore_ascii_case(code))
    }

    /// The prior for an event shot in `codes`; None when they name no known country.
    pub fn prior(&self, codes: &[String]) -> Option<Prior<'_>> {
        let chosen: Vec<&Country> = codes.iter().filter_map(|c| self.country(c)).collect();
        if chosen.is_empty() {
            return None;
        }
        let mut inside: Vec<bool> = self.ranged.iter().map(|r| !r).collect();
        for c in chosen {
            for &i in &c.taxa {
                inside[i as usize] = true;
            }
        }
        Some(Prior { regions: self, inside })
    }
}

pub struct Prior<'a> {
    regions: &'a Regions,
    inside: Vec<bool>,
}

impl Prior<'_> {
    /// The taxon is seen in the event's countries, or no country lists it.
    pub fn inside(&self, taxon: u32) -> bool {
        self.inside.get(taxon as usize).copied().unwrap_or(true)
    }

    /// The photo's five most likely names in the region. Facts from before plan 2g have no
    /// candidates and keep their names.
    pub fn guesses(&self, f: &Facts) -> Vec<Guess> {
        let known: Vec<Candidate> =
            f.species_taxa.iter().copied().filter(|c| (c.0 as usize) < self.regions.taxa.len()).collect();
        if known.is_empty() {
            return f.species.clone();
        }
        group(weigh(&known, |i| self.inside(i)), &self.regions.taxa, TOP)
    }
}

/// The candidates' probabilities with the region's weights. The denominator is the weighted
/// candidates plus the mass past them, counted as local, so a short list stays unsure.
pub fn weigh(candidates: &[Candidate], inside: impl Fn(u32) -> bool) -> Vec<(usize, f64)> {
    let tail = (1.0 - candidates.iter().map(|c| f64::from(c.1)).sum::<f64>()).max(0.0);
    let w: Vec<(usize, f64)> =
        candidates.iter().map(|c| (c.0 as usize, f64::from(c.1) * if inside(c.0) { 1.0 } else { OUTSIDE })).collect();
    let norm = w.iter().map(|x| x.1).sum::<f64>() + tail;
    w.into_iter().map(|(i, p)| (i, p / norm)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(genus: &str, species: &str, common: &str) -> [String; 8] {
        ["Animalia", "Chordata", "Aves", "Pelecaniformes", "Ardeidae", genus, species, common].map(String::from)
    }

    /// Chinese egret (0), Great egret (1), Little egret (2), Pacific reef heron (3, listed nowhere).
    fn regions() -> Regions {
        let taxa = vec![
            row("Egretta", "eulophotes", "Chinese egret"),
            row("Ardea", "alba", "Great egret"),
            row("Egretta", "garzetta", "Little egret"),
            row("Egretta", "sacra", "Pacific reef heron"),
        ];
        let c = |code: &str, name: &str, taxa: &[u32]| Country {
            code: code.into(),
            name: name.into(),
            taxa: taxa.to_vec(),
            counts: vec![],
        };
        Regions::new(taxa, vec![c("FR", "France", &[1, 2]), c("CN", "China", &[0, 1, 2])]).unwrap()
    }

    fn facts(taxa: &[(u32, f32)]) -> Facts {
        Facts { species_taxa: taxa.iter().map(|&(i, p)| Candidate(i, p)).collect(), ..Facts::default() }
    }

    #[test]
    fn a_close_call_goes_to_the_local_species() {
        let r = regions();
        let f = facts(&[(0, 0.70), (1, 0.25), (2, 0.04)]);
        let fr = r.prior(&["fr".into()]).unwrap();
        let g = fr.guesses(&f);
        // 0.25 / (0.70 * 0.05 + 0.25 + 0.04 + 0.01 past the list) = 0.746
        assert_eq!(g[0].name, "Great egret");
        assert!((g[0].p - 0.25 / 0.335).abs() < 1e-6, "{}", g[0].p);
        let cn = r.prior(&["CN".into()]).unwrap();
        assert_eq!(cn.guesses(&f)[0].name, "Chinese egret", "it lives in China");
    }

    #[test]
    fn a_photo_that_leaves_no_doubt_keeps_its_species() {
        let r = regions();
        let fr = r.prior(&["FR".into()]).unwrap();
        let g = fr.guesses(&facts(&[(0, 0.95), (2, 0.004)]));
        assert_eq!(g[0].name, "Chinese egret", "0.0475 against 0.004");
    }

    #[test]
    fn unlisted_taxa_are_local_everywhere_and_unknown_codes_name_no_region() {
        let r = regions();
        let fr = r.prior(&["FR".into()]).unwrap();
        assert!(fr.inside(3) && fr.inside(1) && !fr.inside(0));
        assert!(r.prior(&["XX".into()]).is_none() && r.prior(&[]).is_none());
        let both = r.prior(&["FR".into(), "CN".into()]).unwrap();
        assert!(both.inside(0), "two countries: either list counts");
        assert_eq!(r.countries()[0].name, "China", "sorted by name");
    }

    #[test]
    fn facts_without_candidates_keep_their_names() {
        let r = regions();
        let mut f = facts(&[]);
        f.species = vec![Guess {
            name: "Chinese egret".into(),
            scientific: "Egretta eulophotes".into(),
            family: "Ardeidae".into(),
            order: "Pelecaniformes".into(),
            class: "Aves".into(),
            p: 0.7,
            names: None,
        }];
        assert_eq!(r.prior(&["FR".into()]).unwrap().guesses(&f), f.species);
    }

    #[test]
    fn loads_the_files_and_refuses_a_list_for_other_taxa() {
        let dir = tempfile::tempdir().unwrap();
        let taxa: Vec<[String; 8]> = regions().taxa.clone();
        std::fs::write(dir.path().join(TAXA_SIDECAR), serde_json::json!({ "taxa": taxa }).to_string()).unwrap();
        let file = |n: usize| serde_json::json!({ "taxa": n, "countries": [{ "code": "FR", "name": "France", "taxa": [1, 2] }] });
        std::fs::write(dir.path().join(FILE), file(4).to_string()).unwrap();
        assert_eq!(Regions::load(dir.path()).unwrap().country("fr").unwrap().taxa, vec![1, 2]);
        std::fs::write(dir.path().join(FILE), file(5).to_string()).unwrap();
        assert!(Regions::load(dir.path()).is_err());
    }

    #[test]
    fn an_extinct_species_is_local_nowhere() {
        let dir = tempfile::tempdir().unwrap();
        let taxa: Vec<[String; 8]> = regions().taxa.clone();
        std::fs::write(dir.path().join(TAXA_SIDECAR), serde_json::json!({ "taxa": taxa }).to_string()).unwrap();
        let write = |extinct: &[u32]| {
            let file = serde_json::json!({ "taxa": 4, "extinct": extinct,
                "countries": [{ "code": "FR", "name": "France", "taxa": [1, 2] }] });
            std::fs::write(dir.path().join(FILE), file.to_string()).unwrap();
        };
        write(&[3]);
        let r = Regions::load(dir.path()).unwrap();
        let fr = r.prior(&["FR".into()]).unwrap();
        assert!(!fr.inside(3), "on no list, but known to be gone");
        assert!(fr.inside(0), "on no list: its range is unknown");
        write(&[4]);
        assert!(Regions::load(dir.path()).is_err(), "past the taxa");
    }

    #[test]
    fn reads_the_observation_counts_and_refuses_counts_for_other_taxa() {
        let dir = tempfile::tempdir().unwrap();
        let taxa: Vec<[String; 8]> = regions().taxa.clone();
        std::fs::write(dir.path().join(TAXA_SIDECAR), serde_json::json!({ "taxa": taxa }).to_string()).unwrap();
        let write = |country: serde_json::Value| {
            let file = serde_json::json!({ "taxa": 4, "countries": [country] });
            std::fs::write(dir.path().join(FILE), file.to_string()).unwrap();
        };
        write(serde_json::json!({ "code": "FR", "name": "France", "taxa": [1, 2], "counts": [5, 7] }));
        let r = Regions::load(dir.path()).unwrap();
        assert_eq!(r.country("FR").unwrap().counts, vec![5, 7]);
        assert_eq!(r.taxa().len(), 4);
        assert_eq!(r.taxa()[1][7], "Great egret");
        write(serde_json::json!({ "code": "FR", "name": "France", "taxa": [1, 2] }));
        assert!(Regions::load(dir.path()).unwrap().country("FR").unwrap().counts.is_empty(), "lists from before");
        write(serde_json::json!({ "code": "FR", "name": "France", "taxa": [1, 2], "counts": [5] }));
        let err = Regions::load(dir.path()).err().expect("a count missing");
        assert!(format!("{err:#}").contains("FR"), "{err:#}");
    }
}
