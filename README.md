<p align="center">
    <img src="src-tauri/icons/128x128@2x.png" width="128" alt="Pickadee's logo, a red-whiskered bulbul">
</p>

<h1 align="center">Pickadee</h1>

<p align="center"><strong>Photo culling for wildlife photographers.<br>From a full memory card to your best shots, on your own computer.</strong></p>

<p align="center">
    <a href="#install"><img alt="For Windows" src="https://img.shields.io/badge/for-Windows-blue?style=flat"></a>
    <a href="LICENSE"><img alt="Licence: AGPL-3.0" src="https://img.shields.io/badge/licence-AGPL--3.0-blue?style=flat"></a>
    <a href="https://github.com/Pickadee/pickadee-desktop/actions/workflows/checks.yml"><img alt="Checks" src="https://github.com/Pickadee/pickadee-desktop/actions/workflows/checks.yml/badge.svg?branch=main"></a>
</p>

<p align="center">Free and open source. No account, no cloud, no tracking.</p>

<p align="center">
    <img src=".github/screenshot.webp" alt="Culling a burst of a great cormorant with a fish: the photo at full size with its eye found, and below it the frames suggested as keeps and as rejects">
</p>

Put a camera card in and Pickadee copies the photos and videos into your library. It sorts each burst into frames to keep and frames to reject, and names the species. Your keepers then go on to the photo software you already use.

## Why Pickadee

- It judges what you judge: is the eye sharp? You can check any frame at 1:1, on the real raw.
- It sorts each burst for you, sharpest eye first, and one key accepts the result.
- It never deletes a photo from your library. Rejects move to a folder of their own.
- Your photos never leave your computer, and culling works offline.

## Features

### Import a card

<table>
    <tr>
        <td width="50%"><img src=".github/readme/import.webp" width="400" alt="A day found on a camera card: 742 photos and 9 videos, with eight thumbnails and a box to name the event"></td>
        <td width="50%"><b>From the card to your library</b><ul><li>Shoot days are told apart, and each becomes an event you can name</li><li>Photos you starred in the camera are copied first, and you can cull while the rest arrives</li><li>The card is cleared for the next shoot once every copy has been read back and matches. You can turn this off</li></ul></td>
    </tr>
</table>

### Cull

<table>
    <tr>
        <td width="50%"><img src=".github/readme/eye.webp" width="400" alt="A scops owl at night with a frame around it, its name, and a label on its eye that reads: Eye, sharp"></td>
        <td width="50%"><b>Is the eye sharp?</b><ul><li>Finds the animal, and the eye when it is a bird</li><li>Measures how sharp it is against the best frame of the burst</li><li><kbd>Z</kbd> shows the eye at 1:1</li><li>If it picked the wrong spot, <kbd>E</kbd> lets you mark the eye yourself</li></ul></td>
    </tr>
    <tr>
        <td colspan="2"><img src=".github/readme/burst.webp" width="820" alt="A burst of a mallard sorted in two piles: five frames to keep, each with its stars and a close-up of the eye, and one reject marked Soft eye"><br><b>Bursts, already sorted</b><ul><li>Two piles under the photo, keeps and rejects, with the reason on each reject: soft eye, missed focus, overexposed and so on</li><li><kbd>Enter</kbd> accepts the whole burst, and <kbd>Shift</kbd>+<kbd>K</kbd> keeps one frame and rejects the others</li></ul></td>
    </tr>
    <tr>
        <td width="50%"><img src=".github/readme/videos.webp" width="400" alt="A clip of two mallards playing, with the controls under it"></td>
        <td width="50%"><b>Video clips too</b><ul><li>Cull clips beside the photos of the same event</li><li>Play them in slow motion or frame by frame</li></ul></td>
    </tr>
    <tr>
        <td width="50%"><img src=".github/readme/rejects.webp" width="400" alt="The three rejects of an owl event, their size, 110 MB, and a button that reads: Move 3 to _Rejects"></td>
        <td width="50%"><b>Get your disk space back</b><ul><li>See how much space each event's rejects take</li><li>Move them all to one <code>_Rejects</code> folder, ready to delete</li></ul></td>
    </tr>
</table>

### Species

<table>
    <tr>
        <td width="50%"><img src=".github/readme/species.webp" width="400" alt="Three species with their names in English, French and Chinese: African scops owl, lesser flamingo and water rail"></td>
        <td width="50%"><b>It names what you saw</b><ul><li>Birds, mammals, reptiles, amphibians and dragonflies</li><li>Names in English, French and Chinese</li><li>Saved as a keyword in an XMP sidecar, so your other photo programs can find it too</li></ul></td>
    </tr>
    <tr>
        <td width="50%"><img src=".github/readme/packs.webp" width="400" alt="Four packs: wild cats complete with three of three, giraffes, zebras and camels at two of three"></td>
        <td width="50%"><b>A life list that fills itself</b><ul><li>Every species you photograph, with how to tell it from its look-alikes</li><li>What you have seen and what is left, by country or for the whole world</li><li>Packs to complete, such as owls or wild cats</li></ul></td>
    </tr>
    <tr>
        <td colspan="2"><img src=".github/readme/search.webp" width="820" alt="Results for the search: kingfisher flying. Eight bursts, each showing a kingfisher in flight"><br><b>Find the photo you remember</b><ul><li>Press <kbd>Ctrl</kbd>+<kbd>K</kbd> and describe it: "kingfisher flying"</li><li>It also finds events, species, file names, cameras and lenses</li></ul></td>
    </tr>
</table>

### Send your keepers on

**Export to** opens your keepers in any photo program found on your computer, or in one you pick. It can also save JPEGs cropped to the animal.

### Keys

| Key | What it does |
| --- | --- |
| <kbd>K</kbd> / <kbd>X</kbd> | Keep / reject |
| <kbd>1</kbd> to <kbd>5</kbd> | Keep with that many stars |
| <kbd>Space</kbd> | Accept the suggestion for this photo |
| <kbd>Enter</kbd> | Accept the whole burst |
| <kbd>Shift</kbd>+<kbd>K</kbd> / <kbd>Shift</kbd>+<kbd>X</kbd> | Keep only this frame / reject the whole burst |
| <kbd>Z</kbd> | The eye at 1:1, or the whole photo |
| <kbd>Ctrl</kbd>+<kbd>Z</kbd> | Undo |

Press <kbd>?</kbd> on a photo to see them all.

### File support

| | From a card |
| --- | --- |
| Raw | ARW, NEF, DNG |
| Photos | JPEG, HEIF (Windows needs an HEVC decoder to show HEIF) |
| Videos | MP4, MOV |

CR2, CR3, RAF, ORF and RW2 raws can't be imported from a card yet. Pickadee lists them when they are already in your library folder.

Pickadee has mostly been used with Sony cameras. If your camera's raws don't open, please [open an issue](https://github.com/Pickadee/pickadee-desktop/issues) with its model.

## Your photos are safe

- Pickadee never changes, renames or overwrites a camera original. Your decisions go into its own catalog and into XMP sidecars.
- A file is cleared from the card only after it and its library copy have both been read in full and are identical.
- There is no telemetry or crash reporting. Pickadee goes online to look for updates and to fetch facts about a species you open. Every site is listed in Settings and in [`connections.rs`](src-tauri/src/connections.rs), with what is sent.

## Install

> [!IMPORTANT]
> The models that suggest keepers, name species and search by scene are **not in the installer yet**. Without them, Pickadee still imports, shows, sorts and exports your photos. See [Models](#models).

Download the latest installer from [Releases](https://github.com/Pickadee/pickadee-desktop/releases) and run it. After that, Pickadee updates itself.

Windows may say it "protected your PC", because the installer isn't signed with a Windows certificate yet. Choose **More info**, then **Run anyway**.

| | What you need |
| --- | --- |
| System | 64-bit Windows with WebView2 |
| Graphics card | One with 4 GB of memory is enough for the models. Without a usable one they run on the processor, more slowly |

### Models

Until the models come with the installer, the `export_*.py` scripts in [`tools/`](tools/) build the folder they go in. [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) lists every model with its source and licence.

## Help

Pickadee is young, and bug reports are welcome as [issues](https://github.com/Pickadee/pickadee-desktop/issues). [CONTRIBUTING.md](CONTRIBUTING.md) says what to include. Pull requests from outside are not accepted for now.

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
