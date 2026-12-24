import assert from "node:assert/strict";
import { lasted, storageChip } from "../src/lib/storage.ts";

const share = "\\\\server\\photos\\events";

assert.equal(lasted(20_000), "under a minute");
assert.equal(lasted(4 * 60_000 + 5_000), "4 min");
assert.equal(lasted(3 * 3600_000), "3 h");

// Before the first look, and while it runs.
assert.deepEqual(storageChip(null, 0).state, "checking");
assert.equal(storageChip({ state: "checking", root: share, reason: null, sinceMs: null }, 0).text, "Library…");

// Online: "Library", green, whatever the folder is (a share or a drive): no kind of storage named.
const on = storageChip({ state: "online", root: share, reason: null, sinceMs: 0 }, 2 * 3600_000);
assert.deepEqual([on.text, on.state], ["Library", "online"]);
assert.ok(on.title.startsWith(`${share} answers, for 2 h.`), on.title);

// Offline: says so, why, for how long, and what still works.
const off = storageChip({ state: "offline", root: share, reason: "it doesn't answer", sinceMs: 0 }, 4 * 60_000);
assert.deepEqual([off.text, off.state], ["Library offline", "offline"]);
assert.ok(off.title.startsWith(`${share}: it doesn't answer, for 4 min.`), off.title);
assert.match(off.title, /decisions are kept/);
assert.doesNotMatch(off.title, /NAS/);
assert.equal(storageChip({ state: "offline", root: "E:\\Photos", reason: "the folder isn't there", sinceMs: null }, 0).text, "Library offline");
console.log("storage: ok");
