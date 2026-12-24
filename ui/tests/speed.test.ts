import assert from "node:assert/strict";
import { mbps } from "../src/lib/format.ts";

// The import drawer's transfer speed: one decimal place below 10 MB/s, whole numbers
// from there, with the thousands separator of the other counts.

assert.equal(mbps(86), "86");
assert.equal(mbps(86.4), "86");
assert.equal(mbps(190.6), "191");
assert.equal(mbps(10), "10");
assert.equal(mbps(9.94), "9.9");
assert.equal(mbps(9.96), "10", "rounds up to a whole 10");
assert.equal(mbps(8), "8.0");
assert.equal(mbps(0.04), "0.0");
assert.equal(mbps(0), "0.0");
assert.equal(mbps(1250), "1,250");

console.log("speed: ok");
