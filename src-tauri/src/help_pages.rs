// The website's help pages. Written by `npm run docs` in pickadee-web, from its help folder: don't edit.
[
("card/events", r##"---
title: What is an event, and how do I name or join one?
description: An event is one shoot with its own folder. Name it or join days in the import panel, and rename it later from the top bar.
---

# What is an event, and how do I name or join one?

An event is a group of photos and videos from one shoot, kept in its own folder. You name it, or join several days into one, in the import panel.

## How days are counted

Pickadee splits a card by shoot day. A day runs from 04:00 to 03:59 the next morning, on your camera's clock, so photos taken after midnight stay with the evening before.

## Name a new event

Type in **Event name (optional)** before you import. An event without a name is shown by its date.

## Join days into one event

Press **Join** between two new days. The button changes to **Joined**. Press it again to split them.

## Add a day to an event you already have

1. Choose **Join to an existing event instead**.
2. Pick the event under **Or join to**.

A day that already has an event from the same camera model goes back to it on its own. If that day's event was shot with another camera, Pickadee makes a separate event unless you join them.

## Rename an event later

1. Open the event.
2. Click its name in the top bar.
3. Choose **Rename**.
4. Type the new name and press `Enter`.

If Pickadee created the event's folder, the folder is renamed too. Characters that Windows does not allow in folder names are left out of the folder's name.

Related: [Where does Pickadee keep my photos?](/docs/start/library)
"##),
("card/keep-card", r##"---
title: Can I import without clearing the card?
description: Yes. Turn off Clear the card after import in Settings, under Library, before you import.
---

# Can I import without clearing the card?

Yes. Turn off **Clear the card after import**. It is on when you first install Pickadee, so change it before your first import if you want to keep the files on the card.

## Turn clearing off

1. Open **Settings** with `Ctrl` + `,`.
2. Choose **Library**.
3. Turn off the **Clear the card after import** switch.

The change is saved at once and applies to the imports that follow, until you turn it back on.

## What happens then

Pickadee copies your new photos and videos into the library and checks each copy, the same as before. It removes nothing from the card. When every file has been copied, the panel says the card is safe to eject.

## The next time you insert the card

Pickadee knows which files are already in your library and counts only the new ones. If there are none, the card's box says nothing is new.

If you turn clearing back on, a later import that brings in new files also checks the older files on that card and removes the ones that match their library copy. A card with nothing new cannot be imported, so Pickadee does not clear it.

Related: [Is it safe to let Pickadee clear my card?](/docs/card/safety)
"##),
("card/room", r##"---
title: What happens if the card does not fit on the disk?
description: Pickadee offers to import what fits, taking your highest-starred photos first, and leaves the whole card uncleared.
---

# What happens if the card does not fit on the disk?

Pickadee tells you how much space is missing and offers to **Import what fits**. The files that do not fit stay on the card.

## Before you import

The import panel shows the free space on your library's disk and what would be left after this card. If the card is too big, it shows how much the disk is short. Pickadee keeps 500 MB free in all cases.

## Which files are copied

- Photos with the most stars from the camera go first, then in the order you took them.
- Copying stops at the first photo that does not fit. A lower-rated photo does not jump ahead of it.
- Videos are copied only when all the photos fit, and then each video that fits in the space left.

## Your card is not cleared

When anything is left behind for lack of space, Pickadee removes nothing from the card, including the files it did copy. The finished panel says how many stayed on the card.

## Import the rest

1. Free some space on the library's disk.
2. Take the card out and insert it again.
3. Press **Import**. Only the files that are not in your library yet are counted.

If the disk has no usable space at all, the import button is unavailable. Pickadee reads the free space again when you press it, and again when a waiting card's turn comes.

Related: [How do I get disk space back?](/docs/space/free-space)
"##),
("card/safety", r##"---
title: Is it safe to let Pickadee clear my card?
description: Pickadee removes a file from the card only after reading it and its library copy in full and finding them identical.
---

# Is it safe to let Pickadee clear my card?

Pickadee removes a file from your card only after checking that your library holds an identical copy. After that, the library copy may be your only one, so keep a backup of your library.

## Checks during the copy

Each copied file is read back from the disk and compared with what was read from the card. A copy that does not match is tried once more.

## Checks before removing

Clearing starts only after an import that finished without being stopped. For each file, Pickadee reads the card file and the library copy in full again. It removes the card file only when:

- the two are identical
- they match the check recorded at import, where there is one
- the copy is inside your library, on a different drive from the card

A raw file and its matching JPG or HEIF go together or both stay. The same applies to a video and its preview and information files. A video's small thumbnail is removed with it, without being copied to the library.

## What stays on the card

- files that failed to copy, differ or are missing from the library
- files you protected in the camera
- file types Pickadee does not import
- the camera's own database

Pickadee never formats the card. It clears only removable drives.

## If something goes wrong

If you pull the card out or press **Stop**, clearing ends and the remaining files stay. Pickadee lists the files it kept and why. Each removed file is written to a log, and if the log cannot be written, clearing stops.

A later import from the same card that brings in new files checks the older ones again. A card with nothing new on it cannot be imported, so Pickadee does not clear it.

Related: [Can I import without clearing the card?](/docs/card/keep-card)
"##),
("cull/burst", r##"---
title: How do I cull a burst?
description: Check the suggested piles, press Enter to accept the whole burst, or press Shift+K to keep only the frame on screen.
---

# How do I cull a burst?

Open a burst, check which frames Pickadee suggests keeping, then press `Enter` to accept them. Culling means deciding which photos to keep and which to reject.

## What a burst is

A burst is a run of frames shot one after another. Pickadee groups frames whose camera file numbers follow each other, taken no more than 2 seconds apart, at the same focal length (zoom). A frame that fits no burst stands alone.

## What you see

- The large photo is the frame on screen.
- Under it are the burst's frames, split into a kept group and a rejected group. Rejected frames are sorted by reason. Within each group, the sharpest eye comes first.
- Frames still being analysed wait in their own group.
- Until you decide, a frame's place is only a suggestion. In the side panel, the suggested **Keep** or **Reject** button has a dashed outline.

## Accept the suggestion

1. Press `←` or `→` to look through the frames.
2. Press `Enter`. Every undecided frame takes the decision of the group it is in. Kept frames get the suggested stars, and rejected frames get the suggested reasons.
3. The next burst opens.

`Space` accepts the suggestion for the frame on screen only. `Enter` waits until the whole burst has been analysed.

## Keep a different frame

- `K` keeps the frame on screen and leaves the others as they are. A burst can hold several keepers.
- `Shift` + `K` keeps the frame on screen and rejects the rest of the burst.
- `Shift` + `X` rejects the whole burst.

`Ctrl` + `Z` undoes your last action, including a whole burst accepted with `Enter`.

Related: [Why was my photo rejected?](/docs/cull/reasons)
"##),
("cull/export", r##"---
title: How do I send my keepers to my editor?
description: Show your kept photos in the grid, click Export to and pick your editor from the list.
---

# How do I send my keepers to my editor?

Show your kept photos in the grid, click the export button and pick your editor. Pickadee opens the program with your files.

## Export your keepers

1. Press `G` to open the grid.
2. Pick the **Kept** filter. You can also pick a star level.
3. Click the export button. It names the number of photos, for example **Export 12 to**.
4. Pick your editor. If it is not listed, click **Choose a program…**.

To send only some photos, select them first. From a single photo, click **Export to** in the side panel, or right-click the photo.

## Good to know

- The list shows programs on your computer that say they open your type of file, plus any you chose yourself.
- The programs you use most appear as quick buttons.
- Exporting marks the photos sent as kept.
- If one launch cannot take every file, Pickadee tells you how many are left. Export those next.

## Denoised versions

A raw file is the unprocessed photo from your camera. If Pickadee has found a denoised (noise-cleaned) version of a photo, the list lets you choose **Denoised** or **Original**. Your choice is remembered for each program.

## Cropped JPEGs

**Cropped JPEGs…** in the same list saves pictures cropped to the animal into a folder you choose. These files say where the photos were taken, so check that before you share them. Photos with no animal found are left out.
"##),
("cull/keys", r##"---
title: Which keys does Pickadee use?
description: K keeps, X rejects, Space accepts a suggestion and Enter accepts a burst. Press ? on a photo to see the full list.
---

# Which keys does Pickadee use?

`K` keeps a photo, `X` rejects it, `Space` accepts the suggestion and `Enter` accepts the whole burst. The tables below cover the photo view. A burst is a run of frames shot one after another.

## See the keys in the app

Press `?` on a photo, or click the keyboard icon above the frames. `Esc` closes the list. **Settings** also has a **Keyboard** section. Both are lists to read; you cannot change the keys there.

## Decide

| Key | What it does |
|---|---|
| `K` | Keep |
| `X` | Reject |
| `1` to `5` | Keep with that many stars |
| `0` | Remove the stars |
| `Space` | Accept the suggestion for this photo |
| `Ctrl` + `Z` | Undo |
| `Ctrl` + `Y` or `Ctrl` + `Shift` + `Z` | Redo |

## Bursts and moving around

| Key | What it does |
|---|---|
| `Shift` + `K` | Keep only this frame of the burst |
| `Shift` + `X` | Reject the whole burst |
| `Enter` | Accept the burst as sorted |
| `←` `→` | Previous or next photo |
| `↑` `↓` | Previous or next burst |
| `F` or `Shift` + `F` | Next or previous filter (all, kept, rejected) |
| `G` | Switch between the grid and the photo |

## Look closer

| Key | What it does |
|---|---|
| `Z` | Fit the photo, or show it at 100% at the eye |
| `+` `−` | Zoom in or out |
| `F11` | Full screen |
| `B` | Show the eye and animal boxes |
| `L` | Magnifying lens for the eye |
| `V` | Change what the frame thumbnails show |
| `C` | Pin this photo to compare others with it |
| `O` | Show clipped highlights and shadows |
| `N` | Noise reduction |

## Work with the photo

| Key | What it does |
|---|---|
| `E` | Mark the eye yourself |
| `Alt` + arrow keys | Nudge the eye mark |
| `Ctrl` + `C` | Copy the photo as a small JPEG without its location |
| `Ctrl` + `S` | Save that JPEG to a folder |

Video clips have their own keys.

Related: [How do I cull video clips?](/docs/cull/videos)
"##),
("cull/override", r##"---
title: How do I keep a photo that Pickadee rejected?
description: Open the photo and press K. You can also clear a decision, undo it, or bring a photo back from the rejects folder.
---

# How do I keep a photo that Pickadee rejected?

Open the photo and press `K`, or click **Keep**. Your decision replaces the suggestion, and the reject reasons are removed.

## Change a decision

- `K` keeps the photo, and `X` rejects it.
- `1` to `5` keeps it with that many stars.

After a key decision, the next photo appears.

## Change several photos

A burst is a run of frames shot one after another. In the frames under the photo, `Ctrl` + click picks single frames and `Shift` + click picks a range. Then press `K` or `X`.

## Clear a decision

Click **Clear the decision** (the undo arrow beside the stars). Clicking the lit **Keep** or **Reject** button does the same. The photo becomes undecided, with no stars and no reasons.

## Undo

`Ctrl` + `Z` undoes your last action in this event, and `Ctrl` + `Y` redoes it. An event is one set of photos, for example an outing you named "Kingfisher". Undo covers what you did since you opened the app.

## If the photo is already in the rejects folder

1. Press `G` to open the grid.
2. Pick the **Rejected** filter.
3. Select the photos.
4. Click **Keep**, or **Put back** to make them undecided again.

The files return to the event's folder.

Related: [Why was my photo rejected?](/docs/cull/reasons)
"##),
("cull/reasons", r##"---
title: Why was my photo rejected?
description: Each rejected photo can carry reasons such as Soft eye or Missed focus. Here is what every label means.
---

# Why was my photo rejected?

The reason appears with the rejected frames under the photo. A photo can have more than one. Hover over the lit or dashed **Reject** button to see the facts behind a suggestion.

## Reasons Pickadee suggests

These come from the rules Pickadee starts with. A burst is a run of frames shot one after another.

- **Soft**: the animal is far less sharp than in the sharpest frame of the burst.
- **Soft eye**: the eye is much less sharp than the animal's body.
- **Missed focus**: nothing in the frame is in focus, or the background is much sharper than the animal.
- **Overexposed**: too much of the animal is pure white, so detail is lost.
- **Underexposed**: the animal is very dark.

Frames whose eye is below the **Keep cut-off** in **Settings** also get **Soft eye**. A new install starts at 60% of the sharpest eye in the burst. A frame with no measured eye gets **Soft** instead.

## Reasons you usually choose yourself

With those starting rules, Pickadee does not reject a photo for these on its own.

- **Eye hidden**: you cannot see the eye.
- **Eye closed**: the eye is shut.
- **Cut off**: part of the animal is outside the frame.
- **No subject**: there is no animal. Pickadee may mark such a photo as unsure.
- **Obstructed**: something is in the way.
- **Not picked**: you chose another frame of the burst, for example with `Shift` + `K`.

## Other labels

- **Rejected by you**: you rejected a frame that Pickadee had suggested keeping.
- **No reason**: the photo was rejected without one.
- **Unsure**: the photo came close to failing a check. It stays in the kept group until you decide.

## Change the reasons

1. Open the rejected photo.
2. In the side panel, click a reason to turn it on or off.

Related: [How do I keep a photo that Pickadee rejected?](/docs/cull/override)
"##),
("cull/sharpness", r##"---
title: How does Pickadee judge sharpness?
description: It measures how sharp a bird's eye is and compares that with the sharpest eye in the same burst.
---

# How does Pickadee judge sharpness?

Pickadee finds a bird's eye, measures how sharp it is, and compares it with the sharpest eye in the same burst. A burst is a run of frames shot one after another.

It finds the eyes of birds only. For a mammal or any other animal it goes by how sharp the whole animal is, unless you mark the eye yourself.

## The percentage on the thumbnails

The number beside the small eye icon is that comparison. **100%** is the sharpest eye in the burst, and **60%** means the eye measures 60% as sharp as that one. It does not compare photos from different bursts.

A photo on its own has no percentage, and neither does a frame where no eye was measured. Pickadee then goes by how sharp the whole animal is. It also checks focus in other ways, such as whether anything in the frame is sharp at all.

## Look at the eye yourself

1. Press `Z`, or click **100% at eye**. At 100%, one pixel of the photo fills one pixel of your screen.
2. Press `Z` again, or click **Fit**, to see the whole photo.

If Pickadee has no eye, the view goes to the camera's focus point, or else the middle. A raw file is the unprocessed photo from your camera. Until it has loaded, you see the camera's preview image.

`L` shows a magnifying lens for the eye.

## Correct the eye

If the eye is in the wrong place, or Pickadee found none, press `E` and click on the eye. Pickadee measures the burst again. `Alt` with the arrow keys nudges the mark. **Back to the engine's eye** removes your mark.

## Set your own limits

In **Settings**, under **General**, **Keep cut-off** suggests rejecting frames below a sharpness you choose. A new install starts at 60%, and 0 switches it off. **Stars by sharpness** sets the percentage needed for each star rating.

Related: [What do the stars mean?](/docs/cull/stars)
"##),
("cull/stars", r##"---
title: What do the stars mean?
description: Stars rate your keepers from 1 to 5. You set them yourself or accept the ones Pickadee suggests.
---

# What do the stars mean?

Stars rate the photos you keep, from 1 to 5. You can set them yourself, or accept the ones Pickadee suggests. Dimmer stars are suggestions that you have not accepted yet.

## Suggested stars

A burst is a run of frames shot one after another. With the settings Pickadee starts with, its pick of a burst usually gets 4 stars and the other frames worth keeping get 3. A photo on its own gets 3.

If you turn on **Stars by sharpness** in **Settings**, the stars of a frame in a burst follow how sharp its eye is compared with the burst's sharpest. When no eye is measured, the whole animal is used.

## What changes the stars

- `1` to `5`, or a click on a star, keeps the photo with that rating.
- `0`, or a click on the current rating, removes the stars. A kept photo stays kept.
- `Space` or `Enter` accepts a suggestion, including its stars.
- `K` keeps a photo without adding stars.
- `X` rejects a photo and removes its stars.
- **Clear the decision** removes the stars and makes the photo undecided.

Video clips work differently: rejecting a clip keeps its stars.

## Stars from other software

A sidecar is a small file beside a photo that holds its rating. When Pickadee finds photos already stored on your network storage, a rating of 1 to 5 in the sidecar becomes the starting stars. Pickadee also writes your stars to sidecars in folders it is allowed to write to.

## Show only rated photos

Pick a star level in the filters to see kept photos with that rating or higher.
"##),
("cull/videos", r##"---
title: How do I cull video clips?
description: Open the Videos view of an event, play each clip, then press K to keep it or X to reject it.
---

# How do I cull video clips?

Open the **Videos** view of an event, watch each clip, then press `K` to keep it or `X` to reject it. An event is one set of photos and clips, for example an outing you named "Kingfisher".

## Decide

1. Click **Videos**, or press `V` in the grid.
2. A selected clip starts playing.
3. Press `K` or `X`. The next undecided clip is selected.

Press `1` to `5` to keep a clip with stars, or `0` to remove them. Rejecting a clip keeps its stars. **Clear** makes it undecided again. `Ctrl` + `Z` undoes a clip decision.

## Playback keys

| Key | What it does |
|---|---|
| `Space` | Play or pause |
| `S` | Stop |
| `←` `→` | Back or forward 1 second |
| `Shift` + `←` `→` | Back or forward 5 seconds |
| `,` `.` | One frame back or forward |
| `[` `]` | Slower or faster |
| `L` | Loop |
| `M` | Sound off or on |
| `↑` `↓` | Previous or next clip |
| `F` | Full screen |
| `G` | Return to the grid |

## Move the rejects

Click the move button under the clips. It names the number of clips, for example **Move 3 to _Rejects**. Each clip moves with its sidecar (its small details file) and its proxy (a lighter copy for playback), if it has them. Clips found in folders you made yourself are only marked, and stay where they are.

To bring back a moved clip, select it and press `K`, or click **Restore**.
"##),
("more/agents", r##"---
title: How do I connect an AI agent to Pickadee?
description: Point an MCP client at pickadee.exe with the --mcp option and a copy of your catalog. Access is read-only.
---

# How do I connect an AI agent to Pickadee?

Pickadee has a built-in server for MCP (Model Context Protocol, a standard way for AI agents to use other programs). It lets an agent read your events, look at your photos and answer questions from these help pages. It is read-only.

**Privacy warning:** an agent whose model runs in the cloud sends everything it reads, photos included, to its model provider. Event and photo names can reveal places. Connect only photos you are willing to share.

## Set it up

1. Quit Pickadee with **Quit Pickadee** in its notification area menu. Closing the window leaves it running.
2. Make a new folder for the agent.
3. Copy `catalog.sqlite` into it from your data folder, shown in **Settings** under **Library**. Copy `thresholds.json` and `ranker.json` too if they are there.
4. Add this server to your MCP client, with your own folders:

```json
{
  "mcpServers": {
    "pickadee": {
      "command": "<Pickadee install folder>\\pickadee.exe",
      "args": ["--mcp", "--data", "<agent data folder>", "--library", "<library folder>"]
    }
  }
}
```

`--data` is the folder with the copy. Pickadee refuses its own data folder. `--library` is the full path of the folder holding your photos.

The copy does not follow later changes, so copy the catalog again to refresh it.

## The five tools

| Tool | What it does |
| --- | --- |
| `list_events` | Lists your events, newest first |
| `list_photos` | Lists an event's photos with your decisions, Pickadee's suggestions and species names |
| `render_photo` | Shows one photo, whole or close up on the eye |
| `search_docs` | Finds the help pages that answer a question about Pickadee |
| `read_doc` | Gives one help page in full |

The help pages are built into Pickadee, so the agent answers for the version you have installed.

The agent cannot decide, move or change your photos. The server makes no network request. Photos outside the library folder are not shown, and photos not yet analysed are marked as waiting.
"##),
("more/privacy", r##"---
title: Does Pickadee send my photos anywhere?
description: No. Pickadee goes online only to update itself and to fetch facts about a species.
---

# Does Pickadee send my photos anywhere?

No. Pickadee never sends your photos or usage data. It analyses them on your computer.

## What goes over the internet

| When | Site | What is sent |
| --- | --- | --- |
| It looks for an update and downloads it | `github.com` and `release-assets.githubusercontent.com` | Nothing about you or your photos |
| It downloads its models, during setup or from Settings | `github.com` and `release-assets.githubusercontent.com` | Nothing about you or your photos |
| You open a species in the life list and its facts need fetching | `en.wikipedia.org` | The species' scientific name |
| Same moment, for its conservation status | `www.wikidata.org` | The identifier of that species' entry |

The life list is your record of photographed species. As with any web request, these sites see your internet address. Requests for species facts also say they come from Pickadee and give its version number.

Pickadee looks for updates shortly after it starts and every few hours. Species facts are kept on your computer and fetched again only after a while.

## Links you click

A Wikipedia link in Pickadee opens in your web browser, which then visits the site as usual.

## Reports and exports

Open **Settings**, then **Privacy**, to see what is sent. **Report** there gathers the delays and errors of the last 30 days, without names. You can read it, copy it or save it as a file. Pickadee does not send it.

Files you export or share are yours to send. If you connect an AI agent to Pickadee, the agent can send what it reads to its own provider.

If your library (the folder holding your photos) is on a network drive, Pickadee reads and writes your photos there.
"##),
("more/updates", r##"---
title: How does Pickadee update itself?
description: Pickadee downloads new versions in the background and installs them when you click Restart to update.
---

# How does Pickadee update itself?

The installed Pickadee looks for a new version on its own and downloads it in the background. It installs it when you click **Restart to update**.

## When it looks

It looks about 30 seconds after it starts, then every 6 hours. You can also look at any time:

1. Open **Settings**.
2. Click **About**.
3. In the **Updates** row, click **Check now**.

The button shows when Pickadee is up to date or when the last look failed.

## Install an update

When the download is ready, **Restart to update** appears at the top of the window and in **Settings**, under **About**.

1. Click **Restart to update**.
2. Pickadee closes, the installer runs without asking questions, and the new version opens.

Your settings, your catalog (Pickadee's record of your photos and decisions) and the models it uses to analyse photos stay as they are.

## Safety

Every update is signed. Pickadee refuses a download whose signature does not match.

## If it fails

The **Updates** row says **Couldn't look for an update** and gives the reason. Pickadee tries again later, or you can click **Check now**.

Related: [How do I install Pickadee?](/docs/start/install)
"##),
("names/life-list", r##"---
title: What is the life list?
description: The life list is your record of every species you have photographed, in the world and in each country.
---

# What is the life list?

The life list is your record of the species you have photographed, set against the species known in the world and in each country you visited. Open it with **Life list** in the sidebar.

## How a species gets on it

A species is seen as soon as one of your photos carries its name. Pickadee may have written the name, or you may have picked it. Rejected photos count too. Photos whose file is gone do not count, and neither do events you removed from Pickadee.

## Seen and left to see

- **Seen** lists the species you have photographed.
- **Left to see** lists the known species you have not photographed in that place.
- **All** shows both.

Tick **Confirmed only** to keep the species whose name was set by you, and not only by Pickadee. In **Left to see**, tick **New species only** to hide species you have already seen somewhere else.

You can filter by group, such as birds or mammals, sort the list, and search species by name. Click a species to see your photos of it and how to tell it from similar ones, when Pickadee has notes for it.

## Countries

The list starts with **World**, followed by the countries you have visited. A country comes from the countries of your events. Pickadee guesses them from the event's name, and you can change them in **Where was this shot?**. Events without a country are gathered under **No country**.

Related: [What is an event, and how do I name or join one?](/docs/card/events)
"##),
("names/packs", r##"---
title: What are packs?
description: Packs are sets of animal cards in your life list, completed by photographing every regular species in them.
---

# What are packs?

Packs are sets of related species that you collect like cards, such as "Birds of prey" or "Owls". Each card is one species (one particular kind of animal). Open the life list, your record of photographed species, and click **Packs**.

## How many there are

Pickadee defines 57 bird packs and 26 mammal packs. Reptiles, amphibians and dragonflies have one pack for each scientific family. You see only the packs that apply to the place you are looking at, so the number differs from country to country.

## Collect cards

Any photo of a species taken in that place collects its card. The card turns gold when you have kept one of those photos.

## Complete a pack

A pack has regular cards and rare cards. A pack is complete when you have collected all its regular cards, and it then shows a green tick. Rare cards are extra and never count against you.

## Country and world

Choose **World** or a country in the life list.

- In a country, regular species are the ones that make up most of the recorded sightings of their animal group there. The others are rare.
- In **World**, a species is regular if it is regular in at least one country. Your photos from anywhere collect it.

Events with no country have no packs.
"##),
("names/search", r##"---
title: How do I find a photo?
description: Press Ctrl+K and type an event, an animal, a file name, a camera or a description of the scene.
---

# How do I find a photo?

Press `Ctrl` + `K` and start typing in the search box at the top of the window. Results appear as you type.

## Open the search box

`Ctrl` + `Shift` + `F` also works. So does `/`, except on the culling screen, the rejects screen, the life list, or while you type in another field.

Move through the results with the arrow keys and press `Enter` to open one. Press `Enter` with nothing highlighted to see the full results page. `Esc` closes the list, and a second `Esc` clears the box.

## What you can type

| You type | You find |
| --- | --- |
| Part of an event name, such as Kingfisher | Events |
| A species name in English, French, Chinese or pinyin | Animals you have photographed |
| A pack name | Packs from the life list (your record of species) |
| A file name, camera or lens | Photos |
| A description of what is in the picture | Photos that look like it |

## Search by scene

You can describe a moment in a sentence, for example "a kingfisher diving". You can write in other languages too. Pickadee compares your words with how the pictures look. If you name a species, photos tagged with it move up.

On the results page, each photo stands for a burst (photos taken in quick succession), best match first. Use **Photos in** to search **All events** or one open event.

When nothing looks close enough, you get no photos. Bursts Pickadee has not analysed yet cannot be found this way, and the results page tells you how many are still waiting.
"##),
("names/species", r##"---
title: How does Pickadee name the animal in a photo?
description: Pickadee compares the animal with a list of species on your computer and writes the name when it is sure enough.
---

# How does Pickadee name the animal in a photo?

Pickadee compares the animal in the photo with a list of species, on your own computer. It names a burst (photos taken in quick succession) as a whole, and writes the name when it is at least 50% sure.

## What it can name

It names birds, mammals, reptiles, amphibians and dragonflies. A species is one particular kind of animal, such as the common kingfisher.

The countries of an event (one outing or shoot) help it choose. Species recorded in those countries are favoured. Pickadee guesses the countries from the event's name, and you can change them in **Where was this shot?**.

## When it is not sure

The details panel shows the best guess and how sure Pickadee is. Under **Pick the species** it offers up to three names. Click one to set it for that photo. `Ctrl` + `Z` undoes your pick.

## When the name is wrong

The details panel has no way to type a new name or to replace one that is already written. Setting the right countries for the event can change a name Pickadee wrote. It does not change a name you picked.

## Languages

Names can show in English, French and Chinese with pinyin (Chinese sounds written in Latin letters). Open **Settings**, then **General**, then **Species names** to switch languages on or off and set their order. The first one is the main name. A species with no name in your languages shows its English or scientific name.

## Where the name is saved

The name is kept in Pickadee's catalog. With **Write sidecars** on, it also goes into an XMP file beside the photo, a small text file that other photo programs can read. It is saved there as a keyword, in English or in Latin when there is no English name.

Related: [How are bursts grouped?](/docs/cull/burst)
"##),
("names/threatened", r##"---
title: What does the threatened mark mean?
description: It marks a species the IUCN Red List rates Vulnerable, Endangered or Critically Endangered.
---

# What does the threatened mark mean?

The small diamond mark means the photo shows a threatened species. It appears for species the IUCN Red List, a world list of species at risk, rates **Vulnerable**, **Endangered** or **Critically Endangered**. Hover over the mark to see which one.

## Where you see it

- On photos in an event's grid.
- Beside the species name in the details panel.
- In a button near the event's name, with a count of threatened sightings.

Click that button to list the sightings. Each shows the species and the photo, with the date and time when known. It also shows where the photo was taken if the file has GPS, and the event's name if not. Click a sighting to open its photo. Pickadee sends this list nowhere. If you want to report a sighting, you do it yourself.

## Why a mark can be missing

Pickadee learns a species' status when you open that species in the life list (your record of photographed species). This needs an internet connection the first time, and the status is then kept on your computer. Until you have done this, that species has no mark.

The mark also needs the photo to have a species name. After opening a species in the life list, open the event again to see the mark.
"##),
("space/free-space", r##"---
title: How do I get disk space back?
description: Move your rejects into the _Rejects folder, then delete them yourself in Windows. Pickadee does not delete library photos.
---

# How do I get disk space back?

Move your rejected photos out to the `_Rejects` folder, then delete them yourself in Windows. Pickadee never deletes a photo from your library, and moving one frees no space by itself.

## Move the rejects out

A reject is a photo you marked as not worth keeping.

1. Open the event and use the **Grid** view (`G`).
2. Choose **Rejected** in the left column. The size of the rejects shows at the bottom.
3. With no photos selected, press **Move N to _Rejects**, where N is the number of photos.

For videos, open the **Videos** view (`V`) and press **Move N to _Rejects** there. This moves the videos that Pickadee imported.

## Delete them

1. Click the event's name in the top bar and choose **Open the folder**.
2. Open `camera`, then `_Rejects`. Some events keep `_Rejects` directly in the event folder.
3. Check what is inside, then delete the files you do not want.

Pickadee cannot bring back a file you have deleted. When you return to the event, it reads the folder again and the deleted photos drop out.

## Find the events with the most rejects

Click **Library** in the top bar. Under **Most rejects**, the panel lists up to four events with at least 1 GB of rejects. Click one to open it on its rejects.

Choosing **Remove from Pickadee** for an event frees no space, because its files stay where they are.

Related: [Where do rejected photos go, and how do I get one back?](/docs/space/rejects-folder)
"##),
("space/gauge", r##"---
title: What does the disk gauge in the top bar show?
description: How full your library's disk is, in green, yellow or red, and whether the library folder is reachable.
---

# What does the disk gauge in the top bar show?

The **Library** button in the top bar shows whether your library folder is reachable and how full its disk is.

## The colours

| Bar colour | Meaning |
| --- | --- |
| Green | Less than 85% full |
| Yellow | 85% full or more |
| Red | 95% full or more |
| Grey | The library is offline, and this is the last level seen |

From yellow upwards, the button also shows the free space in figures.

## The dot

A green dot means the library is reachable. An orange dot with **Library offline** means it is not. A grey dot means Pickadee is still looking.

If the disk does not report its size, there is no bar. When the window is short of room during culling, the button may shrink to its dot.

## Click it for details

The panel shows:

- free space, disk size and how full the disk is
- space taken by **Photos**, **Videos**, **Rejects** and **Other files**
- **Shot in the last 30 days**, which shows how fast you are filling the disk
- **Most rejects**, the events where rejects take the most space

While the library is offline, the panel says why and since when, and shows the figures last seen.

Related: [How do I get disk space back?](/docs/space/free-space)
"##),
("space/rejects-folder", r##"---
title: Where do rejected photos go, and how do I get one back?
description: They stay where they are until you move them to a _Rejects folder inside the event. Select one and press Keep to bring it back.
---

# Where do rejected photos go, and how do I get one back?

Rejecting a photo only marks it. The file moves to a `_Rejects` folder inside its event when you press **Move N to _Rejects**.

## Where the folder is

For an imported camera card it is inside the `camera` folder. An action camera's folder has its own. Some older or existing event folders keep `_Rejects` directly inside them.

A photo moves together with its matching JPG or HEIF and its XMP file, a small file beside the photo that stores stars and other notes. Pickadee does not overwrite a file that is already there. It gives the moved one a different name instead.

## Bring a photo back

1. Open the event and use the **Grid** view (`G`).
2. Choose **Rejected** in the left column.
3. Select the photo.
4. Press **Keep** to mark it as a keeper, or **Put back** to leave it undecided.

If the photo had been moved, its files go back to the folder that holds `_Rejects`.

## Bring a video back

Open the **Videos** view (`V`), select the clip and press **Restore** (`K`).

## Good to know

Undo takes back your decision but leaves a restored file where it is. Files cannot be moved while the library folder is unreachable. A file you deleted from `_Rejects` in Windows cannot be restored by Pickadee.

Related: [How do I get disk space back?](/docs/space/free-space)
"##),
("start/files", r##"---
title: Which photo and video files does Pickadee open?
description: Pickadee opens raw files from Sony, Nikon, Canon, Fujifilm, Olympus, OM System, Panasonic, Pentax and Samsung cameras, DNG, JPG and HEIF photos, and MP4 and MOV videos.
---

# Which photo and video files does Pickadee open?

From a camera card, Pickadee imports raw files, JPG and HEIF photos, and MP4 and MOV videos. A raw file holds the data from the camera's sensor before it is turned into a finished picture.

## Photos on a card

Pickadee looks in the card's `DCIM` folder.

| Kind | File endings |
| --- | --- |
| Raw | `.ARW`, `.NEF`, `.NRW`, `.CR2`, `.CR3`, `.RAF`, `.ORF`, `.RW2`, `.PEF`, `.SRW`, `.DNG` |
| JPG | `.JPG`, `.JPEG` |
| HEIF | `.HIF`, `.HEIC`, `.HEIF` |

A JPG or HEIF with the same name as a raw file, in the same folder, counts as one photo with it. The two are copied and moved together.

HEIF photos need an HEVC decoder in Windows. Pickadee does not include one, and without it those photos cannot be shown.

## Raw files by camera

| Camera | File ending |
| --- | --- |
| Sony | `.ARW` |
| Nikon | `.NEF`, `.NRW` |
| Canon | `.CR2`, `.CR3` |
| Fujifilm | `.RAF` |
| Olympus, OM System | `.ORF` |
| Panasonic | `.RW2` |
| Pentax | `.PEF` |
| Samsung | `.SRW` |
| Cameras, drones and phones that write DNG | `.DNG` |

When Pickadee can't decode a raw's sensor data yet, it shows the picture the camera stored inside the file, with a note naming the camera. The 1:1 view is then that picture and not the sensor's data. This is the case for Fujifilm cameras with an X-Trans sensor, for raws saved smaller than the sensor (Canon's mRAW and sRAW, Sony's smaller sizes), and for Nikon raws saved with High efficiency compression.

A few raws hold no JPEG at all, and have no thumbnail for now: Canon raws taken with HDR PQ on, and the DNG files of some phones and action cameras.

## Videos on a card

Pickadee imports MP4 and MOV videos from `DCIM`. It also imports MP4 clips from the separate clip folder that some cameras use, along with their small preview copy and information file when the card has them.

Video import is on by default. You can turn off **Import videos** in **Settings**, under **Library**.

## Other files

A card import leaves other file types on the card. It does not copy them and it does not delete them.
"##),
("start/first-import", r##"---
title: How do I import my first card?
description: Put the card in a reader, press Import, name the event and start the copy. Pickadee checks each file it copies.
---

# How do I import my first card?

Put your camera card in a card reader and press **Import**. Pickadee copies the new photos and videos into your library and checks each copy.

**Pickadee clears the card after a finished import unless you turn that off.** Read [Can I import without clearing the card?](/docs/card/keep-card) first if you want the files to stay on it.

## Import the card

1. Put the card in the reader. A box for it appears at the bottom of the sidebar, with the number of new photos.
2. Press **Import** on that box.
3. Look at the days Pickadee found. Each new day becomes an event, which is a folder for one shoot.
4. Type an **Event name (optional)**, for example Kingfisher.
5. Check the free space shown above the buttons.
6. Press the **Import** button, which shows how many photos and videos it will bring in.

## While it copies

Press **Keep culling** to hide the panel and start choosing photos. The copy carries on. The photos you gave the most stars in the camera are copied first.

**Stop** ends the import after the current file. A stopped import does not clear the card.

## When it finishes

The panel says how many photos were imported and how many were cleared from the card. Press **Open** to go to the event. If clearing is off, it says the card is safe to eject.

## If the card does not appear

A camera plugged in by USB may use a transfer mode with no drive letter, which Pickadee cannot read. Put the card in a card reader, or switch the camera to its Mass Storage mode if it has one.

Related: [What is an event, and how do I name or join one?](/docs/card/events)
"##),
("start/install", r##"---
title: How do I install Pickadee?
description: Run the setup file on 64-bit Windows, allow it past the unsigned-app warning, then follow the short first-run setup.
---

# How do I install Pickadee?

Download the Pickadee setup file and run it on a 64-bit Windows computer. The first time Pickadee opens, it walks you through a short setup.

## Run the setup file

The installer is not signed yet, so Windows may say it "protected your PC".

1. Run the setup file.
2. If the warning appears, choose **More info**.
3. Choose **Run anyway**.

## First run

1. Leave **Download the models while I set up** ticked. A model is the part of Pickadee that finds the animal, finds a bird's eye or names the species. The download is 1.48 GB.
2. Press **Set up Pickadee**. You can go on with the next steps meanwhile, and pause the download.
3. Under **Library**, press **Browse…** and pick the folder that holds your photos, or will hold them. You can also type its full path and press `Enter`.
4. Check the **Data folder**. Pickadee keeps its catalog there, on this computer. The catalog is its record of your photos and decisions.
5. Press **Continue**. Under **Culling** (choosing which photos to keep), set the **ISO cut-off** and the **Accent** colour. Keepers at or above that ISO are denoised first.
6. Press **Continue**, then **Go to Events**.

Suggestions start once the models are in. The top of the window shows how far the download is.

## Get the models later

Without the models, Pickadee still imports, shows and sorts your photos, but it suggests nothing.

1. Open **Settings**, then **Engine and models**.
2. Press **Download 1.48 GB**. To use models copied from another computer, press **Use a folder…** instead.

If the connection drops or you close Pickadee, the download goes on where it stopped. Pickadee checks every file. If one arrives damaged, press **Try again**.

## What your computer needs

You need about 1.7 GB of free space for the models. If the disk is too full, press **Choose another folder…** and pick one on another disk.

The models run on the graphics card when Pickadee can use it. Otherwise they run on the processor, which is slower.

## After setup

A **Getting started** strip shows four tasks and ticks each one as you do it. You can hide it with the cross.

Related: [How do updates work?](/docs/more/updates)
"##),
("start/library", r##"---
title: Where does Pickadee keep my photos?
description: In the library folder you choose, with one folder per event and your camera's own file names.
---

# Where does Pickadee keep my photos?

Your photos are ordinary files in the library folder you chose during setup, for example a folder in `Pictures\Pickadee`. It can be on this computer or on a network share.

## One folder per event

An event is one shoot. Its folder is named with the first day and the name you typed, such as `2026-05-23_Kingfisher`. Without a name, the folder is the date alone. If that folder name is taken, Pickadee adds a number.

## Inside an event

- `camera` holds the photos from a camera card.
- An action camera gets its own folder beside it.
- `Video` holds that device's videos, with the small preview copies in `Proxy`.
- `_Rejects` holds the rejected photos you have moved out.

Files keep the names your camera gave them. If a different file with the same name is already there, the new one goes into another folder, such as `camera-2`.

## Folders you already had

Pickadee lists the folders at the top of your library as events. Reading them does not move or rename your photos.

## What is stored elsewhere

The catalog, Pickadee's record of your photos and decisions, is in the data folder on this computer. Your photos are not stored inside the catalog.

To open an event's folder, open the event, click its name in the top bar and choose **Open the folder**.

Related: [How do I get disk space back?](/docs/space/free-space)
"##),
]
