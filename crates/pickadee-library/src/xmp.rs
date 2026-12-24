//! XMP sidecars (spec §7.3). Pickadee writes the rating and its own verdict and reasons,
//! and keeps every other property already in the file. Lightroom and Adobe tools write their
//! properties as attributes of `rdf:Description`, sometimes as elements; both are handled.
//!
//! The species (plan 2f) is a keyword: `pickadee:Species`, an entry in `dc:subject` (Lightroom's
//! keyword list) and `Species|<name>` in `lr:hierarchicalSubject` (its keyword hierarchy). When
//! the species changes, only Pickadee's own entries are swapped; every other keyword stays.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::decisions::reasons_text;
use crate::fsops;
use crate::library::Library;
use crate::model::*;

pub const PICKADEE_NS: &str = "https://github.com/Pickadee/ns/xmp/1.0/";
/// How the namespace ends, in every build.
const NS_END: &str = "/ns/xmp/1.0/";
const XMP_NS: &str = "http://ns.adobe.com/xap/1.0/";
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const LR_NS: &str = "http://ns.adobe.com/lightroom/1.0/";
/// The parent of the species keyword in Lightroom's keyword hierarchy.
const SPECIES_PARENT: &str = "Species";

/// What Pickadee owns in a sidecar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fields {
    pub rating: i32,
    pub verdict: String,
    pub reasons: String,
    /// The species keyword, if any.
    pub species: Option<String>,
}

impl Fields {
    /// Stars for keepers and undecided photos; -1 for rejects (the Adobe convention).
    pub fn of(d: &Decision) -> Self {
        Self {
            rating: if d.verdict == Verdict::Reject { -1 } else { i32::from(d.stars) },
            verdict: d.verdict.as_str().to_string(),
            reasons: reasons_text(&d.reasons),
            species: d.species.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SyncReport {
    pub written: usize,
    pub failed: Vec<(PhotoId, String)>,
}

/// `DSC.ARW` → `DSC.xmp`, the name Adobe tools and FastRawViewer use.
pub fn sidecar_path(photo: &Path) -> PathBuf {
    photo.with_extension("xmp")
}

/// Earlier builds wrote the same properties under another prefix and a namespace with the same end.
/// Those are read, and written back, as ours: else a changed verdict would leave the old one beside
/// the new, and a changed species its old keyword.
fn as_ours(text: &str) -> Cow<'_, str> {
    if text.contains("xmlns:pickadee=") {
        return Cow::Borrowed(text);
    }
    for (at, _) in text.match_indices("xmlns:") {
        let rest = &text[at + "xmlns:".len()..];
        let Some((prefix, rest)) = rest.split_once("=\"") else { continue };
        let Some((uri, _)) = rest.split_once('"') else { continue };
        if !uri.ends_with(NS_END)
            || prefix.is_empty()
            || !prefix.chars().all(|c| c.is_ascii_alphanumeric())
            || !text.contains(&format!("{prefix}:Verdict"))
        {
            continue;
        }
        let mut ours = text.replacen(
            &format!("xmlns:{prefix}=\"{uri}\""),
            &format!("xmlns:pickadee=\"{PICKADEE_NS}\""),
            1,
        );
        for name in ["Verdict", "RejectReasons", "Species"] {
            for before in [" ", "\n", "\t", "<", "</"] {
                ours = ours.replace(&format!("{before}{prefix}:{name}"), &format!("{before}pickadee:{name}"));
            }
        }
        return Cow::Owned(ours);
    }
    Cow::Borrowed(text)
}

/// A new sidecar, or `existing` with Pickadee's properties set and everything else kept.
pub fn merge(existing: Option<&str>, f: &Fields) -> Result<String> {
    let Some(existing) = existing else { return fresh(f) };
    let existing = &*as_ours(existing);
    let old = prop_value(existing, "pickadee:Species").filter(|s| !s.is_empty());
    let new = f.species.as_deref().filter(|s| !s.is_empty());
    let props = [
        ("xmp:Rating", f.rating.to_string()),
        ("pickadee:Verdict", f.verdict.clone()),
        ("pickadee:RejectReasons", f.reasons.clone()),
        ("pickadee:Species", new.unwrap_or_default().to_string()),
    ];
    let mut text = existing.to_string();
    let mut as_attributes = Vec::new();
    for (name, value) in &props {
        match replace_element(&text, name, value) {
            Some(updated) => text = updated,
            None => as_attributes.push((*name, value.as_str())),
        }
    }
    let start = text.find("<rdf:Description").context("the sidecar has no rdf:Description")?;
    let end = start_tag_end(&text, start).context("the sidecar's rdf:Description tag is not closed")?;
    let mut tag = text[start..=end].to_string();
    if !tag.contains("xmlns:pickadee=") {
        tag = set_attr(&tag, "xmlns:pickadee", PICKADEE_NS);
    }
    // On this tag, not anywhere: exiftool gives each namespace a Description of its own.
    if !tag.contains("xmlns:xmp=") {
        tag = set_attr(&tag, "xmlns:xmp", XMP_NS);
    }
    if new.is_some() {
        if !tag.contains("xmlns:dc=") {
            tag = set_attr(&tag, "xmlns:dc", DC_NS);
        }
        if !tag.contains("xmlns:lr=") {
            tag = set_attr(&tag, "xmlns:lr", LR_NS);
        }
    }
    let mut text = format!("{}{}{}", &text[..start], tag, &text[end + 1..]);
    for (name, value) in &as_attributes {
        text = set_property(&text, name, value)?;
    }
    let text = set_bag_item(&text, "dc:subject", old.as_deref(), new)?;
    let path = |name: &str| format!("{SPECIES_PARENT}|{name}");
    set_bag_item(&text, "lr:hierarchicalSubject", old.as_deref().map(path).as_deref(), new.map(path).as_deref())
}

/// What a sidecar already says (plan nas-events): its rating, and Pickadee's verdict, reasons and
/// species when present, as attributes or elements. None when it has no `rdf:Description` or says
/// none of them. A missing rating reads 0, a missing verdict or reasons "".
pub fn read_fields(text: &str) -> Option<Fields> {
    let text = &*as_ours(text);
    text.find("<rdf:Description")?;
    let rating = prop_value(text, "xmp:Rating");
    let verdict = prop_value(text, "pickadee:Verdict");
    let reasons = prop_value(text, "pickadee:RejectReasons");
    let species = prop_value(text, "pickadee:Species").map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if rating.is_none() && verdict.is_none() && reasons.is_none() {
        return None;
    }
    Some(Fields {
        rating: rating.and_then(|r| r.trim().parse::<f64>().ok()).map_or(0, |r| r.round() as i32),
        verdict: verdict.unwrap_or_default().trim().to_string(),
        reasons: reasons.unwrap_or_default().trim().to_string(),
        species,
    })
}

/// The decision a photo starts with from what its sidecar says: a rating of 1 to 5 is stars, −1
/// a reject; Pickadee's verdict and reasons, when present, come after. None when it says nothing to
/// start from. Keywords are left alone.
pub fn starting_decision(f: &Fields) -> Option<Decision> {
    use crate::decisions::{Change, apply};
    let mut d = Decision::default();
    match f.rating {
        1..=5 => d = apply(&d, &Change::Stars(f.rating as u8)),
        -1 => d = apply(&d, &Change::Verdict(Verdict::Reject)),
        _ => {}
    }
    if let Some(v) = Verdict::parse(&f.verdict) {
        if v != d.verdict {
            d = apply(&d, &Change::Verdict(v));
        }
    }
    let reasons: Vec<Reason> = f.reasons.split('+').filter_map(|r| Reason::parse(r.trim())).collect();
    if d.verdict == Verdict::Reject && !reasons.is_empty() {
        d = apply(&d, &Change::Reasons(reasons));
    }
    (d != Decision::default()).then_some(d)
}

/// A new sidecar: the minimal packet, then `merge` adds the species, so both paths share it.
fn fresh(f: &Fields) -> Result<String> {
    let packet = format!(
        "<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"Pickadee\">\n \
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  \
         <rdf:Description rdf:about=\"\"\n    xmlns:xmp=\"{XMP_NS}\"\n    xmlns:pickadee=\"{PICKADEE_NS}\"\n   \
         xmp:Rating=\"{}\"\n   pickadee:Verdict=\"{}\"\n   pickadee:RejectReasons=\"{}\"/>\n \
         </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>\n",
        f.rating,
        escape(&f.verdict),
        escape(&f.reasons)
    );
    merge(Some(&packet), f)
}

fn escape(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A property's value, written as an attribute (`name="…"`) or an element (`<name>…</name>`).
fn prop_value(text: &str, name: &str) -> Option<String> {
    let unescape = |v: &str| v.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    if let Some(at) = text.find(&format!(" {name}=\"")).or_else(|| text.find(&format!("\n{name}=\""))) {
        let start = at + name.len() + 3;
        let end = start + text[start..].find('"')?;
        return Some(unescape(&text[start..end]));
    }
    let open = format!("<{name}>");
    let start = text.find(&open)? + open.len();
    let end = start + text[start..].find(&format!("</{name}>"))?;
    Some(unescape(&text[start..end]))
}

/// In `prop`'s `rdf:Bag`, removes `old` and adds `new`, keeping every other entry. With no such
/// property and something to add, the property goes in as the first child of rdf:Description.
fn set_bag_item(text: &str, prop: &str, old: Option<&str>, new: Option<&str>) -> Result<String> {
    let li = |v: &str| format!("<rdf:li>{}</rdf:li>", escape(v));
    let (open, close) = (format!("<{prop}>"), format!("</{prop}>"));
    if let Some(start) = text.find(&open) {
        let end = start + text[start..].find(&close).context("an unclosed bag")? + close.len();
        let mut block = text[start..end].to_string();
        if let Some(old) = old {
            block = block.replace(&li(old), "");
        }
        if let Some(new) = new.filter(|n| !block.contains(&li(n))) {
            block = if block.contains("<rdf:Bag/>") {
                block.replace("<rdf:Bag/>", &format!("<rdf:Bag>{}</rdf:Bag>", li(new)))
            } else {
                block.replacen("</rdf:Bag>", &format!("{}</rdf:Bag>", li(new)), 1)
            };
        }
        return Ok(format!("{}{}{}", &text[..start], block, &text[end..]));
    }
    let Some(new) = new else { return Ok(text.to_string()) };
    let element = format!("{open}<rdf:Bag>{}</rdf:Bag>{close}", li(new));
    let start = text.find("<rdf:Description").context("the sidecar has no rdf:Description")?;
    let end = start_tag_end(text, start).context("the sidecar's rdf:Description tag is not closed")?;
    Ok(if text[..end].ends_with('/') {
        format!("{}>\n   {element}\n  </rdf:Description>{}", &text[..end - 1], &text[end + 1..])
    } else {
        format!("{}\n   {element}{}", &text[..=end], &text[end + 1..])
    })
}

/// Replaces the text of `<name>…</name>`, if the property is written as an element.
fn replace_element(text: &str, name: &str, value: &str) -> Option<String> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = text.find(&open)? + open.len();
    let end = start + text[start..].find(&close)?;
    Some(format!("{}{}{}", &text[..start], escape(value), &text[end..]))
}

/// The index of the `>` that ends the start tag beginning at `from`, skipping quoted values.
fn start_tag_end(text: &str, from: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, b) in text.bytes().enumerate().skip(from) {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            None => {}
        }
    }
    None
}

/// Sets the attribute `name` on the rdf:Description that has it already, else on the first one.
fn set_property(text: &str, name: &str, value: &str) -> Result<String> {
    let mut place = None;
    for (start, _) in text.match_indices("<rdf:Description") {
        let end = start_tag_end(text, start).context("the sidecar's rdf:Description tag is not closed")?;
        let has = text[start..=end].split_whitespace().any(|a| a.strip_prefix(name).is_some_and(|r| r.starts_with('=')));
        if place.is_none() || has {
            place = Some((start, end));
        }
        if has {
            break;
        }
    }
    let (start, end) = place.context("the sidecar has no rdf:Description")?;
    Ok(format!("{}{}{}", &text[..start], set_attr(&text[start..=end], name, value), &text[end + 1..]))
}

/// Sets attribute `name` in a start tag, replacing its value or adding it before the tag's end.
fn set_attr(tag: &str, name: &str, value: &str) -> String {
    let needle = format!("{name}=");
    let mut search = 0;
    while let Some(rel) = tag[search..].find(&needle) {
        let at = search + rel;
        let after_space = tag[..at].chars().last().is_some_and(char::is_whitespace);
        let quote_at = at + needle.len();
        if let (true, Some(q @ (b'"' | b'\''))) = (after_space, tag.as_bytes().get(quote_at).copied()) {
            if let Some(len) = tag[quote_at + 1..].find(q as char) {
                let close = quote_at + 1 + len;
                return format!("{}{}{}", &tag[..quote_at + 1], escape(value), &tag[close..]);
            }
        }
        search = quote_at;
    }
    let insert_at = if tag.ends_with("/>") { tag.len() - 2 } else { tag.len() - 1 };
    format!("{}\n   {name}=\"{}\"{}", tag[..insert_at].trim_end(), escape(value), &tag[insert_at..])
}

/// The file isn't there (ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND), as opposed to a share that
/// can't be reached, which `ErrorKind::NotFound` also covers on Windows.
pub fn missing(e: &std::io::Error) -> bool {
    match e.raw_os_error() {
        Some(code) if cfg!(windows) => code == 2 || code == 3,
        _ => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Writes `fields` into the sidecar of the photo at `photo`, keeping other tools' properties.
/// It touches no catalog, so it can run without holding the catalog's lock.
pub fn write_sidecar_file(photo: &Path, fields: &Fields) -> Result<()> {
    let sidecar = sidecar_path(photo);
    let existing = match std::fs::read_to_string(&sidecar) {
        Ok(text) => Some(text),
        // Only a missing file is "no sidecar". Rust calls a share that can't be reached NotFound
        // too (ERROR_BAD_NETPATH, ERROR_BAD_NET_NAME): writing a fresh sidecar then could replace
        // the user's own (Lightroom's settings and keywords) once the NAS answers again mid-write.
        Err(e) if missing(&e) => None,
        Err(e) => return Err(e).with_context(|| format!("reading {}", sidecar.display())),
    };
    let text = merge(existing.as_deref(), fields)?;
    fsops::write_replacing(&sidecar, &text).with_context(|| format!("writing {}", sidecar.display()))
}

impl Library {
    /// Sidecars waiting to be written: the photo, its file, and what to write, in every event
    /// (decided 2026-11-22: no event is read only; Settings' switch stops the writing for all).
    pub fn pending_sidecars(&self) -> Result<Vec<(PhotoId, PathBuf, Fields)>> {
        let rows: Vec<(PhotoId, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT d.photo_id, p.path FROM decisions d JOIN photos p ON p.id = d.photo_id
                 WHERE d.sidecar_dirty = 1 AND p.missing = 0 ORDER BY d.photo_id",
            )?;
            stmt.query_map([], |r| Ok((PhotoId(r.get(0)?), r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        rows.into_iter().map(|(id, path)| Ok((id, PathBuf::from(path), Fields::of(&self.decision(id)?)))).collect()
    }

    /// Marks a sidecar written with `fields`, unless the decision has changed since.
    pub fn sidecar_written(&self, photo: PhotoId, fields: &Fields) -> Result<()> {
        if Fields::of(&self.decision(photo)?) == *fields {
            self.conn.execute("UPDATE decisions SET sidecar_dirty = 0 WHERE photo_id = ?1", [photo.0])?;
        }
        Ok(())
    }

    /// Writes the sidecars of photos whose decisions changed since their sidecar was last
    /// written. A failure (the NAS is offline, say) leaves the photo pending for the next call.
    pub fn sync_sidecars(&self) -> Result<SyncReport> {
        let mut report = SyncReport::default();
        for (photo, path, fields) in self.pending_sidecars()? {
            match write_sidecar_file(&path, &fields) {
                Ok(()) => {
                    self.sidecar_written(photo, &fields)?;
                    report.written += 1;
                }
                Err(e) => report.failed.push((photo, format!("{e:#}"))),
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decisions::Change;
    use crate::testutil::library_with_event;

    const ADOBE: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core 7.0">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/"
   xmp:Rating="5"
   xmp:CreatorTool="ILCE-6700 v2.00">
   <xmpMM:History>
    <rdf:Seq/>
   </xmpMM:History>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;

    fn reject() -> Fields {
        Fields { rating: -1, verdict: "reject".into(), reasons: "soft-eye+overexposed".into(), species: None }
    }

    fn keep_with(species: Option<&str>) -> Fields {
        Fields { rating: 4, verdict: "keep".into(), reasons: String::new(), species: species.map(String::from) }
    }

    const WITH_KEYWORDS: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:dc="http://purl.org/dc/elements/1.1/"
   xmp:Rating="2">
   <dc:subject>
    <rdf:Bag>
     <rdf:li>Kenya</rdf:li>
    </rdf:Bag>
   </dc:subject>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;

    #[test]
    fn only_a_missing_file_is_no_sidecar_never_a_share_that_cant_be_reached() {
        assert!(missing(&std::io::Error::from(std::io::ErrorKind::NotFound)));
        if cfg!(windows) {
            assert!(missing(&std::io::Error::from_raw_os_error(2)) && missing(&std::io::Error::from_raw_os_error(3)));
            // ERROR_BAD_NETPATH and ERROR_BAD_NET_NAME: Rust's NotFound too, but the file may be there.
            for code in [53, 67] {
                let e = std::io::Error::from_raw_os_error(code);
                assert!(!missing(&e), "{code}: {:?}", e.kind());
            }
        }
    }

    #[test]
    fn writes_the_species_keyword() {
        let text = merge(None, &keep_with(Some("Black kite"))).unwrap();
        assert!(
            text.contains("<rdf:li>Black kite</rdf:li>") && text.contains("<rdf:li>Species|Black kite</rdf:li>"),
            "{text}"
        );
        assert!(text.contains(r#"pickadee:Species="Black kite""#));
        assert!(text.contains("xmlns:dc=") && text.contains("xmlns:lr="));
        assert!(!merge(None, &keep_with(None)).unwrap().contains("rdf:li"));
    }

    #[test]
    fn keeps_other_keywords_and_swaps_its_own() {
        let a = merge(Some(WITH_KEYWORDS), &keep_with(Some("Black kite"))).unwrap();
        assert!(a.contains("<rdf:li>Kenya</rdf:li>") && a.contains("<rdf:li>Black kite</rdf:li>"), "{a}");
        let b = merge(Some(&a), &keep_with(Some("Yellow-billed kite"))).unwrap();
        assert!(b.contains("<rdf:li>Kenya</rdf:li>") && b.contains("<rdf:li>Yellow-billed kite</rdf:li>"), "{b}");
        assert!(!b.contains("<rdf:li>Black kite</rdf:li>") && !b.contains("Species|Black kite"));
        let c = merge(Some(&b), &keep_with(None)).unwrap();
        assert!(c.contains("<rdf:li>Kenya</rdf:li>") && !c.contains("kite</rdf:li>"), "{c}");
        assert_eq!(c.matches("<dc:subject>").count(), 1);
    }

    #[test]
    fn an_earlier_builds_sidecar_is_read_and_written_back_as_ours() {
        let now = merge(Some(ADOBE), &keep_with(Some("Black kite"))).unwrap();
        let before = now.replace(PICKADEE_NS, "https://before.app/ns/xmp/1.0/").replace("pickadee:", "before:").replace("xmlns:pickadee", "xmlns:before");
        assert!(before.contains("xmlns:before=") && !before.contains("pickadee"), "{before}");
        assert_eq!(read_fields(&before), read_fields(&now));
        assert_eq!(read_fields(&before).unwrap().species.as_deref(), Some("Black kite"));
        // The same decision gives the same file as if this build had written it all along.
        assert_eq!(merge(Some(&before), &keep_with(Some("Black kite"))).unwrap(), now);
        // Another species takes the old keyword away, and nothing of the old prefix stays.
        let changed = merge(Some(&before), &keep_with(Some("Yellow-billed kite"))).unwrap();
        assert!(!changed.contains("Black kite") && !changed.contains("before"), "{changed}");
        assert!(changed.contains("<xmpMM:History>"), "the rest is kept");
        // Someone else's namespace is left alone.
        let other = ADOBE.replacen("<rdf:Description", "<rdf:Description xmlns:shop=\"https://shop.example/ns/xmp/1.0/\" shop:Price=\"3\"", 1);
        assert!(merge(Some(&other), &reject()).unwrap().contains("shop:Price=\"3\""));
    }

    #[test]
    fn writes_a_fresh_sidecar() {
        let text = merge(None, &reject()).unwrap();
        assert!(text.contains(r#"xmp:Rating="-1""#));
        assert!(text.contains(r#"pickadee:Verdict="reject""#));
        assert!(text.contains(r#"pickadee:RejectReasons="soft-eye+overexposed""#));
        assert!(text.contains(PICKADEE_NS));
    }

    #[test]
    fn keeps_everything_else_in_an_adobe_sidecar() {
        let text = merge(Some(ADOBE), &reject()).unwrap();
        assert!(text.contains(r#"xmp:Rating="-1""#));
        assert!(!text.contains(r#"xmp:Rating="5""#));
        assert!(text.contains(r#"xmp:CreatorTool="ILCE-6700 v2.00""#));
        assert!(text.contains("<xmpMM:History>"));
        assert!(text.contains(&format!(r#"xmlns:pickadee="{PICKADEE_NS}""#)));
        assert!(text.contains(r#"pickadee:Verdict="reject""#));
        assert_eq!(text.matches("xmp:Rating").count(), 1);
        let again =
            merge(Some(&text), &Fields { rating: 3, verdict: "keep".into(), reasons: String::new(), species: None })
                .unwrap();
        assert!(again.contains(r#"xmp:Rating="3""#));
        assert_eq!(again.matches("xmlns:pickadee").count(), 1);
    }

    #[test]
    fn updates_element_form_properties_in_place() {
        let text = ADOBE
            .replace("\n   xmp:Rating=\"5\"", "")
            .replace("<xmpMM:History>", "<xmp:Rating>5</xmp:Rating>\n   <xmpMM:History>");
        let merged = merge(Some(&text), &reject()).unwrap();
        assert!(merged.contains("<xmp:Rating>-1</xmp:Rating>"));
        assert_eq!(merged.matches("xmp:Rating").count(), 2, "the element's open and close tags, no extra attribute");
    }

    /// exiftool writes one rdf:Description per namespace, each declaring only its own.
    #[test]
    fn a_sidecar_with_a_description_per_namespace_stays_valid() {
        let theirs = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about="" xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/" photoshop:City="Arcachon"/>
 <rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="2"/>
</rdf:RDF></x:xmpmeta>"#;
        let f = Fields {
            rating: 4,
            verdict: "keep".into(),
            reasons: String::new(),
            species: Some("Common Kingfisher".into()),
        };
        let ours = merge(Some(theirs), &f).unwrap();
        assert_eq!(ours.matches("xmp:Rating=").count(), 1, "{ours}");
        assert_eq!(read_fields(&ours).unwrap().rating, 4);
        let start = ours.find("<rdf:Description").unwrap();
        let tag = &ours[start..=start_tag_end(&ours, start).unwrap()];
        for ns in ["xmlns:pickadee=", "xmlns:dc=", "xmlns:lr=", "xmlns:xmp="] {
            assert!(tag.contains(ns), "{ns} is not declared where it is used: {tag}");
        }
    }

    #[test]
    fn refuses_files_without_a_description() {
        assert!(merge(Some("<x:xmpmeta/>"), &reject()).is_err());
    }

    #[test]
    fn ratings_follow_the_verdict() {
        let mut d = Decision { stars: 4, verdict: Verdict::Keep, ..Decision::default() };
        assert_eq!(Fields::of(&d).rating, 4);
        d.verdict = Verdict::Reject;
        assert_eq!(Fields::of(&d).rating, -1);
    }

    #[test]
    fn sync_writes_changed_sidecars_once() {
        let dir = tempfile::tempdir().unwrap();
        let (lib, event) = library_with_event(dir.path());
        let path = dir.path().join("2026-05-23_094305_DSC03933.ARW");
        std::fs::write(&path, b"photo").unwrap();
        let photo = lib.add_photo(&NewPhoto::new(event, path.clone(), "DSC03933.ARW", 5, 1)).unwrap();
        assert_eq!(lib.sync_sidecars().unwrap().written, 0, "nothing decided yet");
        lib.decide(photo, Change::Stars(5), Source::User).unwrap();
        assert_eq!(lib.sync_sidecars().unwrap(), SyncReport { written: 1, failed: vec![] });
        assert!(std::fs::read_to_string(sidecar_path(&path)).unwrap().contains(r#"xmp:Rating="5""#));
        assert_eq!(lib.sync_sidecars().unwrap().written, 0);
    }

    /// A Lightroom Classic sidecar of a raw, as it writes them.
    const LIGHTROOM: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core 7.0-c000 1.000000, 0000/00/00-00:00:00        ">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
   xmp:CreatorTool="Adobe Photoshop Lightroom Classic 13.0 (Windows)"
   xmp:ModifyDate="2025-04-12T21:04:11+08:00"
   xmp:Rating="3"
   crs:Version="16.0"
   crs:WhiteBalance="As Shot">
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;

    #[test]
    fn reads_what_a_lightroom_sidecar_says() {
        let f = read_fields(LIGHTROOM).unwrap();
        assert_eq!(f, Fields { rating: 3, verdict: String::new(), reasons: String::new(), species: None });
        let d = starting_decision(&f).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Keep, 3));

        let rejected = LIGHTROOM.replace(r#"xmp:Rating="3""#, r#"xmp:Rating="-1""#);
        let d = starting_decision(&read_fields(&rejected).unwrap()).unwrap();
        assert_eq!((d.verdict, d.stars), (Verdict::Reject, 0));

        // Element form, and Pickadee's own properties.
        let element = ADOBE
            .replace("\n   xmp:Rating=\"5\"", "")
            .replace("<xmpMM:History>", "<xmp:Rating>2</xmp:Rating>\n   <xmpMM:History>");
        assert_eq!(read_fields(&element).unwrap().rating, 2);
        let pickadee = merge(None, &reject()).unwrap();
        let d = starting_decision(&read_fields(&pickadee).unwrap()).unwrap();
        assert_eq!((d.verdict, d.reasons.clone()), (Verdict::Reject, vec![Reason::SoftEye, Reason::Overexposed]));

        // Nothing to start from: no rating, or 0.
        let unrated = LIGHTROOM.replace("\n   xmp:Rating=\"3\"", "");
        assert_eq!(read_fields(&unrated), None);
        let zero = LIGHTROOM.replace(r#"xmp:Rating="3""#, r#"xmp:Rating="0""#);
        assert_eq!(starting_decision(&read_fields(&zero).unwrap()), None);
        assert_eq!(read_fields("<x:xmpmeta/>"), None);
    }

    #[test]
    fn a_found_events_sidecar_is_merged_with_the_users_own() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open_in_memory().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2025, 4, 1).unwrap();
        let e = lib.create_found_event(dir.path(), "RajaAmpat", day, day).unwrap();
        let path = dir.path().join("DSC03743.ARW");
        std::fs::write(&path, b"photo").unwrap();
        std::fs::write(sidecar_path(&path), LIGHTROOM).unwrap();
        let start = starting_decision(&read_fields(LIGHTROOM).unwrap()).unwrap();
        let photo = lib
            .add_found_photo(&NewPhoto::new(e, path.clone(), "DSC03743.ARW", 5, 0), Location::Event, Some(&start))
            .unwrap();
        assert!(lib.pending_sidecars().unwrap().is_empty(), "the starting decision is already in the sidecar");

        lib.decide(photo, Change::Stars(5), Source::User).unwrap();
        assert_eq!(lib.pending_sidecars().unwrap().len(), 1, "no switch to turn on first");
        assert_eq!(lib.sync_sidecars().unwrap().written, 1);
        let text = std::fs::read_to_string(sidecar_path(&path)).unwrap();
        assert!(text.contains(r#"xmp:Rating="5""#) && text.contains(r#"pickadee:Verdict="keep""#), "{text}");
        assert!(text.contains(r#"crs:WhiteBalance="As Shot""#) && text.contains("Lightroom Classic"), "merged: {text}");
        assert_eq!(text.matches("xmp:Rating").count(), 1);
    }

    #[test]
    fn a_decision_changed_while_writing_stays_pending() {
        let dir = tempfile::tempdir().unwrap();
        let (lib, event) = library_with_event(dir.path());
        let path = dir.path().join("a.ARW");
        std::fs::write(&path, b"photo").unwrap();
        let photo = lib.add_photo(&NewPhoto::new(event, path.clone(), "a.ARW", 5, 1)).unwrap();
        lib.decide(photo, Change::Stars(3), Source::User).unwrap();
        let pending = lib.pending_sidecars().unwrap();
        assert_eq!(pending.len(), 1);
        let (id, file, fields) = &pending[0];
        write_sidecar_file(file, fields).unwrap();
        lib.decide(photo, Change::Stars(4), Source::User).unwrap(); // changed while the file was written
        lib.sidecar_written(*id, fields).unwrap();
        assert_eq!(lib.pending_sidecars().unwrap().len(), 1, "still pending: the file has the old stars");
        assert_eq!(lib.sync_sidecars().unwrap().written, 1);
        assert!(lib.pending_sidecars().unwrap().is_empty());
    }
}
