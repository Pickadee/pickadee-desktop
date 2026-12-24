// The keys the screens name (keys.ts): the list on ? and Settings agree, and every key the
// command list has for the photo view is in both.
import assert from "node:assert/strict";
import { CULL } from "../src/lib/commands.ts";
import { caps, SETTINGS_KEYS, SHEET } from "../src/lib/keys.ts";

const sheet = SHEET.flatMap((c) => c.keys.map(([cap]) => cap));
const settings = SETTINGS_KEYS.flatMap(([k]) => k.split(" · "));

assert.equal(new Set(sheet).size, sheet.length, "a key is listed once");
assert.equal(new Set(settings).size, settings.length, "Settings lists a key once");
for (const cap of sheet) assert.ok(settings.includes(cap), `Settings' Keyboard lists ${cap}`);

assert.equal(caps("photo.rate"), "1–5");
assert.equal(caps("eye.nudge"), "Alt ← →");
assert.equal(caps("burst.keepOnly"), "Shift K");
assert.equal(caps("zoom.in", "zoom.out"), "+ −");

// A key on neither list: give it a row, or put it under `also`. A plain key may share its row ("← →").
const lists = (list: string[], cap: string) => list.includes(cap) || list.some((row) => !/Ctrl|Alt|Shift/.test(row) && row.split(" ").includes(cap));
for (const c of CULL.filter((c) => c.keys?.photo)) {
  assert.ok(lists(settings, caps(c.id)), `Settings lists ${c.id} (${caps(c.id)})`);
  // Shift+F is in Settings only.
  if (c.id !== "filter.previous") assert.ok(lists(sheet, caps(c.id)), `? lists ${c.id} (${caps(c.id)})`);
}

console.log("keys: ok");
