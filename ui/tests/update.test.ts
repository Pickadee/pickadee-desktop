import assert from "node:assert/strict";
import { megabytes, updateView } from "../src/lib/update.ts";

const min = 60_000;

assert.equal(megabytes(9_100_000, 13_400_000), "9.1 of 13.4 MB");
assert.equal(megabytes(9_100_000, 0), "9.1 MB");

// A developer run: no row, no pill.
const dev = updateView({ state: "current", lookedMs: null, enabled: false }, 0);
assert.deepEqual([dev.shown, dev.pill], [false, null]);

// Up to date: Check now, and when Pickadee looked.
const cur = updateView({ state: "current", lookedMs: 0, enabled: true }, 12 * min);
assert.deepEqual([cur.shown, cur.headline, cur.looked, cur.action, cur.pill], [true, "Up to date", "Looked 12 min ago", "check", null]);
assert.equal(updateView({ state: "current", lookedMs: null, enabled: true }, 0).looked, "Not looked yet");

// Ready: the pill, the version and its notes, Restart to update.
const ready = updateView({ state: "ready", version: "0.23.0", notes: "Faster import\n", lookedMs: 0, enabled: true }, min);
assert.equal(ready.pill, "Pickadee 0.23.0 is ready. Restart to update");
assert.deepEqual([ready.headline, ready.detail, ready.action], ["Pickadee 0.23.0 is ready", "Faster import", "restart"]);
assert.equal(updateView({ state: "ready", version: "0.23.0", notes: " ", lookedMs: 0, enabled: true }, 0).detail, null);

// Downloading: how far, no button, no pill yet.
const down = updateView({ state: "downloading", version: "0.23.0", done: 6_700_000, total: 13_400_000, lookedMs: null, enabled: true }, 0);
assert.deepEqual([down.headline, down.progress, down.action, down.pill], ["Downloading Pickadee 0.23.0 · 6.7 of 13.4 MB", 0.5, null, null]);
assert.equal(updateView({ state: "downloading", version: "1", done: 5, total: 0, lookedMs: null, enabled: true }, 0).progress, null);

// A failed look says so, with why, and can look again.
const failed = updateView({ state: "failed", error: "offline", lookedMs: 0, enabled: true }, 0);
assert.deepEqual([failed.headline, failed.detail, failed.action], ["Couldn't look for an update", "offline", "check"]);

console.log("update: ok");
