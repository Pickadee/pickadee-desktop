# AGENTS.md

Instructions for coding agents working in this repository, and useful to human contributors too. Keep it short: link to the detailed docs instead of copying them, and fix a line here when it stops being true.

## What this is

**Pickadee** is a Windows desktop app for culling wildlife photos, mostly birds. It copies photos and videos off a camera card, shows each raw at full size, helps the user keep or reject burst by burst, names the species, and hands keepers to other photo software. All analysis runs on the user's PC. **Pickadee Training** is a separate program, in a private repository of its own (`pickadee-training`), that learns from the user's decisions and writes the model Pickadee follows.

Stack: Tauri 2, Rust (edition 2024), Svelte 5 with TypeScript and Vite, SQLite, ONNX Runtime on DirectML. Windows is the supported platform. The macOS code is type-checked but has never been run.

## Hard rules

These protect people's photos. Never weaken one, or the test behind it, to make a change pass. Some paths below (`docs/`, `backlog/`, `data/`, `models/`) are only on the maintainer's PC: in a clone without them, skip what needs them.

1. **Never delete a photo, video, sidecar or DNG in the library,** and never use the Recycle Bin. Confirmed rejects move to `_Rejects` inside their event. `crates/pickadee-library/tests/no_delete_calls.rs` scans the source for calls that delete or overwrite. A new entry in its `ALLOWED` list needs the maintainer's agreement.
2. **Never overwrite.** A copy or move goes to a free name.
3. **Never modify or rename a camera original.** Decisions go to the catalog and XMP sidecars. An import creates and names folders only.
4. **A card is read-only until its import is checked.** Only files whose library copy reads back the same may be cleared from it.
5. **Photos move only when the user acts.** The engine suggests; the user decides.
6. **No telemetry, analytics or crash service,** not even opt-in. Performance and error logs stay on the PC, without photo, event, folder or place names.
7. **Every outside site is declared** in `src-tauri/src/connections.rs`, with what is sent. A test fails on any other, and Settings shows the list to users.

## Setup

You need Rust (version pinned in `rust-toolchain.toml`), the Visual Studio C++ build tools, Node 22 and WebView2.

```powershell
. .\scripts\env.ps1     # only if this checkout has a toolchains\ folder; once per terminal
npm install
```

`scripts/env.ps1` points Rust and npm at `toolchains\` beside it. Without that folder it does nothing, and your normal rustup install is used. In a Git worktree, dot-source the main checkout's copy, or a second toolchain gets downloaded. Never point a worktree's `CARGO_TARGET_DIR` at another checkout's `target\`: Cargo tells their crates apart by file dates only, and quietly links the other one's code.

### Run the UI alone (fastest, no Rust needed)

```powershell
npm run dev             # http://127.0.0.1:1420, on mock data
```

Outside the app, `ui/src/lib/api.ts` sends every call to `mock.ts`. `?scenario=` and `?screen=` open a given state; the top comments of `ui/src/lib/mock.ts` and `ui/src/App.svelte` list them.

### Run the app

A developer run refuses to start on the installed app's data, so give it its own folders:

```powershell
$env:PICKADEE_DATA = "$PWD\data\dev\my-check\data"
$env:PICKADEE_LIBRARY = "$PWD\data\dev\my-check\library"
npm run tauri dev
```

Other switches: `PICKADEE_DEV_CARD=<folder with a DCIM inside>` acts as a card, `PICKADEE_DEV_OFFLINE` fails every network request, and `PICKADEE_ENGINE_CPU` skips the GPU. Never open a real catalog or write to a real photo library from a developer run.

## Checks

Before calling a change done, run `.\scripts\verify.ps1` and paste its table. It runs what the changed files need:
the changed crates' tests and the app's for Rust; the type check, the UI tests and the screen sweep for the UI
(about 3 minutes for both). `-Full` runs every crate without stopping at a failure: before a release.

While working, run the narrowest check:

```powershell
npm run check                                                            # types (~20 s)
node --experimental-strip-types --test ui/tests/cull.test.ts             # one UI test file
cd ui; node --experimental-strip-types --test tests/*.test.ts; cd ..     # all UI tests (~4 s)
cargo test -p pickadee-library --lib --tests                             # the crate you changed
cargo test -p pickadee-app                                               # the app; whenever Rust changed
cargo test --workspace --no-fail-fast                                    # every crate; before a release (~1.5 min once built)
```

- Pickadee Training builds five of these crates (`link`, `rank`, `engine`, `library`, `raw`) straight from this folder,
  when `pickadee-training` sits beside it: a change here is in its next build. `verify.ps1` then runs its tests too
  when one of the five changed. A change that needs both is two commits, this repository's first.
- **No Training code here:** this repository is public and Training's isn't. How models are learned, the eye marks and
  their measurements stay there. Here, a model is only loaded and used.
- A new catalog migration, engine version or ranker format stops the installed Training from being asked, until
  a Training built with it is installed (`to_ask` in `src-tauri/src/training.rs`). Release both then, and say so.
- `--lib --tests` skips building the example rigs. Every crate depends on others, so a change to one can break a
  crate you didn't touch: run the workspace before a release, and after changing a shared constant such as the
  engine version.

- **A feature added, changed or removed is not done until its docs are.** Every time, unasked: update the help pages, which
  live in the website's folder, `pickadee-web/help/`, beside this one (add, correct or delete them, with `sections.json`).
  Then run `npm run docs` there: it stops on a missing page or a broken link, and writes the site's `content/` and the copy
  the MCP server answers from, `src-tauri/src/help_pages.rs`, which goes in the same commit as the code. Never edit either
  by hand. Search the site's own text (`app/(site)/page.tsx`) for the
  feature too: it names only what is in the released version. If no page needs a change, say so in the report.
- **A visible change has checks of its own:** see [ui/AGENTS.md](ui/AGENTS.md#checking-a-visible-change).
- **Don't run `cargo fmt` over the workspace.** The code isn't fully rustfmt-clean, so it would bury your change in unrelated edits. Match `rustfmt.toml` (120 columns) in the lines you touch.
- Tests that need `models\` or `samples\` skip when those are absent. Both are git-ignored, so a passing run in a fresh clone hasn't tested the engine. Say so.
- **Models, thresholds or ranking:** read [crates/pickadee-engine/AGENTS.md](crates/pickadee-engine/AGENTS.md) first, in whichever crate the change is.
- `.github/workflows/checks.yml` runs the types, the UI tests and every crate's tests on GitHub at each push, without models or photos. Report what you ran and what you couldn't.

## Where things are

| Path | What it holds |
|---|---|
| `src-tauri/` | The app: Tauri commands, jobs, updates (crate `pickadee-app`) |
| `ui/src/` | Its interface: `views/`, `components/`, `lib/` (logic and state); tests in `ui/tests/` |
| `crates/pickadee-link` | The files shared with Pickadee Training: where each program is, the names, the writing |
| `crates/pickadee-library` | Catalog, migrations (`schema.rs`), decisions, XMP, file moves |
| `crates/pickadee-ingest` | Cards, verified copy, shoot days, naming, clearing a card |
| `crates/pickadee-raw` | Raw decoding, embedded JPEGs, metadata |
| `crates/pickadee-engine` | Animal, eye and species models, sharpness, suggestions, the worker process |
| `crates/pickadee-rank`, `pickadee-cli` | Personal ranker, the `pickadee-cli` command line |
| `tools/` | Model and data export scripts, test rigs, measuring scripts |
| `docs/superpowers/` | `specs/` (why), `plans/` (how), and one record per finished feature with its measurements. Its `README.md` says which are current: read it first |
| `docs/design/` | Local copies of the design canvas and design system |
| `backlog/` | Tasks, managed by the `backlog` command (git-ignored) |

Git-ignored: `docs/` (for now) and `backlog/`, which exist only in the maintainer's main checkout, so a worktree reads them there; also `data/`, `released/`, `models/`, `samples/*`, `toolchains/`, `target/`. Put test data, logs and screenshots in `data\dev\<name>\`.

## Code conventions

- A new or changed Tauri command goes in three places: the Rust handler (registered in `src-tauri/src/main.rs`), its typed wrapper in `ui/src/lib/api.ts`, and `ui/src/lib/mock.ts`.
- An action in Cull is a command: see [Commands](ui/AGENTS.md#commands).
- Never change an existing catalog migration. Add a new one in `schema.rs`, and index what it queries: real catalogs hold tens of thousands of photos.
- Never block the window. Slow work runs off the main thread, and the app must stay usable while the library's storage is offline.
- Assume the library is on a slow network disk and raws reach about 100 MB. Measure speed on files like that, not on a local SSD.
- No hard-coded machine paths, drive letters or addresses in product code.
- Never load pickled model files (`.pt`, `.pkl`) from the internet. Use ONNX with a checked hash.
- Comments say why, and name the task or spec section when there is one.

## Interface rules

**Read [ui/AGENTS.md](ui/AGENTS.md) before drawing or changing a screen,** on the design canvas too. It holds the interface
rules, how designs are proposed, how an action becomes a command, and how a visible change is checked. First of all: a new
screen or a visible change is agreed as a mockup before `ui/src` changes.

## Decisions already made

Several replaced an earlier choice, and older specs, plans and comments may still describe that one. Don't bring it back without asking.

| Topic | Decision |
|---|---|
| Vocabulary | "Event", never "trip" or "album" |
| File names | Imported photos and videos keep the camera's name. A clash goes to another folder (`camera-2`). Older imports with a date prefix stay as they are |
| Different cameras, same day | Not assumed to belong together: the second card may be a friend's |
| Import order | 5-star photos first, down to 1, then those without stars; copying and checking overlap |
| Bursts | Every frame that passes the checks is suggested as a keep. There is no limit of one keeper per burst |
| Raw view | The real raw at full size; the embedded JPEG is only a first paint. People judge focus on the eye at 1:1 |
| Export | One generic **Export to**: programs found on the PC, or one the user picks. No queue folders. Exporting marks a photo as kept |
| Species | Written as XMP keywords in English, never as folders. Other languages are for display only |
| Search | No good match shows nothing, not the nearest results |
| Life list | A reference of species seen, with no culling marks on it |
| Cameras in MTP or PTP mode | Detected and explained, not read |
| Catalog | SQLite on the PC, never on a network share. A separate search engine was considered and set aside |
| Training | Lives in Pickadee Training, a separate program people may install, with its own version and installer. Its code is in a private repository since 2026-12-24, because this one is public |
| Planning a day | Removed, with the tides, the weather, the map and "likely here" |

## Tasks

Work is tracked with [Backlog.md](https://backlog.md) in `backlog/`, on the maintainer's PC only: never commit it, and run `backlog` from the main checkout, not a worktree. `TASK-` numbers in code and commits refer to it. Start with `backlog instructions overview`, and search before creating a task. Change tasks only through the `backlog` command, never by editing the files. Statuses are Idea, Refined (scope agreed), In Progress and Done. Mark a task Done only when the work is on `main` and its criteria are proven; leave unproven ones unchecked and say so.

## Git and releases

- Run `git status --short` first: other sessions may be working in the same checkout. Stage explicit paths, never `git add -A`, and leave changes you didn't make alone.
- Commit finished work without being asked (see below); tag only when asked. Never push: the maintainer does, or asks for that one push.
- A commit subject is a plain sentence saying what now happens, with the task: `An import keeps every file's own name; only folders are made or named`.
- **This repository is public.** Before committing, check for names, emails, home paths, network addresses, keys, and photos that are private or carry a location. `python tools/check_public.py` searches for them (add `--history` before a push); its private words and photos are listed in the git-ignored `data/private-words.txt` and `data/private-photos.txt`.
- After changing dependencies, run `python tools/third_party_licences.py` to refresh `THIRD-PARTY-NOTICES.md` and `THIRD-PARTY-LICENCES.txt` (the installer carries both), and add any new model, data set or font to the first by hand.
- Releases are the maintainer's (agents working for the maintainer: see below). `python tools\bump_version.py <old> <new>` changes every version file together, and `scripts\release.ps1` builds and signs the installer. Pickadee Training has its own version and scripts, in its repository. The steps are in `docs/updates.md`, on the maintainer's PC. Never commit or print the signing key.

## Working for the maintainer

These apply to agents in the maintainer's own sessions, which often run several at once in this checkout and its worktrees.

- **Commit finished work, unasked.** Each finished and checked piece of work is committed (never `backlog/`, see Tasks). The maintainer is the only author: no `Co-Authored-By` or "Generated with" line for an agent, whatever the tool's default is.
- **Installers only on request.** The maintainer decides when a version is cut. Don't bump the version or run `scripts\release.ps1` until they ask; a merge, a finished plan or a go on a proof page is not that request. Say what is committed and not yet in an installer.
- **When asked for an installer,** bump the version (minor for a feature, patch for fixes), commit the bump alone, run `scripts\release.ps1` and give the installer's full path in `released\`. Say what's new and what to try first. Never run the installer from a session: the maintainer installs it.
- **Check the number right before bumping.** Re-read the version and list `released\`, newest first: another session may have released meanwhile. Take the next number after what is there.
- **One installer for parallel work.** When several sessions or branches are finishing, merge them all before cutting the version asked for.
- **"Merge" means into `main`.** Resolve conflicts yourself. After a merge, remove the worktree and its branch (unlink a junctioned `node_modules` first).
- **Plans run task by task.** Run an approved plan with one subagent per task, without asking which way to run it.
- **Backlog, unasked.** When a task finishes, and at every release, mark what shipped Done (every commit since the last version, other sessions' too), following `backlog instructions task-finalization`. Shipped work with no task gets one, created as Done. A new idea gets a priority, so the top one can be picked each day. A decision the maintainer makes is recorded in its task.
- **End with where the work is.** Say whether it is merged, built and released, with the version, and name any work still sitting in a worktree or unmerged branch. A status question covers every session and worktree, not only this one.
- **Measure on the real library when it's connected,** and revise the plan from what you measured. When it's offline, use a local copy under `data\dev\`. Questions about photos start from the catalog's metadata (read only), not from reading 100 MB raws.
- **A repeated correction becomes a rule.** When the maintainer has to say the same thing twice, add it to this file, or to the nested one it belongs in, in the same turn.

## Contributing

- **Pull requests from outside the project are not accepted for now.** Bug reports and ideas are welcome as issues.
- The code is under the GNU Affero General Public License v3 (AGPL-3.0-only, in `LICENSE`). Third-party licences are in `THIRD-PARTY-NOTICES.md`.
- State the source and licence of any model, dataset, font or code added, and keep it compatible with the AGPL. Nothing under non-commercial or research-only terms goes in, not even for a tool or a comparison: a feature without a free model waits for one of our own (the maintainer, 2026-12-24). The bird eye model (`crates/pickadee-engine/learned_eye.json`) was learned from the maintainer's own photos and marks, and is under this repository's licence.
- Useful bug reports give the app version, the camera model and file type, and the report saved from Settings › Privacy. Check a raw for its location data before sharing it. Security problems are reported privately: [SECURITY.md](SECURITY.md).
