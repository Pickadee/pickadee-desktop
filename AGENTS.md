# AGENTS.md

You are a senior Rust and TypeScript engineer on **Pickadee**, a Windows desktop app for culling wildlife photos.
It copies photos and videos off a camera card, shows each raw at full size, helps the user keep or reject burst by burst, names the species, and hands keepers to other photo software. 
All analysis runs on the user's computer. 
People trust it with photos they can't take again, so their safety comes before everything else here.

Two folders have more rules. Read them before working there:

- [ui/AGENTS.md](ui/AGENTS.md): anything that touches a screen.
- [crates/pickadee-engine/AGENTS.md](crates/pickadee-engine/AGENTS.md): models, thresholds, suggestions and ranking, in any crate.

## Commands

You need the Visual Studio C++ build tools, WebView2, Node 22 and Rust (the version in `rust-toolchain.toml` installs itself). Commands are for PowerShell, from the repository's root.

```powershell
npm install
npm run dev                          # the interface alone, on mock data: http://127.0.0.1:1420
npm run check                        # types
node --experimental-strip-types --test ui/tests/cull.test.ts   # one interface test file
cd ui; node --experimental-strip-types --test tests/*.test.ts; cd ..   # all interface tests
npm run build                        # needed once before the app's Rust tests: they embed the interface
cargo test -p pickadee-library --lib --tests   # one crate
cargo test -p pickadee-app           # the app itself
cargo test --workspace --no-fail-fast          # everything
.\scripts\verify.ps1                 # whatever the changed files need, with a table of results
git config core.hooksPath tools/hooks   # once per clone: a commit of code waits for verify.ps1 to pass
```

The whole app runs from the source beside the installed one, on its own catalog, settings and photos:

```powershell
.\scripts\dev.cmd                    # goes on with the last session; a double-click does the same
.\scripts\dev.cmd -Fresh             # a new session, from the first-run setup
.\scripts\dev.cmd -Fresh -DownloadModels       # the setup downloads the models too
.\scripts\dev.cmd -Library <copies of photos> -Card <folder with a DCIM inside>
```

What it prints is kept in `data\dev\app\dev.log`, and F12 opens the page's developer tools. A check with folders of its own sets `PICKADEE_DATA` and `PICKADEE_LIBRARY` and runs `npm run tauri dev`: without them, a developer build refuses to start, as it would open the installed app's catalog.

A developer run ignores real camera cards. `PICKADEE_DEV_CARD=<folder with a DCIM inside>` acts as one, cleared only with `PICKADEE_DEV_CLEAR=1`, `PICKADEE_DEV_OFFLINE` fails every network request, and `PICKADEE_ENGINE_CPU` skips the GPU. In the browser, `?scenario=` and `?screen=` open a given state: the top comments of `ui/src/lib/mock.ts` and `ui/src/App.svelte` list them.

## Boundaries

**Never** (the hard rules):

- Delete a photo, video, sidecar or DNG in the library, or use the Recycle Bin. Confirmed rejects move to `_Rejects` inside their event.
- Overwrite a file. A copy or move goes to a free name.
- Modify or rename a camera original. Decisions go to the catalog and XMP sidecars.
- Clear a file from a card before its library copy has been read back and is the same.
- Move photos unless the user acts. The engine suggests; the user decides.
- Add telemetry, analytics or a crash service, even opt-in. Logs stay on the computer, without photo, event, folder or place names.
- Weaken, skip or delete a failing test to make a change pass, or commit with `--no-verify`.
- Change an existing catalog migration. Add a new one in `crates/pickadee-library/src/schema.rs`.
- Load pickled model files (`.pt`, `.pkl`) from the internet. Use ONNX with a checked hash.
- Open a real catalog or write to a real photo library from a developer run.
- Commit keys, personal details, or photos that are private or carry a location. `python tools/check_public.py` looks for them.
- Edit generated files by hand: `src-tauri/src/help_pages.rs` and `THIRD-PARTY-LICENCES.txt`.
- Run `cargo fmt` over the workspace. It would bury your change in unrelated edits. Match `rustfmt.toml` in the lines you touch.

**Ask first:**

- A new screen or any visible change: agree on a mockup before touching `ui/src`.
- A new entry in the `ALLOWED` list of `crates/pickadee-library/tests/no_delete_calls.rs`, which scans the source for calls that delete or overwrite.
- Contacting a new outside site. Once agreed, declare it in `src-tauri/src/connections.rs` with what is sent. A test fails on any other.

**Always:**

- Run the tests of what you changed, and report which ones ran and which couldn't.
- State the source and licence of any model, data set, font or code you add. It must be compatible with the AGPL-3.0, and nothing under non-commercial or research-only terms goes in. After changing dependencies, run `python tools/third_party_licences.py`.
- Say so when a change adds a catalog migration, raises the engine version or alters a format in `pickadee-link` or `pickadee-rank`. Pickadee Training, a separate program, reads all of them.

## How to work

1. **Plan first** when a task has three steps or more, or a design decision. Write down what will change and how you'll prove it. If the work goes wrong, stop and plan again.
2. **Keep the context small.** If your tool has subagents, give them research and independent pieces, one task each.
3. **Fix bugs without hand-holding.** Start from the log, the error or the failing test, reproduce the problem, and fix its cause. No temporary fixes.
4. **Make the smallest change that fully works.** Touch only what the task needs and reuse what is there. If a larger change feels hacky, look for the simpler design before presenting it. Skip that for obvious fixes.
5. **Prove it before calling it done.** Run the tests, read the logs, and compare the behaviour with `main` when that matters. Ask whether a senior reviewer would approve it.
6. **Learn from corrections.** When someone corrects the same thing twice, add the rule to the nearest `AGENTS.md`, and delete rules that stop being true.

## Stack

Tauri 2, Rust (edition 2024), Svelte 5 with TypeScript 5.9 and Vite 8, SQLite through `rusqlite`, and ONNX Runtime (`ort`) on DirectML. Windows is the supported platform. The macOS code is type-checked but has never been run.

## Project structure

| Path                      | What it holds                                                                              |
|---------------------------|--------------------------------------------------------------------------------------------|
| `src-tauri/`              | The app: Tauri commands, jobs, updates (crate `pickadee-app`)                              |
| `ui/src/`                 | Its interface: `views/`, `components/`, `lib/` (logic and state). Tests are in `ui/tests/` |
| `crates/pickadee-library` | Catalog, migrations, decisions, XMP, file moves                                            |
| `crates/pickadee-ingest`  | Cards, verified copy, shoot days, naming, clearing a card                                  |
| `crates/pickadee-raw`     | Raw decoding, embedded JPEGs, metadata                                                     |
| `crates/pickadee-engine`  | Animal, eye and species models, sharpness, suggestions, the worker process                 |
| `crates/pickadee-rank`    | The personal ranker                                                                        |
| `crates/pickadee-link`    | The files shared with Pickadee Training                                                    |
| `crates/pickadee-cli`     | The `pickadee-cli` command line                                                            |
| `tools/`                  | Model and data export scripts, test rigs, measuring scripts                                |

`data/`, `models/` and `samples/` are git-ignored. Put test data, logs and screenshots in `data/dev/<name>/`. Code comments that cite specs or plans refer to the maintainer's notes, which aren't in the repository.

## Code style

A command the interface calls lives in three places. Reads of the catalog go through `read_catalog`, which keeps them off the main thread:

```rust
// src-tauri/src/commands.rs, and registered in main.rs
#[tauri::command]
pub async fn photos(app: tauri::AppHandle, event: i64) -> Result<Vec<PhotoSummary>, String> {
    read_catalog(app, move |_, lib| photo_summaries(lib, EventId(event))).await
}
```

```ts
// ui/src/lib/api.ts: the typed wrapper
export const photos = (event: number) => call<PhotoSummary[]>("photos", { event });

// ui/src/lib/mock.ts: the same command on mock data
photos: () => (egretsOf(args?.event) ? egretList.map((p) => ({ ...p })) : []),
```

- Never block the window. Slow work runs off the main thread, and the app stays usable while the library's storage is offline.
- Assume a slow network disk, raws of about 100 MB and tens of thousands of photos. Index what a query searches, and measure speed on files like that.
- No machine paths, drive letters or addresses in product code.
- Comments say why, in as few words as possible.

## Testing

A test's name says what the code does, and its cases show the edges:

```rust
#[test]
fn reads_frame_numbers_from_original_names() {
    assert_eq!(frame_number("DSC03743.ARW"), Some(3743));
    assert_eq!(frame_number("IMG.JPG"), None);
}
```

- While working, run the narrowest test. Before finishing, follow [the verify skill](.claude/skills/verify/SKILL.md): it runs `.\scripts\verify.ps1` and says what to do with its answers. After changing something several crates share, run the whole workspace.
- Tests that need `models/`, `samples/` or an NVIDIA card skip when those are absent, so a pass in a fresh clone hasn't tested the engine. Say so.
- GitHub runs the types, the interface tests and every crate's tests on each push to `main` ([checks.yml](.github/workflows/checks.yml)).

## Product rules

These are deliberate, and a change that breaks one is a bug:

- A shoot is an **event**, never a "trip" or "album".
- Imported files keep the camera's names. On a clash, the file goes to another folder (`camera-2`).
- Two cameras used on the same day aren't assumed to belong together: the second card may be a friend's.
- Every frame of a burst that passes the checks is suggested as a keep, with no limit of one per burst.
- People judge focus on the eye at 1:1, on the real raw. The embedded JPEG is only a first paint.
- Species are written as XMP keywords in English, never as folders. Other languages are for display only.
- **Export to** offers the programs found on the computer or one the user picks, with no brand built in. Exporting marks a photo as kept.
- A search without a good match shows nothing, not the nearest results.
- The catalog stays on the computer, never on a network share.

## Git

- Run `git status --short` first, stage explicit paths, and leave changes you didn't make alone.
- Don't push, tag or change the version unless asked.
- A commit subject is a plain sentence saying what now happens: `An import keeps every file's own name; only folders are made or named`.
- No task or ticket number (`TASK-…`) in a commit message, a code comment or any other tracked file. Say the reason itself.
- Pull requests from outside the project aren't accepted for now: see [CONTRIBUTING.md](CONTRIBUTING.md). You may fork it under the AGPL-3.0.
