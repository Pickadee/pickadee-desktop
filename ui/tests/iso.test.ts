import assert from "node:assert/strict";
import { ISO_MAX, isoOf } from "../src/lib/iso.ts";

// The ISO cut-off (Settings' General and the first run's Culling step share it): a whole number
// from 100, 409,600 at most.

assert.equal(ISO_MAX, 409_600);
assert.equal(isoOf(1600), 1600);
assert.equal(isoOf("3200"), 3200, "as typed");
assert.equal(isoOf(100), 100);
assert.equal(isoOf(1_000_000), ISO_MAX, "capped");
for (const bad of [99, 0, -1600, 1600.5, NaN, "", "  ", "abc", null, undefined]) assert.equal(isoOf(bad), null, String(bad));

console.log("iso: ok");
