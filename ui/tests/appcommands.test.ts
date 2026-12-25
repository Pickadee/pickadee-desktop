// The app's command list (appcommands.ts): its keys on any keyboard, what stops a command, and that
// every command a screen names is in one of the two lists.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { APP, APP_LIST, appCommandOf, type AppHost } from "../src/lib/appcommands.ts";
import { command, CULL } from "../src/lib/commands.ts";
import { wrongParams } from "../src/lib/registry.ts";

/** An app that notes what it is asked; a part it isn't given is a screen that doesn't show. */
function app(over: Record<string, unknown> = {}) {
  const did: string[] = [];
  const part = (name: string, known: Record<string, unknown> = {}): any =>
    new Proxy(known, { get: (t, k) => (k in t ? t[k as string] : (...a: unknown[]) => (did.push([name + String(k), ...a.map((x) => JSON.stringify(x))].join(" ")), null)) });
  const off = { events: null, drawer: null, lifeList: null, settings: null, report: null, setup: null };
  const state = { view: "home", veiled: false, settingsOpen: false, event: null, open: [], accents: ["#DCAE7C"], results: false, updateReady: false, removing: null, ...off };
  return { h: part("", { ...state, ...over }) as AppHost, did, part };
}
const key = (k: string, code: string, mods = "") => ({ key: k, code, ctrlKey: mods.includes("c"), altKey: mods.includes("a"), shiftKey: mods.includes("s"), metaKey: false });
const runs = (k: string, code: string, mods = "", view: Parameters<typeof appCommandOf>[0] = "any") => appCommandOf(view, key(k, code, mods))?.command.id ?? null;

// ----- The lists
const ids = [...APP, ...CULL].map((c) => c.id);
assert.equal(new Set(ids).size, ids.length, "an id names one command, in both lists");
for (const c of APP)
  for (const by of [c.keys, c.also])
    for (const [view, keys] of Object.entries(by ?? {}))
      for (const [k, params] of Object.entries(keys)) {
        assert.equal(wrongParams(c, params), null, `${c.id}'s key ${k}`);
        if (view !== "any") continue;
        // One that works on every screen would run a second command there.
        assert.ok(k.startsWith("ctrl+"), `${k} works in every field, so it takes Ctrl`);
        for (const o of CULL) for (const v of Object.values({ ...o.keys, ...o.also })) assert.ok(!(k in v), `${k} runs ${c.id} and ${o.id}`);
      }

// A screen that names a command that isn't there would do nothing, and say nothing.
const src = new URL("../src/", import.meta.url);
const named = new Set<string>();
for (const file of (readdirSync(src, { recursive: true }) as string[]).filter((f) => f.endsWith(".svelte") || /[\\/]models\.ts$/.test(f)))
  for (const [, id] of readFileSync(new URL(file.replaceAll("\\", "/"), src), "utf8").matchAll(/(?:run|command|answer|act)\(\s*(?:[^"()]*[?:]\s*)?"([a-zA-Z]+\.[a-zA-Z]+)"|\["(models\.\w+)"/g)) {
    if (!id) continue;
    named.add(id);
    assert.ok(command(id) ?? APP_LIST.get(id), `${file} runs ${id}, which is no command`);
  }
assert.ok(named.size > 80, `the screens run commands (${named.size})`);

// ----- Keys
assert.equal(runs("k", "KeyK", "c"), "search.focus");
assert.equal(runs("F", "KeyF", "cs"), "search.focus");
assert.equal(runs("f", "KeyF", "c"), null);
assert.equal(runs("Tab", "Tab", "c"), "event.next");
assert.equal(runs("Tab", "Tab", "cs"), "event.previous");
assert.equal(runs("w", "KeyW", "c"), "event.close");
assert.equal(runs("W", "KeyW", "c"), "event.close", "with Caps Lock too");
assert.equal(runs("w", "KeyW", "ca"), null, "AltGr writes a sign");
assert.equal(runs("w", "KeyW", "cs"), null);
assert.equal(runs("w", "KeyW"), null);
assert.deepEqual(appCommandOf("any", key("5", "Digit5", "c"))?.params, { place: 5 });
assert.equal(runs("1", "Numpad1", "c"), "go.events");
// A French keyboard: its digits need Shift, its W is where Z is, its comma where M is.
assert.equal(runs("&", "Digit1", "c"), "go.events");
assert.equal(runs("z", "KeyW", "c"), null, "Ctrl+Z undoes, and closes nothing");
assert.equal(runs("w", "KeyZ", "c"), "event.close");
assert.equal(runs(",", "KeyM", "c"), "settings.toggle");
// One whose letters aren't Latin.
assert.equal(runs("ц", "KeyW", "c"), "event.close");
assert.equal(runs("А", "KeyF", "cs"), "search.focus");
// / is each screen's own.
assert.equal(runs("/", "Slash", "", "home"), "search.focus");
assert.equal(runs("/", "Slash", "", "lifelist"), "lifeList.focusSearch");
assert.equal(runs("/", "Slash", "", "cull"), null);
assert.equal(runs("ArrowUp", "ArrowUp", "", "lifelist"), "lifeList.up");

// ----- Running one
const run = async (h: AppHost, id: string, p?: Record<string, unknown>) => (await APP_LIST.run(h, id, p)) ?? "ran";
{
  // On the event asked for, else the one on screen.
  const { h, did } = app({ event: 3, open: [3, 4] });
  for (const [id, p] of [["event.rescan"], ["event.rescan", { event: 8 }], ["event.close"], ["event.close", { event: 4 }], ["event.jump", { place: 3 }], ["event.rename", { name: " Kingfisher " }]] as const)
    assert.equal(await run(h, id, p), "ran", id);
  assert.deepEqual(did, ["rescan 3", "rescan 8", "closeEvent 3", "closeEvent 4", "jump 3", 'rename 3 "Kingfisher"']);
}
{
  // Ctrl+W: Settings is the layer on top.
  const { h, did } = app({ event: 3, open: [3], settingsOpen: true });
  await run(h, "event.close");
  assert.deepEqual(did, ["closeSettings"]);
}
{
  const { h, did } = app({ open: [3], hasCard: () => false });
  for (const [id, p, why] of [
    ["event.fly", {}, /no command/],
    ["event.rescan", {}, /No event is on screen/],
    ["event.close", { event: 9 }, /isn't open/],
    ["event.jump", { place: 3 }, /1 event is open/],
    ["event.jump", { place: 1 }, /out of range/],
    ["event.confirmRemove", {}, /No event is about to be removed/],
    ["card.open", { card: "E:\\" }, /No such card/],
    ["card.import", {}, /No card is open/],
    ["search.find", { text: "  " }, /nothing to search/],
    ["search.part", { part: "all" }, /Search, not in Events/],
    ["lifeList.show", { show: "seen" }, /the Life list, not in Events/],
    ["lifeList.species", {}, /No species is selected/],
    ["settings.iso", {}, /no command/],
    ["settings.isoCutoff", { iso: 3200 }, /Settings is closed/],
    ["settings.clearCard", { on: "yes" }, /true or false/],
    ["report.save", {}, /Privacy/],
    ["update.restart", {}, /No update/],
    ["setup.next", {}, /the first setup, not in Events/],
  ] as const)
    assert.match(await run(h, id, p), why, id);
  assert.deepEqual(did, [], "a command that can't run does nothing");
}
{
  // Under a dialog only its own commands work, and the sidebar.
  const { h, did } = app({ veiled: true, removing: 3, event: 3, open: [3] });
  for (const id of ["go.events", "event.close", "settings.toggle", "search.focus", "event.remove"]) assert.match(await run(h, id), /dialog/, id);
  await run(h, "sidebar.toggle");
  await run(h, "event.confirmRemove");
  assert.deepEqual(did, ["toggleSidebar", "remove"]);
}
{
  const { did, part } = app();
  const s = app({ settings: part("settings.") });
  assert.equal(await run(s.h, "settings.starsFrom", { percents: [] }), "ran");
  assert.equal(await run(s.h, "settings.starsFrom", { percents: [20, 40, 60, 80] }), "ran");
  assert.match(await run(s.h, "settings.starsFrom", { percents: [20, 40, 30, 80] }), /rise/);
  assert.match(await run(s.h, "settings.names", { languages: [] }), /at least one/);
  assert.match(await run(s.h, "settings.names", { languages: ["fr", "fr"] }), /each once/);
  assert.match(await run(s.h, "settings.accent", { color: "#FF00FF" }), /accents are/);
  assert.equal(await run(s.h, "settings.clearCard"), "ran");
  assert.equal(await run(s.h, "settings.clearCard", { on: false }), "ran");
  assert.deepEqual(did, [
    'settings.suggest {"stars_from":null}',
    'settings.suggest {"stars_from":[20,40,60,80]}',
    'settings.turn "clear_card_after_import" ',
    'settings.turn "clear_card_after_import" false',
  ]);
}
{
  // An import: only the days on the card, and what the drawer refuses.
  const drawer = app();
  const { h } = app({ drawer: drawer.part("", { days: () => ["2026-10-28"], into: () => "Photos can't be added to that event." }) });
  assert.match(await run(h, "card.name", { day: "2026-10-29", name: "Pyrenees" }), /2026-10-28/);
  assert.equal(await run(h, "card.name", { day: "2026-10-28", name: "Pyrenees" }), "ran");
  assert.match(await run(h, "card.into", { day: "2026-10-28", event: 4 }), /can't be added/);
  assert.deepEqual(drawer.did, ['name "2026-10-28" "Pyrenees"']);
}
{
  // What fails later says why, whatever it threw.
  const { h } = app({ checkForUpdate: () => Promise.reject(new Error("No connection.")), lookAgain: () => Promise.reject("The folder is gone.") });
  assert.equal(await run(h, "update.check"), "No connection.");
  assert.equal(await run(h, "events.lookAgain"), "The folder is gone.");
}

console.log("app commands: ok");
