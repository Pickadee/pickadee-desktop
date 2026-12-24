//! `pickadee-cli dataset build|check` (spec 2026-12-19 public dataset): copies labelled raws
//! with their location, serial and owner fields blanked in place, and refuses a copy that still says
//! where or whose. Nothing is overwritten: a file is written once, after it passes its own check.

mod privacy;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use pickadee_engine::eval::{SpeciesLabel, read_species_labels};
use pickadee_engine::labels::{Label, parse_label};
use pickadee_library::Fields;
use pickadee_library::bursts::{Frame, frame_number, group};
use pickadee_library::xmp::merge;
use sha2::{Digest, Sha256};

const MANIFEST: &str = "manifest.csv";
const HEADER: &str = "file,sha256,bytes,tier,verdict,reasons,species_scientific,species_english,make,model,format,burst,source,licence";
const CARD: &str = "README.md";
const RAW_EXTENSIONS: &[&str] = &["arw", "nef", "cr2", "cr3", "raf", "orf", "rw2", "dng"];

#[derive(Default)]
pub struct Options<'a> {
    /// A folder of unlabelled CC0 raws from raw.pixls.us.
    pub formats: Option<&'a Path>,
    /// A list of file names, one per line, that make the small tier.
    pub small: Option<&'a Path>,
    pub species_labels: Option<&'a Path>,
}

/// Copies every labelled raw of `samples` (and every raw of the format folder) into `out`, which must
/// be new or empty. A file that can't be made safe is named and left out.
pub fn build(samples: &Path, out: &Path, options: &Options) -> Result<()> {
    if out.exists() {
        ensure!(fs::read_dir(out)?.next().is_none(), "{} is not empty; give a new folder", out.display());
    }
    fs::create_dir_all(out)?;
    let species: HashMap<String, SpeciesLabel> =
        options.species_labels.map(read_species_labels).transpose()?.unwrap_or_default();
    let small: HashSet<String> = match options.small {
        Some(list) => fs::read_to_string(list)?.lines().map(|l| l.trim().to_string()).collect(),
        None => HashSet::new(),
    };
    let mut inputs = Vec::new();
    for path in raws(samples)? {
        match parse_label(&name(&path)) {
            Some(label) => inputs.push((path, Some(label))),
            None => println!("left out, no label: {}", name(&path)),
        }
    }
    if let Some(formats) = options.formats {
        inputs.extend(raws(formats)?.into_iter().map(|p| (p, None)));
    }

    let mut rows: Vec<(Row, Frame)> = Vec::new();
    let mut left_out = 0;
    for (path, label) in &inputs {
        let file = name(path);
        match copy(path, out) {
            Ok((sha256, bytes, meta)) => {
                let taxon = species.get(&file).map(|s| s.taxon.clone()).unwrap_or_default();
                if let Some(label) = label {
                    write_new(&out.join(&file).with_extension("xmp"), sidecar(label, &taxon)?.as_bytes())?;
                }
                let frame = Frame {
                    number: label.as_ref().and_then(|l| frame_number(&l.original)),
                    captured_ms: meta.capture.map(|c| c.epoch_ms()),
                    focal_mm: meta.focal_mm,
                };
                let row = Row {
                    sha256,
                    bytes,
                    tier: if label.is_none() || small.contains(&file) { "small" } else { "full" },
                    verdict: label.as_ref().map(|l| l.verdict.clone()).unwrap_or_default(),
                    reasons: label.as_ref().map(|l| l.reasons.join("+")).unwrap_or_default(),
                    species: taxon,
                    make: meta.make.unwrap_or_default(),
                    model: meta.model.unwrap_or_default(),
                    format: path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default(),
                    labelled: label.is_some(),
                    file,
                };
                rows.push((row, frame));
            }
            Err(e) => {
                left_out += 1;
                println!("left out: {file}: {e:#}");
            }
        }
    }

    // Burst ids, grouped as the app groups them.
    rows.sort_by_key(|(r, f)| (!r.labelled, f.captured_ms, f.number));
    let frames: Vec<Frame> = rows.iter().map(|(_, f)| *f).collect();
    let mut burst = vec![String::new(); rows.len()];
    for (n, members) in group(&frames).into_iter().enumerate() {
        for i in members {
            burst[i] = format!("b{:03}", n + 1);
        }
    }
    let mut manifest = format!("{HEADER}\n");
    for ((r, _), burst) in rows.iter().zip(&burst) {
        let (source, licence) =
            if r.labelled { ("maintainer", "CC BY 4.0") } else { ("raw.pixls.us", "CC0") };
        let cells = [
            r.file.as_str(),
            &r.sha256,
            &r.bytes.to_string(),
            r.tier,
            &r.verdict,
            &r.reasons,
            &r.species,
            "",
            &r.make,
            &r.model,
            &r.format,
            if r.labelled { burst.as_str() } else { "" },
            source,
            licence,
        ];
        manifest += &(cells.map(|c| c.replace([',', '"', '\n', '\r'], " ")).join(",") + "\n");
    }
    write_new(&out.join(MANIFEST), manifest.as_bytes())?;
    println!("{} files copied to {}, {left_out} left out", rows.len(), out.display());
    Ok(())
}

struct Row {
    file: String,
    sha256: String,
    bytes: usize,
    tier: &'static str,
    verdict: String,
    reasons: String,
    species: String,
    make: String,
    model: String,
    format: String,
    labelled: bool,
}

/// Blanks one file in memory and writes it only when it passes the check.
fn copy(path: &Path, out: &Path) -> Result<(String, usize, pickadee_raw::Metadata)> {
    let original = fs::read(path)?;
    let found = privacy::scan(&original)?;
    let mut bytes = original.clone();
    found.blank(&mut bytes);
    let problems = file_problems(&original, &bytes)?;
    ensure!(problems.is_empty(), "{}", problems.join("; "));
    let meta = pickadee_raw::read_metadata(&bytes)?;
    write_new(&out.join(name(path)), &bytes)?;
    Ok((hash(&bytes), bytes.len(), meta))
}

/// What is wrong with `copy` as a safe copy of `original`, apart from leaked values.
fn file_problems(original: &[u8], copy: &[u8]) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    let found = privacy::scan(original)?;
    for f in privacy::scan(copy)?.not_blank(copy) {
        problems.push(format!("{} is not blank", f.what));
    }
    let mut expected = original.to_vec();
    found.blank(&mut expected);
    if copy.len() != original.len() {
        problems.push("the file size changed".into());
    } else if copy != expected {
        problems.push("bytes differ outside the private fields (image bytes changed)".into());
    }
    if let Ok(raw) = pickadee_raw::decode(original) {
        match pickadee_raw::decode(copy) {
            Ok(c) if c.data == raw.data => {}
            Ok(_) => problems.push("the sensor data decodes differently".into()),
            Err(e) => problems.push(format!("it no longer decodes: {e}")),
        }
        let size = |b: &[u8]| pickadee_raw::full_jpeg_in(b).ok().and_then(|jpeg| pickadee_raw::jpeg_size(&jpeg));
        if size(original) != size(copy) {
            problems.push("the embedded preview changed".into());
        }
    }
    problems.extend(leaks(copy, &found.needles));
    Ok(problems)
}

/// Which private values turn up anywhere in `bytes`.
fn leaks(bytes: &[u8], needles: &[(String, Vec<u8>)]) -> Vec<String> {
    // One pass over the file whatever the number of values: most positions fail on two bytes.
    let mut by_start: HashMap<[u8; 2], Vec<usize>> = HashMap::new();
    let mut seen = vec![false; 1 << 16];
    for (i, (_, n)) in needles.iter().enumerate() {
        by_start.entry([n[0], n[1]]).or_default().push(i);
        seen[usize::from(u16::from_le_bytes([n[0], n[1]]))] = true;
    }
    // A serial held as a number is four bytes: a set of large raws holds them by chance, so short
    // values are not looked for in the pixels.
    let pixels = privacy::image_data(bytes);
    let mut hits = BTreeMap::new();
    for (at, pair) in bytes.windows(2).enumerate() {
        if seen[usize::from(u16::from_le_bytes([pair[0], pair[1]]))] {
            for &i in &by_start[&[pair[0], pair[1]]] {
                let chance = needles[i].1.len() < 6 && pixels.iter().any(|r| r.contains(&at));
                if !chance && bytes[at..].starts_with(&needles[i].1) {
                    hits.entry(i).or_insert(at);
                }
            }
        }
    }
    hits.into_iter().map(|(i, at)| format!("{} left at byte {at}", needles[i].0)).collect()
}

/// Refuses the whole set, naming each file and reason.
pub fn check(out: &Path, originals: &Path, formats: Option<&Path>) -> Result<()> {
    let manifest = fs::read_to_string(out.join(MANIFEST)).context("reading manifest.csv")?;
    let mut lines = manifest.lines();
    ensure!(lines.next() == Some(HEADER), "manifest.csv has other columns than the build writes");
    let mut problems = Vec::new();
    let mut listed = HashSet::from([MANIFEST.to_string(), CARD.to_string()]);
    let mut needles = Vec::new();
    for line in lines {
        let cells: Vec<&str> = line.split(',').collect();
        ensure!(cells.len() == HEADER.split(',').count(), "manifest.csv: a row has the wrong number of columns");
        let (file, sha256, verdict, reasons, taxon) = (cells[0], cells[1], cells[4], cells[5], cells[6]);
        ensure!(!file.contains(['/', '\\']) && !file.contains(".."), "manifest.csv: {file} is not a plain file name");
        listed.insert(file.to_string());
        let folder = match formats {
            Some(formats) if verdict.is_empty() => formats,
            _ => originals,
        };
        let pair = fs::read(folder.join(file)).and_then(|o| Ok((o, fs::read(out.join(file))?)));
        let (original, copy) = match pair {
            Ok(pair) => pair,
            Err(e) => {
                problems.push(format!("{file}: {e}"));
                continue;
            }
        };
        if hash(&copy) != sha256 {
            problems.push(format!("{file}: its sha256 is not the manifest's"));
        }
        match file_problems(&original, &copy).and_then(|p| Ok((p, privacy::scan(&original)?.needles))) {
            Ok((found, n)) => {
                problems.extend(found.into_iter().map(|p| format!("{file}: {p}")));
                needles.extend(n);
            }
            Err(e) => problems.push(format!("{file}: {e:#}")),
        }
        if !verdict.is_empty() {
            let xmp = Path::new(file).with_extension("xmp").to_string_lossy().into_owned();
            let reasons: Vec<String> = reasons.split('+').filter(|r| !r.is_empty()).map(String::from).collect();
            let label = Label { verdict: verdict.into(), reasons, original: file.into() };
            if parse_label(file).is_none_or(|l| l.verdict != label.verdict || l.reasons != label.reasons) {
                problems.push(format!("{file}: the manifest's verdict is not the file name's"));
            }
            match fs::read(out.join(&xmp)) {
                Ok(text) if text == sidecar(&label, taxon)?.as_bytes() => {}
                Ok(_) => problems.push(format!("{xmp}: holds more or other than the label (an extra element?)")),
                Err(e) => problems.push(format!("{xmp}: {e}")),
            }
            listed.insert(xmp);
        }
    }
    // A serial from one photo must not be in any other file either, the text files included.
    needles.sort();
    needles.dedup();
    for entry in fs::read_dir(out)? {
        let path = entry?.path();
        let file = name(&path);
        if !listed.contains(&file) || !path.is_file() {
            problems.push(format!("{file}: not in manifest.csv"));
            if !path.is_file() {
                continue;
            }
        }
        problems.extend(leaks(&fs::read(&path)?, &needles).into_iter().map(|p| format!("{file}: {p}")));
    }
    match exiftool(out) {
        Some(found) => problems.extend(found?),
        None => println!("exiftool is not installed: no second opinion"),
    }
    problems.sort();
    problems.dedup();
    if !problems.is_empty() {
        bail!("the set is refused:\n  {}", problems.join("\n  "));
    }
    println!("{}: passed", out.display());
    Ok(())
}

/// What exiftool, which shares no code with ours, reports as GPS or serial; None without it.
fn exiftool(out: &Path) -> Option<Result<Vec<String>>> {
    let run = Command::new("exiftool")
        .args(["-r", "-n", "-a", "-ee", "-s", "-p", "$Directory/$FileName\t$GPSLatitude$GPSLongitude", "-f"])
        .arg(out)
        .output();
    let gps = match run {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => return Some(Err(e.into())),
        Ok(o) => o,
    };
    let mut problems: Vec<String> = String::from_utf8_lossy(&gps.stdout)
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .filter(|(_, v)| v.bytes().any(|b| matches!(b, b'1'..=b'9')))
        .map(|(file, _)| format!("{file}: exiftool finds a coordinate"))
        .collect();
    let serials = Command::new("exiftool").args(["-r", "-a", "-G1", "-s", "-ee", "-*Serial*", "-OwnerName", "-Artist"]).arg(out).output();
    match serials {
        Err(e) => return Some(Err(e.into())),
        Ok(o) => problems.extend(
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| l.starts_with('['))
                .filter(|l| l.split_once(':').is_some_and(|(_, v)| v.bytes().any(|b| b.is_ascii_alphanumeric() && b != b'0')))
                .map(|l| format!("exiftool: {l}")),
        ),
    }
    Some(Ok(problems))
}

/// The sidecar written again from the label: nothing else can be in it.
fn sidecar(label: &Label, species: &str) -> Result<String> {
    let rating = match label.verdict.as_str() {
        "reject" => -1,
        "best" => 4,
        _ => 0,
    };
    let verdict = if label.is_keeper() { "keep" } else { "reject" };
    merge(None, &Fields {
        rating,
        verdict: verdict.into(),
        reasons: label.reasons.join("+"),
        species: (!species.is_empty()).then(|| species.to_string()),
    })
}

/// The raw files directly in `folder`, by name.
fn raws(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(folder).with_context(|| format!("reading {}", folder.display()))? {
        let path = entry?.path();
        let raw = path.extension().is_some_and(|e| RAW_EXTENSIONS.iter().any(|r| e.eq_ignore_ascii_case(r)));
        if raw && path.is_file() {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Never over a file that is there (hard rule 2).
fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("{} is already there", path.display()))?;
    file.write_all(bytes).with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests;
