//! French and Chinese names, with pinyin, for the species names the engine gives (plan 2h), from
//! `models\species\names.json` (tools/export_species_names.py: the IOC World Bird List 15.2 for
//! birds, Wikidata for the rest, pinyin by pypinyin). The key is the name as the engine gives
//! it (the English keyword, or the scientific name when there is none), ignoring case.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const FILE: &str = "names.json";

/// A species name in other languages; None where the sources have none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Names {
    pub fr: Option<String>,
    /// Simplified characters.
    pub zh: Option<String>,
    /// The pinyin of `zh`, syllables apart, with tone marks: "hēi yuān".
    pub pinyin: Option<String>,
}

#[derive(Deserialize)]
struct NamesFile {
    names: HashMap<String, RawNames>,
}

#[derive(Deserialize)]
struct RawNames {
    #[serde(default)]
    fr: String,
    #[serde(default)]
    zh: String,
    #[serde(default)]
    pinyin: String,
}

pub struct NameTable {
    names: HashMap<String, Names>,
}

fn some(s: String) -> Option<String> {
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

impl NameTable {
    pub fn load(dir: &Path) -> Result<NameTable> {
        let path = dir.join(FILE);
        let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        let file: NamesFile = serde_json::from_slice(&bytes).with_context(|| format!("reading {}", path.display()))?;
        Ok(NameTable::new(
            file.names
                .into_iter()
                .map(|(k, r)| (k, Names { fr: some(r.fr), zh: some(r.zh), pinyin: some(r.pinyin) }))
                .collect(),
        ))
    }

    /// From names keyed by species name (any case).
    pub fn new(names: HashMap<String, Names>) -> NameTable {
        NameTable { names: names.into_iter().map(|(k, v)| (k.to_lowercase(), v)).collect() }
    }

    /// The names of `name` (an English keyword or a scientific name), ignoring case; None when
    /// the table has none.
    pub fn get(&self, name: &str) -> Option<&Names> {
        self.names.get(&name.trim().to_lowercase()).filter(|n| n.fr.is_some() || n.zh.is_some())
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_names_ignoring_case_and_reads_empty_as_none() {
        let dir = tempfile::tempdir().unwrap();
        let json = r#"{"source":"test","names":{
            "black kite":{"fr":"Milan noir","zh":"黑鸢","pinyin":"hēi yuān"},
            "lion":{"fr":"Lion","zh":"","pinyin":""},
            "nothing":{"fr":"","zh":"","pinyin":""}}}"#;
        std::fs::write(dir.path().join(FILE), json).unwrap();
        let t = NameTable::load(dir.path()).unwrap();
        let kite = t.get("Black Kite").unwrap();
        assert_eq!(kite.fr.as_deref(), Some("Milan noir"));
        assert_eq!((kite.zh.as_deref(), kite.pinyin.as_deref()), (Some("黑鸢"), Some("hēi yuān")));
        assert_eq!(t.get("lion").unwrap().zh, None, "empty means none");
        assert_eq!(t.get("nothing"), None, "no name in any language");
        assert_eq!(t.get("Red kite"), None);
    }
}
