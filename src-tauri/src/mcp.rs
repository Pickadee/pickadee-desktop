//! A read-only MCP server: `pickadee --mcp --data <folder> --library <folder>` lets an
//! agent list the events, read each photo's suggestion, reasons, species and eye, and look at a
//! photo whole or at 1:1 on the eye. It answers from the app's own code (`commands`, `eyecrop`,
//! `follow`, `ranker`), so it says what the Cull screen says. It also answers how-to questions
//! from the website's help pages, whose text is in help_pages.rs.
//!
//! The protocol is JSON-RPC 2.0 over stdin and stdout, one message per line (MCP's stdio
//! transport), written out here rather than taken from an SDK: the whole protocol is the four
//! methods in `Server::handle`. Nothing else may be printed to stdout; messages for people go to
//! stderr.
//!
//! It writes nothing: the catalog opens read-only, no cache is kept, and no photo outside the
//! library folder is read. It makes no network request either. The library folder is looked at
//! before each photo read, as the app does (storage.rs), and the read runs on a thread of its own
//! with a deadline: a library that doesn't answer gives an error within seconds, not a hang.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use pickadee_engine::suggest::Thresholds;
use pickadee_library::{EventId, Library, PhotoId};
use serde_json::{Value, json};

use crate::commands::{PhotoAssessment, PhotoSummary, assess_event_with, photo_summaries};
use crate::geo::Geo;

/// The protocol versions this server speaks, newest first. A client asking for another gets the newest.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// How long a photo read may take before the library counts as not answering. A raw's preview or
/// full-size JPEG comes off the network library in well under a second.
const DEADLINE: Duration = Duration::from_secs(8);
/// `list_photos` gives this many photos when the agent doesn't say. About 300 tokens each with
/// their reasons: 50 keep one answer under 20k tokens.
const PAGE: usize = 50;
/// `render_photo`'s whole view: its default long side, and the range allowed. The preview JPEG is
/// at least 1600 px wide, so more would only be upscaled.
const WHOLE: u32 = 1024;
const WHOLE_MIN: u32 = 256;
const WHOLE_MAX: u32 = 1600;
/// The help pages, each as its id (`section/slug`) and its Markdown, in id order. The pages are kept in
/// pickadee-web, whose `npm run docs` writes the file.
const DOCS: &[(&str, &str)] = &include!("help_pages.rs");
/// `search_docs` gives this many pages at most, best first.
const FOUND: usize = 5;
/// Words of a question that nearly every page has: they find nothing by themselves.
const COMMON: [&str; 28] = [
    "a", "an", "and", "are", "can", "do", "does", "for", "how", "i", "in", "is", "it", "my", "of", "on", "or", "photo",
    "photos", "pickadee", "the", "to", "what", "when", "where", "which", "why", "with",
];

/// What a developer run is told when it names the installed Pickadee's data folder.
pub const INSTALLED_DATA_REFUSED: &str = "The MCP server needs its own data folder: --data names the installed Pickadee's. Copy a catalog to a folder under data\\dev and point --data there.";
const USAGE: &str = "usage: pickadee --mcp --data <folder holding catalog.sqlite> --library <library folder>";

/// `pickadee --mcp …`: checks the folders, then serves on stdin and stdout until stdin closes.
/// Returns the exit code.
pub fn main(args: &[String]) -> i32 {
    let run = || -> Result<()> {
        let (data, library) = folders(args)?;
        let installed = installed_data_folders();
        if installed.iter().any(|i| same_folder(i, &data)) {
            bail!(INSTALLED_DATA_REFUSED);
        }
        use_installed_models();
        let mut server = Server::open(&data, &library)?;
        // The user's own lines from Settings: the suggestions are the app's.
        if let Ok(saved) = crate::config::Config::load(&crate::config::Config::file()) {
            server.lines.choice = saved.suggest;
        }
        let stdin = std::io::stdin();
        serve(&server, stdin.lock(), std::io::stdout().lock())
    };
    match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e:#}");
            2
        }
    }
}

/// `--data` and `--library`, both required. The data folder must be there; the library may be
/// offline (a network share that doesn't answer yet), as the app starts without it too: each photo
/// read then says so in time.
fn folders(args: &[String]) -> Result<(PathBuf, PathBuf)> {
    let value = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1).map(PathBuf::from)
    };
    let (Some(data), Some(library)) = (value("--data"), value("--library")) else { bail!(USAGE) };
    if !data.is_dir() {
        bail!("The data folder {} isn't there.", data.display());
    }
    if !library.is_absolute() {
        bail!("--library is the library folder's full path.");
    }
    Ok((data, library))
}

/// The folders where the installed Pickadee keeps its catalog: the default one, and the one its
/// config file names. Only read, never made.
fn installed_data_folders() -> Vec<PathBuf> {
    let var = |k: &str| std::env::var(k).ok();
    let mut out = vec![crate::platform::data_dir(var)];
    if let Ok(saved) = crate::config::Config::load(&crate::config::Config::file()) {
        out.push(saved.data);
    }
    out
}

/// The installed Pickadee's models folder, when `PICKADEE_MODELS` doesn't name one: the species
/// names and country lists come from it (main.rs does the same).
fn use_installed_models() {
    let var = |k: &str| std::env::var(k).ok();
    let Ok(saved) = crate::config::Config::load(&crate::config::Config::file()) else { return };
    if let Some(models) = saved.models_to_use(var) {
        // SAFETY: called before any thread starts.
        unsafe { std::env::set_var("PICKADEE_MODELS", models) };
    }
}

/// The same folder, however it is written (case, slashes, `..`).
fn same_folder(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => folded(a) == folded(b),
    }
}

/// A path for comparing on Windows: lower case, one kind of slash, no trailing slash.
fn folded(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    s.trim_end_matches('\\').to_string()
}

/// `path` is in the folder `root` (or deeper).
fn inside(root: &Path, path: &Path) -> bool {
    let (root, path) = (folded(root), folded(path));
    path.strip_prefix(&root).is_some_and(|rest| rest.starts_with('\\'))
}

/// The catalog read-only, and what the suggestions are worked out with, as the app has them.
pub struct Server {
    lib: Library,
    library: PathBuf,
    lines: Thresholds,
    geo: Geo,
    ranker: Option<pickadee_rank::Model>,
    deadline: Duration,
    /// A look at the library is stuck on it: until it ends, no other starts and reads fail at once.
    looking: Arc<AtomicBool>,
}

impl Server {
    /// The catalog in `data`, read-only, with Training's check lines and ranker from `data` when
    /// they fit this build (follow.rs), and the region lists from the models folder.
    pub fn open(data: &Path, library: &Path) -> Result<Server> {
        let catalog = data.join("catalog.sqlite");
        if !catalog.is_file() {
            bail!("No catalog in {}: --data names the folder that holds catalog.sqlite.", data.display());
        }
        Ok(Server {
            lib: Library::open_reader(&catalog)?,
            library: library.to_path_buf(),
            lines: crate::follow::read_lines(data).unwrap_or_else(Thresholds::builtin),
            geo: Geo::load(),
            ranker: crate::ranker::load(data),
            deadline: DEADLINE,
            looking: Arc::default(),
        })
    }

    /// `f`, which reads a photo, once the library folder has answered.
    fn read<T: Send + 'static>(&self, f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
        crate::storage::look(&self.library, crate::storage::LOOK_TIMEOUT, &self.looking).map_err(|why| {
            let library = self.library.display();
            anyhow!("The library folder ({library}) can't be read: {why}. Is its drive or network share connected?")
        })?;
        within(self.deadline, f)
    }

    /// One message: the reply, or None for a notification (no id) or a client's reply.
    pub fn handle(&self, msg: &Value) -> Option<Value> {
        let method = msg.get("method")?.as_str()?;
        let id = msg.get("id")?.clone();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => Ok(initialize(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => Ok(self.call(&params)),
            _ => Err(json!({ "code": -32601, "message": format!("No method {method}.") })),
        };
        Some(match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }),
        })
    }

    /// A tool's answer. A failing tool answers too, with `isError`, so the agent reads why.
    fn call(&self, params: &Value) -> Value {
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        let args = params.get("arguments").cloned().unwrap_or(json!({}));
        let content = match name {
            "list_events" => self.list_events().map(|v| vec![text(&v)]),
            "list_photos" => self.list_photos(&args).map(|v| vec![text(&v)]),
            "render_photo" => self.render_photo(&args),
            "search_docs" => search_docs(&args).map(|v| vec![text(&v)]),
            "read_doc" => read_doc(&args).map(|page| vec![json!({ "type": "text", "text": page })]),
            _ => Err(anyhow!(
                "No tool {name}. The tools are list_events, list_photos, render_photo, search_docs and read_doc."
            )),
        };
        match content {
            Ok(content) => json!({ "content": content }),
            Err(e) => json!({ "content": [{ "type": "text", "text": format!("{e:#}") }], "isError": true }),
        }
    }

    /// The events the user sees, newest first, as Home lists them (`commands::events`).
    fn list_events(&self) -> Result<Value> {
        let facts = self.lib.all_card_facts(pickadee_engine::ENGINE)?;
        let events: Vec<Value> = self
            .lib
            .shown_events()?
            .into_iter()
            .map(|e| {
                json!({
                    "id": e.id.0,
                    "name": e.name,
                    "days": days(e.first_day, e.last_day),
                    "photos": facts.get(&e.id).map_or(0, |f| f.counts.photos),
                })
            })
            .collect();
        // The count is given: an agent counting a long list by itself gets it wrong (a trial run
        // said 117 of 142).
        Ok(json!({ "count": events.len(), "events": events }))
    }

    /// One page of an event's photos in capture order, each with the user's decision and the
    /// engine's suggestion as Cull shows them.
    fn list_photos(&self, args: &Value) -> Result<Value> {
        let event = EventId(number(args, "event")?.context("list_photos needs the event's id (list_events gives it).")?);
        let offset = number(args, "offset")?.unwrap_or(0).max(0) as usize;
        let limit = number(args, "limit")?.map_or(PAGE, |n| n.clamp(1, 500) as usize);
        let summaries = photo_summaries(&self.lib, event)?;
        if summaries.is_empty() {
            self.lib.shown_events()?.iter().find(|e| e.id == event).context("No event with this id.")?;
        }
        let assessed = assess_event_with(&self.lib, event, &self.lines, &self.geo, self.ranker.as_ref())?;
        let page: Vec<Value> = summaries
            .iter()
            .skip(offset)
            .take(limit)
            .map(|s| photo_row(s, assessed.iter().find(|a| a.photo == s.id)))
            .collect();
        let next = (offset + limit < summaries.len()).then_some(offset + limit);
        Ok(json!({ "event": event.0, "total": summaries.len(), "offset": offset, "next": next, "photos": page }))
    }

    /// The photo as a JPEG the agent can see, and one line on what it shows.
    fn render_photo(&self, args: &Value) -> Result<Vec<Value>> {
        let id = PhotoId(number(args, "photo")?.context("render_photo needs the photo's id (list_photos gives it).")?);
        let view = args.get("view").and_then(Value::as_str).unwrap_or("eye");
        let p = self.lib.photo(id).context("No photo with this id.")?;
        if !inside(&self.library, &p.path) {
            bail!("Photo {} is outside the library folder this server was given.", id.0);
        }
        let (path, orientation) = (p.path.clone(), p.orientation);
        match view {
            "eye" => {
                // The same point the Cull screen's inset uses (eyecrop::eye_point), and where it came from.
                let point = crate::eyecrop::eye_point(&self.lib, id)?;
                let from = if self.lib.decision(id)?.eye.is_some() {
                    "the user's mark"
                } else if crate::lifelist::facts(&self.lib, id)?.and_then(|f| f.eye).is_some() {
                    "the measured eye"
                } else {
                    "the middle of the frame (no eye known)"
                };
                // Only the read has the deadline: decoding a 61 MP JPEG takes seconds in a debug build.
                let full = self.read(move || crate::state::load_full_jpeg(&path))?;
                let jpeg = pickadee_engine::pack::eye(&full, orientation, point).context("decoding the full-size JPEG")?;
                let line = format!(
                    "Photo {} ({}): {} px square at 1:1 around {from}, at ({:.3}, {:.3}) of the frame.",
                    id.0,
                    p.original_name,
                    pickadee_engine::pack::SIDE,
                    point.0,
                    point.1
                );
                Ok(vec![image(&jpeg), json!({ "type": "text", "text": line })])
            }
            "whole" => {
                let size = number(args, "size")?.map_or(WHOLE, |n| (n.max(0) as u32).clamp(WHOLE_MIN, WHOLE_MAX));
                let preview = self.read(move || crate::state::load_preview(&path))?;
                let (jpeg, w, h) = whole(&preview, orientation, size)?;
                let line = format!("Photo {} ({}): the whole frame, {w} x {h} px, upright.", id.0, p.original_name);
                Ok(vec![image(&jpeg), json!({ "type": "text", "text": line })])
            }
            _ => bail!("view is \"eye\" or \"whole\"."),
        }
    }
}

/// The help pages that answer `query`, best first: those with the most of its words, a word in the
/// title counting most. No match gives no page, as in the app's search.
fn search_docs(args: &Value) -> Result<Value> {
    let query = args.get("query").and_then(Value::as_str).context("search_docs needs a query: a few key words.")?;
    let mut terms: Vec<String> = words(query).filter(|w| w.len() > 1 && !COMMON.contains(&w.as_str())).collect();
    terms.sort();
    terms.dedup();
    let has = |text: &str, term: &str| words(text).any(|w| same_word(&w, term));
    let mut found = Vec::new();
    for (id, file) in DOCS {
        let (title, description, body) = page(file);
        let scores = terms.iter().map(|t| 4 * has(title, t) as usize + 2 * has(description, t) as usize + has(body, t) as usize);
        let (matched, score) = scores.filter(|s| *s > 0).fold((0, 0), |(n, sum), s| (n + 1, sum + s));
        if matched == 0 {
            continue;
        }
        // The line with the most of the words, the first of them. When only the title has them,
        // that is the page's first line: its short answer.
        let lines = body.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#'));
        let excerpt = lines.rev().max_by_key(|l| terms.iter().filter(|t| has(l, t)).count()).unwrap_or("");
        found.push((matched, score, json!({ "id": id, "title": title, "description": description, "excerpt": excerpt })));
    }
    // A stable sort: pages that match equally stay in id order.
    found.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    let pages: Vec<Value> = found.into_iter().take(FOUND).map(|f| f.2).collect();
    Ok(json!({ "count": pages.len(), "pages": pages }))
}

/// One help page's Markdown, without its front matter.
fn read_doc(args: &Value) -> Result<String> {
    let id = args.get("id").and_then(Value::as_str).context("read_doc needs a page's id (search_docs gives it).")?;
    let Some((_, file)) = DOCS.iter().find(|(known, _)| *known == id) else {
        let ids: Vec<&str> = DOCS.iter().map(|(id, _)| *id).collect();
        bail!("No help page {id}. The pages are: {}.", ids.join(", "));
    };
    Ok(page(file).2.to_owned())
}

/// A help page's title and description, from its front matter, and its Markdown after it.
fn page(file: &str) -> (&str, &str, &str) {
    let Some((front, body)) = file.strip_prefix("---").and_then(|f| f.split_once("\n---")) else {
        return ("", "", file);
    };
    let field = |name: &str| front.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':')).map_or("", str::trim);
    (field("title"), field("description"), body.trim())
}

/// The words of `text`, in lower case.
fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase)
}

/// Whether two words are one word with different endings ("rejects", "rejected", "rejecting"):
/// without a plural s, one starts the other and is at most three letters shorter.
fn same_word(a: &str, b: &str) -> bool {
    fn stem(w: &str) -> &str {
        if w.len() > 3 { w.strip_suffix('s').unwrap_or(w) } else { w }
    }
    let (a, b) = (stem(a), stem(b));
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    long.starts_with(short) && (long.len() == short.len() || short.len() >= 3 && long.len() - short.len() <= 3)
}

/// Serves `input` until it ends, one reply line to `out` per request.
pub fn serve(server: &Server, input: impl BufRead, mut out: impl Write) -> Result<()> {
    for line in input.lines() {
        let line = line.context("reading stdin")?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => server.handle(&msg),
            Err(e) => Some(json!({
                "jsonrpc": "2.0", "id": null,
                "error": { "code": -32700, "message": format!("Not JSON: {e}") }
            })),
        };
        if let Some(reply) = reply {
            writeln!(out, "{reply}").context("writing stdout")?;
            out.flush().context("writing stdout")?;
        }
    }
    Ok(())
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
    let version = VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "pickadee", "version": env!("CARGO_PKG_VERSION") },
        "instructions": "Pickadee's catalog of wildlife photos, read-only. Start with list_events, then list_photos for one event (in pages), then render_photo to look at a frame: view \"eye\" is a 320 px square at 1:1 around the bird's eye, how a photographer judges focus; view \"whole\" is the frame scaled down. A photo's verdict is the user's decision; its suggestion is the engine's. For a question about how Pickadee itself works (importing a card, culling, keys, disk space, species, privacy), search_docs finds the help pages and read_doc gives one in full: answer from them.",
    })
}

/// The tools' names, descriptions and argument schemas. The descriptions are what the agent reads
/// to choose a tool: they say what comes back and what it costs.
fn tools() -> Value {
    json!([
        {
            "name": "list_events",
            "description": "The events (one shoot, usually one or a few days) newest first: id, name, days and photo count, and how many events there are.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "list_photos",
            "description": "One event's photos in capture order, a page at a time (default 50, about 300 tokens each). Each has the user's verdict and stars, and the engine's suggestion: keep, reject or unsure, with its stars (0 unless the user turned on Stars by sharpness), reject reasons and the plain lines behind it; the burst it belongs to; the species keyword and the burst's three most likely species; and the eye position as fractions of the frame. `next` is the offset of the next page, null on the last.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "event": { "type": "integer", "description": "The event's id from list_events." },
                    "offset": { "type": "integer", "minimum": 0, "description": "Photos to skip. Default 0." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 500, "description": "Photos in this page. Default 50." }
                },
                "required": ["event"]
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "render_photo",
            "description": "Shows a photo as a JPEG. view \"eye\" (default): a 320 x 320 px square at 1:1 (one camera pixel per pixel) centred on the eye, the user's mark or else the detected eye, which is where focus is judged. view \"whole\": the whole frame, upright, its long side `size` px (default 1024, 256 to 1600). An eye square costs about 140 image tokens, a 1024 px frame about 1000.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "photo": { "type": "integer", "description": "The photo's id from list_photos." },
                    "view": { "type": "string", "enum": ["eye", "whole"], "description": "Default eye." },
                    "size": { "type": "integer", "minimum": 256, "maximum": 1600, "description": "Long side in px for view whole. Default 1024." }
                },
                "required": ["photo"]
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "search_docs",
            "description": "Finds Pickadee's help pages for a question about the app itself: importing a card, culling, keys, disk space, species names, privacy. Give a few key words, not a sentence. Answers 5 pages at most, best first, each with its id, its title (the question it answers), a one-line description and its best matching line; none when nothing matches. The pages are built into the app, so they describe this version.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Key words, for example \"clear card\" or \"rejects folder\"." }
                },
                "required": ["query"]
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "read_doc",
            "description": "One help page in full, as Markdown (about 500 tokens). In a page, a link to /docs/<id> leads to the page with that id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "The page's id from search_docs, for example \"cull/keys\"." }
                },
                "required": ["id"]
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        },
    ])
}

/// One photo as `list_photos` gives it: the summary's fields Cull shows, and its assessment.
fn photo_row(s: &PhotoSummary, a: Option<&PhotoAssessment>) -> Value {
    let assessment = a.and_then(|a| a.assessment.as_ref());
    let eye_seen = a.and_then(|a| a.facts.as_ref()).and_then(|f| f.eye);
    let (eye, eye_from) = match (s.eye, eye_seen) {
        (Some(mark), _) => (Some(mark), Some("mark")),
        (None, Some(seen)) => (Some(seen), Some("measured")),
        (None, None) => (None, None),
    };
    let round = |v: [f64; 2]| [(v[0] * 1000.0).round() / 1000.0, (v[1] * 1000.0).round() / 1000.0];
    json!({
        "id": s.id,
        "name": s.name,
        "captured": s.captured,
        "burst": s.burst,
        "verdict": s.verdict,
        "stars": s.stars,
        "reasons": s.reasons,
        "analysis": a.map_or("waiting", |a| a.status.as_str()),
        "error": a.and_then(|a| a.error.clone()),
        "suggestion": assessment.map(|a| json!({
            "verdict": a.suggestion.verdict,
            "stars": a.suggestion.stars,
            "reasons": a.suggestion.reasons,
            "why": a.suggestion.why,
            "pick": a.pick,
            "rank": a.rank,
        })),
        "species": s.species,
        "guesses": assessment.map(|a| a.species.iter().map(|g| json!({
            "name": g.name, "p": (g.p * 100.0).round() / 100.0
        })).collect::<Vec<_>>()),
        "eye": eye.map(round),
        "eyeFrom": eye_from,
    })
}

/// "2026-05-23", or "2026-05-23..2026-05-25" for several days.
fn days(first: chrono::NaiveDate, last: chrono::NaiveDate) -> String {
    if first == last { first.to_string() } else { format!("{first}..{last}") }
}

/// The integer argument `name`, None when it isn't given.
fn number(args: &Value, name: &str) -> Result<Option<i64>> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_i64().map(Some).with_context(|| format!("{name} is a whole number.")),
    }
}

fn text(v: &Value) -> Value {
    json!({ "type": "text", "text": v.to_string() })
}

fn image(jpeg: &[u8]) -> Value {
    json!({ "type": "image", "mimeType": "image/jpeg", "data": base64::engine::general_purpose::STANDARD.encode(jpeg) })
}

/// The whole frame from the preview JPEG, upright, its long side `size` px: the JPEG, width, height.
fn whole(preview: &[u8], orientation: u16, size: u32) -> Result<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(preview).context("decoding the preview")?;
    let img = pickadee_engine::pack::upright(img, orientation).resize(size, size, FilterType::Triangle).to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 85).encode_image(&img)?;
    Ok((out, img.width(), img.height()))
}

/// `f` on a thread of its own, given up after `limit`: a photo on a library that stopped answering
/// can block a read for minutes. The thread is left to finish by itself.
fn within<T: Send + 'static>(limit: Duration, f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(limit) {
        Ok(result) => result,
        Err(_) => Err(anyhow!(
            "The library didn't answer within {} s. Is its drive or network share connected?",
            limit.as_secs()
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::Cursor;

    use image::{Rgb, RgbImage};
    use pickadee_engine::facts::Facts;
    use pickadee_library::{Change, EngineResult, NewPhoto, Source};

    use super::*;

    /// A data folder with a catalog and a library folder with two JPEG photos in one burst: the
    /// first with a measured eye, the second with the user's mark. Returns the temp folder.
    fn fixture() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let (data, library) = (root.path().join("data"), root.path().join("library"));
        let folder = library.join("2026-05-23 Egrets");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let lib = Library::open(&data.join("catalog.sqlite")).unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("Egrets", &folder, day, day).unwrap();
        for (i, name) in ["A0001.JPG", "A0002.JPG"].iter().enumerate() {
            let path = folder.join(name);
            let img = RgbImage::from_fn(2000, 1200, |x, y| Rgb([(x / 8) as u8, (y / 5) as u8, 90]));
            let mut jpeg = Vec::new();
            JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(&img).unwrap();
            std::fs::write(&path, &jpeg).unwrap();
            let mut new = NewPhoto::new(event, path, name, jpeg.len() as u64, i as u64);
            new.captured_ms = Some(1_000 + i as i64 * 100);
            let photo = lib.add_photo(&new).unwrap();
            // A mark sends the photo back to the engine: its result is kept only when measured at that mark.
            let mark = (i == 1).then_some((0.6, 0.5));
            if let Some(mark) = mark {
                lib.decide(photo, Change::Eye(Some(mark)), Source::User).unwrap();
            }
            let facts = Facts { eye: Some((0.3, 0.4)), ..Facts::default() };
            let json = serde_json::to_string(&facts).unwrap();
            lib.save_engine_result(photo, pickadee_engine::ENGINE, &EngineResult::Done(json), mark).unwrap();
        }
        lib.regroup_bursts(event).unwrap();
        root
    }

    fn server(root: &Path) -> Server {
        Server::open(&root.join("data"), &root.join("library")).unwrap()
    }

    fn call(s: &Server, name: &str, args: Value) -> Value {
        let msg = json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": name, "arguments": args } });
        s.handle(&msg).unwrap()["result"].clone()
    }

    fn answer(result: &Value) -> Value {
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn speaks_the_protocol() {
        let root = fixture();
        let s = server(root.path());
        let input = [
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/list" }),
            json!({ "jsonrpc": "2.0", "id": 4, "method": "ping" }),
        ]
        .iter()
        .map(|m| format!("{m}\n"))
        .collect::<String>()
            + "not json\n";
        let mut out = Vec::new();
        serve(&s, Cursor::new(input), &mut out).unwrap();
        let replies: Vec<Value> =
            String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(replies.len(), 5, "no reply to the notification");
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-03-26", "the client's version when known");
        let names: Vec<&str> =
            replies[1]["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["list_events", "list_photos", "render_photo", "search_docs", "read_doc"]);
        assert_eq!(replies[2]["error"]["code"], -32601);
        assert_eq!(replies[3]["result"], json!({}));
        assert_eq!(replies[4]["error"]["code"], -32700);
    }

    #[test]
    fn says_what_the_app_says() {
        let root = fixture();
        let s = server(root.path());
        let events = answer(&call(&s, "list_events", json!({})));
        assert_eq!(events["events"][0]["name"], "Egrets");
        assert_eq!(events["count"], 1);
        let event = events["events"][0]["id"].as_i64().unwrap();
        let photos = answer(&call(&s, "list_photos", json!({ "event": event })));
        assert_eq!(photos["total"], 2);
        let app = assess_event_with(&s.lib, EventId(event), &s.lines, &s.geo, s.ranker.as_ref()).unwrap();
        for row in photos["photos"].as_array().unwrap() {
            let id = row["id"].as_i64().unwrap();
            let pa = app.iter().find(|a| a.photo == id).unwrap();
            assert_eq!(row["analysis"], pa.status.as_str());
            let a = pa.assessment.as_ref().unwrap_or_else(|| panic!("no assessment: {row} {:?}", pa.error));
            assert_eq!(row["suggestion"]["verdict"], serde_json::to_value(a.suggestion.verdict).unwrap());
            assert_eq!(row["suggestion"]["reasons"], json!(a.suggestion.reasons));
            let names: Vec<&str> = a.species.iter().map(|g| g.name.as_str()).collect();
            let guesses: Vec<&str> =
                row["guesses"].as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap()).collect();
            assert_eq!(guesses, names);
            let (x, y) = crate::eyecrop::eye_point(&s.lib, PhotoId(id)).unwrap();
            assert_eq!(row["eye"], json!([x, y]), "the eye the crop is centred on");
        }
        assert_eq!(photos["photos"][1]["eyeFrom"], "mark");
        let page = answer(&call(&s, "list_photos", json!({ "event": event, "limit": 1 })));
        assert_eq!((page["photos"].as_array().unwrap().len(), page["next"].clone()), (1, json!(1)));
    }

    #[test]
    fn renders_the_eye_and_the_whole_frame() {
        let root = fixture();
        let s = server(root.path());
        let eye = call(&s, "render_photo", json!({ "photo": 1 }));
        assert_eq!(eye["content"][0]["type"], "image", "{eye}");
        let bytes = base64::engine::general_purpose::STANDARD.decode(eye["content"][0]["data"].as_str().unwrap()).unwrap();
        let img = image::load_from_memory(&bytes).unwrap();
        assert_eq!((img.width(), img.height()), (320, 320));
        let whole = call(&s, "render_photo", json!({ "photo": 2, "view": "whole", "size": 500 }));
        let bytes = base64::engine::general_purpose::STANDARD.decode(whole["content"][0]["data"].as_str().unwrap()).unwrap();
        let img = image::load_from_memory(&bytes).unwrap();
        assert_eq!((img.width(), img.height()), (500, 300));
        assert!(whole["content"][1]["text"].as_str().unwrap().contains("500 x 300"));
    }

    #[test]
    fn a_wrong_call_says_why() {
        let root = fixture();
        let s = server(root.path());
        for (name, args, says) in [
            ("list_photos", json!({}), "needs the event"),
            ("list_photos", json!({ "event": 99 }), "No event"),
            ("list_photos", json!({ "event": "one" }), "whole number"),
            ("render_photo", json!({ "photo": 99 }), "No photo"),
            ("render_photo", json!({ "photo": 1, "view": "side" }), "view is"),
            ("search_docs", json!({}), "needs a query"),
            ("read_doc", json!({}), "needs a page's id"),
            // An unknown page lists the ones there are.
            ("read_doc", json!({ "id": "space/moon" }), "No help page space/moon. The pages are: card/events, "),
            ("delete_photo", json!({}), "No tool"),
        ] {
            let r = call(&s, name, args);
            assert_eq!(r["isError"], true, "{name}");
            assert!(r["content"][0]["text"].as_str().unwrap().contains(says), "{name}: {r}");
        }
    }

    #[test]
    fn finds_and_reads_the_help_pages() {
        let root = fixture();
        let s = server(root.path());
        let found = answer(&call(&s, "search_docs", json!({ "query": "How do I get disk space back?" })));
        let best = &found["pages"][0];
        assert_eq!(best["id"], "space/free-space", "{found}");
        assert_eq!(best["title"], "How do I get disk space back?");
        assert!(best["description"].as_str().unwrap().starts_with("Move your rejects"));
        assert!(best["excerpt"].as_str().unwrap().contains("space"), "the line that matches: {best}");
        let count = found["pages"].as_array().unwrap().len();
        assert!(found["count"] == count && count <= FOUND, "the best few: {found}");
        // An ending doesn't hide a page, and a longer word isn't the same word.
        assert!(same_word("rejected", "rejects") && same_word("keys", "key") && !same_word("key", "keyword"));
        let packs = answer(&call(&s, "search_docs", json!({ "query": "what is a pack" })));
        assert_eq!(packs["pages"][0]["id"], "names/packs", "{packs}");
        // Nothing on the subject, only words every question has, or no word: no page.
        for query in ["calibrate my monitor", "how do I", ""] {
            let none = answer(&call(&s, "search_docs", json!({ "query": query })));
            assert_eq!(none, json!({ "count": 0, "pages": [] }), "{query}");
        }
        let page = call(&s, "read_doc", json!({ "id": "space/free-space" }));
        let text = page["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("# How do I get disk space back?\n"), "no front matter: {text}");
        assert!(text.contains("## Delete them") && !text.contains('\r'));
    }

    #[test]
    fn every_help_page_has_its_front_matter() {
        for (id, file) in DOCS {
            let (title, description, body) = page(file);
            assert!(!title.is_empty() && !description.is_empty(), "{id} needs a title and a description");
            assert!(body.starts_with("# "), "{id} starts with its question");
        }
    }

    /// Every file under `root` with its bytes' hash, length and last write.
    fn files(root: &Path) -> BTreeMap<PathBuf, (u64, u64, Option<std::time::SystemTime>)> {
        let mut out = BTreeMap::new();
        let mut dirs = vec![root.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for e in std::fs::read_dir(&dir).unwrap() {
                let e = e.unwrap();
                if e.file_type().unwrap().is_dir() {
                    dirs.push(e.path());
                } else {
                    let bytes = std::fs::read(e.path()).unwrap();
                    let modified = e.metadata().unwrap().modified().ok();
                    let mut hash = std::hash::DefaultHasher::new();
                    std::hash::Hash::hash(&bytes, &mut hash);
                    out.insert(e.path(), (std::hash::Hasher::finish(&hash), bytes.len() as u64, modified));
                }
            }
        }
        out
    }

    #[test]
    fn changes_no_file() {
        let root = fixture();
        let before = files(root.path());
        {
            let s = server(root.path());
            let event = answer(&call(&s, "list_events", json!({})))["events"][0]["id"].clone();
            call(&s, "list_photos", json!({ "event": event }));
            for id in [1, 2] {
                call(&s, "render_photo", json!({ "photo": id }));
                call(&s, "render_photo", json!({ "photo": id, "view": "whole" }));
            }
            call(&s, "render_photo", json!({ "photo": 99 }));
        }
        let mut after = files(root.path());
        // SQLite's lock files: a reader of a catalog in WAL mode makes them when they aren't there
        // (the app's own reader does too) and can't remove them. They hold no data: the -wal is empty.
        for lock in ["catalog.sqlite-shm", "catalog.sqlite-wal"] {
            let path = root.path().join("data").join(lock);
            if !before.contains_key(&path) {
                let (_, len, _) = after.remove(&path).unwrap_or_default();
                assert!(lock.ends_with("shm") || len == 0, "{lock} holds {len} bytes");
            }
        }
        assert_eq!(after, before, "the same files, bytes and write times");
    }

    #[test]
    fn reads_no_photo_outside_the_library() {
        let root = fixture();
        let elsewhere = root.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let s = Server::open(&root.path().join("data"), &elsewhere).unwrap();
        let r = call(&s, "render_photo", json!({ "photo": 1 }));
        assert!(r["content"][0]["text"].as_str().unwrap().contains("outside the library"), "{r}");
    }

    #[test]
    fn a_library_that_does_not_answer_gives_an_error_in_time() {
        let start = std::time::Instant::now();
        let r: Result<()> = within(Duration::from_millis(200), || {
            std::thread::sleep(Duration::from_secs(5));
            Ok(())
        });
        assert!(format!("{:#}", r.unwrap_err()).contains("didn't answer"));
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn needs_both_folders_and_never_the_installed_data() {
        let root = fixture();
        let data = root.path().join("data").to_string_lossy().into_owned();
        let library = root.path().join("library").to_string_lossy().into_owned();
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(folders(&args(&["--data", &data])).is_err(), "no library");
        assert!(folders(&args(&["--library", &library])).is_err(), "no data");
        assert!(folders(&args(&["--data", r"Z:\nowhere", "--library", &library])).is_err(), "no data folder");
        assert!(folders(&args(&["--data", &data, "--library", "photos"])).is_err(), "a relative library");
        assert!(folders(&args(&["--data", &data, "--library", r"\\nas\offline"])).is_ok(), "an offline library");
        assert!(folders(&args(&["--data", &data, "--library", &library])).is_ok());
        assert!(same_folder(Path::new(r"C:\Users\Me\AppData\Local\Pickadee Data\"), Path::new(r"c:/users/me/appdata/local/pickadee data")));
        assert!(inside(Path::new(r"E:\Photos"), Path::new(r"e:\photos\2026\A.ARW")));
        assert!(!inside(Path::new(r"E:\Photos"), Path::new(r"E:\Photos2\A.ARW")), "a folder that only starts the same");
    }
}
