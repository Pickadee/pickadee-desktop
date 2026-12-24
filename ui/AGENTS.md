# Interface rules for agents

For anything that touches a screen: `ui/`, and the boards of the design canvas. The rules in the root
[AGENTS.md](../AGENTS.md) hold here too. Paths are from the repository's root.

## Interface rules

- **Design first.** A new screen or a visible change is agreed as a mockup before `ui/src` changes. The maintainer does this on a design canvas ([how it works](../tools/design-export/README.md)). Without access to it, propose a mockup or screenshot in the issue or pull request.
- **Quiet screens.** Short labels and no explaining sentences, repeated counts or status chatter. Prefer an icon or a visual (a bar, a ring) to a word, and a word to a number. Show only the state that applies: no greyed "not exported" tag, no eye inset when there is no subject.
- **The photo comes first.** Give it all the room you can. Every panel can be resized and folded, and in the cull view the side panels start folded.
- **Panels wait for the user.** No panel or drawer opens by itself. One the user opens or folds stays that way, in the next event and after a restart.
- **Keep the photo clear.** Marks on it stay light: corners rather than full boxes, details on hover, never a layer that hides the picture.
- **One job per screen.** The cull view is for culling that event; the life list is for looking up species. Leave out what serves another screen.
- **Consistent everywhere.** One concept gets the same word, control and place in every view ("All, Kept, Rejected" in the grid, the photo and the videos alike). A fold or hide button sits on the part it hides, in the same spot each time. Filters look different from actions.
- **Nothing lost in a redesign.** Keep every piece of information, view and behaviour a screen had unless removing it was asked for, and check that earlier requests for that screen still hold.
- **Never wipe input.** When a form changes (New becomes Join), what the user typed or chose stays.
- **Generic words.** No software brands built in, nothing about one person's setup: "library", not "NAS".
- **Colours come from the theme.** Every colour, marks on the photo included, is a token from `ui/src/app.css` (the accent, `--info`, the text and line greys), never a new hex picked to stand out. The only exceptions are the usual meanings: keep and success are green, reject and errors are red, a warning is amber, whatever the theme. If no token fits, propose one on the design canvas first.
- **Keyboard first.** Culling works without the mouse: after a verdict, the next photo shows by itself.
- **Familiar conventions.** Where Windows or common photo and video software has a usual form (copy progress, playback speeds, F11), use it.

### Designing

- **Look before drawing.** Read the canvas's boards, and its "Proposal:" boards in `docs/design/canvas/project/canvas.json`, for one that already covers the request.
- **Several real options.** Offer distinct, inventive variants, not one safe one. When asked for more, keep the earlier proposals on the canvas and add beside them.
- **Real data on the canvas.** Boards show real events and photos that load (canvas images are uploaded assets, see the README). The copies in this repo stay neutral: no private names, places or paths.
- **A question is usually a request.** "The fold button should be on the left, isn't it?" means: say why in a line, then draw it.
- **One report, a full sweep.** When one piece of clutter or inconsistency is pointed out, look through every screen for the same kind and fix all of them.
- **Review with a design skill.** For a UI review or an open UX question, use the `impeccable` skill (or another dedicated design skill) and follow its findings.
- **Images on request.** When asked to "send the image", render the boards at high resolution and send the file, not only a link.
- **Back in step.** Once a change is built, update its boards, and the design-system tokens if they moved, and publish only the changed files.

## Commands

Everything the user can do has a name, and one list holds those names. The window's keys and buttons, and any program
or agent that drives Pickadee, run the same commands, so none of them can do something the others can't. The list is
`ui/src/lib/commands.ts`, modelled on LightCraft's. Cull is on it; the other screens join it later.

1. **An action starts as a command,** before its button or key: an id (`burst.accept`: the thing, then the verb), a label,
   the views it works in, its settings, its keys, when it can't run (`off`), and what it does (`run`).
2. **The screen only runs commands.** A button calls `run("burst.accept")`; a component below Cull calls `oncommand`. A key
   goes in the command's `keys`, never in a `keydown` handler. No `onclick` in Cull changes a photo, a filter or the view
   by itself. A mouse gesture may, when it only arranges the window (dragging an edge) or a command gives the same result
   (Shift+click and `photo.select`). Still outside the list, and not an example to follow: moving and putting back rejects,
   exporting, scenes, opening a stack, Show in folder and Open in the default player.
3. **It works without the mouse or the eyes.** What it acts on is in its settings or is the photo, clip or selection on
   screen: never what is hovered, focused or open in a menu.
4. **It never pretends.** `off` says in plain words why it can't run now. A `run` that did nothing returns why.
5. **Settings are flat and described:** text, numbers or a list of them, each with `about` and its limits (`of`, `min`,
   `max`). `runCommand` refuses the wrong ones, so `run` doesn't check them again.
6. **One idea, one command.** `photo.keep` keeps in the photo, the grid and the videos: extend it instead of adding
   `clip.keep`. Beside a toggle (`zoom.toggle`), offer the state itself where it matters (`zoom.fit`, `zoom.eye`).
7. **An id stays** once it has been in an installer: scripts and agents call it. A label may change.
8. **The list knows no screen.** `commands.ts` imports no component, no Svelte state and nothing that touches the page. It acts
   through `CullHost`, which `Cull.svelte` fills in, so Node tests every command without a window.
9. **The hard rules hold for every command,** whoever runs it.

To add one: write it in `commands.ts`, and its `CullHost` part in `Cull.svelte` if it needs a new one; give a photo-view key
its row in `keys.ts`, which the `?` list and Settings read; test it in `ui/tests/commands.test.ts`; and add its key and its button
to `tools/scenarios/mock-cull-commands.txt`. The tests fail on a key used twice, a key on no list, and an id that doesn't exist.

## Code

- Put UI logic in plain `ui/src/lib/*.ts` files, where Node can test it, and keep components thin.

## Checking a visible change

- **Look at visible changes rendered,** in the mock or the real app, at 1440x900 and at the 1024x700 minimum. Passing tests don't show a broken screen.
- **Never open Edge: use the default browser.** A tool that needs one gets it from `defaultBrowser()` in
  [tools/ui-sweep/cdp.mjs](../tools/ui-sweep/cdp.mjs), headless and with a profile of its own. No script names a browser's path.
- **Proof before a build.** For a visible change, write the request's parts to `data\dev\ui-sweep\request.json`
  (format in [tools/ui-sweep/README.md](../tools/ui-sweep/README.md)), run the sweep, and send the maintainer its proof
  page: each part beside the screen that shows it, what changed since the approved screens, faults, keyboard
  recordings. After they say go, approve the new screens (`sweep.mjs --approve`). That go isn't a request for an installer.
- **A visible change is done when its scenario exists and passes.** `node tools\scenarios\run.mjs [name]` builds a developer app, drives it on its own folders (or the mock) and screenshots each step; `--accept [name]` keeps the new screenshots, after a person has looked at them ([tools/scenarios/README.md](../tools/scenarios/README.md)).
- **A repeated correction becomes a check.** Add it to the screen's `expect` list in `tools/ui-sweep/screens.json`,
  so a redesign that drops it fails the sweep.
