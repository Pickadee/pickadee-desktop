import assert from "node:assert/strict";
import { leftEvent } from "../src/lib/leaving.ts";

// Leaving an event's screens for another screen or another event.
assert.equal(leftEvent({ screen: "cull", event: 4 }, { screen: "home", event: null }), 4);
assert.equal(leftEvent({ screen: "cull", event: 4 }, { screen: "cull", event: 5 }), 4);
assert.equal(leftEvent({ screen: "cull", event: 4 }, { screen: "lifelist", event: 4 }), 4, "the life list shows no event");
assert.equal(leftEvent({ screen: "cull", event: 4 }, { screen: "search", event: 4 }), 4);
// Moving within the event is not leaving it.
assert.equal(leftEvent({ screen: "cull", event: 4 }, { screen: "cull", event: 4 }), null);
// Nothing to leave: no event was showing.
assert.equal(leftEvent({ screen: "home", event: null }, { screen: "cull", event: 4 }), null);
assert.equal(leftEvent({ screen: "lifelist", event: 4 }, { screen: "home", event: null }), null);
assert.equal(leftEvent({ screen: "cull", event: null }, { screen: "home", event: null }), null);
console.log("leaving ok");
