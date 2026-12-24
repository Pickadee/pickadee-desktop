//! One GET for the species guide. The app's is ureq with a 20 s timeout and the
//! User-Agent `USER_AGENT` (no personal data; Wikimedia asks for a descriptive one); tests replay
//! recorded answers by URL prefix.

use std::time::Duration;

use anyhow::{Result, anyhow};

/// One GET; the body as text.
pub trait Fetch: Send + Sync {
    fn get(&self, url: &str) -> Result<String>;
}

/// The server answered, but with an error.
/// Unlike a failed connection this is not "offline": the cache isn't what's missing.
#[derive(Debug)]
pub struct Refused {
    pub status: u16,
    pub reason: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.reason, self.status)
    }
}

impl std::error::Error for Refused {}

/// Whether `e` is a server's refusal rather than a failed connection.
pub fn refused(e: &anyhow::Error) -> Option<&Refused> {
    e.downcast_ref::<Refused>()
}

/// Whether `e` is a 429 (Too Many Requests): the server asks the client to slow down. Wikimedia
/// answers so to clients without an account after a burst of about 20 requests.
pub fn rate_limited(e: &anyhow::Error) -> Option<&Refused> {
    refused(e).filter(|r| r.status == 429)
}

/// The host of a URL, for messages (never the query: it says what was asked).
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?']).next().unwrap_or(rest)
}

/// "Pickadee/0.4.0 (https://github.com/Pickadee/pickadee-desktop)".
pub const USER_AGENT: &str =
    concat!("Pickadee/", env!("CARGO_PKG_VERSION"), " (https://github.com/Pickadee/pickadee-desktop)");

/// HTTPS with ureq.
pub struct Http;

impl Fetch for Http {
    fn get(&self, url: &str) -> Result<String> {
        let request = ureq::get(url).timeout(Duration::from_secs(20)).set("User-Agent", USER_AGENT);
        match request.call() {
            Ok(r) => r.into_string().map_err(|e| anyhow!("{}: {e}", host(url))),
            Err(ureq::Error::Status(status, _)) => {
                let reason = format!("{} answered {status}", host(url));
                Err(Refused { status, reason }.into())
            }
            Err(e) => Err(anyhow!("{}: {e}", host(url))),
        }
    }
}

/// Developer switch `PICKADEE_DEV_OFFLINE`: every request fails as with no network, to check
/// what is kept.
pub struct Offline;

impl Fetch for Offline {
    fn get(&self, url: &str) -> Result<String> {
        Err(anyhow!("{}: no network (PICKADEE_DEV_OFFLINE)", host(url)))
    }
}

/// Recorded answers for tests: the first whose URL prefix matches; every URL asked is kept. A
/// refusal (`refusing`) is answered before them, as many times as asked.
#[cfg(test)]
pub struct Replay {
    answers: Vec<(String, String)>,
    /// (URL prefix, status, refusals left).
    refusals: Vec<(String, u16, std::sync::atomic::AtomicUsize)>,
    pub asked: std::sync::Mutex<Vec<String>>,
}

#[cfg(test)]
impl Replay {
    /// (URL prefix, fixture file in `tests/fixtures/notes`).
    pub fn new(answers: &[(&str, &str)]) -> Replay {
        Replay {
            answers: answers.iter().map(|(prefix, file)| (prefix.to_string(), fixture(file))).collect(),
            refusals: Vec::new(),
            asked: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// The next `times` requests under `prefix` are refused with `status`; after that the recorded answers apply.
    pub fn refusing(mut self, prefix: &str, status: u16, times: usize) -> Replay {
        self.refusals.push((prefix.to_string(), status, std::sync::atomic::AtomicUsize::new(times)));
        self
    }

    pub fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

#[cfg(test)]
impl Fetch for Replay {
    fn get(&self, url: &str) -> Result<String> {
        use std::sync::atomic::Ordering::SeqCst;
        self.asked.lock().unwrap().push(url.to_string());
        for (prefix, status, left) in &self.refusals {
            if url.starts_with(prefix.as_str()) && left.try_update(SeqCst, SeqCst, |n| n.checked_sub(1)).is_ok() {
                let reason = format!("{} answered {status}", host(url));
                return Err(Refused { status: *status, reason }.into());
            }
        }
        self.answers
            .iter()
            .find(|(prefix, _)| url.starts_with(prefix.as_str()))
            .map(|(_, body)| body.clone())
            .ok_or_else(|| anyhow!("{}: no recorded answer for {url}", host(url)))
    }
}

/// A recorded answer.
#[cfg(test)]
pub fn fixture(file: &str) -> String {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("notes").join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_never_carry_the_query() {
        let url = "https://en.wikipedia.org/w/api.php?titles=Milvus+migrans";
        assert_eq!(host(url), "en.wikipedia.org");
        assert_eq!(host("https://www.wikidata.org?x=1"), "www.wikidata.org");
        let e = Offline.get(url).unwrap_err();
        assert!(!e.to_string().contains("Milvus"), "{e}");
        assert!(refused(&e).is_none(), "offline is not a refusal");
        let r: anyhow::Error = Refused { status: 400, reason: "out of range".into() }.into();
        assert_eq!(refused(&r).map(|r| r.status), Some(400));
        assert!(rate_limited(&r).is_none(), "a 400 is no request to slow down");
        let r: anyhow::Error = Refused { status: 429, reason: "slow down".into() }.into();
        assert!(rate_limited(&r).is_some() && rate_limited(&e).is_none());
        assert_eq!(
            USER_AGENT,
            format!("Pickadee/{} (https://github.com/Pickadee/pickadee-desktop)", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn replays_by_prefix_and_counts() {
        let url = "https://en.wikipedia.org/w/api.php?titles=Milvus+migrans";
        let r = Replay::new(&[(url, "wiki-black-kite.json")]);
        assert!(r.get(&format!("{url}&x=1")).unwrap().contains("Black kite"));
        assert!(r.get("https://www.wikidata.org/wiki/Q80362").is_err());
        assert_eq!(r.count(), 2);
        // Refused twice with a 429, then answered.
        let r = Replay::new(&[(url, "wiki-black-kite.json")]).refusing("https://en.wikipedia.org/", 429, 2);
        for _ in 0..2 {
            assert_eq!(rate_limited(&r.get(url).unwrap_err()).map(|r| r.status), Some(429));
        }
        assert!(r.get(url).unwrap().contains("Black kite"));
    }
}
