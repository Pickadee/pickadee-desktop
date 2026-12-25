//! The MCP server end to end: starts `pickadee --mcp` on a fixture data and library
//! folder and talks to it as an MCP client does, over its stdin and stdout.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine as _;
use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};
use pickadee_engine::facts::Facts;
use pickadee_library::{EngineResult, Library, NewPhoto};
use serde_json::{Value, json};

/// One event with one JPEG photo whose eye was measured at (0.3, 0.4).
fn fixture(root: &Path) {
    let (data, folder) = (root.join("data"), root.join("library").join("2026-05-23 Egrets"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let lib = Library::open(&data.join("catalog.sqlite")).unwrap();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
    let event = lib.create_event("Egrets", &folder, day, day).unwrap();
    let path = folder.join("A0001.JPG");
    let img = RgbImage::from_fn(2000, 1200, |x, y| Rgb([(x / 8) as u8, (y / 5) as u8, 90]));
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(&img).unwrap();
    std::fs::write(&path, &jpeg).unwrap();
    let photo = lib.add_photo(&NewPhoto::new(event, path, "A0001.JPG", jpeg.len() as u64, 1)).unwrap();
    let facts = serde_json::to_string(&Facts { eye: Some((0.3, 0.4)), ..Facts::default() }).unwrap();
    lib.save_engine_result(photo, pickadee_engine::ENGINE, &EngineResult::Done(facts), None).unwrap();
    lib.regroup_bursts(event).unwrap();
}

struct Client {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: i64,
}

impl Client {
    fn start(root: &Path) -> Client {
        Client::on(root, &root.join("library"))
    }

    fn on(root: &Path, library: &Path) -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_pickadee"))
            .args(["--mcp", "--data"])
            .arg(root.join("data"))
            .arg("--library")
            .arg(library)
            // No models folder: the server must answer without the species lists.
            .env("PICKADEE_MODELS", root.join("no-models"))
            .env("PICKADEE_ENGINE_CPU", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Client { child, stdin, stdout, next: 1 }
    }

    fn send(&mut self, msg: Value) {
        writeln!(self.stdin, "{msg}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"));
        assert_eq!(reply["id"], id);
        reply["result"].clone()
    }

    fn tool(&mut self, name: &str, args: Value) -> Value {
        let r = self.request("tools/call", json!({ "name": name, "arguments": args }));
        assert_ne!(r["isError"], true, "{name}: {r}");
        r
    }
}

#[test]
fn an_agent_lists_events_and_looks_at_the_eye() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path());
    let start = Instant::now();
    let mut client = Client::start(root.path());

    let init = client.request(
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }),
    );
    assert_eq!(init["serverInfo"]["name"], "pickadee");
    client.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    assert_eq!(client.request("tools/list", json!({}))["tools"].as_array().unwrap().len(), 5);

    // The help pages are inside the program: a question finds a page, and the page reads whole.
    let found: Value = serde_json::from_str(
        client.tool("search_docs", json!({ "query": "clear card" }))["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    let page = client.tool("read_doc", json!({ "id": found["pages"][0]["id"] }));
    assert!(page["content"][0]["text"].as_str().unwrap().starts_with("# "), "{found} {page}");

    let events: Value =
        serde_json::from_str(client.tool("list_events", json!({}))["content"][0]["text"].as_str().unwrap()).unwrap();
    let event = events["events"][0]["id"].clone();
    let photos: Value = serde_json::from_str(
        client.tool("list_photos", json!({ "event": event }))["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    let photo = photos["photos"][0]["id"].clone();
    assert_eq!(photos["photos"][0]["eye"], json!([0.3, 0.4]));

    let eye = client.tool("render_photo", json!({ "photo": photo, "view": "eye" }));
    assert_eq!(eye["content"][0]["mimeType"], "image/jpeg");
    let bytes = base64::engine::general_purpose::STANDARD.decode(eye["content"][0]["data"].as_str().unwrap()).unwrap();
    let img = image::load_from_memory(&bytes).unwrap().to_rgb8();
    assert_eq!(img.dimensions(), (320, 320));
    // Not blank: the gradient under the eye, not one colour.
    let (min, max) = img.pixels().fold((255u8, 0u8), |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])));
    assert!(max - min > 20, "a flat crop: {min}..{max}");
    // The crop is centred on the eye: at (0.3, 0.4) of 2000 x 1200, red is 600 / 8 = 75 there.
    let centre = img.get_pixel(160, 160)[0];
    assert!(centre.abs_diff(75) <= 3, "red {centre} at the centre");

    drop(client.stdin);
    let status = client.child.wait().unwrap();
    assert!(status.success(), "it ends when stdin closes: {status}");
    assert!(start.elapsed() < Duration::from_secs(30));
}

/// The library is on a share that doesn't answer (192.0.2.1 is an address kept for examples, where
/// no machine is; Windows takes 9 s and more to give up on it): the catalog's tools answer as ever,
/// and looking at a photo gives an error within seconds, the second time at once.
#[test]
fn a_library_that_does_not_answer_is_an_error_within_seconds() {
    let root = tempfile::tempdir().unwrap();
    let library = Path::new(r"\\192.0.2.1\photos");
    let folder = library.join("2026-05-23 Egrets");
    let data = root.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    {
        let lib = Library::open(&data.join("catalog.sqlite")).unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        let event = lib.create_event("Egrets", &folder, day, day).unwrap();
        lib.add_photo(&NewPhoto::new(event, folder.join("A0001.ARW"), "A0001.ARW", 1, 1)).unwrap();
        lib.regroup_bursts(event).unwrap();
    }
    let mut client = Client::on(root.path(), library);
    let start = Instant::now();
    let events: Value =
        serde_json::from_str(client.tool("list_events", json!({}))["content"][0]["text"].as_str().unwrap()).unwrap();
    client.tool("list_photos", json!({ "event": events["events"][0]["id"] }));
    println!("the catalog's tools: {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(5), "the catalog is on this computer");
    for view in ["eye", "whole"] {
        let start = Instant::now();
        let args = json!({ "photo": 1, "view": view });
        let r = client.request("tools/call", json!({ "name": "render_photo", "arguments": args }));
        println!("{view}: {:?} {r}", start.elapsed());
        assert_eq!(r["isError"], true, "{r}");
        assert!(r["content"][0]["text"].as_str().unwrap().contains("library folder"), "{r}");
        assert!(start.elapsed() < Duration::from_secs(6), "{:?}", start.elapsed());
    }
    client.child.kill().unwrap();
    client.child.wait().unwrap();
}

#[test]
fn it_refuses_to_start_without_its_folders() {
    let out = Command::new(env!("CARGO_BIN_EXE_pickadee")).args(["--mcp"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--data"));
    assert!(out.stdout.is_empty(), "nothing but protocol on stdout");
}
