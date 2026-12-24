//! The life list (plan life-list): the species the user has photographed, in the world and in
//! each country they have been to, against the species known there, numbered
//! like a field guide. A species is seen when a photo carries its keyword (`decisions.species`),
//! whoever set it, and confirmed when the user set or accepted it on one of them. What is known
//! in a country, and how often it is observed there, comes from plan 2g's country lists
//! (GBIF's openly licensed records; tools/export_species_regions_gbif.py). A species' detail
//! also says how to tell it from its look-alikes in the scope (`guide`, plan species-guide). Species
//! are also collected in packs (`species_packs`), completed by those regular in the scope.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::guide::{self, Guide};
use crate::names::{NameTable, Names};
use crate::region::Regions;
use crate::species_packs::{self, Pack};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Birds,
    Mammals,
    Reptiles,
    Amphibians,
    Dragonflies,
    Other,
}

impl Group {
    pub const ALL: [Group; 6] =
        [Group::Birds, Group::Mammals, Group::Reptiles, Group::Amphibians, Group::Dragonflies, Group::Other];

    /// The group of a taxa-file class; None for classes the lists don't cover.
    pub fn of(class: &str) -> Option<Group> {
        match class {
            "Aves" => Some(Group::Birds),
            "Mammalia" => Some(Group::Mammals),
            "Squamata" | "Testudines" | "Crocodylia" => Some(Group::Reptiles),
            "Amphibia" => Some(Group::Amphibians),
            // Every insect in the taxa file is a dragonfly or a damselfly (Odonata).
            "Insecta" => Some(Group::Dragonflies),
            _ => None,
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// The English name some taxa carry in the taxa file instead of none.
const NO_NAME: &str = "english common name not available";
/// A country's regular species make up this share of its group's observations there, in percent; the
/// rest (vagrants, escapes) are rare.
const REGULAR_PERCENT: u64 = 99;
/// No species is regular on fewer observations than this: in a thinly observed country, the share
/// alone would take in species seen once.
const REGULAR_FLOOR: u64 = 5;
/// The name of the place for sightings on events with no country.
pub const NO_COUNTRY: &str = "No country";

/// A taxon's English name, or "" when it has none.
fn english(t: &[String; 8]) -> &str {
    let name = t[7].trim();
    if name.eq_ignore_ascii_case(NO_NAME) { "" } else { name }
}

/// How a name is written, best first: a capital first letter, then as few other capitals as
/// possible ("Black kite" before "Black Kite" before "black kite").
fn spelling(name: &str) -> (bool, usize) {
    let mut chars = name.chars();
    let first_lower = !chars.next().is_some_and(char::is_uppercase);
    (first_lower, chars.filter(|c| c.is_uppercase()).count())
}

/// The engine's name key of a taxon (`species::group`), in lower case.
fn key_of(t: &[String; 8]) -> String {
    match english(t) {
        "" => format!("{} {}", t[5], t[6]).to_lowercase(),
        name => name.to_lowercase(),
    }
}

/// A species as the engine names it: the taxa sharing one name.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The engine's name key in lower case: the English name, or "genus species".
    pub key: String,
    /// As the keyword is written ("Black kite"); the scientific name when there is no English one.
    pub name: String,
    /// "Genus species" of its most observed taxon (its first when none is observed).
    pub scientific: String,
    /// "Genus species" of each of its taxa, `scientific` first, without repeats (for the guide).
    pub scientifics: Vec<String>,
    pub family: String,
    pub order: String,
    pub class: String,
    pub group: Group,
    /// Rows of the taxa file.
    pub taxa: Vec<u32>,
    /// Position among the listed entries, from 1; None when no country lists it.
    pub number: Option<u32>,
    /// Records in all countries.
    pub observations: u64,
    /// Regular in at least one country.
    pub regular: bool,
    /// Its place in `Dex::packs`; None for the few taxa with no family.
    pub pack: Option<usize>,
}

/// The fewest observations a regular species of a group has, from the group's counts in a country:
/// those of the last species that makes up the top share, or the floor.
fn regular_from(mut counts: Vec<u64>) -> u64 {
    counts.sort_unstable_by(|a, b| b.cmp(a));
    let total: u64 = counts.iter().sum();
    let mut run = 0;
    let last = counts.into_iter().find(|n| {
        run += n;
        run * 100 >= total * REGULAR_PERCENT
    });
    last.unwrap_or(0).max(REGULAR_FLOOR)
}

#[derive(Clone, Debug, PartialEq)]
pub struct CountryList {
    pub code: String,
    pub name: String,
    /// The entries listed there, in field-guide order, with their observations there.
    pub entries: Vec<(usize, u64)>,
    at: HashMap<usize, usize>,
    /// The regular ones of `entries` (`regular_from`, per group).
    regular: HashSet<usize>,
}

impl CountryList {
    pub fn has(&self, entry: usize) -> bool {
        self.at.contains_key(&entry)
    }

    /// The entry's number in this list, from 1.
    pub fn number(&self, entry: usize) -> Option<u32> {
        self.at.get(&entry).map(|&i| i as u32 + 1)
    }

    pub fn observations(&self, entry: usize) -> Option<u64> {
        self.at.get(&entry).map(|&i| self.entries[i].1)
    }

    /// The entry is regular here, not a rarity: it completes its pack.
    pub fn regular(&self, entry: usize) -> bool {
        self.regular.contains(&entry)
    }
}

/// The field guide: every animal name the species model knows, and every country's list.
pub struct Dex {
    pub entries: Vec<Entry>,
    by_key: HashMap<String, usize>,
    /// By name, as the country lists are.
    countries: Vec<CountryList>,
    by_code: HashMap<String, usize>,
    /// The listed entries per group.
    listed: [u32; 6],
    /// The packs in the order they show: those written for birds and mammals, then one per family of
    /// the other groups.
    pub packs: Vec<Pack>,
}

impl Dex {
    pub fn new(regions: &Regions) -> Dex {
        let taxa = regions.taxa();
        // The name groups of the animal taxa, in the order of their first row.
        let mut entries: Vec<Entry> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        for (i, t) in taxa.iter().enumerate() {
            if t[0] != "Animalia" {
                continue;
            }
            let Some(group) = Group::of(&t[2]) else { continue };
            let key = key_of(t);
            if let Some(&e) = at.get(&key) {
                entries[e].taxa.push(i as u32);
                // "Black kite" rather than "Black Kite" when the taxa spell it both ways.
                let name = english(t);
                if !name.is_empty() && spelling(name) < spelling(&entries[e].name) {
                    entries[e].name = name.to_string();
                }
                continue;
            }
            let scientific = format!("{} {}", t[5], t[6]);
            let name = match english(t) {
                "" => scientific.clone(),
                name => name.to_string(),
            };
            at.insert(key.clone(), entries.len());
            entries.push(Entry {
                key,
                name,
                scientific,
                scientifics: vec![],
                family: t[4].clone(),
                order: t[3].clone(),
                class: t[2].clone(),
                group,
                taxa: vec![i as u32],
                number: None,
                observations: 0,
                regular: false,
                pack: None,
            });
        }
        // Field-guide order: by group, then the taxa file's order (a stable sort keeps it).
        entries.sort_by_key(|e| (e.group, e.taxa[0]));
        let mut entry_of = vec![usize::MAX; taxa.len()];
        let mut by_key = HashMap::with_capacity(entries.len() * 2);
        for (e, entry) in entries.iter().enumerate() {
            by_key.insert(entry.key.clone(), e);
            for &t in &entry.taxa {
                entry_of[t as usize] = e;
            }
        }
        // A taxon's scientific name finds its entry too, unless an English name has it.
        for (e, entry) in entries.iter().enumerate() {
            for &t in &entry.taxa {
                let t = &taxa[t as usize];
                by_key.entry(format!("{} {}", t[5], t[6]).to_lowercase()).or_insert(e);
            }
        }

        // Fossils have records too, but nobody can collect them: they are never regular.
        let extinct: HashSet<&str> = species_packs::builtin()
            .iter()
            .filter(|p| p.id.starts_with("extinct-"))
            .flat_map(|p| p.families.iter().map(String::as_str))
            .collect();

        let mut countries = Vec::with_capacity(regions.countries().len());
        let mut listed_entry = vec![false; entries.len()];
        let mut taxon_obs = vec![0u64; taxa.len()];
        for c in regions.countries() {
            let mut seen: HashMap<usize, u64> = HashMap::new();
            for (j, &t) in c.taxa.iter().enumerate() {
                let e = entry_of.get(t as usize).copied().unwrap_or(usize::MAX);
                if e == usize::MAX {
                    continue;
                }
                let n = u64::from(c.counts.get(j).copied().unwrap_or(0));
                *seen.entry(e).or_default() += n;
                taxon_obs[t as usize] += n;
            }
            let mut list: Vec<(usize, u64)> = seen.into_iter().collect();
            list.sort_unstable();
            for &(e, n) in &list {
                listed_entry[e] = true;
                entries[e].observations += n;
            }
            let at = list.iter().enumerate().map(|(i, &(e, _))| (e, i)).collect();
            let mut regular = HashSet::new();
            for g in Group::ALL {
                let of = || {
                    list.iter().filter(|(e, _)| entries[*e].group == g && !extinct.contains(entries[*e].family.as_str()))
                };
                let from = regular_from(of().map(|&(_, n)| n).collect());
                regular.extend(of().filter(|&&(_, n)| n >= from).map(|&(e, _)| e));
            }
            for &e in &regular {
                entries[e].regular = true;
            }
            let (code, name) = (c.code.to_uppercase(), c.name.clone());
            countries.push(CountryList { code, name, entries: list, at, regular });
        }
        // The scientific name of a name shared by several taxa is its most observed one's: "Black
        // kite" is Milvus migrans more often than M. aegyptius.
        for entry in entries.iter_mut().filter(|e| e.taxa.len() > 1) {
            let first = entry.taxa[0];
            let top = entry
                .taxa
                .iter()
                .copied()
                .fold(first, |a, b| if taxon_obs[b as usize] > taxon_obs[a as usize] { b } else { a });
            if top != first {
                let t = &taxa[top as usize];
                entry.scientific = format!("{} {}", t[5], t[6]);
                entry.family = t[4].clone();
                entry.order = t[3].clone();
            }
        }
        for entry in &mut entries {
            let mut all = vec![entry.scientific.clone()];
            for &t in &entry.taxa {
                let t = &taxa[t as usize];
                let s = format!("{} {}", t[5], t[6]);
                if !all.iter().any(|a| a.eq_ignore_ascii_case(&s)) {
                    all.push(s);
                }
            }
            entry.scientifics = all;
        }
        let mut packs = species_packs::builtin().to_vec();
        let mut pack_of: HashMap<(Group, String), usize> = HashMap::new();
        for (i, p) in packs.iter().enumerate() {
            pack_of.extend(p.families.iter().map(|f| ((p.group, f.clone()), i)));
        }
        for entry in entries.iter_mut().filter(|e| !e.family.is_empty()) {
            let family = &entry.family;
            let at = *pack_of.entry((entry.group, family.clone())).or_insert_with(|| {
                packs.push(Pack {
                    id: family.to_lowercase(),
                    title: family.clone(),
                    group: entry.group,
                    families: vec![family.clone()],
                });
                packs.len() - 1
            });
            entry.pack = Some(at);
        }
        let mut number = 0;
        let mut listed = [0u32; 6];
        for (e, entry) in entries.iter_mut().enumerate() {
            if listed_entry[e] {
                number += 1;
                entry.number = Some(number);
                listed[entry.group.index()] += 1;
            }
        }
        let by_code = countries.iter().enumerate().map(|(i, c)| (c.code.clone(), i)).collect();
        Dex { entries, by_key, countries, by_code, listed, packs }
    }

    /// The entry for a keyword: its English name or a taxon's "genus species", ignoring case and
    /// spaces around it.
    pub fn find(&self, keyword: &str) -> Option<usize> {
        self.by_key.get(&keyword.trim().to_lowercase()).copied()
    }

    pub fn country(&self, code: &str) -> Option<&CountryList> {
        self.by_code.get(&code.trim().to_uppercase()).map(|&i| &self.countries[i])
    }

    /// Every country's list, by name.
    pub fn countries(&self) -> &[CountryList] {
        &self.countries
    }

    /// The entries some country lists.
    pub fn listed(&self) -> u32 {
        self.listed.iter().sum()
    }

    /// The codes the dex has a list for, as it writes them, without repeats.
    fn known(&self, codes: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in codes {
            if let Some(list) = self.country(c)
                && !out.contains(&list.code)
            {
                out.push(list.code.clone());
            }
        }
        out
    }
}

/// A photo with a species keyword.
#[derive(Clone, Debug, PartialEq)]
pub struct Sighting {
    pub photo: i64,
    pub event: i64,
    pub event_name: String,
    /// YYYY-MM-DD: the capture day, else the event's first day.
    pub day: String,
    /// The event's countries (ISO 3166 alpha-2); empty when it has none.
    pub codes: Vec<String>,
    pub keyword: String,
    /// "keep", "undecided" or "reject".
    pub verdict: String,
    pub stars: u8,
    /// The photo is in the event's `_Rejects` folder.
    pub in_rejects: bool,
    /// The user set or accepted the keyword (not only the engine).
    pub by_hand: bool,
    /// The subject's share of the frame, from the facts; for choosing the card's photo.
    pub subject_area: Option<f64>,
    /// The subject touches a frame edge (facts `edges`): a whole animal makes a better card.
    pub cut_off: bool,
}

/// An event, for the places the life list shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    pub event: i64,
    pub name: String,
    /// The event's first day.
    pub day: String,
    pub codes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Show {
    Seen,
    Left,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    Number,
    Observed,
    Recent,
    Name,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    /// "world", "none" (events with no country), or an ISO code.
    pub scope: String,
    pub show: Show,
    pub group: Option<Group>,
    #[serde(default)]
    pub text: String,
    /// Only species the user confirmed on a photo.
    #[serde(default)]
    pub confirmed_only: bool,
    /// Left to see: only species seen nowhere.
    #[serde(default)]
    pub new_only: bool,
    pub sort: Sort,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub key: String,
    /// The world number, or the country number in a country.
    pub number: Option<u32>,
    pub name: String,
    pub scientific: Option<String>,
    pub family: Option<String>,
    pub group: Group,
    pub names: Option<Names>,
    /// Photographed in the scope.
    pub seen: bool,
    /// Not in the scope, but somewhere else (country names).
    pub seen_elsewhere: Vec<String>,
    pub confirmed: bool,
    pub kept: bool,
    /// The best stars among its photos in the scope.
    pub stars: u8,
    /// Its photos in the scope.
    pub photos: u32,
    /// The photo for its card.
    pub best: Option<i64>,
    pub first_day: Option<String>,
    pub last_day: Option<String>,
    /// Records in the scope (the world: all countries).
    pub observations: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub total: usize,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupTally {
    pub group: Group,
    pub seen: u32,
    pub known: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tally {
    pub seen: u32,
    pub known: u32,
    pub groups: Vec<GroupTally>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub code: String,
    pub name: String,
    pub tally: Tally,
    /// Events with photos there.
    pub events: u32,
    pub last_day: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unplaced {
    pub tally: Tally,
    pub events: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub world: Tally,
    pub photos: u32,
    pub places: Vec<Place>,
    pub unplaced: Option<Unplaced>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SightingRow {
    pub photo: i64,
    pub event: i64,
    pub event_name: String,
    pub day: String,
    pub verdict: String,
    pub stars: u8,
    pub in_rejects: bool,
    pub by_hand: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountryName {
    pub code: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LivesIn {
    pub code: String,
    pub name: String,
    pub observations: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    /// In the world scope.
    pub row: Row,
    /// As the country asked for shows it (its number and observations there, its photos there);
    /// None in the world, in No country and for an unknown scope.
    pub scope_row: Option<Row>,
    pub order: Option<String>,
    pub class: Option<String>,
    /// Latest first.
    pub sightings: Vec<SightingRow>,
    /// "" (No country) last.
    pub seen_in: Vec<CountryName>,
    /// The user's places whose list has it, most observed first.
    pub lives_in: Vec<LivesIn>,
    /// How to tell it, in the scope asked for.
    pub guide: GuideView,
    /// Its pack in the scope asked for; in the world when the scope has none, or in No country.
    pub pack: Option<PackView>,
}

/// A pack in a scope: how many of its cards are collected. A card is a species; it is collected by any
/// photo of it there, and gold when one was kept.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackView {
    pub id: String,
    pub title: String,
    pub group: Group,
    /// Its scientific families, for the search.
    pub families: Vec<String>,
    /// "world" or a country code: where it is counted.
    pub scope: String,
    /// The regular cards, which complete it.
    pub regular: u32,
    /// Those of them collected.
    pub collected: u32,
    /// The rare cards, which never count against it.
    pub rare: u32,
    pub rare_collected: u32,
    /// Collected cards, regular or rare, with a kept photo.
    pub gold: u32,
    /// Photos for its picture: up to three of its cards', the gold ones first.
    pub best: Vec<i64>,
}

/// A pack's regular cards of one scientific family.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FamilyCards {
    pub family: String,
    pub rows: Vec<Row>,
}

/// An open pack.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackCards {
    pub pack: PackView,
    /// Those with a regular card in the scope.
    pub families: Vec<FamilyCards>,
    pub rare: Vec<Row>,
}

/// A look-alike in a group, or a related species, as the detail shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberView {
    /// The life list's key; None when no entry has the name.
    pub key: Option<String>,
    /// The entry's name, or the scientific name without an entry.
    pub name: String,
    pub names: Option<Names>,
    /// As the guide writes it (a related species: the entry's).
    pub scientific: String,
    /// For its icon (Other without an entry).
    pub group: Group,
    /// The photo for its portrait when seen (the best in the world).
    pub best: Option<i64>,
    /// How it differs from the others: the group's line, else its first mark, else "". Related
    /// species have none.
    pub line: String,
    /// Seen anywhere.
    pub seen: bool,
    /// The scope's country lists it; in the world, some country does.
    pub here: bool,
    /// The species the detail is about.
    pub this: bool,
}

/// Look-alikes, with the order to look at things in.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupView {
    pub id: String,
    pub title: String,
    /// The countries it applies in, as the dex names them; empty: everywhere.
    #[serde(rename = "where")]
    pub where_: Vec<CountryName>,
    pub tell: Vec<String>,
    pub mistake: Option<String>,
    pub remember: Option<String>,
    /// In the group's order.
    pub members: Vec<MemberView>,
}

/// How to tell a species: its marks, and the look-alikes of the scope.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideView {
    pub marks: Vec<String>,
    pub remember: Option<String>,
    /// The groups it is in that apply in the scope (in a country, those for everywhere or for it).
    pub groups: Vec<GroupView>,
    /// With no group in the scope: up to four entries of its genus, else its family, that the
    /// scope's country lists (any country in the world), most observed there first.
    pub related: Vec<MemberView>,
}

/// A seen species: an entry of the dex, or a keyword that matches none.
struct Seen {
    key: String,
    entry: Option<usize>,
    /// The entry's name, or the keyword as first written.
    name: String,
    /// Indices into the sightings.
    sightings: Vec<usize>,
    /// The countries its sightings count in.
    countries: BTreeSet<String>,
    /// Some sighting counts under No country.
    unplaced: bool,
}

impl Seen {
    fn group(&self, dex: &Dex) -> Group {
        self.entry.map_or(Group::Other, |e| dex.entries[e].group)
    }
}

/// An item of a page: an entry of the guide, a seen species, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Item {
    entry: Option<usize>,
    seen: Option<usize>,
}

#[derive(Clone, Copy)]
enum Scope<'d> {
    World,
    Unplaced,
    Country(&'d CountryList),
}

pub struct LifeList<'a> {
    dex: &'a Dex,
    names: Option<&'a NameTable>,
    sightings: Vec<Sighting>,
    /// The countries each sighting counts in (the dex's codes); empty: No country.
    counts_in: Vec<Vec<String>>,
    /// With the codes the dex knows only.
    visits: Vec<Visit>,
    seen: Vec<Seen>,
    seen_at: HashMap<String, usize>,
    seen_of_entry: HashMap<usize, usize>,
    /// The ID notes and look-alike groups (the built-in guide unless `with_guide`).
    guide: &'a Guide,
}

fn some_text(s: &Option<String>) -> Option<String> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

fn verdict_rank(v: &str) -> u8 {
    match v {
        "keep" => 2,
        "reject" => 0,
        _ => 1,
    }
}

/// The photo for a species' card: the best verdict, out of `_Rejects`, the most stars, the whole
/// animal (not cut off by a frame edge), the biggest subject, the latest day.
fn best<'s>(sightings: &[&'s Sighting]) -> Option<&'s Sighting> {
    let rank = |s: &Sighting| {
        let area = s.subject_area.map_or(0, |a| (a.clamp(0.0, 1.0) * 1e6) as u64);
        (verdict_rank(&s.verdict), !s.in_rejects, s.stars, !s.cut_off, area)
    };
    sightings
        .iter()
        .copied()
        .max_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.day.cmp(&b.day)).then_with(|| a.photo.cmp(&b.photo)))
}

impl<'a> LifeList<'a> {
    pub fn new(
        dex: &'a Dex,
        names: Option<&'a NameTable>,
        sightings: Vec<Sighting>,
        visits: Vec<Visit>,
    ) -> LifeList<'a> {
        let visits: Vec<Visit> = visits.into_iter().map(|v| Visit { codes: dex.known(&v.codes), ..v }).collect();
        let mut seen: Vec<Seen> = Vec::new();
        let mut seen_at: HashMap<String, usize> = HashMap::new();
        let mut seen_of_entry: HashMap<usize, usize> = HashMap::new();
        let mut counts_in = Vec::with_capacity(sightings.len());
        for (i, s) in sightings.iter().enumerate() {
            let entry = dex.find(&s.keyword);
            let key = entry.map_or_else(|| s.keyword.trim().to_lowercase(), |e| dex.entries[e].key.clone());
            let codes = dex.known(&s.codes);
            // The event's countries whose list has it; all of them when none does.
            let listed: Vec<String> = match entry {
                Some(e) => codes.iter().filter(|c| dex.country(c).is_some_and(|l| l.has(e))).cloned().collect(),
                None => vec![],
            };
            let here = if listed.is_empty() { codes } else { listed };
            let k = match seen_at.get(&key) {
                Some(&k) => k,
                None => {
                    let name = entry.map_or_else(|| s.keyword.trim().to_string(), |e| dex.entries[e].name.clone());
                    seen.push(Seen {
                        key: key.clone(),
                        entry,
                        name,
                        sightings: vec![],
                        countries: BTreeSet::new(),
                        unplaced: false,
                    });
                    seen_at.insert(key, seen.len() - 1);
                    if let Some(e) = entry {
                        seen_of_entry.insert(e, seen.len() - 1);
                    }
                    seen.len() - 1
                }
            };
            let sp = &mut seen[k];
            sp.sightings.push(i);
            if here.is_empty() {
                sp.unplaced = true;
            }
            sp.countries.extend(here.iter().cloned());
            counts_in.push(here);
        }
        LifeList { dex, names, sightings, counts_in, visits, seen, seen_at, seen_of_entry, guide: Guide::builtin() }
    }

    /// The same list with another guide (tests).
    pub fn with_guide(self, guide: &'a Guide) -> LifeList<'a> {
        LifeList { guide, ..self }
    }

    /// Every photo sighted, with its species' key (what the search reads of the tags).
    pub fn photo_keys(&self) -> impl Iterator<Item = (i64, &str)> {
        self.seen.iter().flat_map(|s| s.sightings.iter().map(|&i| (self.sightings[i].photo, s.key.as_str())))
    }

    fn scope(&self, scope: &str) -> Option<Scope<'a>> {
        match scope.trim() {
            "world" => Some(Scope::World),
            "none" => Some(Scope::Unplaced),
            code => self.dex.country(code).map(Scope::Country),
        }
    }

    /// The sighting counts in the scope.
    fn counts(&self, sighting: usize, scope: Scope) -> bool {
        match scope {
            Scope::World => true,
            Scope::Unplaced => self.counts_in[sighting].is_empty(),
            Scope::Country(c) => self.counts_in[sighting].contains(&c.code),
        }
    }

    fn seen_in(&self, seen: &Seen, scope: Scope) -> bool {
        match scope {
            Scope::World => true,
            Scope::Unplaced => seen.unplaced,
            Scope::Country(c) => seen.countries.contains(&c.code),
        }
    }

    fn item_seen_in(&self, item: Item, scope: Scope) -> bool {
        item.seen.is_some_and(|s| self.seen_in(&self.seen[s], scope))
    }

    fn sightings_in(&self, item: Item, scope: Scope) -> Vec<&Sighting> {
        item.seen.map_or_else(Vec::new, |s| {
            self.seen[s].sightings.iter().filter(|&&i| self.counts(i, scope)).map(|&i| &self.sightings[i]).collect()
        })
    }

    fn name_of(&self, item: Item) -> &str {
        match (item.entry, item.seen) {
            (Some(e), _) => &self.dex.entries[e].name,
            (None, Some(s)) => &self.seen[s].name,
            (None, None) => "",
        }
    }

    fn key_of(&self, item: Item) -> &str {
        match (item.entry, item.seen) {
            (Some(e), _) => &self.dex.entries[e].key,
            (None, Some(s)) => &self.seen[s].key,
            (None, None) => "",
        }
    }

    fn group_of(&self, item: Item) -> Group {
        item.entry.map_or(Group::Other, |e| self.dex.entries[e].group)
    }

    fn number_of(&self, item: Item, scope: Scope) -> Option<u32> {
        let e = item.entry?;
        match scope {
            Scope::Country(c) => c.number(e),
            _ => self.dex.entries[e].number,
        }
    }

    fn observations_of(&self, item: Item, scope: Scope) -> Option<u64> {
        let e = item.entry?;
        match scope {
            Scope::World => self.dex.entries[e].number.map(|_| self.dex.entries[e].observations),
            Scope::Unplaced => None,
            Scope::Country(c) => c.observations(e),
        }
    }

    fn names_of(&self, item: Item) -> Option<&Names> {
        self.names?.get(self.key_of(item))
    }

    /// The scope's items before filters: its seen species and its list.
    fn items(&self, scope: Scope) -> Vec<Item> {
        let mut out: Vec<Item> = Vec::new();
        for (i, s) in self.seen.iter().enumerate() {
            if self.seen_in(s, scope) {
                out.push(Item { entry: s.entry, seen: Some(i) });
            }
        }
        let add = |e: usize, out: &mut Vec<Item>| {
            let seen = self.seen_of_entry.get(&e).copied();
            // Those seen in the scope are in already.
            if !seen.is_some_and(|s| self.seen_in(&self.seen[s], scope)) {
                out.push(Item { entry: Some(e), seen });
            }
        };
        match scope {
            Scope::World => {
                for (e, entry) in self.dex.entries.iter().enumerate() {
                    if entry.number.is_some() {
                        add(e, &mut out);
                    }
                }
            }
            Scope::Country(c) => {
                for &(e, _) in &c.entries {
                    add(e, &mut out);
                }
            }
            Scope::Unplaced => {}
        }
        out
    }

    fn matches(&self, item: Item, text: &str) -> bool {
        let names = self.names_of(item);
        let scientific = item.entry.map(|e| self.dex.entries[e].scientific.as_str());
        [
            Some(self.name_of(item)),
            scientific,
            names.and_then(|n| n.fr.as_deref()),
            names.and_then(|n| n.zh.as_deref()),
            names.and_then(|n| n.pinyin.as_deref()),
        ]
        .into_iter()
        .flatten()
        .any(|s| fold(s).contains(text))
    }

    fn row(&self, item: Item, scope: Scope) -> Row {
        let entry = item.entry.map(|e| &self.dex.entries[e]);
        let here = self.sightings_in(item, scope);
        let seen = !here.is_empty();
        let mut seen_elsewhere = Vec::new();
        if let (false, Some(s)) = (seen, item.seen) {
            let s = &self.seen[s];
            seen_elsewhere = s.countries.iter().filter_map(|c| self.dex.country(c)).map(|c| c.name.clone()).collect();
            seen_elsewhere.sort();
            if s.unplaced {
                seen_elsewhere.push(NO_COUNTRY.to_string());
            }
        }
        Row {
            key: self.key_of(item).to_string(),
            number: self.number_of(item, scope),
            name: self.name_of(item).to_string(),
            scientific: entry.map(|e| e.scientific.clone()),
            family: entry.map(|e| e.family.clone()),
            group: self.group_of(item),
            names: self.names_of(item).cloned(),
            seen,
            seen_elsewhere,
            confirmed: here.iter().any(|s| s.by_hand),
            kept: here.iter().any(|s| s.verdict == "keep"),
            stars: here.iter().map(|s| s.stars).max().unwrap_or(0),
            photos: here.len() as u32,
            best: best(&here).map(|s| s.photo),
            first_day: here.iter().map(|s| s.day.as_str()).min().map(String::from),
            last_day: here.iter().map(|s| s.day.as_str()).max().map(String::from),
            observations: self.observations_of(item, scope),
        }
    }

    pub fn page(&self, q: &Query) -> Page {
        let Some(scope) = self.scope(&q.scope) else { return Page { total: 0, rows: vec![] } };
        let text = fold(&q.text);
        let mut items: Vec<Item> = self
            .items(scope)
            .into_iter()
            .filter(|&item| {
                let seen = self.item_seen_in(item, scope);
                let shown = match q.show {
                    Show::Seen => seen,
                    Show::Left => !seen,
                    Show::All => true,
                };
                shown
                    && q.group.is_none_or(|g| self.group_of(item) == g)
                    && !(q.confirmed_only && seen && !self.sightings_in(item, scope).iter().any(|s| s.by_hand))
                    && !(q.new_only && q.show == Show::Left && item.seen.is_some())
                    && (text.is_empty() || self.matches(item, &text))
            })
            .collect();

        struct Key<'k> {
            number: Option<u32>,
            observations: Option<u64>,
            last_day: Option<&'k str>,
            name: String,
        }
        let keys: HashMap<(Option<usize>, Option<usize>), Key> = items
            .iter()
            .map(|&item| {
                let last_day = match q.sort {
                    Sort::Recent => item.seen.and_then(|s| {
                        self.seen[s]
                            .sightings
                            .iter()
                            .filter(|&&i| self.counts(i, scope))
                            .map(|&i| self.sightings[i].day.as_str())
                            .max()
                    }),
                    _ => None,
                };
                let key = Key {
                    number: self.number_of(item, scope),
                    observations: self.observations_of(item, scope),
                    last_day,
                    name: self.name_of(item).to_lowercase(),
                };
                ((item.entry, item.seen), key)
            })
            .collect();
        // None last, whichever way the values run.
        fn some_first<T: Ord>(a: Option<T>, b: Option<T>, cmp: impl Fn(T, T) -> Ordering) -> Ordering {
            match (a, b) {
                (Some(a), Some(b)) => cmp(a, b),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
        }
        items.sort_by(|a, b| {
            let (ka, kb) = (&keys[&(a.entry, a.seen)], &keys[&(b.entry, b.seen)]);
            let by_number = || some_first(ka.number, kb.number, |x, y| x.cmp(&y));
            let first = match q.sort {
                Sort::Number => Ordering::Equal,
                Sort::Observed => some_first(ka.observations, kb.observations, |x, y| y.cmp(&x)),
                Sort::Recent => some_first(ka.last_day, kb.last_day, |x, y| y.cmp(x)),
                Sort::Name => ka.name.cmp(&kb.name),
            };
            first.then_with(by_number).then_with(|| ka.name.cmp(&kb.name))
        });
        let total = items.len();
        let rows = items.into_iter().skip(q.offset).take(q.limit).map(|item| self.row(item, scope)).collect();
        Page { total, rows }
    }

    fn regular_in(&self, e: usize, scope: Scope) -> bool {
        match scope {
            Scope::Country(c) => c.regular(e),
            _ => self.dex.entries[e].regular,
        }
    }

    /// The scope's cards of each pack, in field-guide order: its list and the species seen there.
    fn pack_items(&self, scope: Scope) -> BTreeMap<usize, Vec<Item>> {
        let mut out: BTreeMap<usize, Vec<Item>> = BTreeMap::new();
        for item in self.items(scope) {
            if let Some(p) = item.entry.and_then(|e| self.dex.entries[e].pack) {
                out.entry(p).or_default().push(item);
            }
        }
        for items in out.values_mut() {
            items.sort_by_key(|i| i.entry);
        }
        out
    }

    /// The pack over its cards in the scope; None when it doesn't show there: no regular card and
    /// none collected.
    fn pack_view(&self, p: usize, items: &[Item], scope: Scope) -> Option<PackView> {
        let pack = &self.dex.packs[p];
        let code = match scope {
            Scope::Country(c) => c.code.clone(),
            _ => "world".to_string(),
        };
        let (mut regular, mut collected, mut rare, mut rare_collected) = (0, 0, 0, 0);
        let mut photos: Vec<(bool, i64)> = Vec::new();
        for item in items {
            let here = self.sightings_in(*item, scope);
            let (all, got) = match item.entry.is_some_and(|e| self.regular_in(e, scope)) {
                true => (&mut regular, &mut collected),
                false => (&mut rare, &mut rare_collected),
            };
            *all += 1;
            if let Some(b) = best(&here) {
                *got += 1;
                photos.push((here.iter().any(|s| s.verdict == "keep"), b.photo));
            }
        }
        if regular == 0 && photos.is_empty() {
            return None;
        }
        let gold = photos.iter().filter(|(kept, _)| *kept).count() as u32;
        photos.sort_by_key(|(kept, _)| !kept);
        Some(PackView {
            id: pack.id.clone(),
            title: pack.title.clone(),
            group: pack.group,
            families: pack.families.clone(),
            scope: code,
            regular,
            collected,
            rare,
            rare_collected,
            gold,
            best: photos.into_iter().take(3).map(|(_, photo)| photo).collect(),
        })
    }

    /// The world or a country: No country has no list, so no packs.
    fn pack_scope(&self, scope: &str) -> Option<Scope<'a>> {
        self.scope(scope).filter(|s| !matches!(s, Scope::Unplaced))
    }

    /// The packs of the world or a country, in their order.
    pub fn packs(&self, scope: &str) -> Vec<PackView> {
        let Some(scope) = self.pack_scope(scope) else { return vec![] };
        self.pack_items(scope).iter().filter_map(|(&p, items)| self.pack_view(p, items, scope)).collect()
    }

    /// One pack's cards: the regular ones by family, then the rare ones. None when it doesn't show in
    /// the scope.
    pub fn pack(&self, scope: &str, id: &str) -> Option<PackCards> {
        let scope = self.pack_scope(scope)?;
        let p = self.dex.packs.iter().position(|p| p.id == id)?;
        let items = self.pack_items(scope).remove(&p)?;
        let pack = self.pack_view(p, &items, scope)?;
        let of = |i: &Item| i.entry.map_or("", |e| self.dex.entries[e].family.as_str());
        let (regular, rare): (Vec<Item>, Vec<Item>) =
            items.into_iter().partition(|i| i.entry.is_some_and(|e| self.regular_in(e, scope)));
        let rows = |items: Vec<Item>| items.into_iter().map(|i| self.row(i, scope)).collect::<Vec<Row>>();
        let families = self.dex.packs[p].families.iter().filter_map(|f| {
            let rows = rows(regular.iter().copied().filter(|i| of(i) == f).collect());
            (!rows.is_empty()).then(|| FamilyCards { family: f.clone(), rows })
        });
        Some(PackCards { families: families.collect(), rare: rows(rare), pack })
    }

    /// The pack of an entry in the scope, else in the world.
    fn pack_of(&self, e: usize, scope: Scope) -> Option<PackView> {
        let p = self.dex.entries[e].pack?;
        let within = |scope| self.pack_view(p, self.pack_items(scope).get(&p)?, scope);
        match scope {
            Scope::Country(_) => within(scope),
            _ => None,
        }
        .or_else(|| within(Scope::World))
    }

    fn tally<'s>(
        &self,
        seen: impl Iterator<Item = &'s Seen>,
        mut known: [u32; 6],
        listed: impl Fn(usize) -> bool,
    ) -> Tally {
        let mut got = [0u32; 6];
        for s in seen {
            let g = s.group(self.dex).index();
            got[g] += 1;
            if !s.entry.is_some_and(&listed) {
                known[g] += 1;
            }
        }
        let groups: Vec<GroupTally> = Group::ALL
            .iter()
            .filter(|g| known[g.index()] > 0)
            .map(|&g| GroupTally { group: g, seen: got[g.index()], known: known[g.index()] })
            .collect();
        Tally { seen: got.iter().sum(), known: known.iter().sum(), groups }
    }

    fn country_tally(&self, c: &CountryList) -> Tally {
        let mut known = [0u32; 6];
        for &(e, _) in &c.entries {
            known[self.dex.entries[e].group.index()] += 1;
        }
        self.tally(self.seen.iter().filter(|s| s.countries.contains(&c.code)), known, |e| c.has(e))
    }

    fn world_tally(&self) -> Tally {
        self.tally(self.seen.iter(), self.dex.listed, |e| self.dex.entries[e].number.is_some())
    }

    fn places(&self) -> Vec<Place> {
        #[derive(Default)]
        struct At {
            events: u32,
            last_day: Option<String>,
        }
        let mut at: BTreeMap<String, At> = BTreeMap::new();
        for v in &self.visits {
            for code in &v.codes {
                let p = at.entry(code.clone()).or_default();
                p.events += 1;
                if p.last_day.as_deref().is_none_or(|d| v.day.as_str() > d) {
                    p.last_day = Some(v.day.clone());
                }
            }
        }
        let mut places: Vec<Place> = at
            .into_iter()
            .filter_map(|(code, p)| {
                let c = self.dex.country(&code)?;
                Some(Place {
                    code: c.code.clone(),
                    name: c.name.clone(),
                    tally: self.country_tally(c),
                    events: p.events,
                    last_day: p.last_day,
                })
            })
            .collect();
        places.sort_by(|a, b| b.last_day.cmp(&a.last_day).then_with(|| a.name.cmp(&b.name)));
        places
    }

    pub fn summary(&self) -> Summary {
        let unplaced = self.seen.iter().any(|s| s.unplaced).then(|| {
            let seen = self.seen.iter().filter(|s| s.unplaced);
            Unplaced {
                tally: self.tally(seen, [0; 6], |_| false),
                events: self.visits.iter().filter(|v| v.codes.is_empty()).count() as u32,
            }
        });
        Summary { world: self.world_tally(), photos: self.sightings.len() as u32, places: self.places(), unplaced }
    }

    /// The guide's note of an entry: that of any of its taxa, the most observed one's first.
    fn note_of(&self, e: usize) -> Option<&'a guide::Note> {
        let guide: &'a Guide = self.guide;
        self.dex.entries[e].scientifics.iter().find_map(|s| guide.note(s))
    }

    /// The groups naming any of the entry's taxa, without repeats: a region's before those for
    /// everywhere, each kind in the guide's order (`Guide::order`).
    fn groups_of(&self, e: usize) -> Vec<&'a guide::Group> {
        let guide: &'a Guide = self.guide;
        let mut out: Vec<&guide::Group> = Vec::new();
        for s in &self.dex.entries[e].scientifics {
            for g in guide.groups_of(s) {
                if !out.iter().any(|o| o.id == g.id) {
                    out.push(g);
                }
            }
        }
        out.sort_by_key(|g| guide.order(g));
        out
    }

    /// No country lists the entry: no open record goes by its name (a fossil, or a species filed
    /// under another name), so none counts for it. Like plan 2g's region filter, the guide
    /// takes it to live everywhere.
    fn unlisted(&self, e: usize) -> bool {
        self.dex.entries[e].number.is_none()
    }

    /// The entry of a name the guide writes ("genus species"; a subspecies counts
    /// for its species).
    fn entry_of(&self, scientific: &str) -> Option<usize> {
        let key = guide::key(scientific);
        if key.is_empty() { None } else { self.dex.find(&key) }
    }

    /// The scope's country lists the entry; in the world (and No country), some country does.
    fn listed_in(&self, e: usize, scope: Scope) -> bool {
        match scope {
            Scope::Country(c) => c.has(e),
            _ => self.dex.entries[e].number.is_some(),
        }
    }

    /// Countries as the dex names them (an unknown code as itself).
    fn country_names(&self, codes: &[String]) -> Vec<CountryName> {
        codes
            .iter()
            .map(|c| match self.dex.country(c) {
                Some(l) => CountryName { code: l.code.clone(), name: l.name.clone() },
                None => CountryName { code: c.trim().to_uppercase(), name: c.trim().to_uppercase() },
            })
            .collect()
    }

    /// A member as shown: `name` is the guide's display name, if any. An entry no country lists
    /// is `here` in every scope (`unlisted`).
    fn member(
        &self,
        entry: Option<usize>,
        scientific: &str,
        name: Option<&str>,
        line: String,
        scope: Scope,
        this: Option<usize>,
    ) -> MemberView {
        let name = name.map(str::trim).filter(|n| !n.is_empty());
        let Some(e) = entry else {
            return MemberView {
                key: None,
                name: name.unwrap_or(scientific).to_string(),
                names: None,
                scientific: scientific.to_string(),
                group: Group::Other,
                best: None,
                line,
                seen: false,
                here: false,
                this: false,
            };
        };
        let item = Item { entry: Some(e), seen: self.seen_of_entry.get(&e).copied() };
        let all = self.sightings_in(item, Scope::World);
        MemberView {
            key: Some(self.dex.entries[e].key.clone()),
            name: name.map_or_else(|| self.dex.entries[e].name.clone(), String::from),
            names: self.names_of(item).cloned(),
            scientific: scientific.to_string(),
            group: self.dex.entries[e].group,
            best: best(&all).map(|s| s.photo),
            line,
            seen: !all.is_empty(),
            here: self.unlisted(e) || self.listed_in(e, scope),
            this: this == Some(e),
        }
    }

    /// A member's line: the group's, else its first mark, else "".
    fn line_of(&self, m: &guide::Member, entry: Option<usize>) -> String {
        some_text(&m.line)
            .or_else(|| {
                let note = self.guide.note(&m.scientific).or_else(|| entry.and_then(|e| self.note_of(e)));
                note.and_then(|n| n.marks.first().cloned())
            })
            .unwrap_or_default()
    }

    fn group_view(&self, g: &guide::Group, members: Vec<MemberView>) -> GroupView {
        GroupView {
            id: g.id.clone(),
            title: g.title.clone(),
            where_: self.country_names(&g.where_),
            tell: g.tell.clone(),
            mistake: some_text(&g.mistake),
            remember: some_text(&g.remember),
            members,
        }
    }

    /// An entry no country lists that still belongs among related species in the scope: one the
    /// user has seen; in a country, one the guide places there (a member of a group that applies
    /// there: its records are filed under another name);
    /// in the world, one the guide writes about at all. The taxa's other unlisted entries (7,564 of
    /// them) are mostly fossils and species of far-off places with no open records: the app
    /// check found the African hartebeests as the Chamois's "Related species here" in France, and,
    /// with any note counting, the Common eland.
    fn unlisted_relative(&self, x: usize, scope: Scope) -> bool {
        if !self.unlisted(x) {
            return false;
        }
        if self.seen_of_entry.contains_key(&x) {
            return true;
        }
        match scope {
            Scope::Country(c) => self.groups_of(x).iter().any(|g| g.applies_in(&c.code)),
            _ => self.note_of(x).is_some() || !self.groups_of(x).is_empty(),
        }
    }

    /// Up to four entries of the same genus, else the same family, that the scope lists, most
    /// observed there first, never `e` itself. With fewer than four, entries no country lists that
    /// the user has seen or the guide places in the scope (`unlisted_relative`) of the same genus,
    /// then the same family, follow in field-guide order.
    fn related(&self, e: usize, scope: Scope) -> Vec<MemberView> {
        const MAX: usize = 4;
        let me = &self.dex.entries[e];
        let genus = |x: &Entry| x.scientific.split_whitespace().next().map(str::to_lowercase);
        let my_genus = genus(me);
        let same_genus = |x: &Entry| my_genus.is_some() && genus(x) == my_genus;
        let same_family = |x: &Entry| !me.family.is_empty() && x.family == me.family;
        let observed = |x: usize| match scope {
            Scope::Country(c) => c.observations(x).unwrap_or(0),
            _ => self.dex.entries[x].observations,
        };
        let listed = |same: &dyn Fn(&Entry) -> bool| {
            let candidates: Vec<usize> = match scope {
                Scope::Country(c) => c.entries.iter().map(|&(x, _)| x).collect(),
                _ => (0..self.dex.entries.len()).collect(),
            };
            let mut found: Vec<usize> = candidates
                .into_iter()
                .filter(|&x| x != e && self.listed_in(x, scope) && same(&self.dex.entries[x]))
                .collect();
            found.sort_by(|&a, &b| observed(b).cmp(&observed(a)).then(a.cmp(&b)));
            found.truncate(MAX);
            found
        };
        let mut found = listed(&same_genus);
        if found.is_empty() {
            found = listed(&same_family);
        }
        for same in [&same_genus as &dyn Fn(&Entry) -> bool, &same_family] {
            for x in 0..self.dex.entries.len() {
                if found.len() >= MAX {
                    break;
                }
                if x != e && !found.contains(&x) && same(&self.dex.entries[x]) && self.unlisted_relative(x, scope) {
                    found.push(x);
                }
            }
        }
        found
            .into_iter()
            .map(|x| self.member(Some(x), &self.dex.entries[x].scientific, None, String::new(), scope, Some(e)))
            .collect()
    }

    /// How to tell the entry in the scope: its marks, the groups that apply there (in a country:
    /// those for everywhere or for it; a region's first), or else related species.
    fn guide_view(&self, e: usize, scope: Scope) -> GuideView {
        let note = self.note_of(e);
        let groups: Vec<GroupView> = self
            .groups_of(e)
            .into_iter()
            .filter(|g| match scope {
                Scope::Country(c) => g.applies_in(&c.code),
                _ => true,
            })
            .map(|g| {
                let members = g
                    .members
                    .iter()
                    .map(|m| {
                        let x = self.entry_of(&m.scientific);
                        self.member(x, &m.scientific, m.name.as_deref(), self.line_of(m, x), scope, Some(e))
                    })
                    .collect();
                self.group_view(g, members)
            })
            .collect();
        let related = if groups.is_empty() { self.related(e, scope) } else { vec![] };
        GuideView {
            marks: note.map(|n| n.marks.clone()).unwrap_or_default(),
            remember: note.and_then(|n| some_text(&n.remember)),
            groups,
            related,
        }
    }

    /// One species by its key (`Row.key`): seen, or in the guide. `scope` ("world", "none" or a
    /// country code; an unknown one counts as the world) is for its guide (the look-alikes of
    /// that country, and whether they live there) and `scope_row`.
    pub fn detail(&self, key: &str, scope: &str) -> Option<Detail> {
        let guide_scope = self.scope(scope).unwrap_or(Scope::World);
        let item = match self.dex.find(key) {
            Some(e) => Item { entry: Some(e), seen: self.seen_of_entry.get(&e).copied() },
            None => Item { entry: None, seen: Some(*self.seen_at.get(&key.trim().to_lowercase())?) },
        };
        let entry = item.entry.map(|e| &self.dex.entries[e]);
        let mut sightings: Vec<&Sighting> = self.sightings_in(item, Scope::World);
        sightings.sort_by(|a, b| b.day.cmp(&a.day).then_with(|| b.photo.cmp(&a.photo)));
        let mut seen_in: Vec<CountryName> = Vec::new();
        if let Some(s) = item.seen {
            let s = &self.seen[s];
            seen_in = s
                .countries
                .iter()
                .filter_map(|c| self.dex.country(c))
                .map(|c| CountryName { code: c.code.clone(), name: c.name.clone() })
                .collect();
            seen_in.sort_by(|a, b| a.name.cmp(&b.name));
            if s.unplaced {
                seen_in.push(CountryName { code: String::new(), name: NO_COUNTRY.to_string() });
            }
        }
        let mut lives_in: Vec<LivesIn> = match item.entry {
            Some(e) => self
                .places()
                .into_iter()
                .filter_map(|p| {
                    let observations = self.dex.country(&p.code)?.observations(e)?;
                    Some(LivesIn { code: p.code, name: p.name, observations })
                })
                .collect(),
            None => vec![],
        };
        lives_in.sort_by(|a, b| b.observations.cmp(&a.observations).then_with(|| a.name.cmp(&b.name)));
        Some(Detail {
            row: self.row(item, Scope::World),
            scope_row: match guide_scope {
                Scope::Country(_) => Some(self.row(item, guide_scope)),
                _ => None,
            },
            order: entry.map(|e| e.order.clone()).filter(|o| !o.is_empty()),
            class: entry.map(|e| e.class.clone()),
            sightings: sightings
                .into_iter()
                .map(|s| SightingRow {
                    photo: s.photo,
                    event: s.event,
                    event_name: s.event_name.clone(),
                    day: s.day.clone(),
                    verdict: s.verdict.clone(),
                    stars: s.stars,
                    in_rejects: s.in_rejects,
                    by_hand: s.by_hand,
                })
                .collect(),
            seen_in,
            lives_in,
            guide: item.entry.map(|e| self.guide_view(e, guide_scope)).unwrap_or_default(),
            pack: item.entry.and_then(|e| self.pack_of(e, guide_scope)),
        })
    }
}

/// For search: lower case, Latin accents and pinyin tone marks dropped, and no spaces, hyphens
/// or apostrophes, so "hēi yuān" and "heiyuan" meet.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let plain = match c {
            c if c.is_whitespace() => continue,
            '-' | '\'' | '`' | '\u{2018}' | '\u{2019}' | '\u{2010}' | '\u{2011}' | '\u{2013}' | '\u{2014}' => continue,
            // Combining marks (tones written apart from their letter).
            '\u{300}'..='\u{36f}' => continue,
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ǎ' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ě' | 'ę' | 'ė' | 'ẽ' => 'e',
            'ğ' => 'g',
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ǐ' => 'i',
            'ł' => 'l',
            'ḿ' => 'm',
            'ñ' | 'ń' | 'ň' | 'ǹ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ǒ' | 'ő' => 'o',
            'ř' => 'r',
            'ś' | 'š' | 'ş' => 's',
            'ť' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ǔ' | 'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            'æ' => {
                out.push_str("ae");
                continue;
            }
            'œ' => {
                out.push_str("oe");
                continue;
            }
            'ß' => {
                out.push_str("ss");
                continue;
            }
            c => c,
        };
        out.push(plain);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::Country;

    fn taxon(
        phylum: &str,
        class: &str,
        order: &str,
        family: &str,
        genus: &str,
        species: &str,
        common: &str,
    ) -> [String; 8] {
        ["Animalia", phylum, class, order, family, genus, species, common].map(String::from)
    }

    fn bird(order: &str, family: &str, genus: &str, species: &str, common: &str) -> [String; 8] {
        taxon("Chordata", "Aves", order, family, genus, species, common)
    }

    /// Black kite (0), Great (1), Chinese (2), Dimorphic (3, on no list) and Little egret (4), Lion
    /// twice (5, 6), a dragonfly with no English name (7) and a malformed Metazoa row (8).
    fn regions() -> Regions {
        let mut metazoa = taxon("Chordata", "Mammalia", "", "Felidae", "Theria", "Panthera pardus (L.)", "");
        metazoa[0] = "Metazoa".into();
        let taxa = vec![
            bird("Accipitriformes", "Accipitridae", "Milvus", "migrans", "Black kite"),
            bird("Pelecaniformes", "Ardeidae", "Ardea", "alba", "Great egret"),
            bird("Pelecaniformes", "Ardeidae", "Egretta", "eulophotes", "Chinese egret"),
            bird("Pelecaniformes", "Ardeidae", "Egretta", "dimorpha", "Dimorphic egret"),
            bird("Pelecaniformes", "Ardeidae", "Egretta", "garzetta", "Little egret"),
            taxon("Chordata", "Mammalia", "Carnivora", "Felidae", "Panthera", "leo", "Lion"),
            taxon("Chordata", "Mammalia", "Carnivora", "Felidae", "Panthera", "leo", "lion"),
            taxon("Arthropoda", "Insecta", "Odonata", "Libellulidae", "Neurothemis", "terminata", ""),
            metazoa,
        ];
        let c = |code: &str, name: &str, taxa: &[u32], counts: &[u32]| Country {
            code: code.into(),
            name: name.into(),
            taxa: taxa.to_vec(),
            counts: counts.to_vec(),
        };
        Regions::new(
            taxa,
            vec![
                c("FR", "France", &[0, 1, 4], &[900, 500, 700]),
                c("CN", "China", &[0, 1, 2, 4, 7], &[50, 40, 30, 60, 5]),
                c("TZ", "Tanzania", &[0, 5, 6], &[10, 300, 2]),
            ],
        )
        .unwrap()
    }

    fn names() -> NameTable {
        let kite =
            Names { fr: Some("Milan noir".into()), zh: Some("黑鸢".into()), pinyin: Some("hēi yuān".into()) };
        NameTable::new([("black kite".to_string(), kite)].into_iter().collect())
    }

    fn sighting(photo: i64, event: i64, day: &str, codes: &[&str], keyword: &str) -> Sighting {
        Sighting {
            photo,
            event,
            event_name: format!("Event {event}"),
            day: day.into(),
            codes: codes.iter().map(|c| c.to_string()).collect(),
            keyword: keyword.into(),
            verdict: "undecided".into(),
            stars: 0,
            in_rejects: false,
            by_hand: false,
            subject_area: None,
            cut_off: false,
        }
    }

    fn visit(event: i64, day: &str, codes: &[&str]) -> Visit {
        Visit {
            event,
            name: format!("Event {event}"),
            day: day.into(),
            codes: codes.iter().map(|c| c.to_string()).collect(),
        }
    }

    fn query(scope: &str, show: Show, sort: Sort) -> Query {
        Query {
            scope: scope.into(),
            show,
            group: None,
            text: String::new(),
            confirmed_only: false,
            new_only: false,
            sort,
            offset: 0,
            limit: 1000,
        }
    }

    fn keys(p: &Page) -> Vec<&str> {
        p.rows.iter().map(|r| r.key.as_str()).collect()
    }

    #[test]
    fn the_guide_is_in_field_guide_order_and_numbered() {
        let r = regions();
        let dex = Dex::new(&r);
        let names: Vec<&str> = dex.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Black kite",
                "Great egret",
                "Chinese egret",
                "Dimorphic egret",
                "Little egret",
                "Lion",
                "Neurothemis terminata"
            ],
            "the Metazoa row is absent"
        );
        let numbers: Vec<Option<u32>> = dex.entries.iter().map(|e| e.number).collect();
        assert_eq!(numbers, [Some(1), Some(2), Some(3), None, Some(4), Some(5), Some(6)]);
        let lion = &dex.entries[dex.find("lion").unwrap()];
        assert_eq!((lion.taxa.clone(), lion.observations, lion.group), (vec![5, 6], 302, Group::Mammals));
        let dragonfly = &dex.entries[6];
        assert_eq!((dragonfly.key.as_str(), dragonfly.group), ("neurothemis terminata", Group::Dragonflies));
        let fr = dex.country("fr").unwrap();
        let n = |k: &str| fr.number(dex.find(k).unwrap());
        assert_eq!(
            (n("black kite"), n("great egret"), n("little egret"), n("chinese egret")),
            (Some(1), Some(2), Some(3), None)
        );
        assert_eq!(fr.observations(dex.find("little egret").unwrap()), Some(700));
        assert_eq!(dex.listed(), 6);
        assert_eq!(dex.countries().iter().map(|c| c.code.as_str()).collect::<Vec<_>>(), ["CN", "FR", "TZ"]);
    }

    #[test]
    fn a_name_spelled_two_ways_shows_in_sentence_case() {
        let taxa = vec![
            bird("Accipitriformes", "Accipitridae", "Milvus", "aegyptius", "Black Kite"),
            bird("Accipitriformes", "Accipitridae", "Milvus", "migrans", "Black kite"),
            taxon("Chordata", "Mammalia", "Carnivora", "Felidae", "Panthera", "leo", "Lion"),
            taxon("Chordata", "Mammalia", "Carnivora", "Felidae", "Panthera", "leo", "lion"),
        ];
        let dex = Dex::new(&Regions::new(taxa.clone(), vec![]).unwrap());
        let names: Vec<(&str, &str)> = dex.entries.iter().map(|e| (e.name.as_str(), e.scientific.as_str())).collect();
        assert_eq!(
            names,
            [("Black kite", "Milvus aegyptius"), ("Lion", "Panthera leo")],
            "nothing observed: the first taxon's scientific name"
        );
        assert_eq!(spelling("Cape Verde warbler"), (false, 1));
        let kenya = Country { code: "KE".into(), name: "Kenya".into(), taxa: vec![0, 1], counts: vec![30, 900] };
        let dex = Dex::new(&Regions::new(taxa, vec![kenya]).unwrap());
        assert_eq!(dex.entries[0].scientific, "Milvus migrans", "the most observed taxon names it");
        assert_eq!(dex.entries[0].observations, 930);
    }

    #[test]
    fn keywords_match_ignoring_case_and_by_scientific_name() {
        let r = regions();
        let dex = Dex::new(&r);
        let kite = dex.find("Black kite");
        assert!(kite.is_some());
        assert_eq!(dex.find("BLACK KITE"), kite);
        assert_eq!(dex.find("Milvus migrans"), kite);
        assert_eq!(dex.find(" black kite "), kite);
        assert_eq!(dex.find("Neurothemis terminata"), Some(6));
        assert_eq!(dex.find("Unknown bird"), None);
    }

    #[test]
    fn a_sighting_counts_in_the_event_countries_that_list_it_else_in_all() {
        let r = regions();
        let dex = Dex::new(&r);
        let fc = ["FR", "CN"];
        let s = vec![
            sighting(1, 1, "2026-05-01", &fc, "Chinese egret"),
            sighting(2, 1, "2026-05-01", &fc, "Great egret"),
            sighting(3, 1, "2026-05-01", &fc, "Dimorphic egret"),
            sighting(4, 1, "2026-05-01", &fc, "Unknown bird"),
            sighting(5, 2, "2026-05-02", &[], "Little egret"),
        ];
        let list =
            LifeList::new(&dex, None, s, vec![visit(1, "2026-05-01", &fc), visit(2, "2026-05-02", &[])]);
        let seen = |scope: &str| {
            let mut k: Vec<String> =
                keys(&list.page(&query(scope, Show::Seen, Sort::Name))).into_iter().map(String::from).collect();
            k.sort();
            k
        };
        assert_eq!(seen("CN"), ["chinese egret", "dimorphic egret", "great egret", "unknown bird"]);
        assert_eq!(seen("FR"), ["dimorphic egret", "great egret", "unknown bird"], "the Chinese egret only in China");
        assert_eq!(seen("none"), ["little egret"]);
        let other = list.page(&query("world", Show::Seen, Sort::Number));
        let unknown = other.rows.iter().find(|r| r.key == "unknown bird").unwrap();
        assert_eq!((unknown.group, unknown.number, unknown.name.as_str()), (Group::Other, None, "Unknown bird"));
        assert_eq!(other.rows.last().unwrap().key, "unknown bird", "unnumbered last");
        assert_eq!(other.rows.iter().find(|r| r.key == "dimorphic egret").unwrap().number, None);
    }

    #[test]
    fn tallies_and_places() {
        let r = regions();
        let dex = Dex::new(&r);
        let s = vec![
            sighting(1, 3, "2026-03-01", &["FR"], "Lion"),
            sighting(2, 4, "2026-04-01", &["CN"], "Dimorphic egret"),
            sighting(3, 4, "2026-04-01", &["CN"], "Unknown bird"),
            sighting(4, 4, "2026-04-02", &["CN"], "black KITE"),
        ];
        let visits = vec![
            visit(3, "2026-03-01", &["FR"]),
            visit(4, "2026-04-01", &["cn"]),
        ];
        let list = LifeList::new(&dex, None, s, visits);
        let sum = list.summary();
        assert_eq!(sum.photos, 4);
        assert_eq!(sum.world.seen, 4, "distinct species");
        assert_eq!(sum.world.known, 6 + 2, "the listed plus the seen unlisted ones");
        let g = |t: &Tally, g: Group| t.groups.iter().find(|x| x.group == g).map(|x| (x.seen, x.known));
        assert_eq!(g(&sum.world, Group::Birds), Some((2, 5)));
        assert_eq!(g(&sum.world, Group::Other), Some((1, 1)));
        assert_eq!(g(&sum.world, Group::Reptiles), None, "no known reptile");
        let codes: Vec<&str> = sum.places.iter().map(|p| p.code.as_str()).collect();
        assert_eq!(codes, ["CN", "FR"], "latest visit first");
        let fr = &sum.places[1];
        assert_eq!((fr.tally.seen, fr.tally.known), (1, 3 + 1), "the zoo lion counts in France");
        assert_eq!(g(&fr.tally, Group::Mammals), Some((1, 1)));
        assert_eq!((fr.events, fr.last_day.as_deref()), (1, Some("2026-03-01")));
        let cn = &sum.places[0];
        assert_eq!((cn.tally.seen, cn.tally.known), (3, 5 + 2));
        assert!(sum.unplaced.is_none(), "every sighting has a country");

        let s = vec![sighting(1, 2, "2026-01-01", &[], "Lion"), sighting(2, 2, "2026-01-01", &[], "lion")];
        let list = LifeList::new(&dex, None, s, vec![visit(2, "2026-01-01", &[])]);
        let sum = list.summary();
        assert_eq!(sum.unplaced, Some(Unplaced { tally: list.tally(list.seen.iter(), [0; 6], |_| false), events: 1 }));
        assert_eq!((sum.unplaced.as_ref().unwrap().tally.seen, sum.world.seen, sum.photos), (1, 1, 2));
        assert!(sum.places.is_empty());
    }

    #[test]
    fn left_to_see_by_observations() {
        let r = regions();
        let dex = Dex::new(&r);
        let none = LifeList::new(&dex, None, vec![], vec![]);
        let left = none.page(&query("FR", Show::Left, Sort::Observed));
        assert_eq!(keys(&left), ["black kite", "little egret", "great egret"]);
        assert_eq!(left.rows.iter().map(|r| r.observations).collect::<Vec<_>>(), [Some(900), Some(700), Some(500)]);
        assert_eq!(
            left.rows.iter().map(|r| r.number).collect::<Vec<_>>(),
            [Some(1), Some(3), Some(2)],
            "France's numbers"
        );

        let list = LifeList::new(&dex, None, vec![sighting(1, 1, "2026-05-01", &["CN"], "Black kite")], vec![]);
        let left = list.page(&query("FR", Show::Left, Sort::Observed));
        assert_eq!(keys(&left), ["black kite", "little egret", "great egret"], "seen elsewhere still left here");
        assert_eq!(left.rows[0].seen_elsewhere, ["China"]);
        assert!(!left.rows[0].seen && left.rows[1].seen_elsewhere.is_empty());
        let new = list.page(&Query { new_only: true, ..query("FR", Show::Left, Sort::Observed) });
        assert_eq!(keys(&new), ["little egret", "great egret"]);
        let world = list.page(&query("world", Show::Left, Sort::Observed));
        assert_eq!(keys(&world), ["little egret", "great egret", "lion", "chinese egret", "neurothemis terminata"]);
        assert_eq!(world.rows[0].observations, Some(760));
        let seen = list.page(&Query { new_only: true, ..query("FR", Show::Seen, Sort::Observed) });
        assert_eq!(seen.total, 0, "nothing seen in France; New species only is for Left to see");
    }

    #[test]
    fn the_best_photo() {
        let s = |photo: i64, verdict: &str, stars: u8, area: Option<f64>, day: &str, in_rejects: bool| Sighting {
            verdict: verdict.into(),
            stars,
            subject_area: area,
            in_rejects,
            ..sighting(photo, 1, day, &["FR"], "Black kite")
        };
        let pick = |list: &[Sighting]| best(&list.iter().collect::<Vec<_>>()).map(|s| s.photo);
        let d = "2026-05-01";
        assert_eq!(pick(&[s(1, "undecided", 5, None, d, false), s(2, "keep", 0, None, d, false)]), Some(2));
        assert_eq!(pick(&[s(1, "reject", 5, None, d, false), s(2, "undecided", 0, None, d, false)]), Some(2));
        assert_eq!(pick(&[s(1, "keep", 2, None, d, false), s(2, "keep", 1, Some(0.9), d, false)]), Some(1));
        assert_eq!(pick(&[s(1, "keep", 2, Some(0.3), d, false), s(2, "keep", 2, Some(0.2), d, false)]), Some(1));
        let cut = Sighting { cut_off: true, ..s(1, "undecided", 0, Some(0.7), d, false) };
        assert_eq!(pick(&[cut, s(2, "undecided", 0, Some(0.2), d, false)]), Some(2), "a whole animal first");
        let cut = Sighting { cut_off: true, ..s(1, "keep", 3, Some(0.7), d, false) };
        assert_eq!(pick(&[cut, s(2, "keep", 1, Some(0.2), d, false)]), Some(1), "the user's stars come first");
        assert_eq!(
            pick(&[s(1, "keep", 2, Some(0.3), "2026-05-02", false), s(2, "keep", 2, Some(0.3), d, false)]),
            Some(1)
        );
        assert_eq!(
            pick(&[s(1, "keep", 5, Some(0.9), d, true), s(2, "keep", 0, None, d, false)]),
            Some(2),
            "in _Rejects"
        );
        assert_eq!(
            pick(&[s(1, "reject", 0, None, d, false), s(2, "keep", 0, None, d, true)]),
            Some(2),
            "a better verdict"
        );
        assert_eq!(pick(&[]), None);

        // The rows count the scope's sightings only.
        let r = regions();
        let dex = Dex::new(&r);
        let list = LifeList::new(
            &dex,
            None,
            vec![
                Sighting { verdict: "keep".into(), stars: 5, ..sighting(10, 1, "2026-05-01", &["FR"], "Black kite") },
                sighting(11, 2, "2026-06-01", &["CN"], "Black kite"),
                sighting(12, 2, "2026-06-03", &["CN"], "Black kite"),
            ],
            vec![],
        );
        let row = |scope: &str| list.page(&query(scope, Show::Seen, Sort::Number)).rows.remove(0);
        let fr = row("FR");
        assert_eq!(
            (fr.best, fr.photos, fr.first_day.as_deref(), fr.last_day.as_deref()),
            (Some(10), 1, Some("2026-05-01"), Some("2026-05-01"))
        );
        assert!(fr.kept && fr.stars == 5);
        let cn = row("CN");
        assert_eq!(
            (cn.best, cn.photos, cn.first_day.as_deref(), cn.last_day.as_deref()),
            (Some(12), 2, Some("2026-06-01"), Some("2026-06-03"))
        );
        assert!(!cn.kept && cn.stars == 0);
        let world = row("world");
        assert_eq!(
            (world.best, world.photos, world.first_day.as_deref(), world.last_day.as_deref()),
            (Some(10), 3, Some("2026-05-01"), Some("2026-06-03"))
        );
    }

    #[test]
    fn search_in_every_language() {
        let r = regions();
        let dex = Dex::new(&r);
        let names = names();
        let list =
            LifeList::new(&dex, Some(&names), vec![sighting(1, 1, "2026-05-01", &["CN"], "Dimorphic egret")], vec![]);
        let find = |text: &str| {
            keys(&list.page(&Query { text: text.into(), ..query("world", Show::All, Sort::Number) }))
                .into_iter()
                .map(String::from)
                .collect::<Vec<_>>()
        };
        for text in ["heiyuan", "hēi yuān", "milan noir", "黑鸢", "milvus", "BLACK", "Milan-Noir"] {
            assert_eq!(find(text), ["black kite"], "{text}");
        }
        assert_eq!(find("egret"), ["great egret", "chinese egret", "little egret", "dimorphic egret"]);
        assert_eq!(find("  "), find(""), "an empty search finds all");
        assert_eq!(find("").len(), 7);
        let row = list.page(&query("world", Show::All, Sort::Number)).rows.remove(0);
        assert_eq!(row.names.unwrap().pinyin.as_deref(), Some("hēi yuān"));
        assert_eq!(fold("Hēi Yuān’s Œuf-à-Lǜ"), "heiyuansoeufalu");
    }

    #[test]
    fn pages_slice_after_sorting() {
        let r = regions();
        let dex = Dex::new(&r);
        let list = LifeList::new(&dex, None, vec![], vec![]);
        let page = list.page(&Query { offset: 2, limit: 2, ..query("world", Show::All, Sort::Number) });
        assert_eq!(page.total, 6);
        assert_eq!(keys(&page), ["chinese egret", "little egret"]);
        let by_name = list.page(&Query { offset: 4, limit: 10, ..query("world", Show::All, Sort::Name) });
        // Black kite, Chinese egret, Great egret, Lion, Little egret, Neurothemis terminata.
        assert_eq!((by_name.total, keys(&by_name)), (6, vec!["little egret", "neurothemis terminata"]));
        assert!(list.page(&Query { offset: 9, ..query("world", Show::All, Sort::Name) }).rows.is_empty());
        assert_eq!(list.page(&query("XX", Show::All, Sort::Name)), Page { total: 0, rows: vec![] }, "an unknown scope");
        let birds = list.page(&Query { group: Some(Group::Birds), ..query("CN", Show::All, Sort::Number) });
        assert_eq!(keys(&birds), ["black kite", "great egret", "chinese egret", "little egret"]);
    }

    #[test]
    fn confirmed_only_hides_what_only_the_engine_named() {
        let r = regions();
        let dex = Dex::new(&r);
        let list = LifeList::new(
            &dex,
            None,
            vec![
                Sighting { by_hand: true, ..sighting(1, 1, "2026-05-01", &["FR"], "Black kite") },
                sighting(2, 1, "2026-05-01", &["FR"], "Great egret"),
            ],
            vec![],
        );
        let seen = list.page(&Query { confirmed_only: true, ..query("world", Show::Seen, Sort::Number) });
        assert_eq!(keys(&seen), ["black kite"]);
        assert!(seen.rows[0].confirmed);
        let all = list.page(&Query { confirmed_only: true, ..query("FR", Show::All, Sort::Number) });
        assert_eq!(keys(&all), ["black kite", "little egret"], "unseen ones stay");
        let plain = list.page(&query("FR", Show::Seen, Sort::Number));
        assert_eq!(plain.rows.iter().map(|r| r.confirmed).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn the_detail_of_a_species() {
        let r = regions();
        let dex = Dex::new(&r);
        let names = names();
        let list = LifeList::new(
            &dex,
            Some(&names),
            vec![
                sighting(1, 1, "2026-05-01", &["FR"], "Black kite"),
                sighting(2, 2, "2026-06-01", &["CN"], "Black Kite"),
                sighting(3, 3, "2026-07-01", &[], "black kite"),
                sighting(4, 1, "2026-05-01", &["FR"], "Unknown bird"),
            ],
            vec![
                visit(1, "2026-05-01", &["FR"]),
                visit(2, "2026-06-01", &["CN"]),
                visit(3, "2026-07-01", &[]),
            ],
        );
        let d = list.detail("black kite", "world").unwrap();
        assert_eq!(d.sightings.iter().map(|s| s.photo).collect::<Vec<_>>(), [3, 2, 1], "latest first");
        assert_eq!(d.sightings[1].event_name, "Event 2");
        let seen_in: Vec<(&str, &str)> = d.seen_in.iter().map(|c| (c.code.as_str(), c.name.as_str())).collect();
        assert_eq!(seen_in, [("CN", "China"), ("FR", "France"), ("", "No country")]);
        let lives: Vec<(&str, u64)> = d.lives_in.iter().map(|l| (l.code.as_str(), l.observations)).collect();
        assert_eq!(lives, [("FR", 900), ("CN", 50)], "not Tanzania: the user has not been there");
        assert_eq!((d.row.number, d.row.photos, d.row.seen, d.row.name.as_str()), (Some(1), 3, true, "Black kite"));
        assert_eq!((d.order.as_deref(), d.class.as_deref()), (Some("Accipitriformes"), Some("Aves")));
        assert_eq!(d.row.names.as_ref().unwrap().fr.as_deref(), Some("Milan noir"));
        assert_eq!(list.detail("Milvus migrans", "world").unwrap().row.key, "black kite");
        // The row as the country asked for shows it: France's number, observations and photos.
        let fr = list.detail("black kite", "FR").unwrap().scope_row.unwrap();
        assert_eq!((fr.number, fr.observations, fr.photos, fr.seen), (Some(1), Some(900), 1, true));
        let cn = list.detail("black kite", "cn").unwrap().scope_row.unwrap();
        assert_eq!((cn.number, cn.observations, cn.photos), (Some(1), Some(50), 1));
        assert_eq!(d.scope_row, None, "none in the world");
        assert_eq!(list.detail("black kite", "none").unwrap().scope_row, None);
        assert_eq!(list.detail("black kite", "XX").unwrap().scope_row, None);
        let lion = list.detail("lion", "FR").unwrap().scope_row.unwrap();
        assert_eq!((lion.number, lion.observations, lion.seen), (None, None, false), "not on France's list");

        let lion = list.detail("lion", "world").unwrap();
        assert!(!lion.row.seen && lion.sightings.is_empty() && lion.seen_in.is_empty());
        assert_eq!(lion.lives_in, [], "only in Tanzania");
        assert_eq!(lion.row.observations, Some(302));
        let unknown = list.detail("Unknown bird", "world").unwrap();
        assert_eq!((unknown.row.group, unknown.row.number, unknown.lives_in.len()), (Group::Other, None, 0));
        assert_eq!(unknown.guide, GuideView::default(), "no entry, no guide");
        assert!(list.detail("nope", "world").is_none());
    }

    /// `regions()` with a second Black kite taxon (9, which only the guide has a note for), the
    /// Western Cattle Egret (10; France and Tanzania), the White stork (11; France), the Greylag
    /// goose (12; on no list) and the Intermediate egret as the taxa name it (13; on no list, as
    /// it is filed under Ardea intermedia there).
    fn guide_regions() -> Regions {
        let mut taxa = regions().taxa().to_vec();
        taxa.push(bird("Accipitriformes", "Accipitridae", "Milvus", "lineatus", "Black kite"));
        taxa.push(bird("Pelecaniformes", "Ardeidae", "Bubulcus", "ibis", "Western Cattle Egret"));
        taxa.push(bird("Ciconiiformes", "Ciconiidae", "Ciconia", "ciconia", "White stork"));
        taxa.push(bird("Anseriformes", "Anatidae", "Anser", "anser", "Greylag goose"));
        taxa.push(bird("Pelecaniformes", "Ardeidae", "Egretta", "intermedia", "Plumed Egret"));
        let c = |code: &str, name: &str, taxa: &[u32], counts: &[u32]| Country {
            code: code.into(),
            name: name.into(),
            taxa: taxa.to_vec(),
            counts: counts.to_vec(),
        };
        Regions::new(
            taxa,
            vec![
                c("FR", "France", &[0, 1, 4, 10, 11], &[900, 500, 700, 300, 200]),
                c("CN", "China", &[0, 1, 2, 4, 7], &[50, 40, 30, 60, 5]),
                c("TZ", "Tanzania", &[0, 5, 6, 10], &[10, 300, 2, 80]),
            ],
        )
        .unwrap()
    }

    fn test_guide() -> Guide {
        Guide::parse(guide::tests::GUIDE).unwrap()
    }

    fn ids(v: &GuideView) -> Vec<&str> {
        v.groups.iter().map(|g| g.id.as_str()).collect()
    }

    #[test]
    fn an_entrys_note_comes_through_any_of_its_taxa() {
        let r = guide_regions();
        let dex = Dex::new(&r);
        let kite = &dex.entries[dex.find("black kite").unwrap()];
        assert_eq!(kite.scientifics, ["Milvus migrans", "Milvus lineatus"], "the most observed first");
        let g = test_guide();
        let list = LifeList::new(&dex, None, vec![], vec![]).with_guide(&g);
        let guide = list.detail("black kite", "CN").unwrap().guide;
        assert_eq!(guide.marks, ["Pale patch at the base of the primaries"]);
        assert_eq!(guide.remember.as_deref(), Some("Fork = kite."));
        assert!(guide.groups.is_empty() && guide.related.is_empty(), "no other Milvus or Accipitridae listed");
        let lion = list.detail("lion", "TZ").unwrap().guide;
        assert_eq!(lion, GuideView::default(), "no note, no group, no relative");
    }

    #[test]
    fn the_groups_in_a_country_and_in_the_world() {
        let r = guide_regions();
        let dex = Dex::new(&r);
        let g = test_guide();
        let egret =
            Names { fr: Some("Aigrette garzette".into()), zh: Some("白鹭".into()), pinyin: Some("bái lù".into()) };
        let names = NameTable::new([("little egret".to_string(), egret)].into_iter().collect());
        let list = LifeList::new(
            &dex,
            Some(&names),
            vec![
                sighting(1, 1, "2026-05-01", &["FR"], "Great egret"),
                sighting(2, 2, "2026-06-01", &["CN"], "Little egret"),
            ],
            vec![],
        )
        .with_guide(&g);

        // China: China's group first, then the one for everywhere; not Europe's.
        let cn = list.detail("little egret", "CN").unwrap().guide;
        assert_eq!(cn.marks, ["Black bill, black legs", "Yellow feet"]);
        assert_eq!(cn.remember.as_deref(), Some("Golden slippers."));
        assert_eq!(ids(&cn), ["white-egrets-east-asia", "neck-in-flight"]);
        let east = &cn.groups[0];
        let members: Vec<_> = east
            .members
            .iter()
            .map(|m| (m.key.as_deref(), m.name.as_str(), m.line.as_str(), m.seen, m.here, m.this))
            .collect();
        assert_eq!(
            members,
            [
                (Some("little egret"), "Little egret", "Yellow feet", true, true, true),
                (Some("great egret"), "Great egret", "Heron-sized; the gape runs past the eye", true, true, false),
                (Some("chinese egret"), "Chinese egret", "", false, true, false),
                (None, "Egretta sacra", "Dark or white; on rocky shores", false, false, false),
                (Some("plumed egret"), "Intermediate egret", "The gape stops below the eye", false, true, false),
            ],
            "the group's order; an empty line falls back to the first mark; a member with no entry; the \
             guide's name for the taxa's Plumed Egret, which no country lists and so lives here"
        );
        assert_eq!(east.members[4].scientific, "Egretta intermedia");
        assert_eq!(east.members[0].names.as_ref().unwrap().fr.as_deref(), Some("Aigrette garzette"));
        assert_eq!((east.members[1].best, east.members[1].group), (Some(1), Group::Birds), "seen in France");
        assert_eq!((east.members[3].group, east.members[3].best), (Group::Other, None));
        assert_eq!(east.tell, ["Feet first.", "Then the gape."]);
        assert_eq!(east.mistake.as_deref(), Some("Every white egret called a Little egret."));
        let wh: Vec<(&str, &str)> = east.where_.iter().map(|c| (c.code.as_str(), c.name.as_str())).collect();
        assert_eq!(wh, [("CN", "China"), ("HK", "HK")], "a country with no list goes by its code");
        let stork = &cn.groups[1].members[1];
        assert_eq!((stork.name.as_str(), stork.here), ("White stork", false), "listed in France only");
        assert!(cn.related.is_empty(), "in a group: no related species");

        // France: Europe's group, every member listed there, then the one for everywhere.
        let fr = list.detail("little egret", "FR").unwrap().guide;
        assert_eq!(ids(&fr), ["white-egrets-europe", "neck-in-flight"]);
        let europe: Vec<(&str, bool)> = fr.groups[0].members.iter().map(|m| (m.name.as_str(), m.here)).collect();
        assert_eq!(europe, [("Little egret", true), ("Great egret", true), ("Western Cattle Egret", true)]);
        assert!(fr.groups[1].members[1].here, "the White stork lives in France");
        assert_eq!((fr.groups[0].mistake.clone(), fr.groups[0].remember.clone()), (None, None));

        // The world (and No country): every group, with its countries, the regions' first.
        let world = list.detail("little egret", "world").unwrap().guide;
        assert_eq!(ids(&world), ["white-egrets-east-asia", "white-egrets-europe", "neck-in-flight"]);
        assert!(world.groups[2].where_.is_empty(), "everywhere");
        let wh: Vec<&str> = world.groups[1].where_.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(wh, ["France", "ES"]);
        assert!(world.groups[2].members[1].here, "some country lists the White stork");
        assert!(world.groups[0].members[4].here, "no country lists the Plumed Egret");
        assert_eq!(list.detail("little egret", "none").unwrap().guide, world);
        assert_eq!(list.detail("little egret", "XX").unwrap().guide, world, "an unknown scope is the world");
        // The Great egret's own detail marks it, not the Little egret.
        let great = list.detail("great egret", "FR").unwrap().guide;
        let this: Vec<bool> = great.groups[0].members.iter().map(|m| m.this).collect();
        assert_eq!((ids(&great), this), (vec!["white-egrets-europe"], vec![false, true, false]));
    }

    #[test]
    fn related_species_by_genus_then_family_in_the_scope() {
        let r = guide_regions();
        let dex = Dex::new(&r);
        let g = test_guide();
        let list = LifeList::new(&dex, None, vec![sighting(1, 1, "2026-05-01", &["CN"], "Chinese egret")], vec![])
            .with_guide(&g);
        let related = |key: &str, scope: &str| {
            let guide = list.detail(key, scope).unwrap().guide;
            assert!(guide.groups.is_empty(), "{key} in {scope}: in no group there");
            guide.related.iter().map(|m| m.key.clone().unwrap()).collect::<Vec<_>>()
        };
        // The Chinese egret's group is for China and Hong Kong: in France, the Egretta listed there.
        // No unlisted one: the taxa's Plumed Egret is in the guide's East Asian group only, and
        // the Dimorphic egret has no note, no group and wasn't seen, like the fossils and far-off
        // species that make most of the unlisted entries.
        assert_eq!(related("chinese egret", "FR"), ["little egret"]);
        // The Dimorphic egret (no list, no group) in China: most observed first, never itself,
        // then the Plumed Egret, which the guide's group for China places there.
        assert_eq!(related("dimorphic egret", "CN"), ["little egret", "chinese egret", "plumed egret"]);
        // In the world, any unlisted one the guide writes about.
        assert_eq!(related("dimorphic egret", "world"), ["little egret", "chinese egret", "plumed egret"]);
        // No other Ardea in Tanzania: the Ardeidae there; the guide places no unlisted one there.
        assert_eq!(related("great egret", "TZ"), ["western cattle egret"]);
        let m = &list.detail("dimorphic egret", "CN").unwrap().guide.related[1];
        assert_eq!(
            (m.line.as_str(), m.seen, m.here, m.this, m.scientific.as_str()),
            ("", true, true, false, "Egretta eulophotes")
        );
        let plumed = &list.detail("dimorphic egret", "CN").unwrap().guide.related[2];
        assert_eq!((plumed.name.as_str(), plumed.here), ("Plumed Egret", true), "unlisted: here");

        // Once seen, the Dimorphic egret is among them anywhere: the user photographed it.
        let list = LifeList::new(
            &dex,
            None,
            vec![
                sighting(1, 1, "2026-05-01", &["CN"], "Chinese egret"),
                sighting(2, 2, "2026-08-01", &["ID"], "Dimorphic egret"),
            ],
            vec![],
        )
        .with_guide(&g);
        let guide = list.detail("chinese egret", "FR").unwrap().guide;
        let keys: Vec<&str> = guide.related.iter().map(|m| m.key.as_deref().unwrap()).collect();
        assert_eq!(keys, ["little egret", "dimorphic egret"]);
        assert!(guide.related[1].seen && guide.related[1].here);
    }

    #[test]
    fn related_species_listed_there_come_before_unlisted_ones_and_stop_at_four() {
        // Five Egretta listed in France and one on no list: the four most observed in France.
        let egret = |species: &str, common: &str| bird("Pelecaniformes", "Ardeidae", "Egretta", species, common);
        let taxa = vec![
            egret("garzetta", "Little egret"),
            egret("eulophotes", "Chinese egret"),
            egret("sacra", "Pacific reef heron"),
            egret("gularis", "Western reef heron"),
            egret("thula", "Snowy egret"),
            egret("caerulea", "Little blue heron"),
            egret("intermedia", "Plumed Egret"),
        ];
        let fr = Country {
            code: "FR".into(),
            name: "France".into(),
            taxa: vec![0, 1, 2, 3, 4, 5],
            counts: vec![900, 5, 40, 30, 20, 10],
        };
        let r = Regions::new(taxa, vec![fr]).unwrap();
        let dex = Dex::new(&r);
        let g = Guide::empty();
        let list = LifeList::new(&dex, None, vec![], vec![]).with_guide(&g);
        let keys = |key: &str| {
            let d = list.detail(key, "FR").unwrap().guide;
            d.related.iter().map(|m| m.key.clone().unwrap()).collect::<Vec<_>>()
        };
        assert_eq!(
            keys("little egret"),
            ["pacific reef heron", "western reef heron", "snowy egret", "little blue heron"]
        );
        // The Plumed Egret's relatives: four listed ones, so no unlisted one.
        assert_eq!(keys("plumed egret"), ["little egret", "pacific reef heron", "western reef heron", "snowy egret"]);
    }

    #[test]
    fn the_guide_as_the_ui_reads_it() {
        let r = guide_regions();
        let dex = Dex::new(&r);
        let g = test_guide();
        let list = LifeList::new(&dex, None, vec![], vec![]).with_guide(&g);
        let d = serde_json::to_value(list.detail("little egret", "world").unwrap()).unwrap();
        assert!(d["scopeRow"].is_null());
        let group = &d["guide"]["groups"][1];
        assert_eq!(group["where"][0], serde_json::json!({ "code": "FR", "name": "France" }));
        let fr = serde_json::to_value(list.detail("little egret", "FR").unwrap()).unwrap();
        assert_eq!((fr["scopeRow"]["number"].clone(), fr["scopeRow"]["observations"].clone()), (3.into(), 700.into()));
        assert_eq!(group["members"][0]["this"], true);
        assert_eq!(group["members"][0]["key"], "little egret");
        assert!(d["guide"]["related"].is_array() && d["guide"]["remember"] == "Golden slippers.");
    }

    #[test]
    fn the_query_and_rows_as_the_ui_sends_and_reads_them() {
        let q: Query = serde_json::from_value(serde_json::json!({
            "scope": "FR", "show": "left", "group": "birds", "text": "", "confirmedOnly": false,
            "newOnly": true, "sort": "observed", "offset": 0, "limit": 120
        }))
        .unwrap();
        assert_eq!(
            (q.show, q.group, q.new_only, q.sort, q.limit),
            (Show::Left, Some(Group::Birds), true, Sort::Observed, 120)
        );
        let q: Query = serde_json::from_value(serde_json::json!({
            "scope": "world", "show": "seen", "group": null, "sort": "number", "offset": 0, "limit": 1
        }))
        .unwrap();
        assert!(q.group.is_none() && q.text.is_empty() && !q.confirmed_only);
        let r = regions();
        let dex = Dex::new(&r);
        let list = LifeList::new(&dex, None, vec![sighting(1, 1, "2026-05-01", &["FR"], "Black kite")], vec![]);
        let row = serde_json::to_value(&list.page(&q).rows[0]).unwrap();
        assert_eq!(row["group"], "birds");
        assert_eq!(row["seenElsewhere"], serde_json::json!([]));
        assert_eq!(row["firstDay"], "2026-05-01");
    }

    #[test]
    fn regular_is_the_top_99_percent_of_the_observations_with_a_floor() {
        assert_eq!(regular_from(vec![10, 900, 80, 10]), 10, "980 of 1000 is short of 99 percent, 990 is not");
        assert_eq!(regular_from(vec![9, 900, 91]), 91, "991 of 1000 is enough");
        assert_eq!(regular_from(vec![3, 2, 1]), 5, "a thinly observed country: the floor");
        assert_eq!(regular_from(vec![]), 5);
    }

    /// Birds of prey in two families, with an escape in France; a lizard's family has no written pack.
    fn pack_regions() -> Regions {
        let taxa = vec![
            bird("Accipitriformes", "Accipitridae", "Milvus", "migrans", "Black kite"),
            bird("Accipitriformes", "Accipitridae", "Buteo", "buteo", "Common buzzard"),
            bird("Accipitriformes", "Accipitridae", "Parabuteo", "unicinctus", "Harris's hawk"),
            bird("Falconiformes", "Falconidae", "Falco", "tinnunculus", "Common kestrel"),
            bird("Coraciiformes", "Alcedinidae", "Alcedo", "atthis", "Common kingfisher"),
            taxon("Chordata", "Squamata", "Squamata", "Lacertidae", "Podarcis", "muralis", "Common wall lizard"),
        ];
        let c = |code: &str, name: &str, taxa: &[u32], counts: &[u32]| Country {
            code: code.into(),
            name: name.into(),
            taxa: taxa.to_vec(),
            counts: counts.to_vec(),
        };
        let fr = c("FR", "France", &[0, 1, 2, 3, 4, 5], &[3000, 4000, 8, 3000, 2000, 7]);
        let us = c("US", "United States", &[2, 3], &[9000, 2]);
        Regions::new(taxa, vec![fr, us, c("CN", "China", &[0, 4], &[500, 400])]).unwrap()
    }

    #[test]
    fn a_fossil_is_never_regular() {
        let taxa = vec![
            bird("Dinornithiformes", "Dinornithidae", "Dinornis", "giganteus", ""),
            bird("Coraciiformes", "Alcedinidae", "Alcedo", "atthis", "Common kingfisher"),
        ];
        let nz = Country { code: "NZ".into(), name: "New Zealand".into(), taxa: vec![0, 1], counts: vec![90, 10] };
        let r = Regions::new(taxa, vec![nz]).unwrap();
        let dex = Dex::new(&r);
        let list = LifeList::new(&dex, None, vec![], vec![]);
        for scope in ["NZ", "world"] {
            assert_eq!(list.packs(scope).iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Kingfishers"]);
        }
    }

    fn kept(photo: i64, event: i64, codes: &[&str], keyword: &str) -> Sighting {
        Sighting { verdict: "keep".into(), ..sighting(photo, event, "2026-05-01", codes, keyword) }
    }

    fn progress(p: &PackView) -> (u32, u32, u32, u32, u32) {
        (p.collected, p.regular, p.gold, p.rare_collected, p.rare)
    }

    #[test]
    fn packs_follow_the_country() {
        let r = pack_regions();
        let dex = Dex::new(&r);
        let list = LifeList::new(&dex, None, vec![], vec![]);
        let titles =
            |scope: &str| list.packs(scope).into_iter().map(|p| (p.title.clone(), progress(&p))).collect::<Vec<_>>();
        assert_eq!(
            titles("FR"),
            [
                ("Birds of prey".to_string(), (0, 3, 0, 0, 1)),
                ("Kingfishers".to_string(), (0, 1, 0, 0, 0)),
                ("Lacertidae".to_string(), (0, 1, 0, 0, 0)),
            ],
            "the hawk's 8 observations are under 1 percent of the birds'; the lizard's 7 are all the reptiles'"
        );
        assert_eq!(titles("US"), [("Birds of prey".to_string(), (0, 1, 0, 0, 1))], "the kestrel is under the floor");
        assert_eq!(
            titles("world")[0],
            ("Birds of prey".to_string(), (0, 4, 0, 0, 0)),
            "the hawk is regular in one country"
        );
        assert_eq!(list.packs("none"), []);
        assert_eq!(list.packs("XX"), []);
        assert!(list.pack("FR", "kingfishers").is_some());
        assert_eq!(list.pack("US", "kingfishers"), None, "no kingfisher there");
        assert_eq!(list.pack("FR", "nothing"), None);
    }

    #[test]
    fn a_card_is_collected_and_gold_where_its_photo_was_taken() {
        let r = pack_regions();
        let dex = Dex::new(&r);
        let list = LifeList::new(
            &dex,
            None,
            vec![
                kept(1, 1, &["CN"], "Black kite"),
                sighting(2, 2, "2026-05-02", &["FR"], "Common buzzard"),
                kept(3, 2, &["FR"], "Harris's hawk"),
            ],
            vec![visit(1, "2026-05-01", &["CN"]), visit(2, "2026-05-02", &["FR"])],
        );
        let of = |scope: &str| list.pack(scope, "birds-of-prey").unwrap();
        let fr = of("FR");
        assert_eq!(progress(&fr.pack), (1, 3, 1, 1, 1), "the hawk is gold and rare; the kite of China isn't here");
        assert_eq!(fr.pack.best, [3, 2], "gold first");
        let names = |rows: &[Row]| rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        assert_eq!(
            fr.families.iter().map(|f| (f.family.as_str(), names(&f.rows))).collect::<Vec<_>>(),
            [
                ("Accipitridae", vec!["Black kite".to_string(), "Common buzzard".to_string()]),
                ("Falconidae", vec!["Common kestrel".to_string()]),
            ]
        );
        assert_eq!(names(&fr.rare), ["Harris's hawk"]);
        let kite = &fr.families[0].rows[0];
        assert_eq!((kite.seen, kite.kept, kite.seen_elsewhere.clone()), (false, false, vec!["China".to_string()]));
        assert_eq!(progress(&of("CN").pack), (1, 1, 1, 0, 0), "complete");
        assert_eq!(progress(&of("world").pack), (3, 4, 2, 0, 0));
        // A species' detail names its pack in the scope, or in the world when the scope hasn't got it.
        let pack = |key: &str, scope: &str| list.detail(key, scope).unwrap().pack.unwrap();
        assert_eq!(progress(&pack("black kite", "FR")), (1, 3, 1, 1, 1));
        assert_eq!((pack("common kingfisher", "US").scope, pack("black kite", "FR").scope), ("world".into(), "FR".into()));
    }

    #[test]
    fn a_pack_with_only_a_rarity_shows_once_it_is_collected() {
        let r = pack_regions();
        let dex = Dex::new(&r);
        let stray = vec![sighting(1, 1, "2026-05-01", &["US"], "Common kingfisher")];
        let list = LifeList::new(&dex, None, stray, vec![]);
        let p = list.pack("US", "kingfishers").unwrap();
        assert_eq!(progress(&p.pack), (0, 0, 0, 1, 1), "on no list there: rare");
        assert_eq!(p.families, []);
    }
}
