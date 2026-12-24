//! Facts about a species (plan species-guide): English Wikipedia's article, found by the scientific
//! name, and the IUCN status from Wikidata. Only the scientific name is sent. What comes back is
//! kept in the catalog (`species_notes`), so each species is fetched once, again after 180 days
//! (30 for an article that wasn't there), and shows offline after that. The catalog is never locked
//! while a request runs.

use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Duration, Utc};
use pickadee_library::Library;
use serde::{Deserialize, Serialize};
use tauri::Manager;

use crate::fetch::{Fetch, rate_limited, refused};
use crate::state::AppState;

/// A note is fetched again after this long.
pub const FRESH_DAYS: i64 = 180;
/// "No article" is asked again sooner: one may be written.
pub const MISSING_FRESH_DAYS: i64 = 30;
/// A note kept without its IUCN status because Wikidata couldn't be asked (a 429, say) is asked again the next time it shows after a day.
pub const UNCHECKED_FRESH_DAYS: i64 = 1;
/// What shows when Wikipedia can't be reached and nothing is kept yet.
pub const OFFLINE: &str = "Facts come from Wikipedia and need the internet once. They are kept after.";
/// What shows when Wikipedia answered 429 (Pickadee has no account, so Wikimedia limits it after a
/// burst of about 20 requests, then to about 500 an hour) and nothing is kept yet.
pub const SLOW_DOWN: &str = "Wikipedia asked Pickadee to slow down. Try again in a minute.";
/// The lead and the description keep at most this many paragraphs, and characters in all.
const MAX_PARAGRAPHS: usize = 2;
const MAX_CHARS: usize = 900;
/// The headings of the section that describes the animal, in lower case.
const SECTIONS: [&str; 6] =
    ["description", "identification", "description and identification", "appearance", "characteristics", "morphology"];

/// What Wikipedia says about a species, cut short.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    /// The article's title ("Black kite"; the scientific name redirects there).
    pub title: String,
    pub url: String,
    /// The lead's paragraphs: at most 2, at most 900 characters in all, cut at a sentence end.
    pub lead: Vec<String>,
    /// The first Description (or Identification, Appearance…) section, cut the same way; empty
    /// when the article has none.
    pub description: Vec<String>,
    /// That section's heading.
    pub section: Option<String>,
    /// The IUCN Red List category from Wikidata: "LC", "NT", "VU", "EN", "CR", "EW", "EX" or "DD".
    pub iucn: Option<String>,
    /// The article in French and Chinese Wikipedia.
    pub fr_url: Option<String>,
    pub zh_url: Option<String>,
    /// Wikidata couldn't be asked for the status (no network, a 429, an answer that didn't parse):
    /// the note is kept without it, and asked again after `UNCHECKED_FRESH_DAYS`, not 180.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub iucn_unchecked: bool,
}

/// Wikipedia's answer: a note, or no article.
#[derive(Clone, Debug, PartialEq)]
pub enum Article {
    Found(Note),
    Missing,
}

impl Article {
    /// As the catalog keeps it: the note's JSON, or `{"missing":true}`.
    fn body(&self) -> Result<String> {
        Ok(match self {
            Article::Found(note) => serde_json::to_string(note)?,
            Article::Missing => r#"{"missing":true}"#.to_string(),
        })
    }

    fn parse(body: &str) -> Option<Article> {
        let v: serde_json::Value = serde_json::from_str(body).ok()?;
        if v.get("missing").and_then(serde_json::Value::as_bool) == Some(true) {
            return Some(Article::Missing);
        }
        serde_json::from_value(v).ok().map(Article::Found)
    }
}

/// The detail's About section.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct About {
    pub note: Option<Note>,
    /// English Wikipedia has no article under that name.
    pub missing: bool,
    /// When what shows was fetched (RFC 3339); None when nothing is kept.
    pub fetched_at: Option<String>,
    /// Why nothing shows: the internet is needed once (`OFFLINE`), Wikipedia asked to slow down
    /// (`SLOW_DOWN`), or the error. None whenever a note (or "missing") shows, even one kept from
    /// before a failed refresh.
    pub offline: Option<String>,
}

/// Wikipedia or Wikidata couldn't be reached (not a refusal, not an answer that didn't parse).
#[derive(Debug)]
struct Unreachable(String);

impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unreachable {}

fn get(fetch: &dyn Fetch, url: &str) -> Result<String> {
    fetch.get(url).map_err(|e| if refused(&e).is_some() { e } else { Unreachable(format!("{e:#}")).into() })
}

/// The catalog's key: the casefolded "genus species" (a subspecies counts for its species).
pub fn key(scientific: &str) -> String {
    scientific.split_whitespace().take(2).collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The name as Wikipedia titles it: "Milvus migrans".
fn title(key: &str) -> String {
    let mut chars = key.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// The article by its scientific name, following redirects: its plain text, Wikidata item, address
/// and its links to other languages.
pub fn wikipedia_url(scientific: &str) -> String {
    let title: String = url::form_urlencoded::byte_serialize(title(&key(scientific)).as_bytes()).collect();
    format!(
        "https://en.wikipedia.org/w/api.php?action=query&format=json&formatversion=2&redirects=1\
         &prop=extracts%7Cpageprops%7Clanglinks%7Cinfo&explaintext=1&lllimit=max&llprop=url&inprop=url\
         &ppprop=wikibase_item&titles={title}"
    )
}

/// The item's IUCN conservation status (P141).
pub fn wikidata_url(item: &str) -> String {
    format!("https://www.wikidata.org/w/api.php?action=wbgetclaims&format=json&entity={item}&property=P141")
}

/// The IUCN category of a Wikidata item; None for any other.
pub fn iucn(item: &str) -> Option<&'static str> {
    Some(match item {
        "Q211005" => "LC",
        "Q719675" => "NT",
        "Q278113" => "VU",
        // Wikidata's "endangered" (IUCN status), the value P141 allows now; claims made before
        // it was split from "endangered species" may still name Q11394. The app check found the
        // Secretarybird's EN missing.
        "Q96377276" | "Q11394" => "EN",
        "Q219127" => "CR",
        "Q239509" => "EW",
        "Q237350" => "EX",
        "Q3245245" => "DD",
        _ => return None,
    })
}

#[derive(Deserialize)]
struct Answer {
    query: Option<Query>,
    error: Option<ApiError>,
}

#[derive(Deserialize)]
struct ApiError {
    #[serde(default)]
    info: String,
}

#[derive(Deserialize)]
struct Query {
    #[serde(default)]
    pages: Vec<Page>,
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    title: String,
    #[serde(default)]
    missing: bool,
    #[serde(default)]
    invalid: bool,
    pageprops: Option<PageProps>,
    fullurl: Option<String>,
    #[serde(default)]
    langlinks: Vec<LangLink>,
    #[serde(default)]
    extract: String,
}

#[derive(Deserialize)]
struct PageProps {
    wikibase_item: Option<String>,
}

#[derive(Deserialize)]
struct LangLink {
    lang: String,
    url: Option<String>,
    title: Option<String>,
}

/// A section of the plain extract: its heading's level (2 for `== … ==`) and its paragraphs.
struct Section {
    level: usize,
    heading: String,
    paragraphs: Vec<String>,
}

/// `== Description ==` → (2, "Description").
fn heading(line: &str) -> Option<(usize, &str)> {
    let open = line.chars().take_while(|&c| c == '=').count();
    let close = line.chars().rev().take_while(|&c| c == '=').count();
    if open < 2 || close < 2 || line.len() <= open + close {
        return None;
    }
    let inner = line[open..line.len() - close].trim();
    (!inner.is_empty()).then_some((open, inner))
}

/// What the plain extract leaves of a pronunciation it drops: "The chamois (; French: [ʃamwa] ;
/// Rupicapra rupicapra)" becomes "The chamois (French: [ʃamwa]; Rupicapra rupicapra)", an emptied
/// "()" goes, and so do doubled spaces ("Japanese buzzard  (Buteo japonicus)").
fn tidy(line: &str) -> String {
    let mut s = line.replace("(; ", "(").replace("(;", "(").replace(" ;", ";");
    for empty in [" ()", " ( )", "()", "( )"] {
        s = s.replace(empty, "");
    }
    s.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The lead's paragraphs and the sections. A paragraph is a line; empty lines and headings go.
fn split(extract: &str) -> (Vec<String>, Vec<Section>) {
    let mut lead = Vec::new();
    let mut sections: Vec<Section> = Vec::new();
    for line in extract.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some((level, title)) = heading(line) {
            sections.push(Section { level, heading: title.to_string(), paragraphs: vec![] });
        } else {
            match sections.last_mut() {
                Some(s) => s.paragraphs.push(tidy(line)),
                None => lead.push(tidy(line)),
            }
        }
    }
    (lead, sections)
}

/// The first section that describes the animal, with its subsections' paragraphs.
fn description(sections: &[Section]) -> Option<(String, Vec<String>)> {
    let at = sections.iter().position(|s| SECTIONS.contains(&s.heading.to_lowercase().as_str()))?;
    let level = sections[at].level;
    let paragraphs = std::iter::once(&sections[at])
        .chain(sections[at + 1..].iter().take_while(|s| s.level > level))
        .flat_map(|s| s.paragraphs.iter().cloned())
        .collect();
    Some((sections[at].heading.clone(), paragraphs))
}

/// The byte offsets just after each sentence of `p`: a '.', '!' or '?' (and any closing bracket
/// or quote) at the end, or before a space and a capital letter. An initial ("G. Swinhoe") is not
/// an end, nor is "M. m. migrans" or "i.e. the".
fn sentence_ends(p: &str) -> Vec<usize> {
    let chars: Vec<(usize, char)> = p.char_indices().collect();
    let mut ends = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !matches!(chars[i].1, '.' | '!' | '?') {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < chars.len() && matches!(chars[j].1, ')' | ']' | '"' | '\'' | '\u{2019}' | '\u{201d}') {
            j += 1;
        }
        if j == chars.len() {
            ends.push(p.len());
        } else if chars[j].1.is_whitespace() {
            let next = chars[j..].iter().find(|(_, c)| !c.is_whitespace()).map(|&(_, c)| c);
            let initial = chars[i].1 == '.'
                && i >= 1
                && chars[i - 1].1.is_uppercase()
                && (i == 1 || !chars[i - 2].1.is_alphanumeric());
            if next.is_some_and(char::is_uppercase) && !initial {
                ends.push(chars[j].0);
            }
        }
        i = j;
    }
    ends
}

/// At most `MAX_PARAGRAPHS` paragraphs and `MAX_CHARS` characters in all: the last one that
/// doesn't fit is cut after its last sentence that does (or dropped when none does). A first
/// paragraph with no sentence short enough is cut at a word, with "…". A paragraph that ends the
/// cut on a colon goes: the list it opens ("It includes four subspecies:") isn't shown.
fn cut(paragraphs: &[String]) -> Vec<String> {
    let mut out = cut_to_fit(paragraphs);
    while out.last().is_some_and(|p| p.ends_with(':')) {
        out.pop();
    }
    out
}

fn cut_to_fit(paragraphs: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut room = MAX_CHARS;
    for p in paragraphs.iter().take(MAX_PARAGRAPHS) {
        let n = p.chars().count();
        if n <= room {
            out.push(p.clone());
            room -= n;
            continue;
        }
        let fits = sentence_ends(p).into_iter().rev().find(|&b| p[..b].chars().count() <= room);
        match fits {
            Some(b) => out.push(p[..b].trim_end().to_string()),
            None if out.is_empty() => {
                let end = p.char_indices().nth(room.saturating_sub(1)).map_or(p.len(), |(b, _)| b);
                let at_word = p[..end].rfind(char::is_whitespace).unwrap_or(end);
                out.push(format!("{}…", p[..at_word].trim_end()));
            }
            None => {}
        }
        break;
    }
    out
}

/// The status from Wikidata's P141 claims: a preferred one first, never a deprecated one; Ok(None)
/// when Wikidata answered without one. Err when it couldn't be asked (no network, a 429, an
/// answer that doesn't parse): the note is kept without it and asked again sooner
/// (`UNCHECKED_FRESH_DAYS`).
fn status(fetch: &dyn Fetch, item: &str) -> Result<Option<String>, ()> {
    let well_formed = item.len() > 1 && item.starts_with('Q') && item[1..].bytes().all(|b| b.is_ascii_digit());
    if !well_formed {
        return Ok(None);
    }
    let body = get(fetch, &wikidata_url(item)).map_err(|_| ())?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|_| ())?;
    if v.get("claims").is_none() {
        return Err(());
    }
    let Some(claims) = v.pointer("/claims/P141").and_then(serde_json::Value::as_array) else { return Ok(None) };
    let value = |c: &serde_json::Value| {
        c.pointer("/mainsnak/datavalue/value/id").and_then(serde_json::Value::as_str).and_then(iucn)
    };
    let rank_is =
        |c: &serde_json::Value, r: &str| c.get("rank").and_then(serde_json::Value::as_str).unwrap_or("normal") == r;
    Ok(["preferred", "normal"]
        .iter()
        .find_map(|r| claims.iter().filter(|c| rank_is(c, r)).find_map(value))
        .map(str::to_string))
}

/// Asks Wikipedia (and Wikidata, when the article has an item) about a species.
pub fn fetch_note(fetch: &dyn Fetch, scientific: &str) -> Result<Article> {
    let body = get(fetch, &wikipedia_url(scientific))?;
    let answer: Answer = serde_json::from_str(&body).context("Wikipedia's answer didn't parse")?;
    if let Some(e) = answer.error {
        bail!("Wikipedia refused the request: {}", e.info);
    }
    let Some(page) = answer.query.and_then(|q| q.pages.into_iter().next()) else {
        bail!("Wikipedia answered without an article");
    };
    if page.missing || page.invalid {
        return Ok(Article::Missing);
    }
    let (lead, sections) = split(&page.extract);
    let (section, paragraphs) = description(&sections).map_or((None, vec![]), |(h, p)| (Some(h), p));
    let link = |lang: &str| {
        let l = page.langlinks.iter().find(|l| l.lang == lang)?;
        l.url
            .clone()
            .or_else(|| l.title.as_ref().map(|t| format!("https://{lang}.wikipedia.org/wiki/{}", t.replace(' ', "_"))))
    };
    let status = page.pageprops.as_ref().and_then(|p| p.wikibase_item.as_deref()).map(|item| status(fetch, item));
    let (iucn, iucn_unchecked) = match status {
        Some(Ok(iucn)) => (iucn, false),
        Some(Err(())) => (None, true),
        None => (None, false),
    };
    Ok(Article::Found(Note {
        url: page
            .fullurl
            .clone()
            .unwrap_or_else(|| format!("https://en.wikipedia.org/wiki/{}", page.title.replace(' ', "_"))),
        fr_url: link("fr"),
        zh_url: link("zh"),
        title: page.title,
        lead: cut(&lead),
        description: cut(&paragraphs),
        section,
        iucn,
        iucn_unchecked,
    }))
}

fn when(at: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(at).ok().map(|t| t.with_timezone(&Utc))
}

fn shown(article: Article, fetched_at: String) -> About {
    match article {
        Article::Found(note) => About { note: Some(note), missing: false, fetched_at: Some(fetched_at), offline: None },
        Article::Missing => About { note: None, missing: true, fetched_at: Some(fetched_at), offline: None },
    }
}

/// The About section of a species: what is kept, unless `refresh` is set or it is stale (180
/// days; 30 for "no article"; 1 for a note whose IUCN status Wikidata couldn't give). A stale one
/// is fetched again and kept when that fails; a status kept from before stays when Wikidata
/// can't be asked again.
pub fn about(lib: &Mutex<Library>, fetch: &dyn Fetch, scientific: &str, refresh: bool) -> Result<About> {
    about_at(lib, fetch, scientific, refresh, Utc::now())
}

pub fn about_at(
    lib: &Mutex<Library>,
    fetch: &dyn Fetch,
    scientific: &str,
    refresh: bool,
    now: DateTime<Utc>,
) -> Result<About> {
    let key = key(scientific);
    if key.is_empty() {
        bail!("No scientific name to look up");
    }
    let kept = lib.lock().unwrap().species_note(&key)?;
    let kept = kept.and_then(|(at, body)| Some((Article::parse(&body)?, at)));
    if let Some((article, at)) = &kept {
        let days = match article {
            Article::Missing => MISSING_FRESH_DAYS,
            Article::Found(note) if note.iucn_unchecked => UNCHECKED_FRESH_DAYS,
            Article::Found(_) => FRESH_DAYS,
        };
        if !refresh && when(at).is_some_and(|t| now - t < Duration::days(days)) {
            return Ok(shown(article.clone(), at.clone()));
        }
    }
    match fetch_note(fetch, scientific) {
        Ok(mut article) => {
            if let (Article::Found(new), Some((Article::Found(old), _))) = (&mut article, &kept)
                && new.iucn_unchecked
                && new.iucn.is_none()
            {
                new.iucn.clone_from(&old.iucn);
            }
            let lib = lib.lock().unwrap();
            lib.save_species_note(&key, &article.body()?)?;
            let at = lib.species_note(&key)?.map_or_else(|| now.to_rfc3339(), |(at, _)| at);
            Ok(shown(article, at))
        }
        Err(e) => Ok(match kept {
            Some((article, at)) => shown(article, at),
            None => {
                let why = if rate_limited(&e).is_some() {
                    SLOW_DOWN.to_string()
                } else if e.downcast_ref::<Unreachable>().is_some() {
                    OFFLINE.to_string()
                } else {
                    format!("{e:#}")
                };
                About { note: None, missing: false, fetched_at: None, offline: Some(why) }
            }
        }),
    }
}

/// The detail's About section for a species by its scientific name; `refresh` asks again.
#[tauri::command]
pub async fn species_about(app: tauri::AppHandle, scientific: String, refresh: bool) -> Result<About, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        about(&state.library, state.fetch.as_ref(), &scientific, refresh).map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// An article's link on English, French or Chinese Wikipedia, as a note gives them: nothing else
/// is opened, and nothing that could be read as more than one argument.
pub fn wikipedia_link(url: &str) -> bool {
    ["https://en.wikipedia.org/wiki/", "https://fr.wikipedia.org/wiki/", "https://zh.wikipedia.org/wiki/"]
        .iter()
        .any(|p| url.len() > p.len() && url.starts_with(p))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"')
}

/// The About section's links open in the default browser (the app has no shell plugin).
#[tauri::command]
pub fn open_wikipedia(url: String) -> Result<(), String> {
    if !wikipedia_link(&url) {
        return Err(format!("Not a Wikipedia article: {url}"));
    }
    crate::platform::open(std::ffi::OsStr::new(&url)).map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::{Offline, Replay};

    #[test]
    fn only_wikipedia_articles_open() {
        assert!(wikipedia_link("https://en.wikipedia.org/wiki/Black_kite"));
        assert!(wikipedia_link("https://zh.wikipedia.org/wiki/%E9%BB%91%E9%B8%A2"));
        assert!(wikipedia_link("https://fr.wikipedia.org/wiki/Martin-pêcheur_d'Europe"));
        assert!(!wikipedia_link("https://en.wikipedia.org/wiki/"));
        assert!(!wikipedia_link("https://de.wikipedia.org/wiki/Schwarzmilan"));
        assert!(!wikipedia_link("https://en.wikipedia.org.example.com/wiki/Black_kite"));
        assert!(!wikipedia_link("http://en.wikipedia.org/wiki/Black_kite"));
        assert!(!wikipedia_link("https://en.wikipedia.org/wiki/A \"B\""));
        assert!(!wikipedia_link("file:///C:/Windows/notepad.exe"));
    }

    fn kite() -> Replay {
        Replay::new(&[
            (wikipedia_url("Milvus migrans").as_str(), "wiki-black-kite.json"),
            (wikidata_url("Q80362").as_str(), "wikidata-black-kite.json"),
        ])
    }

    fn found(a: Article) -> Note {
        match a {
            Article::Found(n) => n,
            Article::Missing => panic!("missing"),
        }
    }

    fn chars(p: &[String]) -> usize {
        p.iter().map(|s| s.chars().count()).sum()
    }

    #[test]
    fn names_and_addresses() {
        assert_eq!(key(" Milvus  migrans lineatus "), "milvus migrans", "a subspecies counts for its species");
        assert_eq!(title("milvus migrans"), "Milvus migrans");
        let url = wikipedia_url("milvus MIGRANS");
        assert!(
            url.starts_with("https://en.wikipedia.org/w/api.php?") && url.ends_with("&titles=Milvus+migrans"),
            "{url}"
        );
        assert_eq!((iucn("Q278113"), iucn("Q211005"), iucn("Q5")), (Some("VU"), Some("LC"), None));
        assert_eq!((iucn("Q96377276"), iucn("Q11394"), iucn("Q3350324")), (Some("EN"), Some("EN"), None));
    }

    #[test]
    fn endangered_as_wikidata_names_it_now() {
        // The Secretarybird's P141 (Q168748, 2026-11-09), on the Black kite's article.
        let fetch = Replay::new(&[
            (wikipedia_url("Milvus migrans").as_str(), "wiki-black-kite.json"),
            (wikidata_url("Q80362").as_str(), "wikidata-endangered.json"),
        ]);
        let n = found(fetch_note(&fetch, "Milvus migrans").unwrap());
        assert_eq!((n.iucn.as_deref(), n.iucn_unchecked), (Some("EN"), false));
    }

    #[test]
    fn the_black_kite_from_wikipedia_and_wikidata() {
        let fetch = kite();
        let n = found(fetch_note(&fetch, "Milvus migrans").unwrap());
        assert_eq!(fetch.count(), 2, "Wikipedia, then Wikidata");
        assert_eq!((n.title.as_str(), n.url.as_str()), ("Black kite", "https://en.wikipedia.org/wiki/Black_kite"));
        // The lead's third paragraph goes: at most two.
        assert_eq!(n.lead.len(), 2);
        assert!(n.lead[0].starts_with("The black kite or fire kite (Milvus migrans) is a medium-sized bird of prey"));
        assert!(n.lead[1].ends_with("They are vociferous with a distinct shrill whinnying call."));
        // The Description's one long paragraph, cut at a sentence end within 900 characters.
        assert_eq!(n.section.as_deref(), Some("Description"));
        assert_eq!(n.description.len(), 1);
        let d = &n.description[0];
        assert!(d.starts_with("Black kites can be distinguished from red kites by their slightly smaller size"), "{d}");
        assert!(d.ends_with('.') && d.chars().count() <= 900 && d.chars().count() > 600, "{}: {d}", d.len());
        assert_eq!(n.iucn.as_deref(), Some("LC"));
        assert_eq!(n.fr_url.as_deref(), Some("https://fr.wikipedia.org/wiki/Milan_noir"));
        assert_eq!(n.zh_url.as_deref(), Some("https://zh.wikipedia.org/wiki/%E9%BB%91%E9%B8%A2"));
    }

    #[test]
    fn the_chinese_egret_is_vulnerable() {
        let fetch = Replay::new(&[
            (wikipedia_url("Egretta eulophotes").as_str(), "wiki-chinese-egret.json"),
            (wikidata_url("Q392152").as_str(), "wikidata-chinese-egret.json"),
        ]);
        let n = found(fetch_note(&fetch, "Egretta eulophotes").unwrap());
        assert_eq!((n.title.as_str(), n.iucn.as_deref()), ("Chinese egret", Some("VU")));
        assert_eq!(n.lead.len(), 1, "a lead of one paragraph");
        assert_eq!(n.description.len(), 1, "the Description's one paragraph fits");
        assert!(n.description[0].ends_with("the legs black with yellow feet."));
        assert_eq!(n.zh_url.as_deref(), Some("https://zh.wikipedia.org/wiki/%E9%BB%84%E5%98%B4%E7%99%BD%E9%B9%AD"));
    }

    #[test]
    fn the_little_egret_without_wikidata() {
        // No Wikidata answer recorded: the request fails, the note doesn't.
        let fetch = Replay::new(&[(wikipedia_url("Egretta garzetta").as_str(), "wiki-little-egret.json")]);
        let n = found(fetch_note(&fetch, "Egretta garzetta").unwrap());
        assert_eq!(fetch.count(), 2);
        assert_eq!((n.title.as_str(), n.iucn.as_deref(), n.iucn_unchecked), ("Little egret", None, true));
        assert_eq!(n.fr_url.as_deref(), Some("https://fr.wikipedia.org/wiki/Aigrette_garzette"));
        // The lead's two paragraphs come to more than 900 characters: the second is cut.
        assert_eq!(n.lead.len(), 2);
        assert!(n.lead[0].ends_with("The young fledge at about six weeks of age."), "{}", n.lead[0]);
        assert!(chars(&n.lead) <= 900 && n.lead[1].ends_with('.'), "{:?}", n.lead);
        assert!(n.lead[1].starts_with("It is a polytypic species"));
        assert_eq!(n.section.as_deref(), Some("Description"));
        assert!(n.description[0].starts_with("The adult little egret is 55–65 cm"), "the heading's empty line goes");
        assert!(chars(&n.description) <= 900);
        assert!(n.description.iter().all(|p| !p.contains("==")));
    }

    #[test]
    fn a_missing_article() {
        let fetch = Replay::new(&[(wikipedia_url("Pickadia nonexistens").as_str(), "wiki-missing.json")]);
        assert_eq!(fetch_note(&fetch, "Pickadia nonexistens").unwrap(), Article::Missing);
        assert_eq!(fetch.count(), 1, "no Wikidata item to ask");
        let lib = Mutex::new(Library::open_in_memory().unwrap());
        let now = Utc::now();
        let a = about_at(&lib, &fetch, "Pickadia nonexistens", false, now).unwrap();
        assert!(a.missing && a.note.is_none() && a.offline.is_none() && a.fetched_at.is_some());
        assert_eq!(lib.lock().unwrap().species_note("pickadia nonexistens").unwrap().unwrap().1, r#"{"missing":true}"#);
        // Asked again after 30 days, not before.
        about_at(&lib, &fetch, "Pickadia nonexistens", false, now + Duration::days(29)).unwrap();
        assert_eq!(fetch.count(), 2);
        about_at(&lib, &fetch, "Pickadia nonexistens", false, now + Duration::days(31)).unwrap();
        assert_eq!(fetch.count(), 3);
    }

    #[test]
    fn the_catalog_keeps_a_note_for_180_days() {
        let lib = Mutex::new(Library::open_in_memory().unwrap());
        let fetch = kite();
        let now = Utc::now();
        let first = about_at(&lib, &fetch, "Milvus migrans", false, now).unwrap();
        assert_eq!(fetch.count(), 2);
        let note = first.note.clone().unwrap();
        assert!(!first.missing && first.offline.is_none());
        let at = first.fetched_at.clone().unwrap();
        assert_eq!(lib.lock().unwrap().species_note("milvus migrans").unwrap().unwrap().0, at);
        // Inside 180 days: the catalog's, no request; a subspecies finds it too.
        let again = about_at(&lib, &fetch, "Milvus migrans lineatus", false, now + Duration::days(179)).unwrap();
        assert_eq!(fetch.count(), 2);
        assert_eq!(again, first);
        // Refresh asks again.
        about_at(&lib, &fetch, "Milvus migrans", true, now + Duration::days(1)).unwrap();
        assert_eq!(fetch.count(), 4);
        // After 180 days it is fetched again.
        let later = about_at(&lib, &fetch, "Milvus migrans", false, now + Duration::days(181)).unwrap();
        assert_eq!(fetch.count(), 6);
        assert_eq!(later.note, Some(note));
    }

    #[test]
    fn offline_with_and_without_a_kept_note() {
        let lib = Mutex::new(Library::open_in_memory().unwrap());
        let now = Utc::now();
        // Nothing kept: the internet is needed once.
        let none = about_at(&lib, &Offline, "Milvus migrans", false, now).unwrap();
        assert_eq!(none, About { note: None, missing: false, fetched_at: None, offline: Some(OFFLINE.into()) });
        assert_eq!(lib.lock().unwrap().species_note("milvus migrans").unwrap(), None, "nothing saved");
        // Kept and stale, or refreshed: the kept note shows, and stays.
        let first = about_at(&lib, &kite(), "Milvus migrans", false, now).unwrap();
        let before = lib.lock().unwrap().species_note("milvus migrans").unwrap();
        let stale = about_at(&lib, &Offline, "Milvus migrans", false, now + Duration::days(200)).unwrap();
        assert_eq!(stale, first);
        assert_eq!(about_at(&lib, &Offline, "Milvus migrans", true, now).unwrap(), first);
        assert_eq!(lib.lock().unwrap().species_note("milvus migrans").unwrap(), before);
    }

    #[test]
    fn another_error_says_what_it_is() {
        let lib = Mutex::new(Library::open_in_memory().unwrap());
        // An answer that isn't Wikipedia's.
        let fetch = Replay::new(&[("https://en.wikipedia.org/", "wikidata-no-status.json")]);
        let a = about_at(&lib, &fetch, "Milvus migrans", false, Utc::now()).unwrap();
        assert_eq!(a.offline.as_deref(), Some("Wikipedia answered without an article"));
        assert!(about_at(&lib, &fetch, "  ", false, Utc::now()).is_err(), "no name");
    }

    #[test]
    fn sentences_end_before_a_capital() {
        let p = "Its range (M. m. migrans) is wide. It flies (5 ft). Seen by G. Swinhoe, i.e. the first. End";
        let ends: Vec<&str> = sentence_ends(p).into_iter().map(|b| &p[b.saturating_sub(12)..b]).collect();
        assert_eq!(ends, ["ns) is wide.", "lies (5 ft).", ". the first."], "not after M., m., G. or i.e.");
        assert_eq!(sentence_ends("One. Two."), [4, 9]);
        let long = "word ".repeat(400);
        let c = cut(std::slice::from_ref(&long));
        assert!(c[0].ends_with("word…") && c[0].chars().count() <= 900, "no sentence end: cut at a word");
        let short = "A short one.".to_string();
        assert_eq!(
            cut(&[short.clone(), long.clone(), short.clone()]),
            vec![short.clone()],
            "a second without a fit goes"
        );
    }

    #[test]
    fn leftovers_of_a_dropped_pronunciation_and_a_list_with_no_items_go() {
        // As English Wikipedia's plain extracts gave them in the app check (2026-11-09).
        assert_eq!(
            tidy("The chamois (; French: [ʃamwa] ; Rupicapra rupicapra), or Alpine chamois, is a goat-antelope."),
            "The chamois (French: [ʃamwa]; Rupicapra rupicapra), or Alpine chamois, is a goat-antelope."
        );
        assert_eq!(
            tidy("The eastern buzzard or Japanese buzzard  (Buteo japonicus) is a bird of prey."),
            "The eastern buzzard or Japanese buzzard (Buteo japonicus) is a bird of prey."
        );
        assert_eq!(
            tidy("The mallard () or wild duck ( ) is a dabbling duck."),
            "The mallard or wild duck is a dabbling duck."
        );
        assert_eq!(tidy("Unchanged (Milvus migrans; a kite)."), "Unchanged (Milvus migrans; a kite).");
        // The Eastern buzzard's lead: two paragraphs, the second opening a list of subspecies.
        let extract = "The eastern buzzard  (Buteo japonicus) is a bird of prey.\nIt includes four subspecies:\n\
                       B. j. japonicus – Japan\nB. j. toyoshimai – the Bonin Islands\n\n== Distribution ==\nEast Asia.";
        let (lead, _) = split(extract);
        assert_eq!(
            cut(&lead),
            ["The eastern buzzard (Buteo japonicus) is a bird of prey."],
            "no list without its items"
        );
        let colon = |s: &str| s.to_string();
        assert_eq!(cut(&[colon("Two kinds:"), colon("The first.")]), ["Two kinds:", "The first."], "its items follow");
        assert!(cut(&[colon("Only this:")]).is_empty());
    }

    #[test]
    fn on_demand_a_429_asks_to_try_again_in_a_minute() {
        let lib = Mutex::new(Library::open_in_memory().unwrap());
        let slow = Replay::new(&[]).refusing("https://en.wikipedia.org/", 429, usize::MAX);
        let now = Utc::now();
        // Nothing kept: Wikipedia asked Pickadee to slow down; nothing saved.
        let a = about_at(&lib, &slow, "Milvus migrans", false, now).unwrap();
        assert_eq!(a, About { note: None, missing: false, fetched_at: None, offline: Some(SLOW_DOWN.into()) });
        assert_eq!(lib.lock().unwrap().species_note("milvus migrans").unwrap(), None);
        // Kept: the kept note shows, stale or refreshed, as for any other failure.
        let first = about_at(&lib, &kite(), "Milvus migrans", false, now).unwrap();
        assert_eq!(about_at(&lib, &slow, "Milvus migrans", true, now).unwrap(), first);
        assert_eq!(about_at(&lib, &slow, "Milvus migrans", false, now + Duration::days(200)).unwrap(), first);
    }

    #[test]
    fn a_wikidata_429_keeps_the_note_and_a_refresh_fills_in_the_status() {
        let lib = Mutex::new(Library::open_in_memory().unwrap());
        let fetch = Replay::new(&[(wikipedia_url("Milvus migrans").as_str(), "wiki-black-kite.json")]).refusing(
            &wikidata_url("Q80362"),
            429,
            usize::MAX,
        );
        let now = Utc::now();
        let a = about_at(&lib, &fetch, "Milvus migrans", false, now).unwrap();
        let note = a.note.unwrap();
        assert_eq!((note.title.as_str(), note.iucn.as_deref(), a.offline), ("Black kite", None, None));
        assert!(note.iucn_unchecked);
        let body = lib.lock().unwrap().species_note("milvus migrans").unwrap().unwrap().1;
        assert!(body.contains(r#""iucn":null"#) && body.contains(r#""iucnUnchecked":true"#), "{body}");
        // Within a day it shows as kept; after a day it is asked again, with no refresh (nothing in
        // the app asks for one while a note shows). Nothing waits out a 429.
        let kite = kite();
        about_at(&lib, &kite, "Milvus migrans", false, now + Duration::hours(20)).unwrap();
        assert_eq!(kite.count(), 0);
        let later = about_at(&lib, &kite, "Milvus migrans", false, now + Duration::hours(25)).unwrap();
        assert_eq!(kite.count(), 2);
        let note = later.note.unwrap();
        assert_eq!((note.iucn.as_deref(), note.iucn_unchecked), (Some("LC"), false));
        assert!(!lib.lock().unwrap().species_note("milvus migrans").unwrap().unwrap().1.contains("iucnUnchecked"));
        // A refresh while Wikidata refuses keeps the status known from before, and asks again soon.
        let again = about_at(&lib, &fetch, "Milvus migrans", true, now + Duration::days(2)).unwrap().note.unwrap();
        assert_eq!((again.iucn.as_deref(), again.iucn_unchecked), (Some("LC"), true));
    }

    #[test]
    fn a_wikidata_item_with_no_status_is_kept_180_days() {
        let lib = Mutex::new(Library::open_in_memory().unwrap());
        let fetch = Replay::new(&[
            (wikipedia_url("Milvus migrans").as_str(), "wiki-black-kite.json"),
            (wikidata_url("Q80362").as_str(), "wikidata-no-status.json"),
        ]);
        let now = Utc::now();
        let note = about_at(&lib, &fetch, "Milvus migrans", false, now).unwrap().note.unwrap();
        assert_eq!((note.iucn.as_deref(), note.iucn_unchecked), (None, false), "Wikidata answered: no status");
        about_at(&lib, &fetch, "Milvus migrans", false, now + Duration::days(30)).unwrap();
        assert_eq!(fetch.count(), 2, "not asked again");
    }

    #[test]
    fn about_as_the_ui_reads_it() {
        let lib = Mutex::new(Library::open_in_memory().unwrap());
        let a = about_at(&lib, &kite(), "Milvus migrans", false, Utc::now()).unwrap();
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["note"]["frUrl"], "https://fr.wikipedia.org/wiki/Milan_noir");
        assert_eq!(v["note"]["iucn"], "LC");
        assert_eq!(v["missing"], false);
        assert!(v["fetchedAt"].is_string() && v["offline"].is_null());
        assert!(v["note"]["section"].is_string() && v["note"]["lead"].is_array() && v["note"]["zhUrl"].is_string());
    }
}
