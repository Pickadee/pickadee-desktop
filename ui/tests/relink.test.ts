import assert from "node:assert/strict";
import { followedLine, footLines, inLibrary, latest, noneFound, offerLine, tallyRows } from "../src/lib/relink.ts";

// Relinking what moved outside the app: its words.

const check = (o: object = {}) => ({ photos: 352, photosTotal: 360, videos: 0, videosTotal: 0, joins: null, refusal: null, ...o });
const lines = (o: object) => {
  const f = footLines(check(o));
  return [f.title, f.note, f.tone, f.can];
};

// The foot's two lines.
assert.deepEqual(lines({}), ["352 of 360 photos found", "8 aren’t in this folder", "text", true]);
assert.deepEqual(lines({ photos: 359 }), ["359 of 360 photos found", "1 isn’t in this folder", "text", true]);
assert.deepEqual(lines({ photos: 360, videos: 2, videosTotal: 2 }), ["All 360 photos found", "2 videos too", "ok", true]);
assert.deepEqual(lines({ photos: 360 }), ["All 360 photos found", "", "ok", true]);
assert.deepEqual(lines({ photos: 0 }), ["None of its photos are here", "", "muted", false]);
assert.deepEqual(lines({ joins: "ElmPark2" }), ["352 of 360 photos found", "ElmPark2 has this folder already: the two become one event", "text", true]);
assert.deepEqual(lines({ refusal: "It is inside another event's folder." }), ["352 of 360 photos found", "It is inside another event's folder.", "text", false]);
assert.deepEqual(lines({ photos: 0, photosTotal: 0, videos: 2, videosTotal: 2 }), ["All 2 videos found", "", "ok", true]);
assert.deepEqual([footLines("looking").title, footLines("looking").can], ["Looking for its photos…", false]);
assert.deepEqual([footLines(null).title, footLines(null).can], ["", false]);

// The tally's rows.
const rows = (same: number, elsewhere: number, missing: string[], total = same + elsewhere + missing.length) =>
  tallyRows({ total, same, elsewhere, missing }).map((r) => `${r.strong} ${r.rest}${r.names ? ` (${r.names})` : ""}`);
assert.deepEqual(rows(110, 31, ["EastBayViewFromHill", "ElmPark"]), [
  "110 events in the same place",
  "31 events found elsewhere in this folder",
  "2 events not found (EastBayViewFromHill, ElmPark)",
]);
assert.deepEqual(rows(143, 0, []), ["All 143 events in the same place"]);
assert.deepEqual(rows(0, 0, ["a", "b"]), ["None of your 2 events are in this folder"]);
assert.deepEqual(rows(1, 0, ["a", "b", "c", "d", "e", "f", "g", "h"]), ["1 event in the same place", "8 events not found (a, b, c, d, e and 3 more)"]);
assert.deepEqual(rows(0, 0, []), []);
assert.equal(noneFound({ total: 143, same: 0, elsewhere: 0, missing: [] }), true);
assert.equal(noneFound({ total: 0, same: 0, elsewhere: 0, missing: [] }), false);

// The followed line.
assert.equal(followedLine([]), null);
assert.deepEqual(followedLine([{ name: "BoisClair", folder: "2026-10-16_BoisClair-Owls" }]), { strong: "BoisClair", rest: "is now in", folder: "2026-10-16_BoisClair-Owls" });
assert.deepEqual(followedLine(Array(31).fill({ name: "a", folder: "b" })), { strong: "31 events", rest: "followed their folders", folder: null });

// A slow answer for a folder left meanwhile is dropped.
const ask = latest();
const first = ask();
assert.equal(first(), true);
const second = ask();
assert.equal(first(), false);
assert.equal(second(), true);

// Folders as shown.
assert.equal(inLibrary("\\\\server\\events\\2026\\ElmPark", "\\\\server\\events\\"), "2026\\ElmPark");
assert.equal(inLibrary("E:\\Events-old\\ElmPark", "E:\\Events"), "E:\\Events-old\\ElmPark");
assert.equal(offerLine({ matched: 214, total: 360 }), "214 of its 360 photos are in it");
