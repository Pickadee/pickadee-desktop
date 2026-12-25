//! Every site the app connects to, what for and what it sends there, as Settings shows
//! it. A request to a site that isn't here fails the test below. Photos are never sent.

use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Connection {
    pub what: &'static str,
    pub sites: &'static [&'static str],
    pub sent: &'static str,
}

pub const CONNECTIONS: &[Connection] = &[
    Connection { what: "Updates", sites: &["github.com", "release-assets.githubusercontent.com"], sent: "Nothing about you or your photos" },
    Connection { what: "Models", sites: &["github.com", "release-assets.githubusercontent.com"], sent: "Nothing about you or your photos" },
    Connection {
        what: "Species guide",
        sites: &["en.wikipedia.org", "www.wikidata.org"],
        sent: "The name of a species",
    },
];

#[tauri::command]
pub fn connections() -> &'static [Connection] {
    CONNECTIONS
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use super::*;

    /// Addresses in the code that are no request of the app: names of XML and JSON formats, the app's
    /// own page, and links the user opens in the browser.
    const NOT_ASKED: &[&str] = &[
        "ns.adobe.com",
        "purl.org",
        "www.w3.org",
        "schema.tauri.app",
        "pickadee.app",
        "pickadee.localhost",
        "127.0.0.1",
        "{lang}.wikipedia.org",
        "fr.wikipedia.org",
        "zh.wikipedia.org",
    ];

    /// Where a listed site sends the request on to: no address in the code names them.
    const SENT_ON: &[&str] = &["release-assets.githubusercontent.com"];

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| ["rs", "ts", "svelte", "json"].iter().any(|x| e == *x)) {
                out.push(path);
            }
        }
    }

    /// The hosts in `text`, its comments and its Rust tests left out.
    fn hosts(text: &str) -> BTreeSet<String> {
        let code = match text.split_once("#[cfg(test)]\nmod tests") {
            // The module ends at the first brace in the first column; code after it counts.
            Some((before, tests)) => format!("{before}{}", tests.split_once("\n}\n").map_or("", |(_, after)| after)),
            None => text.to_string(),
        };
        let mut found = BTreeSet::new();
        for line in code.lines().filter(|l| !l.trim_start().starts_with("//") && !l.trim_start().starts_with('*')) {
            for part in line.split("://").skip(1) {
                let before = &line[..line.find(part).unwrap_or(0)];
                if !before.ends_with("http://") && !before.ends_with("https://") {
                    continue;
                }
                let host: String =
                    part.chars().take_while(|c| c.is_ascii_alphanumeric() || ".-{}_".contains(*c)).collect();
                if host.contains('.') || host.starts_with('{') || host.contains("localhost") {
                    found.insert(host);
                }
            }
        }
        found
    }

    #[test]
    fn every_site_in_the_code_is_on_the_list() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = vec![root.join("src-tauri").join("tauri.conf.json")];
        sources(&root.join("src-tauri").join("src"), &mut files);
        sources(&root.join("ui").join("src"), &mut files);
        for entry in std::fs::read_dir(root.join("crates")).unwrap() {
            let src = entry.unwrap().path().join("src");
            if src.is_dir() {
                sources(&src, &mut files);
            }
        }
        let listed: BTreeSet<&str> = CONNECTIONS.iter().flat_map(|c| c.sites).copied().collect();
        let mut asked = BTreeSet::new();
        let mut unknown = Vec::new();
        for file in files.iter().filter(|f| !f.ends_with("connections.rs")) {
            let text = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
            for host in hosts(&text) {
                if NOT_ASKED.contains(&host.as_str()) {
                    continue;
                }
                if !listed.contains(host.as_str()) {
                    unknown.push(format!("{}: {host}", file.display()));
                }
                asked.insert(host);
            }
            for site in &listed {
                if text.contains(&format!("\"{site}\"")) {
                    asked.insert((*site).into());
                }
            }
        }
        assert!(unknown.is_empty(), "sites not on the list in connections.rs:\n{}", unknown.join("\n"));
        for site in listed {
            assert!(asked.contains(site) || SENT_ON.contains(&site), "{site} is listed but nothing asks it");
        }
    }

    #[test]
    fn the_scan_finds_a_new_site() {
        assert!(hosts("let u = \"https://stats.example.com/v1\";").contains("stats.example.com"));
        let after = "#[cfg(test)]\nmod tests {\n    // tests\n}\n\nlet u = \"https://late.example.com\";\n";
        assert_eq!(hosts(after), BTreeSet::from(["late.example.com".to_string()]));
        assert!(hosts("// see https://stats.example.com").is_empty());
    }
}
