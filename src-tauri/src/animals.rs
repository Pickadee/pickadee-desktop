//! The species seen, held ready for the search bar. The life list reads every species
//! keyword and its facts each time it is asked, which is right for its own screen and far too slow
//! between two keystrokes. The bar answers from this snapshot of it instead, made again in the
//! background once the catalog has changed (`search.rs`).
//!
//! It also reads a query's words: "a kingfisher in flight" names the kingfishers, so photo search can
//! put the photos tagged as one first (`named`, `Named::tag`).

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};
use pickadee_engine::lifelist::{Page, Query, Row, Show, Sort, fold};
use pickadee_library::Library;

use crate::geo::Geo;

/// Last words of names that say too little to tell a species by ("a bird in flight").
const GENERIC: &[&str] = &["bird", "animal", "fish", "insect"];
/// What a French name may start with before its noun ("Grande Aigrette").
const SIZES: &[&str] = &["grand", "grande", "petit", "petite"];
/// Words around a name that ask for nothing more than the animal.
const ARTICLES: &[&str] = &["a", "an", "the", "un", "une", "le", "la", "les", "des"];

pub struct Animals {
    /// The life list's species seen anywhere, latest seen first.
    rows: Vec<Row>,
    /// Each row's names in every language, folded, as the life list's own search matches them.
    folded: Vec<Vec<String>>,
    /// The rows a run of words names: "kingfisher" and "common kingfisher", "martin pecheur".
    by_words: HashMap<String, HashSet<u32>>,
    /// Each row's Chinese name.
    chinese: Vec<(Vec<char>, u32)>,
    /// Each tagged photo's row.
    of: HashMap<i64, u32>,
}

/// What a query says of animals.
pub struct Named<'a> {
    animals: &'a Animals,
    rows: HashSet<u32>,
    families: HashSet<&'a str>,
    /// The query is the animal and nothing else: "a kingfisher", not "a kingfisher in flight".
    pub only: bool,
}

/// How a photo's species tag stands to the query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    /// Tagged as an animal the query names.
    Named,
    /// Not tagged, or as a close relative of what the query names (its family).
    Unsaid,
    /// Tagged as something else.
    Other,
}

/// The words of a name or a query: lower case, without accents or a plural's s.
fn words(text: &str) -> Vec<String> {
    let text: String = text.chars().filter(|c| !matches!(c, '\'' | '`' | '\u{2018}' | '\u{2019}')).collect();
    text.split(|c: char| !c.is_alphanumeric())
        .map(fold)
        .filter(|w| !w.is_empty())
        .map(|w| match w.strip_suffix('s') {
            Some(one) if w.len() > 3 && !one.ends_with('s') => one.to_string(),
            _ => w,
        })
        .collect()
}

impl Animals {
    /// Read from the catalog. Without the country lists there is no life list, and an error at once.
    pub fn read(lib: &Library, geo: &Geo) -> Result<Animals> {
        geo.dex().with_context(|| format!("The country lists didn't load: {}", geo.errors.join("; ")))?;
        let list = crate::lifelist::life_list(lib, geo)?;
        let every = Query {
            scope: "world".into(),
            show: Show::Seen,
            group: None,
            text: String::new(),
            confirmed_only: false,
            new_only: false,
            sort: Sort::Recent,
            offset: 0,
            limit: usize::MAX,
        };
        Ok(Animals::new(list.page(&every).rows, list.photo_keys()))
    }

    fn new<'k>(rows: Vec<Row>, photos: impl Iterator<Item = (i64, &'k str)>) -> Animals {
        let at: HashMap<&str, u32> = rows.iter().enumerate().map(|(i, r)| (r.key.as_str(), i as u32)).collect();
        let of = photos.filter_map(|(p, key)| Some((p, *at.get(key)?))).collect();
        let mut by_words: HashMap<String, HashSet<u32>> = HashMap::new();
        let mut chinese = vec![];
        let mut folded = vec![];
        for (i, r) in rows.iter().enumerate() {
            let names = r.names.as_ref();
            let (fr, zh) = (names.and_then(|n| n.fr.as_deref()), names.and_then(|n| n.zh.as_deref()));
            let pinyin = names.and_then(|n| n.pinyin.as_deref());
            let all = [Some(r.name.as_str()), r.scientific.as_deref(), fr, zh, pinyin];
            folded.push(all.into_iter().flatten().map(fold).collect());
            let mut add = |w: &[String]| {
                if !w.is_empty() {
                    by_words.entry(w.join(" ")).or_default().insert(i as u32);
                }
            };
            // English names end with the noun: "kingfisher", "throated kingfisher", ….
            let en = words(&r.name);
            for from in 0..en.len() {
                if !GENERIC.contains(&en[from..].join(" ").as_str()) {
                    add(&en[from..]);
                }
            }
            // French and scientific names start with it: "héron", "héron cendré".
            let fr = fr.map(words).unwrap_or_default();
            add(&fr);
            let noun = &fr[usize::from(fr.len() > 1 && SIZES.contains(&fr[0].as_str()))..];
            for name in [noun, &r.scientific.as_deref().map(words).unwrap_or_default()] {
                for to in 1..=name.len() {
                    add(&name[..to]);
                }
            }
            if let Some(zh) = zh {
                chinese.push((zh.chars().collect(), i as u32));
            }
        }
        Animals { rows, folded, by_words, chinese, of }
    }

    /// The first `limit` species with a name holding `text`, latest seen first, as the life list's page
    /// gives them.
    pub fn page(&self, text: &str, limit: usize) -> Page {
        let text = fold(text);
        let found = || (0..self.rows.len()).filter(|&i| self.folded[i].iter().any(|n| n.contains(&text)));
        Page { total: found().count(), rows: found().take(limit).map(|i| self.rows[i].clone()).collect() }
    }

    /// The animals `query` names, None when it names none that was seen. The longest name wins:
    /// "black kite" is that kite, not every kite.
    pub fn named(&self, query: &str) -> Option<Named<'_>> {
        let w = words(query);
        let mut spans: Vec<(usize, usize, &HashSet<u32>)> = vec![];
        for from in 0..w.len() {
            for to in from + 1..=w.len() {
                if let Some(rows) = self.by_words.get(&w[from..to].join(" ")) {
                    spans.push((from, to, rows));
                }
            }
        }
        let inside = |a: &(usize, usize, &HashSet<u32>)| {
            spans.iter().any(|b| b.0 <= a.0 && a.1 <= b.1 && b.1 - b.0 > a.1 - a.0)
        };
        let kept: Vec<_> = spans.iter().filter(|s| !inside(s)).collect();
        let mut rows: HashSet<u32> = kept.iter().flat_map(|s| s.2.iter().copied()).collect();
        let mut only =
            (0..w.len()).all(|i| ARTICLES.contains(&w[i].as_str()) || kept.iter().any(|s| s.0 <= i && i < s.1));
        if rows.is_empty() {
            // Chinese has no spaces: the longest end of a name found in the query, of two
            // characters at least unless it is the whole name ("狮").
            let end = |name: &[char]| {
                (0..name.len()).find_map(|from| {
                    let part: String = name[from..].iter().collect();
                    (name.len() - from >= 2.min(name.len()) && query.contains(&part)).then_some(name.len() - from)
                })
            };
            let ends: Vec<(usize, u32)> = self.chinese.iter().filter_map(|(n, i)| Some((end(n)?, *i))).collect();
            let longest = ends.iter().map(|e| e.0).max()?;
            rows = ends.iter().filter(|e| e.0 == longest).map(|e| e.1).collect();
            only = query.trim().chars().count() == longest;
        }
        let families = rows.iter().filter_map(|&i| self.rows[i as usize].family.as_deref()).collect();
        Some(Named { animals: self, rows, families, only })
    }
}

impl Named<'_> {
    pub fn tag(&self, photo: i64) -> Tag {
        let Some(row) = self.animals.of.get(&photo) else { return Tag::Unsaid };
        if self.rows.contains(row) {
            return Tag::Named;
        }
        match self.animals.rows[*row as usize].family.as_deref() {
            Some(f) if !self.families.is_empty() && !self.families.contains(f) => Tag::Other,
            _ => Tag::Unsaid,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use pickadee_engine::lifelist::Group;
    use pickadee_engine::names::Names;

    use super::*;

    fn row(name: &str, scientific: &str, family: &str, fr: &str, zh: &str) -> Row {
        let names = Names { fr: Some(fr.into()), zh: Some(zh.into()), pinyin: None };
        Row {
            key: name.to_lowercase(),
            number: None,
            name: name.into(),
            scientific: Some(scientific.into()),
            family: Some(family.into()),
            group: Group::Birds,
            names: Some(names),
            seen: true,
            seen_elsewhere: vec![],
            confirmed: false,
            kept: false,
            stars: 0,
            photos: 1,
            best: None,
            first_day: None,
            last_day: None,
            observations: None,
        }
    }

    /// Photo 1 is a common kingfisher, 2 a white-throated one, 3 a grey heron, 4 a black kite,
    /// 5 a great egret (a heron's relative).
    pub(crate) fn some() -> Animals {
        let rows = vec![
            row("Common kingfisher", "Alcedo atthis", "Alcedinidae", "Martin-pêcheur d'Europe", "普通翠鸟"),
            row("White-throated Kingfisher", "Halcyon smyrnensis", "Alcedinidae", "Martin-chasseur de Smyrne", "白胸翡翠"),
            row("Grey heron", "Ardea cinerea", "Ardeidae", "Héron cendré", "苍鹭"),
            row("Black Kite", "Milvus migrans", "Accipitridae", "Milan noir", "黑鸢"),
            row("Great Egret", "Ardea alba", "Ardeidae", "Grande Aigrette", "大白鹭"),
        ];
        let keys: Vec<String> = rows.iter().map(|r| r.key.clone()).collect();
        Animals::new(rows, keys.iter().enumerate().map(|(i, k)| (i as i64 + 1, k.as_str())))
    }

    fn tags(a: &Animals, query: &str) -> Option<(Vec<Tag>, bool)> {
        a.named(query).map(|n| ((1..=6).map(|p| n.tag(p)).collect(), n.only))
    }

    #[test]
    fn a_query_names_the_animals_seen() {
        use Tag::*;
        let a = some();
        let kingfishers = vec![Named, Named, Other, Other, Other, Unsaid];
        assert_eq!(tags(&a, "a kingfisher in flight"), Some((kingfishers.clone(), false)));
        assert_eq!(tags(&a, "Kingfishers"), Some((kingfishers, true)), "a plural, and nothing else asked");
        let white = vec![Unsaid, Named, Other, Other, Other, Unsaid];
        assert_eq!(tags(&a, "white throated kingfisher diving"), Some((white, false)), "its family isn't against it");
        let kite = vec![Other, Other, Other, Named, Other, Unsaid];
        assert_eq!(tags(&a, "a black kite"), Some((kite, true)));
        let both = vec![Named, Named, Named, Other, Unsaid, Unsaid];
        assert_eq!(tags(&a, "a kingfisher and a heron"), Some((both, false)));
    }

    #[test]
    fn it_names_them_in_french_chinese_and_latin() {
        use Tag::*;
        let a = some();
        let common = vec![Named, Unsaid, Other, Other, Other, Unsaid];
        assert_eq!(tags(&a, "un martin-pêcheur en vol"), Some((common.clone(), false)));
        assert_eq!(tags(&a, "飞行的翠鸟"), Some((common.clone(), false)));
        assert_eq!(tags(&a, "Alcedo atthis"), Some((common, true)));
        let egret = vec![Other, Other, Unsaid, Other, Named, Unsaid];
        assert_eq!(tags(&a, "aigrette"), Some((egret, true)), "without its size");
    }

    #[test]
    fn other_words_name_nothing() {
        let a = some();
        for q in ["a bird in flight", "in flight", "a red car", "un grand arbre", "a white-throated thing", ""] {
            assert!(a.named(q).is_none(), "{q}");
        }
    }

    #[test]
    fn the_bar_finds_a_species_by_part_of_any_name() {
        let a = some();
        let names = |text: &str| a.page(text, 10).rows.into_iter().map(|r| r.name).collect::<Vec<_>>();
        assert_eq!(names("kingf"), ["Common kingfisher", "White-throated Kingfisher"]);
        assert_eq!(names("heron cen"), ["Grey heron"]);
        assert_eq!(names("白鹭"), ["Great Egret"]);
        assert!(names("lion").is_empty());
        let cut = a.page("kingfisher", 1);
        assert_eq!((cut.total, cut.rows.len()), (2, 1));
    }
}
