//! `pickadee-cli import <card> --library <folder> --catalog <file> [--event <day>[..<day>]=<name>]… [--dry-run]`
//! Imports a card without the app, for testing with real cards. `--dry-run` only lists the plan.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, bail};
use chrono::NaiveDate;
use pickadee_ingest::clips::scan_clips;
use pickadee_ingest::copy::FsIo;
use pickadee_ingest::days::shoot_day;
use pickadee_ingest::device::card_device;
use pickadee_ingest::import::{CardContents, EventChoice, run_card_import};
use pickadee_ingest::scan::scan_card;
use pickadee_library::Library;

pub fn run(card: &str, args: &[&str]) -> Result<()> {
    let library = value(args, "--library")?.context("--library <folder> is required")?;
    let catalog = value(args, "--catalog")?.context("--catalog <file> is required")?;
    let choices =
        args.windows(2).filter(|w| w[0] == "--event").map(|w| parse_event(w[1])).collect::<Result<Vec<_>>>()?;
    let dry_run = args.contains(&"--dry-run");

    let scanned = scan_card(Path::new(card))?;
    let mut per_day: std::collections::BTreeMap<NaiveDate, usize> = Default::default();
    for p in &scanned {
        *per_day.entry(shoot_day(p.local)).or_default() += 1;
    }
    println!("{} photos on {card}", scanned.len());
    for (day, n) in &per_day {
        let to = choices.iter().find(|c| c.days.contains(day)).map_or("(one-day event, no name)", |c| c.name.as_str());
        println!("  {day}: {n} photos -> {to}");
    }
    let card_contents =
        CardContents { photos: scanned, clips: scan_clips(Path::new(card))?, device: card_device(Path::new(card)) };
    println!("{} clips on {card}", card_contents.clips.len());
    if dry_run {
        return Ok(());
    }
    let lib = std::sync::Mutex::new(Library::open(Path::new(catalog))?);
    // Progress also comes while a file copies: one line per file, and one per clip.
    let mut shown = (0, 0);
    let report = run_card_import(
        &lib,
        Path::new(library),
        &card_contents,
        &choices,
        &FsIo,
        &mut |p| {
            if (p.file, p.video) != shown {
                shown = (p.file, p.video);
                if p.video == 0 {
                    println!("  [{}/{}] {}", p.file, p.files, p.current);
                } else {
                    println!("  [video {}/{}] {}", p.video, p.videos, p.current);
                }
            }
        },
        &mut |_, _| {},
        &AtomicBool::new(false),
    )?;
    println!("imported {}, already there {}, failed {}", report.imported, report.skipped, report.failed.len());
    println!("videos imported {}, already there {}", report.videos_imported, report.videos_skipped);
    for (path, why) in &report.failed {
        println!("  failed: {} ({why})", path.display());
    }
    if let Some(why) = &report.stopped {
        println!("stopped early: {why}");
    }
    for path in &report.time_from_file {
        println!("  time from the file, no EXIF: {}", path.display());
    }
    Ok(())
}

fn value<'a>(args: &[&'a str], name: &str) -> Result<Option<&'a str>> {
    match args.iter().position(|a| *a == name) {
        None => Ok(None),
        Some(i) => Ok(Some(args.get(i + 1).with_context(|| format!("{name} needs a value"))?)),
    }
}

/// `2026-05-23..2026-05-25=Mangrove egrets` or `2026-05-23=Night`.
fn parse_event(text: &str) -> Result<EventChoice> {
    let (range, name) = text.split_once('=').context("--event needs <day>[..<day>]=<name>")?;
    let (first, last) = range.split_once("..").unwrap_or((range, range));
    let first = NaiveDate::parse_from_str(first, "%Y-%m-%d").with_context(|| format!("bad day {first}"))?;
    let last = NaiveDate::parse_from_str(last, "%Y-%m-%d").with_context(|| format!("bad day {last}"))?;
    if last < first {
        bail!("{range}: the last day is before the first");
    }
    let days = first.iter_days().take_while(|d| *d <= last).collect();
    Ok(EventChoice { days, name: name.trim().to_string(), join: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_event_choices() {
        let c = parse_event("2026-05-23..2026-05-25=Mangrove egrets").unwrap();
        assert_eq!(c.name, "Mangrove egrets");
        assert_eq!(c.days.len(), 3);
        assert_eq!(c.days[0].to_string(), "2026-05-23");
        let single = parse_event("2026-05-23=Night").unwrap();
        assert_eq!((single.days.len(), single.name.as_str()), (1, "Night"));
        assert!(parse_event("2026-05-23").is_err());
        assert!(parse_event("2026-05-25..2026-05-23=x").is_err());
    }
}
