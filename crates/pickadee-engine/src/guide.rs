//! The species guide's ID notes (plan species-guide): each species' field marks and a hook to
//! remember them, and the look-alike groups of an area, with the order to look at things in and
//! the mistake people make. They are written by hand in `tools/guide/` (one slice per region),
//! checked against the species model's taxa and built into `guide.json` by
//! `tools/build_guide.py`, which is compiled in here. Names are matched by their casefolded
//! "genus species".

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use anyhow::{Result, bail};
use serde::Deserialize;

/// The built file's format.
pub const VERSION: u32 = 1;

/// What to look at on one species.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Note {
    /// "Genus species" as the taxa file spells it.
    pub scientific: String,
    /// 1 to 3 field marks, the most telling first.
    #[serde(default)]
    pub marks: Vec<String>,
    /// A hook that makes a mark stick ("Little egret wears golden slippers.").
    #[serde(default)]
    pub remember: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Member {
    pub scientific: String,
    /// The name birders use there, shown in place of the taxa's ("Intermediate egret" for the
    /// taxa's "Plumed Egret"); None: the life list's name.
    #[serde(default)]
    pub name: Option<String>,
    /// How this member differs from the others in the group.
    #[serde(default)]
    pub line: Option<String>,
}

/// Look-alikes: species people mix up in the same area.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Group {
    pub id: String,
    pub title: String,
    /// The countries (ISO 3166 alpha-2) it applies in; empty: everywhere.
    #[serde(default, rename = "where")]
    pub where_: Vec<String>,
    pub members: Vec<Member>,
    /// The order to look at things in.
    #[serde(default)]
    pub tell: Vec<String>,
    #[serde(default)]
    pub mistake: Option<String>,
    #[serde(default)]
    pub remember: Option<String>,
}

impl Group {
    /// The group applies in the country `code`.
    pub fn applies_in(&self, code: &str) -> bool {
        self.where_.is_empty() || self.where_.iter().any(|c| c.trim().eq_ignore_ascii_case(code.trim()))
    }
}

#[derive(Deserialize)]
struct File {
    version: u32,
    #[serde(default)]
    built: String,
    #[serde(default)]
    species: BTreeMap<String, Note>,
    #[serde(default)]
    groups: Vec<Group>,
}

pub struct Guide {
    pub version: u32,
    /// When `guide.json` was built (YYYY-MM-DD).
    pub built: String,
    species: HashMap<String, Note>,
    groups: Vec<Group>,
    /// The groups naming each member, by its key, in the file's order.
    of: HashMap<String, Vec<usize>>,
    /// Each group's place in the file, by id.
    at: HashMap<String, usize>,
}

/// The key of a scientific name: "genus species" in lower case; a subspecies counts for its
/// species.
pub fn key(scientific: &str) -> String {
    scientific.split_whitespace().take(2).collect::<Vec<_>>().join(" ").to_lowercase()
}

static BUILTIN: OnceLock<Guide> = OnceLock::new();

impl Guide {
    /// The built file's JSON.
    pub fn parse(json: &str) -> Result<Guide> {
        let file: File = serde_json::from_str(json)?;
        if file.version != VERSION {
            bail!("guide.json is version {}, Pickadee reads version {VERSION}", file.version);
        }
        let species: HashMap<String, Note> = file.species.into_values().map(|n| (key(&n.scientific), n)).collect();
        let mut of: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, g) in file.groups.iter().enumerate() {
            for m in &g.members {
                let at = of.entry(key(&m.scientific)).or_default();
                if !at.contains(&i) {
                    at.push(i);
                }
            }
        }
        let at = file.groups.iter().enumerate().map(|(i, g)| (g.id.clone(), i)).collect();
        Ok(Guide { version: file.version, built: file.built, species, groups: file.groups, of, at })
    }

    /// A guide with nothing in it.
    pub fn empty() -> Guide {
        Guide {
            version: VERSION,
            built: String::new(),
            species: HashMap::new(),
            groups: vec![],
            of: HashMap::new(),
            at: HashMap::new(),
        }
    }

    /// How groups are shown: a region's (White egrets in France) before those for everywhere
    /// (herons' necks in flight), each kind in the file's order (by id).
    pub fn order(&self, g: &Group) -> (bool, usize) {
        (g.where_.is_empty(), self.at.get(&g.id).copied().unwrap_or(usize::MAX))
    }

    /// The guide built into Pickadee, parsed once. One that doesn't parse is empty (and says so on
    /// stderr); a test checks it does.
    pub fn builtin() -> &'static Guide {
        BUILTIN.get_or_init(|| {
            Guide::parse(include_str!("../guide.json")).unwrap_or_else(|e| {
                eprintln!("guide.json: {e:#}");
                Guide::empty()
            })
        })
    }

    /// The species' marks, by "genus species" (any case; a subspecies finds its species).
    pub fn note(&self, scientific: &str) -> Option<&Note> {
        self.species.get(&key(scientific))
    }

    /// The groups that name the species, in the file's order (by id).
    pub fn groups_of(&self, scientific: &str) -> Vec<&Group> {
        self.of.get(&key(scientific)).map_or_else(Vec::new, |at| at.iter().map(|&i| &self.groups[i]).collect())
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    /// Every species note.
    pub fn notes(&self) -> impl Iterator<Item = &Note> {
        self.species.values()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A small guide: the Black kite through its East Asian name, two egret groups and one for
    /// everywhere, members with no note of their own, one (the Pacific reef heron) that no test
    /// taxon has, and one shown by the name birders use (the taxa's "Plumed Egret").
    pub(crate) const GUIDE: &str = r#"{
      "version": 1, "built": "2026-11-09",
      "species": {
        "milvus lineatus": { "scientific": "Milvus lineatus", "marks": ["Pale patch at the base of the primaries"], "remember": "Fork = kite." },
        "egretta garzetta": { "scientific": "Egretta garzetta", "marks": ["Black bill, black legs", "Yellow feet"], "remember": "Golden slippers." },
        "ardea alba": { "scientific": "Ardea alba", "marks": ["Heron-sized; the gape runs past the eye"] }
      },
      "groups": [
        { "id": "neck-in-flight", "title": "Herons or storks", "where": [],
          "members": [ { "scientific": "Egretta garzetta", "line": "Neck folded back" }, { "scientific": "Ciconia ciconia", "line": "Neck stretched out" } ],
          "tell": ["Look at the neck."], "mistake": null, "remember": null },
        { "id": "white-egrets-east-asia", "title": "White egrets", "where": ["CN", "HK"],
          "members": [ { "scientific": "Egretta garzetta", "line": "Yellow feet" }, { "scientific": "Ardea alba", "line": "" }, { "scientific": "Egretta eulophotes" },
                       { "scientific": "Egretta sacra", "line": "Dark or white; on rocky shores" },
                       { "scientific": "Egretta intermedia", "name": "Intermediate egret", "line": "The gape stops below the eye" } ],
          "tell": ["Feet first.", "Then the gape."], "mistake": "Every white egret called a Little egret.", "remember": "Little: golden slippers." },
        { "id": "white-egrets-europe", "title": "White egrets", "where": ["FR", "ES"],
          "members": [ { "scientific": "Egretta garzetta", "line": "Black bill, yellow feet" }, { "scientific": "Ardea alba", "line": "Big; yellow bill" },
                       { "scientific": "Bubulcus ibis", "line": "Small and stocky; in fields" } ],
          "tell": ["Bill and feet first."] }
      ]
    }"#;

    #[test]
    fn notes_and_groups_by_scientific_name() {
        let g = Guide::parse(GUIDE).unwrap();
        assert_eq!(g.built, "2026-11-09");
        assert_eq!(g.note("EGRETTA GARZETTA").unwrap().remember.as_deref(), Some("Golden slippers."));
        assert_eq!(g.note("Egretta garzetta garzetta").unwrap().marks.len(), 2, "a subspecies finds its species");
        assert!(g.note("Milvus migrans").is_none());
        let ids = |s: &str| g.groups_of(s).iter().map(|g| g.id.as_str()).collect::<Vec<_>>();
        assert_eq!(ids("Egretta garzetta"), ["neck-in-flight", "white-egrets-east-asia", "white-egrets-europe"]);
        assert_eq!(ids("ardea alba"), ["white-egrets-east-asia", "white-egrets-europe"]);
        assert_eq!(ids("Egretta eulophotes"), ["white-egrets-east-asia"], "a member without a note");
        assert!(ids("Milvus migrans").is_empty());
        let europe = &g.groups()[2];
        assert!(europe.applies_in("fr") && !europe.applies_in("CN"));
        assert!(g.groups()[0].applies_in("TZ"), "empty: everywhere");
        assert_eq!((europe.mistake.as_deref(), europe.members[1].line.as_deref()), (None, Some("Big; yellow bill")));
        assert_eq!(g.groups()[1].members[2].line, None);
        let names: Vec<Option<&str>> = g.groups()[1].members.iter().map(|m| m.name.as_deref()).collect();
        assert_eq!(names, [None, None, None, None, Some("Intermediate egret")], "a display name only where written");
        // A region's groups first, each kind in the file's order.
        let mut order: Vec<&Group> = g.groups().iter().collect();
        order.sort_by_key(|x| g.order(x));
        let ids: Vec<&str> = order.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["white-egrets-east-asia", "white-egrets-europe", "neck-in-flight"]);
    }

    #[test]
    fn another_version_is_refused() {
        assert!(Guide::parse(r#"{"version": 2, "species": {}, "groups": []}"#).is_err());
        assert!(Guide::parse("not json").is_err());
        let empty = Guide::parse(r#"{"version": 1}"#).unwrap();
        assert!(empty.groups().is_empty() && empty.notes().next().is_none());
    }

    #[test]
    fn the_built_guide_parses_and_every_name_resolves_against_the_dex() {
        let json = include_str!("../guide.json");
        let g = Guide::parse(json).expect("guide.json parses");
        assert!(g.notes().count() >= 10, "at least the seed's notes");
        assert!(!g.groups().is_empty());
        for n in g.notes() {
            assert!(!n.marks.is_empty() && n.marks.len() <= 3, "{}: 1 to 3 marks", n.scientific);
        }
        for group in g.groups() {
            assert!((2..=7).contains(&group.members.len()), "{}: 2 to 7 members", group.id);
            for m in &group.members {
                let name = m.name.as_deref().unwrap_or("x");
                assert!(!name.trim().is_empty() && name.chars().count() <= 40, "{}: {name:?}", group.id);
            }
        }
        // The seed's East Asian egrets show the Intermediate egret by the name birders use there.
        let east = g.groups().iter().find(|x| x.id == "white-egrets-east-asia").expect("the seed's group");
        let intermediate = east.members.iter().find(|m| m.scientific == "Egretta intermedia").unwrap();
        assert_eq!(intermediate.name.as_deref(), Some("Intermediate egret"));
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/species");
        if !dir.join(crate::region::FILE).is_file() {
            println!("no models\\species: the names aren't checked against the taxa");
            return;
        }
        let regions = crate::region::Regions::load(&dir).unwrap();
        let dex = crate::lifelist::Dex::new(&regions);
        let unknown: Vec<&str> = g
            .notes()
            .map(|n| n.scientific.as_str())
            .chain(g.groups().iter().flat_map(|g| g.members.iter().map(|m| m.scientific.as_str())))
            .filter(|s| dex.find(&key(s)).is_none())
            .collect();
        assert!(unknown.is_empty(), "not in the taxa: {unknown:?}");
    }
}
