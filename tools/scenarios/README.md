# Scenarios

Saved checks that drive the app built from this tree, look at its screen, its catalog and its files, and
screenshot each checkpoint at 1440x900 and 1024x700. One `.txt` file per scenario.

```powershell
node tools\scenarios\run.mjs                    # builds, then runs them all
node tools\scenarios\run.mjs cull-keys          # one
node tools\scenarios\run.mjs --no-build         # the app already built
node tools\scenarios\run.mjs --accept cull-keys # after looking: its screenshots become the reference
```

Needs Node 22, Python with Pillow (it draws the fixture card, `fixture_card.py`) and, for mock scenarios,
a default browser built on Chromium. Each run gets fresh data, library and card folders under `data\dev\scenarios\runs\<name>`,
never a configured or installed Pickadee's; the app is asked where it is before anything is touched. It runs
with `PICKADEE_ENGINE_CPU`, `PICKADEE_DEV_OFFLINE` and no models.

Results are in `data\dev\scenarios\latest\` (`report.html` shows a changed screenshot beside the accepted
one). Accepted screenshots are in `data\dev\scenarios\accepted\`, local to this computer: nothing is accepted by
itself. Exit code 1: a step failed; 3: all steps passed but a screenshot differs.

## Writing one

```
runs: app            # or mock: the UI alone in a browser, no engine, no real files
fixture: card        # card: a card is in; library: it is already imported; none
query: ?screen=...   # mock only

click <aria-label, text or title of a button>
hover <css selector>
key <x | shift+X | ctrl+z | ArrowRight | Enter | Space>
fill <field's label or placeholder> = <text>
expect <text on screen>
expect-not <text>
expect-js <expression that must be true>
expect-files <glob under the run's folder> = <count>
expect-sql <select of one value> = <value>
delete-files <glob in the run's library>   # gone from the disk, as if deleted in Explorer
leave-and-return     # the app's window minimised, then back in front
remember             # note every file in the library and on the card
expect-kept          # each is still there, byte for byte
shot <name>
sleep <ms>
```

Every `click`, `fill` and `expect` retries for 20 s, so `sleep` is rarely needed.
