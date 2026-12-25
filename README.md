# Pickadee

Pickadee is a desktop app for culling wildlife photos (windows only for now). 
Put a camera card in and it copies the photos and videos into your library. 
Each raw opens at full size so you can check focus on the eye at 1:1, and you keep or reject photos burst by burst from the keyboard. Pickadee suggests keepers and names the species. 
You decide, and the keepers go on to the photo software you already use.

All the analysis runs on your computer. Nothing about your photos leaves it.

![Culling a burst of a great cormorant with a fish: the photo at full size with its eye found, and below it the frames suggested as keeps and as rejects](.github/screenshot.webp)

## What it does

- **Import from a card.** Copies are read back and checked before anything on the card can be cleared. Files keep the camera's names, and a shoot day becomes an event folder.
- **Cull.** Full-size raws, burst by burst, with the next photo shown as soon as you give a verdict. Rejects move to a `_Rejects` folder inside their event. Pickadee never deletes a photo.
- **Suggestions.** Local models (see [Models](#models)) find the animal and a bird's eye, measure sharpness and suggest which frames to keep.
- **Species.** Names are written to XMP sidecars as keywords. The life list shows every species you've seen.
- **Export to** any photo program found on your computer, or one you pick.

## Your photos are safe

Pickadee never deletes, overwrites or renames a camera original. Decisions go into its own catalog and into XMP sidecars, and files move only when you act. There is no telemetry or crash reporting, opt-in or otherwise. Every outside site the app contacts is listed in [`src-tauri/src/connections.rs`](src-tauri/src/connections.rs) and in Settings, along with what is sent.

## Install

Download the latest installer from [Releases](https://github.com/Pickadee/pickadee-desktop/releases). The app checks there for updates.

You need 64-bit Windows with WebView2. The models run on the GPU through DirectML and fit in 4 GB of graphics memory. If DirectML can't start, they run on the CPU, more slowly.

The installer isn't signed with a Windows certificate yet, so Windows may warn about an unknown publisher.

### Models

Pickadee's own model for finding a bird's eye is built into the program. The others are not in the installer or in this repository yet. Without a models folder, Pickadee imports, shows, sorts and exports photos, but it doesn't suggest keepers, name species or search by content. [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) lists every model with its source and licence, and the `export_*.py` scripts in `tools/` build the folder.

## Help

Pickadee is young and has mostly been used by one photographer with Sony cameras. Bug reports are welcome as issues: see [CONTRIBUTING.md](CONTRIBUTING.md) for what to include. Pull requests from outside are not accepted for now.

## Build from source

You need Rust (the version is pinned in `rust-toolchain.toml`), the Visual Studio C++ build tools, Node 22 and WebView2.

```powershell
npm install
npm run dev          # the interface alone, on mock data, at http://127.0.0.1:1420
npm run tauri dev    # the whole app
```

A developer run won't open the installed app's catalog, so give it its own folders first. [AGENTS.md](AGENTS.md) covers this, along with the tests, the layout of the code and the rules a change has to follow.

## Licence

Copyright (C) 2026 [fabiouu](https://github.com/fabiouu)

Pickadee is free software under the [GNU Affero General Public License v3.0 only](LICENSE). It comes without any warranty. The packages, models and data it uses keep their own licences, listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
