import assert from "node:assert/strict";
import { percentOf, STARS_START, starsWith } from "../src/lib/suggest.ts";

// The Keep cut-off and the stars' scores (Settings, General).

assert.equal(percentOf("0"), 0);
assert.equal(percentOf(" 60 "), 60);
assert.equal(percentOf("100"), 100);
for (const bad of ["", " ", "101", "-5", "60.5", "1e2", "abc"]) assert.equal(percentOf(bad), null, bad);

assert.deepEqual(starsWith([40, 60, 80, 95], 1, 65), [40, 65, 80, 95]);
assert.deepEqual(starsWith([40, 60, 80, 95], 1, 90), [40, 90, 90, 95], "the ones above go up with it");
assert.deepEqual(starsWith([40, 60, 80, 95], 3, 50), [40, 50, 50, 50], "the ones below come down with it");
assert.deepEqual([...STARS_START].sort((a, b) => a - b), STARS_START);

console.log("suggest: ok");
