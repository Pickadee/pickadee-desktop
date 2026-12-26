# Screen sweep and proof page

Checks the drawn screens before any build, on the mock UI, and writes a page that shows the maintainer what
was built. Spec: `docs/superpowers/specs/2026-12-18-verification-workflow.md`. No packages: the default
browser, headless, over the DevTools protocol, from Node 22. It must be built on Chromium.

```powershell
python tools\ui-sweep\real_photos.py samples               # once: real photos for the mock (git-ignored)
npm run dev                                                 # or .\scripts\verify.ps1, which starts its own
node tools\ui-sweep\sweep.mjs --base http://127.0.0.1:1420  # every screen; --only cull-photo,lifelist for some
node tools\ui-sweep\sweep.mjs --approve                     # after the maintainer's go: the new reference
```

Output in `data\dev\ui-sweep\latest\`: `proof.html`, the screenshots, `report.json`. The approved screens are in
`data\dev\ui-sweep\approved\` of the main checkout, and a worktree uses and updates them there. A run fails on a new fault, a failing checklist item or a failing request part.
A visual change doesn't fail it: it is shown on the proof page for a person to judge.

## What it checks on each screen, at 1440x900 and 1024x700

- a control covered by something else, or out of the window with no way to scroll to it;
- controls behind a drawer or dialog that can still take focus;
- a page with nothing on it;
- text cut by its box without an ellipsis;
- colours that are not theme tokens;
- errors in the console, and missing files;
- the screen's checklist in `screens.json`, and the `everywhere` list;
- notices, not failures: the same count shown twice, explaining sentences, the number of words.

A fault the approved run already had is listed as known and doesn't fail the run.

## screens.json

Each screen has a `query` (the mock's `?screen=` and `?scenario=` switches), optional `steps` (`click:<aria-label,
text or .class>`, `key:<key>` such as `key:x` or `key:shift+X`, `wait:<ms>`), `record: true` for a keyboard
recording, and `expect`: items written from the maintainer's corrections, each a script that returns true when
it holds.

## The request: data\dev\ui-sweep\request.json

Written for each visible change, from the maintainer's own words, one part per thing they asked for:

```json
{
  "text": "the maintainer's message",
  "parts": [
    { "part": "The column is folded when Cull opens", "screen": "cull-photo", "size": 1440,
      "js": "!!document.querySelector('aside.edge[aria-label=Views]')" },
    { "part": "Shift+X rejects the whole burst", "screen": "cull-reject-burst", "note": "See the recording." }
  ]
}
```

A part with `js` is checked; one without is shown for the maintainer to look at. A part no screen shows is a
part not done. Delete the file when the change is approved, or the next proof page shows the old request.

## Limits

The mock draws what `mock.ts` returns: real photos, but made-up names, boxes and eye marks. Raw decoding, the
engine, file moves, imports and the window frame need the real app (`npm run tauri dev`) and its own screenshots.
