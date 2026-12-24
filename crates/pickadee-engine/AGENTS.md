# Engine rules for agents

For models, thresholds, suggestions and ranking, in this crate or another. The rules in the root
[AGENTS.md](../../AGENTS.md) hold here too.

- The engine must fit a 4 GB GPU, one GPU job at a time.
- A change to thresholds, models or ranking needs `pickadee-cli eval` numbers (crate `pickadee-cli`) from before and after. A keeper wrongly suggested as a reject is the worst error.
- The engine's model tests (`analyse`, `detect`) are the slowest part of the workspace run. `Cargo.toml` optimises
  the raw decoder and the engine in developer builds for them: keep it.
- `ENGINE` in `src/lib.rs` is the engine version. Raise it when a result changes meaning: every photo is then analysed
  again, and the installed Pickadee Training stops being asked (root file, Checks).
- What was tried and measured is in `docs/superpowers/engine/` (maintainer's PC only). Look there before testing an idea.
