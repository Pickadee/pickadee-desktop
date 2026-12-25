import assert from "node:assert/strict";
import { foundLine, photoOf, problem, readyOf, segments, STEPS } from "../src/lib/firstrun.ts";

// The first run (plan shell-a): its progress bar, each step's check before Continue, the Library
// step's line about the folder shown, and the Ready step's words from the NAS reading.

// ----- The bar: four segments; the welcome comes before them. ---------------------------------

assert.deepEqual([...STEPS], ["Library", "This computer", "Culling", "Ready"]);
assert.deepEqual(segments(0), ["todo", "todo", "todo", "todo"], "the welcome: nothing started");
assert.deepEqual(segments(1), ["cur", "todo", "todo", "todo"]);
assert.deepEqual(segments(3), ["done", "done", "cur", "todo"]);
assert.deepEqual(segments(4), ["done", "done", "done", "cur"]);

// ----- Continue: what stops each step. --------------------------------------------------------

const s = {
  library: String.raw`D:\Pickadee\data\dev\nas-check\library`,
  data: String.raw`D:\Pickadee\data\dev\firstrun\data`,
  iso_cutoff: 1600,
  accent: "#F4B740",
  models: String.raw`D:\Pickadee\models`,
};
for (const step of [0, 1, 2, 3, 4]) assert.equal(problem(step, s), null, `step ${step}`);
assert.match(problem(1, { ...s, library: "  " })!, /folder that holds your events/);
assert.match(problem(1, { ...s, data: "" })!, /on this computer/);
// A relative folder would land beside wherever Pickadee was started: the whole path, as the app asks
// (config::check_folders, the same words).
const LIBRARY_PATH = String.raw`Type the library folder's full path, from its drive (E:\…) or its network share (\\…).`;
const DATA_PATH = String.raw`Type the data folder's full path on this computer, from its drive (D:\…).`;
for (const rel of ["events", String.raw`nas\events`, String.raw`\events`, "D:events", "."]) {
  assert.equal(problem(1, { ...s, library: rel }), LIBRARY_PATH, rel);
  assert.equal(problem(1, { ...s, data: rel }), DATA_PATH, rel);
}
for (const full of [String.raw`\\192.0.2.127\media\events`, String.raw`E:\Photos`, "D:/Photos", String.raw` D:\Pickadee\data `]) {
  assert.equal(problem(1, { ...s, library: full, data: full }), null, full);
}
assert.equal(problem(2, { ...s, library: "" }), null, "only its own step's fields");
assert.match(problem(3, { ...s, iso_cutoff: 50 })!, /whole number from 100/);
assert.match(problem(3, { ...s, iso_cutoff: "" as unknown as number })!, /whole number from 100/, "an emptied number field");
// ----- The Library step: the folder shown, checked. -------------------------------------------

assert.equal(foundLine(null), null, "no folder typed");
assert.deepEqual(foundLine("unchecked"), { text: "Not checked yet: press Enter", tone: "wait" }, "typed, not checked yet");
assert.deepEqual(foundLine("checking"), { text: "Checking…", tone: "wait" });
assert.deepEqual(foundLine({ reachable: true, folders: 125 }), { text: "125 event folders", tone: "ok" });
assert.deepEqual(foundLine({ reachable: true, folders: 1 }), { text: "1 event folder", tone: "ok" });
assert.deepEqual(foundLine({ reachable: true, folders: 1250 }), { text: "1,250 event folders", tone: "ok" });
assert.deepEqual(foundLine({ reachable: true, folders: 0 }), { text: "No event folders yet", tone: "ok" });
assert.deepEqual(foundLine({ reachable: false, folders: 0 }), { text: "Can't reach this folder", tone: "warn" });

// ----- The photos: three, one per step in turn. -----------------------------------------------

assert.deepEqual(
  [0, 1, 2, 3, 4].map((i) => photoOf(i).file),
  ["leopard.jpg", "egret.jpg", "kingfisher.jpg", "leopard.jpg", "egret.jpg"],
);
assert.ok([0, 1, 2].every((i) => photoOf(i).caption.length > 0));
assert.equal(photoOf(2).focus, "18% 50%", "the kingfisher perches near the left edge: the crop keeps it");

// ----- The Ready step, from the NAS reading. --------------------------------------------------

const idle = { reading: null, eventsLeft: 0, eventsTotal: 0, offline: false, looking: false, found: 0 };

const before = readyOf(null);
assert.equal(before.title, "Pickadee is reading your events.");
assert.match(before.text, /Looking for event folders/);
assert.equal(before.done, null, "no bar before the first report");

const looking = readyOf({ ...idle, looking: true });
assert.match(looking.text, /Looking for event folders/);
assert.equal(looking.done, null);

const reading = readyOf({ ...idle, reading: { event: 7, name: "Tanzania", done: 50, total: 100 }, eventsLeft: 113, eventsTotal: 125, found: 125 });
assert.equal(reading.title, "Pickadee is reading your events.");
assert.equal(reading.text, "12 of 125 read · Tanzania now. Open any event and it goes to the front of the queue.");
assert.equal(reading.warn, false);
assert.ok(Math.abs(reading.done! - 12.5 / 125) < 1e-9, "the events read, and half of the one being read");

const between = readyOf({ ...idle, eventsLeft: 3, eventsTotal: 4, found: 4 });
assert.equal(between.text, "1 of 4 read. Open any event and it goes to the front of the queue.", "between two events");
assert.equal(between.done, 0.25);

const read = readyOf({ ...idle, eventsTotal: 4, found: 4 });
assert.equal(read.title, "Your events are in.");
assert.equal(read.text, "Pickadee has read 4 events from your library. Open one to start culling.");
assert.equal(read.done, 1);

const one = readyOf({ ...idle, eventsTotal: 1, found: 1 });
assert.equal(one.text, "Pickadee has read 1 event from your library. Open one to start culling.");

const empty = readyOf(idle);
assert.equal(empty.title, "Your library has no events yet.");
assert.match(empty.text, /Insert a card/);
assert.equal(empty.done, null);

const offline = readyOf({ ...idle, offline: true });
assert.equal(offline.title, "Pickadee can't reach your library.");
assert.equal(offline.warn, true);
assert.match(offline.text, /every 10 minutes/);
assert.equal(offline.done, null);

console.log("firstrun: ok");
