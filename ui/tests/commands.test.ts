// Cull's command list (commands.ts): what a key runs, what stops a command, and its settings.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { command, commandOf, CULL, runCommand, runSaved, whyNot, wrongParams, type CullHost } from "../src/lib/commands.ts";

/** A Cull that notes what it is asked. */
function cull(over: Record<string, unknown> = {}) {
  const did: string[] = [];
  /** What `known` has, and any other method, which only notes its call. */
  const part = (name: string, known: Record<string, unknown>): any =>
    new Proxy(known, { get: (t, k) => t[k as string] ?? (k in t ? null : (...a: unknown[]) => void did.push([name + String(k), ...a].join(" "))) });
  const grid = part("grid.", { deciding: () => true, canBack: () => true });
  const clips = part("clips.", { clip: () => 7, playable: () => true, canBack: () => true, show: (id: number) => id === 7 });
  const exports = part("exports.", { asking: null, busy: false });
  const state = { view: "photo", photo: 1, marking: false, bursts: 2, selected: [], videos: 1, finer: [], hasMark: false, grid, clips, exports };
  const answers = { has: (id: number) => id < 10, canBack: () => false, whyNotAccept: () => null };
  return { h: part("", { ...state, ...answers, ...over }) as CullHost, did };
}
const key = (k: string, mods = "") => ({ key: k, ctrlKey: mods.includes("c"), altKey: mods.includes("a"), shiftKey: mods.includes("s"), metaKey: mods.includes("m") });
const runs = (view: "photo" | "grid" | "videos", k: string, mods = "") => commandOf(view, key(k, mods))?.command.id ?? null;

// ----- The list itself
assert.equal(new Set(CULL.map((c) => c.id)).size, CULL.length, "an id names one command");
for (const view of ["photo", "grid", "videos"] as const) {
  const seen = new Map<string, string>();
  for (const c of CULL) {
    for (const [k, params] of Object.entries({ ...c.keys?.[view], ...c.also?.[view] })) {
      assert.ok(!seen.has(k), `${view}: ${k} runs ${seen.get(k)} and ${c.id}`);
      seen.set(k, c.id);
      assert.ok(c.views.includes(view), `${c.id} has a key in ${view} but doesn't work there`);
      assert.equal(wrongParams(c, params), null, `${c.id}'s key ${k}`);
    }
  }
}

// A screen that names a command that isn't there would do nothing, and say nothing.
const groups = [...new Set(CULL.map((c) => c.id.split(".")[0]))].join("|");
for (const file of ["views/Cull", "components/EventGrid", "components/CullVideos"]) {
  const ids = [...readFileSync(new URL(`../src/${file}.svelte`, import.meta.url), "utf8").matchAll(new RegExp(`"((?:${groups})\\.\\w+)"`, "g"))].map((m) => m[1]);
  assert.ok(ids.length, `${file} runs commands`);
  for (const id of ids) assert.ok(command(id), `${file} runs ${id}, which is no command`);
}

// ----- Keys
assert.equal(runs("photo", "k"), "photo.keep");
assert.equal(runs("photo", "K", "s"), "burst.keepOnly");
assert.equal(runs("photo", "K"), "photo.keep", "with Caps Lock too");
assert.equal(runs("photo", "Z", "s"), "zoom.toggle", "Shift doesn't count where it has no key of its own");
assert.equal(runs("photo", "3", "s"), "photo.rate", "a keyboard whose digits need Shift");
assert.equal(runs("photo", "+", "cs"), "zoom.in");
assert.equal(runs("photo", "c", "c"), "photo.copyJpeg");
assert.equal(runs("photo", "C", "cs"), null, "Ctrl+Shift+C is another shortcut");
assert.equal(runs("photo", "Z", "cs"), "edit.redo");
assert.equal(runs("photo", "z", "m"), "edit.undo");
assert.equal(runs("photo", "k", "a"), null);
assert.equal(runs("photo", "g"), "view.grid");
assert.equal(runs("grid", "g"), "view.photo");
assert.equal(runs("grid", "v"), "view.videos");
assert.equal(runs("grid", "ArrowRight"), null);
assert.equal(runs("videos", "f"), "view.fullScreen");
assert.deepEqual(commandOf("videos", key("ArrowLeft", "s"))?.params, { seconds: -5 });
assert.deepEqual(commandOf("photo", key("4"))?.params, { stars: 4 });

// ----- Running one
{
  const { h, did } = cull();
  assert.equal(runCommand(h, "photo.rate", { stars: 4 }), null);
  assert.equal(runCommand(h, "photo.keep"), null);
  assert.equal(runCommand(h, "photo.keep", { what: "photo" }), null);
  assert.equal(runCommand(h, "burst.show", { burst: 2 }), null);
  assert.deepEqual(did, ["rate 4", "move keep true", "move keep false", "pickBurst 1"]);
}
{
  const { h, did } = cull();
  for (const [id, p, why] of [
    ["photo.fly", {}, /no command/],
    ["photo.rate", {}, /needs stars/],
    ["photo.rate", { stars: 6 }, /out of range/],
    ["photo.rate", { stars: 2.5 }, /whole/],
    ["photo.rate", { stars: "2" }, /number/],
    ["photo.rate", { stars: 2, photo: 3 }, /has no photo/],
    ["photo.keep", { toString: 1 }, /has no toString/],
    ["filter.show", { show: "best" }, /one of/],
    ["photo.select", { photos: 3 }, /list/],
    ["photo.select", { photos: [3, 99] }, /no such photo/],
    ["photo.show", { photo: 99 }, /no such photo/],
    ["burst.show", { burst: 3 }, /2 bursts/],
    ["video.play", {}, /not in photo/],
    ["view.back", {}, /nothing/],
    ["eye.reset", {}, /no mark/],
  ] as const)
    assert.match(runCommand(h, id, p) ?? "ran", why, id);
  assert.deepEqual(did, [], "a command that can't run does nothing");
}
{
  const { h, did } = cull({ photo: null });
  for (const c of CULL) if (c.id.startsWith("burst.") && !c.params) assert.match(whyNot(h, c) ?? "", /No photo/, c.id);
  assert.match(runCommand(h, "photo.keep") ?? "", /No photo/);
  assert.deepEqual(did, []);
}
{
  // Space says on screen why there is nothing to accept, so it runs all the same.
  const { h, did } = cull({ whyNotAccept: () => "No suggestion." });
  assert.equal(whyNot(h, command("photo.accept")!), "No suggestion.");
  assert.equal(runCommand(h, "photo.accept"), "No suggestion.");
  assert.deepEqual(did, ["accept"]);
}
{
  // The same command acts on what the view shows.
  const clips = cull({ view: "videos" });
  runCommand(clips.h, "photo.keep");
  runCommand(clips.h, "edit.undo");
  runCommand(clips.h, "view.back");
  assert.deepEqual(clips.did, ["clips.keep", "clips.undo undo", "clips.back"]);
  const none = cull({ view: "grid" });
  assert.match(runCommand(none.h, "photo.keep") ?? "", /selected/);
  const some = cull({ view: "grid", selected: [4, 5] });
  runCommand(some.h, "photo.keep");
  runCommand(some.h, "photo.open");
  assert.deepEqual(some.did, ["grid.decide keep", "show 4"]);
}
{
  // What a dialog or the selection must allow first.
  const { h, did } = cull({ view: "grid", selected: [4, 5] });
  h.grid!.rejectsSelected = () => 0;
  h.grid!.rejectsLeft = () => 0;
  h.grid!.sceneKeys = () => [];
  for (const [id, p, why] of [
    ["rejects.putBack", { to: "keep" }, /No reject is selected/],
    ["rejects.move", {}, /No reject is left/],
    ["scene.move", {}, /doesn't group/],
    ["export.answer", { version: "denoised" }, /./],
    ["export.cancel", {}, /No export waits/],
    ["photo.showInFolder", { photos: [99] }, /no such photo/],
  ] as const)
    assert.match((runCommand(h, id, p) as string | null) ?? "ran", why, id);
  assert.deepEqual(did, [], "nothing moved, nothing sent");
  h.grid!.rejectsSelected = () => 2;
  h.grid!.rejectsLeft = () => 2;
  assert.equal(runCommand(h, "rejects.putBack", { to: "keep" }), null);
  assert.equal(runCommand(h, "rejects.move"), null);
  assert.equal(runCommand(h, "photo.showInFolder"), null);
  assert.deepEqual(did, ["grid.putBack keep", "grid.moveRejects", "showInFolder 4,5"]);
}
{
  // Done means saved: it waits for its own change, and says why when the catalog refuses it.
  const wait = (answer: string | null) => new Promise<string | null>((r) => setTimeout(() => r(answer), 5));
  const { h } = cull({ saving: Promise.resolve("An older change failed.") });
  assert.equal(await runSaved(h, "look.lens"), null, "one that changes nothing doesn't answer for the change before");
  (h as any).move = () => void ((h as any).saving = wait("The catalog is read-only."));
  assert.equal(await runSaved(h, "photo.keep"), "The catalog is read-only.");
  (h as any).move = () => void ((h as any).saving = wait(null));
  assert.equal(await runSaved(h, "photo.keep"), null);
}

console.log("commands: ok");
