# Interface rules for agents

For anything that touches a screen. The rules in the root
[AGENTS.md](../AGENTS.md) hold here too. Paths are from the repository's root.

## Interface rules

- **Design first.** A new screen or a visible change is agreed as a mockup before `ui/src` changes. Propose the mockup or a screenshot in the issue.
- **Quiet screens.** Short labels and no explaining sentences, repeated counts or status chatter. Prefer an icon or a visual (a bar, a ring) to a word, and a word to a number. Show only the state that applies: no greyed "not exported" tag, no eye inset when there is no subject.
- **The photo comes first.** Give it all the room you can. Every panel can be resized and folded, and in the cull view the side panels start folded.
- **Panels wait for the user.** No panel or drawer opens by itself. One the user opens or folds stays that way, in the next event and after a restart.
- **Keep the photo clear.** Marks on it stay light: corners rather than full boxes, details on hover, never a layer that hides the picture.
- **One job per screen.** The cull view is for culling that event; the life list is for looking up species. Leave out what serves another screen.
- **Consistent everywhere.** One concept gets the same word, control and place in every view ("All, Kept, Rejected" in the grid, the photo and the videos alike). Lists sit on the same side in the photo, the grid and the videos, and a layout change to one view goes to the others in the same work. A fold or hide button sits on the part it hides, in the same spot each time. Filters look different from actions.
- **Nothing lost in a redesign.** Keep every piece of information, view and behaviour a screen had unless removing it was asked for, and check that earlier requests for that screen still hold.
- **Never wipe input.** When a form changes (New becomes Join), what the user typed or chose stays.
- **Generic words.** No software brands built in, nothing about one person's setup: "library", not "NAS".
- **Colours come from the theme.** Every colour, marks on the photo included, is a token from `ui/src/app.css` (the accent, `--info`, the text and line greys), never a new hex picked to stand out. The only exceptions are the usual meanings: keep and success are green, reject and errors are red, a warning is amber, whatever the theme. If no token fits, propose one with the mockup.
- **Keyboard first.** Culling works without the mouse: after a verdict, the next photo shows by itself.
- **Familiar conventions.** Where Windows or common photo and video software has a usual form (copy progress, playback speeds, F11), use it.
- **One report, a full sweep.** When one piece of clutter or inconsistency is pointed out, look through every screen for the same kind and fix all of them.

## Commands

Everything the user can do has a name, and two lists hold those names. The window's keys and buttons, and any program
or agent that drives Pickadee, run the same commands, so none of them can do something the others can't.

| File in `ui/src/lib/` | What it holds |
|---|---|
| `commands.ts` | Cull's commands, which act through `CullHost` (`Cull.svelte` and the parts it hands out) |
| `appcommands.ts` | Every other screen's, and the keys that work everywhere, which act through `AppHost` |
| `app.svelte.ts` | The app's side of `AppHost`, and `run(id, params)`, the one door to both lists |
| `registry.ts` | What a command is, and how one is found, checked and run |

1. **An action starts as a command,** before its button or key: an id (`burst.accept`: the thing, then the verb), a label,
   the views it works in, its settings, its keys, when it can't run (`off`), and what it does (`run`).
2. **The screen only runs commands.** A button calls `run("burst.accept")`; a component below Cull calls `oncommand`, and one
   shared by several screens calls back to its screen. A key goes in the command's `keys`, never in a `keydown` handler. No
   `onclick` changes a photo, an event, a filter, a setting or the screen by itself.
3. **What isn't a command:** opening or closing a menu, a list or a popover, moving the focus, hovering, typing in a field
   (the command takes the finished text), browsing folders in a dialog (the command takes the folder), and dragging an edge.
   A mouse gesture may act by itself when a command gives the same result (Shift+click and `photo.select`).
4. **It works without the mouse or the eyes.** What it acts on is in its settings or is the photo, clip, event or selection
   on screen: never what is hovered, focused or open in a menu.
5. **It never pretends.** `off` says in plain words why it can't run now. A `run` that did nothing, or that failed, returns
   why; `null` means it is done. A button that shows its own error reads that answer. `run(id, params)` waits until
   the catalog has what the command changed, and gives its refusal. With nothing to
   answer, write `void h.setView("grid")`: the type check refuses a `run` that would pass on what the host returned.
6. **Settings are flat and described:** text, numbers, true or false, or a list of texts or numbers, each with `about` and its
   limits (`of`, `min`, `max`). The list refuses the wrong ones, so `run` doesn't check them again.
7. **One idea, one command.** `photo.keep` keeps in the photo, the grid and the videos: extend it instead of adding
   `clip.keep`. Beside a toggle (`zoom.toggle`), offer the state itself where it matters (`zoom.fit`, `zoom.eye`).
8. **An id stays** once it has been in an installer: scripts and agents call it. A label may change.
9. **The lists know no screen.** They import no component, no Svelte state and nothing that touches the page, so Node tests
   every command without a window. What only a screen can do is a part of the host, which the screen gives while it shows:
   `onMount(() => fill("lifeList", { … }))`.
10. **The hard rules hold for every command,** whoever runs it. One that needs a confirmation on screen opens it, and
    another command answers (`event.remove`, `event.confirmRemove`).

To add one: write it in its list, and its part of the host if it needs a new one; give a photo-view key, or one that works
everywhere, its row in `keys.ts`, which the `?` list and Settings read; test it in `ui/tests/commands.test.ts` or
`appcommands.test.ts`; and add its key and its button to `tools/scenarios/mock-cull-commands.txt` or
`mock-app-commands.txt`. The tests fail on a key used twice, a key on no list, and an id that doesn't exist.

## Code

- Put UI logic in plain `ui/src/lib/*.ts` files, where Node can test it, and keep components thin.

## Checking a visible change

- **Look at visible changes rendered,** in the mock or the real app, at 1440x900 and at the 1024x700 minimum. Passing tests don't show a broken screen.
- **Never open Edge: use the default browser.** A tool that needs one gets it from `defaultBrowser()` in
  [tools/ui-sweep/cdp.mjs](../tools/ui-sweep/cdp.mjs), headless and with a profile of its own. No script names a browser's path.
- **Sweep the screens.** `node tools\ui-sweep\sweep.mjs` checks every screen on the mock and writes a proof page with
  what changed ([tools/ui-sweep/README.md](../tools/ui-sweep/README.md)). `.\scripts\verify.ps1` runs it after an interface change.
- **A visible change is done when its scenario exists and passes.** `node tools\scenarios\run.mjs [name]` builds a developer app, drives it on its own folders (or the mock) and screenshots each step; `--accept [name]` keeps the new screenshots, after a person has looked at them ([tools/scenarios/README.md](../tools/scenarios/README.md)).
- **A repeated correction becomes a check.** Add it to the screen's `expect` list in `tools/ui-sweep/screens.json`,
  so a redesign that drops it fails the sweep.
