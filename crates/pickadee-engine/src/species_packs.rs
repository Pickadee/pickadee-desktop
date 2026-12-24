//! The life list's packs: animals collected like cards, under a name in common words
//! ("Birds of prey"). `species_packs.json` writes them for birds and mammals, each made of
//! scientific families; the other groups get one pack per family, with nothing written
//! (`lifelist::Dex` makes those). `problems` is what the check runs
//! (`cargo run -p pickadee-engine --example check_packs`): every bird and mammal family in one pack.

use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

use serde::Deserialize;

use crate::lifelist::Group;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Pack {
    /// Lower case with hyphens, unique.
    pub id: String,
    /// In English, as the screen shows it.
    pub title: String,
    pub group: Group,
    /// Scientific families, in the order their headings show.
    pub families: Vec<String>,
}

static BUILTIN: OnceLock<Vec<Pack>> = OnceLock::new();

/// The packs written for birds and mammals, in the order they show. A file that doesn't parse gives
/// none, and every family then gets a pack of its own; a test checks it does.
pub fn builtin() -> &'static [Pack] {
    BUILTIN.get_or_init(|| {
        serde_json::from_str(include_str!("../species_packs.json")).unwrap_or_else(|e| {
            eprintln!("species_packs.json: {e}");
            vec![]
        })
    })
}

/// What is wrong with `packs` against the species model's taxa: a bird or mammal family in no pack or
/// in two, a pack's family the taxa don't have in its group, an id used twice.
pub fn problems(packs: &[Pack], taxa: &[[String; 8]]) -> Vec<String> {
    let mut out = Vec::new();
    let mut ids = HashSet::new();
    let mut families: BTreeMap<(Group, &str), Vec<&str>> = BTreeMap::new();
    for t in taxa.iter().filter(|t| t[0] == "Animalia" && !t[4].is_empty()) {
        if let Some(g @ (Group::Birds | Group::Mammals)) = Group::of(&t[2]) {
            families.entry((g, &t[4])).or_default();
        }
    }
    for p in packs {
        if !ids.insert(&p.id) {
            out.push(format!("the id {} is used twice", p.id));
        }
        for f in &p.families {
            match families.get_mut(&(p.group, f.as_str())) {
                Some(of) => of.push(&p.title),
                None => out.push(format!("{f} ({}) is no family of its group in the taxa", p.title)),
            }
        }
    }
    for ((_, family), of) in families {
        match of.len() {
            0 => out.push(format!("{family} is in no pack")),
            1 => {}
            _ => out.push(format!("{family} is in {} packs: {}", of.len(), of.join(", "))),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(id: &str, group: Group, families: &[&str]) -> Pack {
        let families = families.iter().map(|f| f.to_string()).collect();
        Pack { id: id.into(), title: id.to_uppercase(), group, families }
    }

    #[test]
    fn a_family_in_no_pack_or_in_two_is_a_problem() {
        let t = |class: &str, family: &str| ["Animalia", "", class, "", family, "", "", ""].map(String::from);
        let taxa =
            [t("Aves", "Strigidae"), t("Aves", "Tytonidae"), t("Mammalia", "Felidae"), t("Amphibia", "Ranidae"), t("Aves", "")];
        let owls = pack("owls", Group::Birds, &["Strigidae", "Tytonidae"]);
        let cats = pack("cats", Group::Mammals, &["Felidae"]);
        assert_eq!(problems(&[owls.clone(), cats.clone()], &taxa), [""; 0], "a frog needs nothing written");
        assert_eq!(problems(std::slice::from_ref(&owls), &taxa), ["Felidae is in no pack"]);
        let more = pack("cats", Group::Birds, &["Strigidae", "Felidae"]);
        assert_eq!(
            problems(&[owls, cats, more], &taxa),
            [
                "the id cats is used twice",
                "Felidae (CATS) is no family of its group in the taxa",
                "Strigidae is in 2 packs: OWLS, CATS",
            ]
        );
    }

    #[test]
    fn the_built_in_packs_parse_and_share_no_family() {
        let mut seen = HashSet::new();
        for p in builtin() {
            assert!(matches!(p.group, Group::Birds | Group::Mammals), "{}", p.title);
            for f in &p.families {
                assert!(seen.insert(f), "{f} is in two packs");
            }
        }
        assert!(builtin().len() > 50);
    }

    /// Against the real taxa, when `models\` is there.
    #[test]
    fn every_bird_and_mammal_family_is_in_one_pack() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/species");
        if !dir.join("bioclip-2.regions.json").exists() {
            eprintln!("skipped: no models\\species");
            return;
        }
        let regions = crate::region::Regions::load(&dir).unwrap();
        assert_eq!(problems(builtin(), regions.taxa()), [""; 0]);
    }
}
