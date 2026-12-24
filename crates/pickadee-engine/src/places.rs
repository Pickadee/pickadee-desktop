//! Guessing an event's countries from its name (plan 2g), with `models\species\places.json`
//! (tools/export_places.py: GeoNames and pycountry). Names are compared squashed: lower case,
//! accents folded, letters and digits only, so "BoisClair", "Bois Clair" and "bois-clair" look alike.
//!
//! The first rule that answers wins:
//! 1. **countries named:** "Tanzania", "Korea-Seychelles", "Thailande", "HK";
//! 2. **places:** a wildlife place (the Pyrenees, Borneo), a region or subdivision, a name of two
//!    words or more ("Bois Clair"), or a one-word place of `ONE_WORD` people or more; the heaviest
//!    wins;
//! 3. **your words:** words of the user's other events whose countries are known, when every
//!    event using the word agrees ("Baihe" from "Shenzhen-Birding-Baihe");
//! 4. **towns:** a one-word town of `TOWN` people or more, in a country another event is in
//!    ("Collioure", but not "Elm" in Oregon).
//!
//! A word inside a longer match doesn't count alone ("Mongolia" in "Inner Mongolia"). A piece of
//! a joined-up word ("Yuan" in "DuShiMingYuan") counts alone only with five letters or more. Stop
//! words ("birding", "park") never count alone and teach nothing.
//!
//! This is a port of the plan's Python prototype (infer_proto.py), which is the reference: words
//! are made of the same Latin letters, and a possessive "'s" is dropped the same way.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const FILE: &str = "places.json";
/// Longest name tried, in words.
const MAX_WORDS: usize = 5;
/// People a one-word place needs (rule 2); a piece of a joined-up word needs as many.
pub const ONE_WORD: u64 = 15_000;
/// People a one-word town needs (rule 4).
pub const TOWN: u64 = 1_000;
/// Country names short enough to need a word of their own ("HK", but not "hk" inside "HKIsland").
const SHORT_COUNTRIES: [&str; 4] = ["hk", "uk", "usa", "uae"];

/// What a name says: its countries (ISO 3166 alpha-2) and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    pub codes: Vec<String>,
    /// For the header's title: `"Tanzania" in the name`.
    pub why: String,
    /// The rule that answered: "country", "place", "words" or "town".
    pub rule: &'static str,
}

#[derive(Deserialize)]
struct PlacesFile {
    countries: HashMap<String, String>,
    places: HashMap<String, (String, u64)>,
    stop: Vec<String>,
}

pub struct Places {
    countries: HashMap<String, String>,
    places: HashMap<String, (Vec<String>, u64)>,
    stop: HashSet<String>,
}

/// A word of a name: squashed, as written, and whether it is a piece of a joined-up word.
#[derive(Clone, Debug, PartialEq)]
struct Word {
    key: String,
    text: String,
    piece: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Country,
    Place,
    Town,
}

struct Match {
    start: usize,
    len: usize,
    key: String,
    text: String,
    kind: Kind,
}

/// What the events whose countries are known teach: their words (None where they disagree) and
/// the countries they were in.
pub struct Lessons {
    words: HashMap<String, Option<Vec<String>>>,
    visited: HashSet<String>,
}

/// Lower case, Latin accents folded (the same letters tools/export_places.py folds), letters
/// and digits only.
pub fn squash(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        match fold(c) {
            Some(s) => out.push_str(s),
            None if c.is_ascii_alphanumeric() => out.push(c),
            None => {}
        }
    }
    out
}

/// What NFKD and tools/export_places.py's own table leave of a lower-case Latin letter.
fn fold(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ł' | 'ŀ' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' | 'ŉ' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ſ' => "s",
        'ţ' | 'ť' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'æ' => "ae",
        'œ' => "oe",
        'ß' => "ss",
        'þ' => "th",
        'ĳ' => "ij",
        _ => return None,
    })
}

/// A character of a written word: ASCII letters and digits, Latin-1 and Latin Extended-A.
fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || ('\u{c0}'..='\u{ff}').contains(&c) || ('\u{100}'..='\u{17e}').contains(&c)
}

fn lower(c: char) -> bool {
    c.is_ascii_lowercase() || ('\u{e0}'..='\u{ff}').contains(&c)
}

fn upper(c: char) -> bool {
    c.is_ascii_uppercase() || ('\u{c0}'..='\u{de}').contains(&c)
}

fn letter(c: char) -> bool {
    c.is_ascii_alphabetic() || ('\u{c0}'..='\u{ff}').contains(&c)
}

/// The name without its possessive "'s" (an apostrophe, an s, then no word character).
fn drop_possessive(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let next_is_word = chars.get(i + 2).is_some_and(|&c| c.is_alphanumeric() || c == '_');
        if chars[i] == '\'' && chars.get(i + 1).is_some_and(|c| c.eq_ignore_ascii_case(&'s')) && !next_is_word {
            i += 2;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// The name's words in order. Written words split at other characters; a possessive "'s" is
/// dropped; joined-up words split where a lower-case letter meets a capital and where letters
/// meet digits ("ParcOrnithoLeMarais2": parc, ornitho, le, marais). Numbers are dropped.
fn words(name: &str) -> Vec<Word> {
    let name = drop_possessive(name);
    let mut out = Vec::new();
    for word in name.split(|c: char| !word_char(c)).filter(|w| !w.is_empty()) {
        let chars: Vec<char> = word.chars().collect();
        let mut parts: Vec<String> = Vec::new();
        let mut part = String::new();
        for (i, &c) in chars.iter().enumerate() {
            if i > 0 {
                let p = chars[i - 1];
                let split =
                    (lower(p) && upper(c)) || (letter(p) && c.is_ascii_digit()) || (p.is_ascii_digit() && letter(c));
                if split {
                    parts.push(std::mem::take(&mut part));
                }
            }
            part.push(c);
        }
        parts.push(part);
        let kept: Vec<String> =
            parts.into_iter().filter(|p| !squash(p).is_empty() && !p.chars().all(|c| c.is_ascii_digit())).collect();
        let piece = kept.len() > 1;
        out.extend(kept.into_iter().map(|p| Word { key: squash(&p), text: p, piece }));
    }
    out
}

impl Places {
    pub fn load(dir: &Path) -> Result<Places> {
        let path = dir.join(FILE);
        let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        let f: PlacesFile = serde_json::from_slice(&bytes).with_context(|| format!("reading {}", path.display()))?;
        Ok(Places::new(f.countries, f.places, f.stop))
    }

    /// From the file's tables; a place's codes may name several countries ("FR,ES").
    pub fn new(
        countries: HashMap<String, String>,
        places: HashMap<String, (String, u64)>,
        stop: Vec<String>,
    ) -> Places {
        let places = places
            .into_iter()
            .map(|(k, (codes, w))| (k, (codes.split(',').map(str::to_string).collect(), w)))
            .collect();
        Places { countries, places, stop: stop.into_iter().collect() }
    }

    /// Countries, places and towns in the words, longest first; a span inside a match already
    /// taken is skipped.
    fn matches(&self, words: &[Word]) -> Vec<Match> {
        let mut got: Vec<Match> = Vec::new();
        for len in (1..=MAX_WORDS.min(words.len())).rev() {
            for start in 0..=words.len() - len {
                if got.iter().any(|m| m.start <= start && start + len <= m.start + m.len) {
                    continue;
                }
                let span = &words[start..start + len];
                let key: String = span.iter().map(|w| w.key.as_str()).collect();
                let text = span.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
                let single = len == 1;
                let piece = span[0].piece;
                if single && self.stop.contains(&key) {
                    continue;
                }
                let at = |kind| Match { start, len, key: key.clone(), text: text.clone(), kind };
                let country = self.countries.contains_key(&key)
                    && (!single || key.len() >= 4 || (!piece && SHORT_COUNTRIES.contains(&key.as_str())));
                if country {
                    got.push(at(Kind::Country));
                } else if let Some((_, weight)) = self.places.get(&key) {
                    if single && piece && key.len() < 5 {
                        continue;
                    }
                    if !single || *weight >= ONE_WORD {
                        got.push(at(Kind::Place));
                    } else if !piece && key.len() >= 5 && *weight >= TOWN {
                        got.push(at(Kind::Town));
                    }
                }
            }
        }
        got
    }

    /// The heaviest match of `kind` (the first on a tie).
    fn heaviest<'m>(&self, got: &'m [Match], kind: Kind) -> Option<&'m Match> {
        let mut best: Option<&Match> = None;
        for m in got.iter().filter(|m| m.kind == kind) {
            if best.is_none_or(|b| self.places[&m.key].1 > self.places[&b.key].1) {
                best = Some(m);
            }
        }
        best
    }

    /// Rules 1 and 2: what the name alone says.
    pub fn by_name(&self, name: &str) -> Option<Found> {
        let got = self.matches(&words(name));
        let mut codes: Vec<String> = Vec::new();
        let mut said: Vec<String> = Vec::new();
        for m in got.iter().filter(|m| m.kind == Kind::Country) {
            let c = &self.countries[&m.key];
            if !codes.contains(c) {
                codes.push(c.clone());
            }
            said.push(format!("\"{}\"", m.text));
        }
        if !codes.is_empty() {
            return Some(Found { codes, why: format!("{} in the name", said.join(", ")), rule: "country" });
        }
        self.heaviest(&got, Kind::Place).map(|m| Found {
            codes: self.places[&m.key].0.clone(),
            why: format!("\"{}\" in the name", m.text),
            rule: "place",
        })
    }

    fn teaches(&self, w: &Word) -> bool {
        w.key.len() >= 4 && !self.stop.contains(&w.key) && !w.key.chars().all(|c| c.is_ascii_digit())
    }

    /// What `known` events (name, countries) teach.
    pub fn lessons(&self, known: &[(&str, Vec<String>)]) -> Lessons {
        let mut words_taught: HashMap<String, Option<Vec<String>>> = HashMap::new();
        let mut visited = HashSet::new();
        for (name, codes) in known {
            let mut codes = codes.clone();
            codes.sort();
            visited.extend(codes.iter().cloned());
            let mine: HashSet<String> = words(name).into_iter().filter(|w| self.teaches(w)).map(|w| w.key).collect();
            for key in mine {
                words_taught
                    .entry(key)
                    .and_modify(|e| {
                        if e.as_ref() != Some(&codes) {
                            *e = None;
                        }
                    })
                    .or_insert_with(|| Some(codes.clone()));
            }
        }
        Lessons { words: words_taught, visited }
    }

    /// Rules 3 and 4, for a name that rules 1 and 2 left open.
    fn from_lessons(&self, name: &str, lessons: &Lessons) -> Option<Found> {
        let words = words(name);
        let mut hits: Vec<String> = Vec::new();
        let mut found: Vec<&Vec<String>> = Vec::new();
        for w in words.iter().filter(|w| self.teaches(w)) {
            if let Some(Some(codes)) = lessons.words.get(&w.key) {
                hits.push(format!("\"{}\"", w.text));
                if !found.contains(&codes) {
                    found.push(codes);
                }
            }
        }
        if found.len() == 1 {
            return Some(Found {
                codes: found[0].clone(),
                why: format!("{} as in your other events", hits.join(", ")),
                rule: "words",
            });
        }
        let got = self.matches(&words);
        let town = self.heaviest(&got, Kind::Town)?;
        let codes = &self.places[&town.key].0;
        codes.iter().all(|c| lessons.visited.contains(c)).then(|| Found {
            codes: codes.clone(),
            why: format!("\"{}\" in the name", town.text),
            rule: "town",
        })
    }

    /// Rules 1 to 4 for one name, learning from `known` events (name, countries).
    pub fn guess(&self, name: &str, known: &[(&str, Vec<String>)]) -> Option<Found> {
        self.by_name(name).or_else(|| self.from_lessons(name, &self.lessons(known)))
    }

    /// For each event (name, the countries the user set, if any): what the rules find, or None
    /// when the user set them or nothing is found. The events that teach are those the user set
    /// to one or more countries and those rules 1 and 2 place.
    pub fn guess_all(&self, events: &[(&str, Option<&[String]>)]) -> Vec<Option<Found>> {
        let first: Vec<Option<Found>> =
            events.iter().map(|(name, set)| if set.is_some() { None } else { self.by_name(name) }).collect();
        let known: Vec<(&str, Vec<String>)> = events
            .iter()
            .zip(&first)
            .filter_map(|((name, set), f)| match set {
                Some(c) if !c.is_empty() => Some((*name, c.to_vec())),
                Some(_) => None,
                None => f.as_ref().map(|f| (*name, f.codes.clone())),
            })
            .collect();
        let lessons = self.lessons(&known);
        events
            .iter()
            .zip(first)
            .map(|((name, set), f)| if set.is_some() { None } else { f.or_else(|| self.from_lessons(name, &lessons)) })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Places {
        let countries = [
            ("tanzania", "TZ"),
            ("korea", "KR"),
            ("seychelles", "SC"),
            ("mongolia", "MN"),
            ("hk", "HK"),
            ("hongkong", "HK"),
            ("thailande", "TH"),
        ];
        let places = [
            ("innermongolia", "CN", 5_000_000),
            ("shenzhen", "CN", 17_494_398),
            ("yuan", "JP", 283_531),
            ("dushi", "CN", 26_879),
            ("xiaomei", "CN", 18_730),
            ("pool", "CG", 5_000_000),
            ("pyrenees", "FR,ES", 50_000_000),
            ("iledyeu", "FR", 4_850),
            ("yeu", "MM", 20_458),
            ("boisclair", "FR", 4_230),
            ("elm", "US", 6_411),
            ("collioure", "FR", 3_171),
            ("bulbul", "TR", 3_329),
        ];
        Places::new(
            countries.iter().map(|(k, c)| (k.to_string(), c.to_string())).collect(),
            places.iter().map(|(k, c, w)| (k.to_string(), (c.to_string(), *w))).collect(),
            ["birding", "park", "pool", "home"].map(String::from).to_vec(),
        )
    }

    fn codes(f: Option<Found>) -> Vec<String> {
        f.map(|f| f.codes).unwrap_or_default()
    }

    #[test]
    fn squashes_accents_spaces_and_case() {
        assert_eq!(squash("Pyrénées"), "pyrenees");
        assert_eq!(squash("Île d'Yeu"), "iledyeu");
        assert_eq!(squash("Thaïlande"), "thailande");
        assert_eq!(squash("Bois-Clair"), "boisclair");
    }

    #[test]
    fn splits_joined_up_words_and_drops_numbers() {
        let keys = |n: &str| words(n).into_iter().map(|w| (w.key, w.piece)).collect::<Vec<_>>();
        assert_eq!(
            keys("ParcOrnithoLeMarais2"),
            [("parc", true), ("ornitho", true), ("le", true), ("marais", true)].map(|(k, p)| (k.to_string(), p))
        );
        assert_eq!(keys("2026-02_Tanzania"), vec![("tanzania".to_string(), false)]);
        assert_eq!(keys("Birding_BAihe"), vec![("birding".to_string(), false), ("baihe".to_string(), false)]);
        assert_eq!(keys("Linda's wedding"), vec![("linda".to_string(), false), ("wedding".to_string(), false)]);
    }

    #[test]
    fn names_countries_first() {
        let p = places();
        assert_eq!(codes(p.by_name("2025-09_Korea-Seychelles")), ["KR", "SC"]);
        assert_eq!(codes(p.by_name("Vacances Parents Thailande")), ["TH"]);
        assert_eq!(codes(p.by_name("HK Island Bird Park")), ["HK"]);
        assert_eq!(codes(p.by_name("HongKong")), ["HK"]);
        assert_eq!(p.by_name("2026-02_Tanzania").unwrap().why, "\"Tanzania\" in the name");
    }

    #[test]
    fn a_longer_match_wins_over_the_words_inside_it() {
        let p = places();
        assert_eq!(codes(p.by_name("Inner Mongolia")), ["CN"], "not Mongolia");
        assert_eq!(codes(p.by_name("Ile d'Yeu")), ["FR"], "not Yeu in Myanmar");
        assert_eq!(codes(p.by_name("30 ans Pyrénées")), ["FR", "ES"]);
        assert_eq!(codes(p.by_name("BoisClairGarden")), ["FR"]);
    }

    #[test]
    fn pieces_of_joined_up_words_need_five_letters() {
        let p = places();
        assert_eq!(codes(p.by_name("DuShiMingYuan Rooftop")), ["CN"], "dushi (two pieces), not yuan");
        assert_eq!(codes(p.by_name("FreedivingXmasXiaomeiPool")), ["CN"], "pool is a stop word");
        assert_eq!(p.by_name("Shenzhen-Weekend").unwrap().why, "\"Shenzhen\" in the name");
    }

    #[test]
    fn learns_words_from_other_events_when_they_agree() {
        let p = places();
        let known = vec![
            ("Shenzhen-Birding-Baihe", vec!["CN".to_string()]),
            ("Shenzhen-Birding-ElmPark", vec!["CN".to_string()]),
        ];
        let f = p.guess("2026-05_Birding-Baihe-ElmPark-1", &known).unwrap();
        assert_eq!(f.codes, ["CN"], "not Elm in Oregon");
        assert!(f.why.contains("\"Baihe\"") && f.why.ends_with("as in your other events"), "{}", f.why);
        let split = vec![("Lune France", vec!["FR".to_string()]), ("Lune Shenzhen", vec!["CN".to_string()])];
        assert_eq!(p.guess("Lune", &split), None, "the events disagree");
    }

    #[test]
    fn small_towns_count_only_in_countries_already_visited() {
        let p = places();
        let fr = vec![("BoisClair", vec!["FR".to_string()])];
        assert_eq!(codes(p.guess("Collioure", &fr)), ["FR"]);
        assert_eq!(p.guess("Collioure", &[]), None);
        assert_eq!(p.guess("Birding Seaworld_Bulbul", &fr), None, "Turkey was never visited");
    }

    #[test]
    fn guess_all_leaves_the_users_choices_and_learns_from_them() {
        let p = places();
        let cn = vec!["CN".to_string()];
        let none: Vec<String> = vec![];
        let events: Vec<(&str, Option<&[String]>)> = vec![
            ("Shenzhen-Birding-Baihe", None),
            ("Birding_BAihe", None),
            ("LuneHautvent", Some(&cn[..])),
            ("Hautvent Les Chats", None),
            ("Tanzania", Some(&none[..])),
        ];
        let got = p.guess_all(&events);
        assert_eq!(codes(got[0].clone()), ["CN"]);
        assert_eq!(codes(got[1].clone()), ["CN"], "baihe, from the first");
        assert_eq!(got[2], None, "set by the user");
        assert_eq!(codes(got[3].clone()), ["CN"], "hautvent, from the user's choice");
        assert_eq!(got[4], None, "the user chose no region");
    }

    #[test]
    fn follows_the_prototype_on_letters_and_possessives() {
        let keys = |n: &str| words(n).into_iter().map(|w| w.key).collect::<Vec<_>>();
        assert_eq!(keys("Shenzhen深圳Birding"), ["shenzhen", "birding"], "other scripts separate words");
        assert_eq!(keys("Linda's_party"), ["linda", "s", "party"], "'s before a word character stays");
        assert_eq!(squash("Ĳsselmeer"), "ijsselmeer");
        let rules = |n: &str| places().by_name(n).map(|f| f.rule);
        assert_eq!((rules("Tanzania"), rules("Shenzhen"), rules("Lune")), (Some("country"), Some("place"), None));
    }
}
