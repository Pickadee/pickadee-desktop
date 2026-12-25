import assert from "node:assert/strict";
import { modelsChip, modelsView, shows, sizeOf, timeLeft, waiting } from "../src/lib/models.ts";

// The models' download in words: the setup's line, Settings' row and the title bar's chip.

const parts = [
  { part: "animal", done: 225e6, total: 225e6 },
  { part: "species", done: 187e6, total: 682e6 },
  { part: "search", done: 0, total: 574e6 },
];
const base = { enabled: true, parts, done: 412e6, total: 1481e6, secondsLeft: null, folder: String.raw`c:\Data\models` };
type Report = NonNullable<Parameters<typeof modelsView>[0]>;
const of = (s: Record<string, unknown>) => ({ ...base, ...s }) as unknown as Report;

assert.equal(sizeOf(412e6), "412 MB");
assert.equal(sizeOf(1481e6), "1.48 GB");
assert.equal(sizeOf(999.9e6), "1.00 GB", "never 1000 MB");
assert.equal(sizeOf(900e6, 1.48e9), "0.90 GB", "two sizes compared are in one unit");

assert.equal(timeLeft(null), null);
assert.equal(timeLeft(60), "Less than a minute left");
assert.equal(timeLeft(61), "About 2 min left");
assert.equal(timeLeft(3 * 3600), "About 3 h left");

const words = (r: Report) => {
  const v = modelsView(r)!;
  return [v.title, v.detail, v.tone, v.action];
};
assert.equal(modelsView(null), null);
assert.deepEqual(words(of({ state: "none" })), ["Models", "Not downloaded", "wait", "download"]);
assert.deepEqual(words(of({ state: "downloading", secondsLeft: 170 })), ["Models", "412 MB of 1.48 GB · About 3 min left", "run", "pause"]);
assert.deepEqual(words(of({ state: "downloading" })), ["Models", "412 MB of 1.48 GB", "run", "pause"], "no speed yet");
assert.deepEqual(words(of({ state: "paused" })), ["Models paused", "412 MB of 1.48 GB", "wait", "resume"]);
assert.deepEqual(words(of({ state: "offline" })), ["No internet connection", "Goes on by itself when it is back", "warn", null]);
assert.deepEqual(words(of({ state: "full", need: 1.48e9, free: 0.9e9 })), ["Not enough room on C:", "Needs 1.48 GB, 0.90 GB is free", "warn", "folder"]);
assert.equal(modelsView(of({ state: "full", need: 2, free: 1, folder: String.raw`\\disk\models` }))!.title, "Not enough room for the models");
assert.deepEqual(words(of({ state: "damaged", part: "species" })), ["A file arrived damaged", "Name the species · 495 MB to download again", "warn", "retry"]);
assert.equal(modelsView(of({ state: "refused" }))!.action, "retry");
assert.equal(modelsView(of({ state: "unwritable", error: "Access is denied." }))!.detail, "Access is denied.");
assert.deepEqual(words(of({ state: "ready" })), ["Models downloaded", "1.48 GB", "ok", null]);
assert.equal(modelsView(of({ state: "none", enabled: false }))!.action, null, "a developer run has nowhere to download from");

// The title bar: nothing once they are here, nor in a developer run.
assert.equal(modelsChip(of({ state: "ready" })), null);
assert.equal(modelsChip(of({ state: "none", enabled: false })), null);
assert.equal(modelsChip(null), null);
const chip = (s: Record<string, unknown>) => {
  const c = modelsChip(of(s))!;
  return [c.text, c.warn, c.share !== null];
};
assert.deepEqual(chip({ state: "downloading" }), ["Models 27%", false, true]);
assert.deepEqual(chip({ state: "paused" }), ["Models paused", false, false]);
assert.deepEqual(chip({ state: "none" }), ["No models", true, false]);
assert.deepEqual(chip({ state: "offline" }), ["Models stopped", true, false]);

// The setup's photo gains each part once it is whole.
assert.deepEqual(shows(of({ state: "downloading" })), { animal: true, species: false, search: false });
assert.deepEqual(shows(null), { animal: false, species: false, search: false });
assert.equal(waiting(of({ state: "paused" })), true);
assert.equal(waiting(of({ state: "none" })), false);
