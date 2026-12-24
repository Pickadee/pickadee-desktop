import assert from "node:assert/strict";
import { Changes, KEPT, Recent, freshPhotos } from "../src/lib/snapshots.ts";

// The last three events are kept; opening one makes it the newest.
const r = new Recent<number, string>();
r.put(1, "a");
r.put(2, "b");
r.put(3, "c");
assert.equal(r.get(1), "a");
r.put(4, "d");
assert.equal(r.get(2), undefined, "2 was the oldest");
assert.deepEqual(r.keys(), [4, 1, 3], "newest first");
assert.equal(KEPT, 3);

// A decision made while the background read runs is never lost or turned back.
const ph = (id: number, verdict: string) => ({ id, verdict });
const changes = new Changes();
const since = changes.now(); // the read begins
changes.mark(2); // K on photo 2: the screen shows it kept
const onScreen = [ph(1, "undecided"), ph(2, "keep"), ph(3, "keep")];
// The read ran before the decision was written: it says undecided for 2. It also brings what changed
// elsewhere (3 rejected) and a new photo (4).
const fresh = [ph(1, "undecided"), ph(2, "undecided"), ph(3, "reject"), ph(4, "undecided")];
assert.deepEqual(freshPhotos(onScreen, fresh, (id) => changes.since(since, id)), [ph(1, "undecided"), ph(2, "keep"), ph(3, "reject"), ph(4, "undecided")]);
// A photo gone from the catalog goes, changed or not.
assert.deepEqual(freshPhotos(onScreen, [ph(1, "undecided")], () => true), [ph(1, "undecided")]);
// A change before the read began is the catalog's to tell.
assert.equal(changes.since(changes.now(), 2), false);
// Nothing new: nothing to draw again.
assert.equal(freshPhotos(onScreen, onScreen.map((p) => ({ ...p })), () => false), null);
console.log("snapshots: ok");
