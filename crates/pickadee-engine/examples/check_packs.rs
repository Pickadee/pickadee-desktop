//! Checks the life list's packs (`species_packs.json`) against the species model's taxa and the
//! country lists, by the app's own rules: `cargo run -p pickadee-engine --example check_packs`
//! (`-- <models\\species> [codes]` for other lists or countries). Run it again after either changes.
//! It fails (exit 1) when a bird or mammal family is in no pack or in two, then prints how many of each
//! country's species are regular.

use std::path::PathBuf;

use pickadee_engine::lifelist::{Dex, Group, LifeList};
use pickadee_engine::region::Regions;
use pickadee_engine::species_packs;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().map_or_else(|| PathBuf::from("models").join("species"), PathBuf::from);
    let mut codes: Vec<String> = args.collect();
    if codes.is_empty() {
        codes = ["FR", "ES", "CN", "HK", "JP", "TZ", "ID", "MV", "SC"].map(String::from).to_vec();
    }
    let regions = Regions::load(&dir)?;
    let problems = species_packs::problems(species_packs::builtin(), regions.taxa());
    if !problems.is_empty() {
        eprintln!("{}", problems.join("\n"));
        std::process::exit(1);
    }
    let dex = Dex::new(&regions);
    println!("{} packs written, {} with the one-family ones", species_packs::builtin().len(), dex.packs.len());
    let lost = dex.entries.iter().filter(|e| e.number.is_some() && e.pack.is_none()).count();
    println!("{lost} listed species in no pack (no family)");
    for e in dex.entries.iter().filter(|e| e.number.is_some()) {
        if e.pack.is_some_and(|p| dex.packs[p].id.starts_with("extinct-")) {
            println!("listed, but in an extinct pack: {} ({})", e.name, e.family);
        }
    }
    println!("\nRegular of listed, and the fewest observations of a regular one:");
    let share = |all: usize, regular: usize, from: Option<u64>| {
        format!("{regular} of {all}{}", from.map_or(String::new(), |n| format!(" (from {n})")))
    };
    for g in [Group::Birds, Group::Mammals, Group::Reptiles, Group::Amphibians, Group::Dragonflies] {
        let all: Vec<_> = dex.entries.iter().filter(|e| e.group == g && e.number.is_some()).collect();
        println!("{g:?}: world {}", share(all.len(), all.iter().filter(|e| e.regular).count(), None));
        for c in codes.iter().filter_map(|c| dex.country(c)) {
            let of: Vec<_> = c.entries.iter().filter(|(e, _)| dex.entries[*e].group == g).collect();
            let regular: Vec<u64> = of.iter().filter(|(e, _)| c.regular(*e)).map(|x| x.1).collect();
            println!("  {}: {}", c.name, share(of.len(), regular.len(), regular.iter().min().copied()));
        }
    }
    let list = LifeList::new(&dex, None, vec![], vec![]);
    for scope in codes.iter().map(String::as_str).chain(["world"]) {
        let packs = list.packs(scope);
        let written = |g: Group| packs.iter().filter(|p| p.group == g).count();
        println!("\n{scope}: {} packs ({} birds, {} mammals)", packs.len(), written(Group::Birds), written(Group::Mammals));
        for p in packs.iter().filter(|p| matches!(p.group, Group::Birds | Group::Mammals)) {
            println!("  {}: {} regular of {}", p.title, p.regular, p.regular + p.rare);
        }
    }
    Ok(())
}
