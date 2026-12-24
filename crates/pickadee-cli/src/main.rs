//! `pickadee-cli`: command-line tools for Pickadee.

mod bench;
mod dataset;
mod engine;
mod eval;
mod import;
mod region;
mod stats;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

const USAGE: &str = "usage:\n  pickadee-cli bench raw <folder> [--limit N] [--threads N]\n  pickadee-cli import <card> --library <folder> --catalog <file> [--event <day>[..<day>]=<name>]... [--dry-run]\n  pickadee-cli eval <samples folder> [--threads N] [--detector NAME] [--calibrate] [--species-labels PATH]\n  pickadee engine probe\n  pickadee-cli engine-worker\n  pickadee-cli region --names <file>\n  pickadee-cli dataset build <samples> <out> [--formats DIR] [--small LIST] [--species-labels PATH]\n  pickadee-cli dataset check <out> --originals <samples> [--formats DIR]";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["bench", "raw", folder, rest @ ..] => {
            let limit = flag(rest, "--limit")?.unwrap_or(20);
            let threads = flag(rest, "--threads")?.unwrap_or(4);
            bench::raw(&PathBuf::from(folder), limit, threads)
        }
        ["import", card, rest @ ..] => import::run(card, rest),
        ["eval", folder, rest @ ..] => eval::run(
            folder,
            flag(rest, "--threads")?.unwrap_or(4),
            text_flag(rest, "--detector"),
            rest.contains(&"--calibrate"),
            text_flag(rest, "--species-labels"),
        ),
        ["dataset", "build", samples, out, rest @ ..] => {
            let labels = text_flag(rest, "--species-labels").or(Some(eval::SPECIES_LABELS).filter(|p| Path::new(p).is_file()));
            dataset::build(Path::new(samples), Path::new(out), &dataset::Options {
                formats: text_flag(rest, "--formats").map(Path::new),
                small: text_flag(rest, "--small").map(Path::new),
                species_labels: labels.map(Path::new),
            })
        }
        ["dataset", "check", out, rest @ ..] => {
            let originals = text_flag(rest, "--originals").context("dataset check needs --originals <samples>")?;
            dataset::check(Path::new(out), Path::new(originals), text_flag(rest, "--formats").map(Path::new))
        }
        ["engine", "probe"] => engine::probe(),
        ["engine-worker"] => engine::worker(),
        ["region", "--names", file] => region::run(&PathBuf::from(file)),
        _ => bail!(USAGE),
    }
}

/// The number after `name` in `args`, if `name` is there.
fn flag(args: &[&str], name: &str) -> Result<Option<usize>> {
    let Some(i) = args.iter().position(|a| *a == name) else { return Ok(None) };
    let value = args.get(i + 1).with_context(|| format!("{name} needs a number"))?;
    Ok(Some(value.parse().with_context(|| format!("{name} {value} is not a number"))?))
}

/// The text after `name` in `args`, if `name` is there.
fn text_flag<'a>(args: &[&'a str], name: &str) -> Option<&'a str> {
    args.iter().position(|a| *a == name).and_then(|i| args.get(i + 1).copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_number_flags() {
        assert_eq!(flag(&["--limit", "5"], "--limit").unwrap(), Some(5));
        assert_eq!(flag(&["--threads", "2"], "--limit").unwrap(), None);
        assert!(flag(&["--limit"], "--limit").is_err());
        assert!(flag(&["--limit", "x"], "--limit").is_err());
    }
}
