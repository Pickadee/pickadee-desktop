import assert from "node:assert/strict";
import { ScreenClock, body } from "../src/lib/perf.ts";

// A screen change is timed from the router's change to that screen drawing, once.
const c = new ScreenClock();
assert.equal(c.drawn("cull", 3, 100), null, "nothing started");
c.start("cull", 3, 1000);
assert.equal(c.drawn("cull", 4, 1200), null, "another event's screen isn't this change");
assert.equal(c.drawn("home", null, 1200), null, "another screen isn't this change");
assert.equal(c.drawn("cull", 3, 1250), 250);
assert.equal(c.drawn("cull", 3, 1300), null, "read once");

// A newer change replaces an older one that never drew.
c.start("cull", 3, 1000);
c.start("home", null, 1100);
assert.equal(c.drawn("cull", 3, 1200), null);
assert.equal(c.drawn("home", null, 1300), 200);

// What is posted: the measure as JSON, its time to a tenth of a millisecond.
assert.deepEqual(JSON.parse(body({ what: "preview", ms: 41.2567, source: "library", n: 9 })), {
  what: "preview",
  ms: 41.3,
  source: "library",
  n: 9,
});
console.log("perf: ok");
