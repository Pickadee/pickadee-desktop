import assert from "node:assert/strict";
import { byYear, fold, lastRead, nasLine, nasState, rescanLine, search } from "../src/lib/events.ts";

const e = (name: string, firstDay: string, codes: string[] = [], folder = `\\\\nas\\events\\${firstDay.slice(0, 7)}_${name}`) => ({
  name,
  folder,
  firstDay,
  region: { codes },
});
const events = [
  e("Le Teich", "2026-11-10", ["FR"]),
  e("Tanzania", "2026-02-03", ["TZ"]),
  e("Pyrénées", "2024-06-01", ["FR"]),
  e("Hong Kong 2023", "2023-03-14", ["HK"], "\\\\nas\\events\\Hong Kong 2023"),
  e("", "2023-01-02", [], "\\\\nas\\events\\2023-01-02"),
];
const names = { FR: "France", TZ: "Tanzania", HK: "Hong Kong" };

// The search: names and countries, ignoring case and accents.
assert.equal(fold("Pyrénées Ñandú"), "pyrenees nandu");
assert.deepEqual(search(events, "pyrenees").map((x) => x.name), ["Pyrénées"]);
assert.deepEqual(search(events, "FRANCE", names).map((x) => x.name), ["Le Teich", "Pyrénées"]);
assert.deepEqual(search(events, "fr", names).map((x) => x.name), ["Le Teich", "Pyrénées"], "a code too");
assert.deepEqual(search(events, " hong ", names).map((x) => x.name), ["Hong Kong 2023"]);
assert.deepEqual(search(events, "2023-01").map((x) => x.firstDay), ["2023-01-02"], "a nameless event by its folder");
assert.equal(search(events, "").length, 5);
assert.equal(search(events, "kenya", names).length, 0);

// Year groups, in the order given.
assert.deepEqual(
  byYear(events).map((g) => [g.year, g.events.length]),
  [
    ["2026", 2],
    ["2024", 1],
    ["2023", 2],
  ],
);

// The library's reading, in a line.
const idle = { reading: null, eventsLeft: 0, eventsTotal: 118, offline: false, looking: false };
assert.equal(nasLine(null), null);
assert.equal(nasLine(idle), null);
assert.deepEqual(nasLine({ ...idle, offline: true }), {
  warn: true,
  text: "The library isn't reachable; its events show what Pickadee last read.",
});
assert.equal(
  nasLine({ ...idle, eventsLeft: 85, reading: { name: "Tanzania", done: 100, total: 1204 } })?.text,
  "Reading your library's events: 34 of 118 · Tanzania, 100 of 1,204 new photos",
);
assert.equal(nasLine({ ...idle, eventsLeft: 85, reading: { name: "Bali", done: 0, total: 0 } })?.text, "Reading your library's events: 34 of 118 · Bali");
assert.equal(nasLine({ ...idle, looking: true })?.text, "Looking for events in the library…");

// The reading's state for screen readers: the line's rules, without the counts that change each event.
assert.equal(nasState(null), "");
assert.equal(nasState(idle), "");
assert.equal(nasState({ ...idle, offline: true, eventsLeft: 3 }), "The library isn't reachable");
assert.equal(nasState({ ...idle, eventsLeft: 85, reading: { name: "Tanzania", done: 100, total: 1204 } }), "Reading your library's events");
assert.equal(nasState({ ...idle, reading: { name: "Bali", done: 0, total: 0 } }), "Reading your library's events");
assert.equal(nasState({ ...idle, eventsLeft: 2, looking: true }), "Reading your library's events");
assert.equal(nasState({ ...idle, looking: true }), "Looking for events in the library");
// The two agree: a state is read out exactly when the line shows.
for (const x of [
  null,
  idle,
  { ...idle, offline: true },
  { ...idle, offline: true, eventsLeft: 3 },
  { ...idle, eventsLeft: 85, reading: { name: "Tanzania", done: 100, total: 1204 } },
  { ...idle, reading: { name: "Bali", done: 0, total: 0 } },
  { ...idle, eventsLeft: 2 },
  { ...idle, eventsLeft: 2, looking: true },
  { ...idle, looking: true },
]) {
  assert.equal(nasState(x) === "", nasLine(x) === null, JSON.stringify(x));
}

// When the NAS was last read: the newest `readAt` over the events, whatever its offset; events
// never read (Pickadee's own) have none.
assert.equal(lastRead([]), null);
assert.equal(lastRead([{ readAt: null }, {}]), null);
assert.equal(
  lastRead([{ readAt: "2026-11-09T12:40:47+08:00" }, { readAt: null }, { readAt: "2026-11-09T05:00:00+00:00" }, { readAt: "2026-11-08T23:00:00+08:00" }]),
  "2026-11-09T05:00:00.000Z",
  "13:00 in Hong Kong is the newest",
);
assert.equal(lastRead([{ readAt: "not a time" }]), null);

// "Rescan folders"' note: what moved where, what is new, gone or back, and the user's decisions kept.
const none = { moved: 0, toRejects: 0, outOfRejects: 0, fromEvents: 0, renamed: 0, merged: 0, copies: 0, added: 0, missing: 0, returned: 0, conflicts: 0, videosAdded: 0, videosMoved: 0, videosMissing: 0, videosReturned: 0 };
assert.equal(rescanLine(none), "No changes");
assert.equal(rescanLine({ ...none, moved: 12, toRejects: 12, added: 3, missing: 1 }), "12 moved to _Rejects · 3 new · 1 missing");
assert.equal(
  rescanLine({ ...none, moved: 1520, toRejects: 1200, outOfRejects: 20, returned: 2, conflicts: 1 }),
  "1,200 moved to _Rejects · 20 moved out of _Rejects · 300 moved · 2 back · 1 decision of yours kept",
);
assert.equal(rescanLine({ ...none, moved: 4, toRejects: 4, conflicts: 2 }), "4 moved to _Rejects · 2 decisions of yours kept");
assert.equal(rescanLine({ ...none, videosAdded: 61 }), "61 new videos");
assert.equal(rescanLine({ ...none, videosMoved: 1 }), "1 video moved");
assert.equal(rescanLine({ ...none, added: 2, videosMissing: 1 }), "2 new · 1 video missing");
assert.equal(rescanLine({ ...none, fromEvents: 12, renamed: 3, copies: 647 }), "12 from other events · 3 renamed · 647 copies left out");
assert.equal(rescanLine({ ...none, moved: 2, fromEvents: 1, copies: 1, conflicts: 1 }), "2 moved · 1 from another event · 1 copy left out · 1 decision of yours kept");
assert.equal(rescanLine({ ...none, merged: 2300 }), "No changes", "photos made one again aren't said");

console.log("events ok");
