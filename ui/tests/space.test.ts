import assert from "node:assert/strict";
import { size } from "../src/lib/format.ts";
import { rejectBytes } from "../src/lib/grid.ts";
import { diskSize, fillOf, fillText, KEEP_FREE, librarySize, mostRejects, roomFor, spaceParts } from "../src/lib/space.ts";
import { storageChip } from "../src/lib/storage.ts";

const TB = 1e12;
const GB = 1e9;
const of = (pct: number, total = 1000 * GB) => ({ free: total * (1 - pct / 100), total });

// Sizes: terabytes from 1 TB up, no "1000.0 GB".
assert.equal(size(1.0503 * TB), "1.05 TB");
assert.equal(size(999.96 * GB), "1.00 TB");
assert.equal(size(991.7 * GB), "991.7 GB");
assert.equal(size(42.6 * GB), "42.6 GB");
assert.equal(size(612e6), "612 MB");
assert.deepEqual([diskSize(8.9996 * TB), diskSize(500.1 * GB), diskSize(999.9 * GB)], ["9.0 TB", "500 GB", "1.0 TB"]);

// The colours: green under 85% full, yellow from 85%, red from 95%.
const level = (pct: number) => fillOf(of(pct))?.level;
assert.deepEqual([0, 50, 84.9].map(level), ["ok", "ok", "ok"]);
assert.deepEqual([85, 88, 94.9].map(level), ["low", "low", "low"]);
assert.deepEqual([95, 99.9, 100].map(level), ["full", "full", "full"]);
// The figure never says more than the colour does.
assert.deepEqual([84.9, 85, 94.9, 95].map((p) => fillOf(of(p))?.pct), [84, 85, 94, 95]);
assert.equal(fillText({ free: 1.0503 * TB, total: 8.9996 * TB }), "1.05 TB free, 88% full");
// A disk that gives no size.
assert.deepEqual([fillOf(null), fillOf(undefined), fillOf({ free: 0, total: 0 })], [null, null, null]);

// The chip: the bar in its colour, the free space in figures from yellow on.
const root = "\\\\server\\photos\\events";
const chip = (disk: { free: number; total: number } | null, state = "online") => storageChip({ state, root, reason: null, sinceMs: 0, disk } as any, 0);
assert.deepEqual([chip(of(50)).fill, chip(of(50)).free], [{ pct: 50, level: "ok" }, null]);
assert.deepEqual([chip(of(90)).fill, chip(of(90)).free], [{ pct: 90, level: "low" }, "100.0 GB free"]);
assert.deepEqual([chip(of(96)).fill, chip(of(96)).free], [{ pct: 96, level: "full" }, "40.0 GB free"]);
assert.equal(chip(of(90)).title, "Library: 100.0 GB free, 90% full");
// Away: the last fill, with no colour, and the title says it is the last seen.
const away = chip(of(90), "offline");
assert.deepEqual([away.text, away.fill, away.free], ["Library offline", { pct: 90, level: null }, null]);
assert.match(away.title, /When last seen: 100\.0 GB free, 90% full\./);
// No size: no bar, online or away.
assert.deepEqual([chip(null).fill, chip(null).free, chip(null, "offline").fill], [null, null, null]);
assert.doesNotMatch(chip(null, "offline").title, /last seen/);

// The import's room: a card that fits, one that leaves the disk yellow or red, one too big.
const card = (gb: number) => ({ newBytes: gb * GB, neededBytes: gb * GB });
const fits = roomFor(card(58.6), { free: 3 * TB, total: 9 * TB })!;
assert.deepEqual([fits.free, fits.after, fits.short, fits.level], ["3.00 TB free", "2.94 TB left after", false, "ok"]);
const low = roomFor(card(60), of(80))!;
assert.deepEqual([low.after, low.short, low.level], ["140.0 GB left after", false, "low"], "yellow once the card is in");
const red = roomFor(card(60), of(90))!;
assert.deepEqual([red.after, red.short, red.level], ["40.0 GB left after", false, "full"]);
assert.ok(Math.abs(red.used - 90) < 1e-6 && Math.abs(red.card - 6) < 1e-6);
const short = roomFor(card(58.6), { free: 41.2 * GB, total: 9 * TB })!;
assert.deepEqual([short.after, short.short, short.none, short.level], ["17.4 GB short", true, false, "full"]);
assert.ok(short.used + short.card <= 100 + 1e-9, "the bar never runs past the disk");
// Just inside the free space, but not inside what is kept free: short of that.
const close = roomFor(card(100), { free: 100.2 * GB, total: 9 * TB })!;
assert.deepEqual([close.short, close.after], [true, "300 MB short"]);
assert.equal(roomFor(card(100), { free: 100 * GB + KEEP_FREE, total: 9 * TB })!.short, false);
assert.equal(roomFor(card(1), { free: KEEP_FREE, total: 9 * TB })!.none, true, "nothing can go");
// The cards importing before it take their room first: what is free is as the title bar says it,
// what is left counts them, and a card that would fit alone no longer does.
const second = roomFor(card(40), { free: 100 * GB, total: TB }, 30 * GB)!;
assert.deepEqual([second.free, second.after, second.short], ["100.0 GB free", "30.0 GB left after", false]);
assert.ok(Math.abs(second.used - 93) < 1e-6 && Math.abs(second.card - 4) < 1e-6);
const squeezed = roomFor(card(40), { free: 100 * GB, total: TB }, 80 * GB)!;
assert.deepEqual([squeezed.after, squeezed.short, squeezed.none], ["20.0 GB short", true, false]);
assert.equal(roomFor(card(40), { free: 10 * GB, total: TB }, 80 * GB)!.after, "40.0 GB short", "more ahead than the disk has");
// Companion JPGs count; a free space that can't be read, and a card with nothing new, say nothing.
assert.equal(roomFor({ newBytes: 10 * GB, neededBytes: 30 * GB }, { free: 20 * GB, total: TB })!.after, "10.0 GB short");
assert.deepEqual([roomFor(card(5), null), roomFor(card(5), undefined), roomFor(card(0), of(50))], [null, null, null]);

// The panel: what fills the disk, and the events with the most rejects.
const ev = (event: number, rejects: number) => ({ event, name: `E${event}`, firstDay: "2026-05-23", lastDay: "2026-05-23", bytes: rejects * 2, rejects });
const sizes = {
  events: [ev(1, 0.9 * GB), ev(2, 32.1 * GB), ev(3, 79.4 * GB), ev(4, GB), ev(5, 3 * GB), ev(6, 2 * GB)],
  photos: 200 * GB,
  videos: 100 * GB,
  rejects: 120 * GB,
  recent: 0,
};
assert.equal(librarySize(sizes), 420 * GB);
const parts = spaceParts(sizes, of(80));
assert.deepEqual(parts.map((p) => [p.key, Math.round(p.bytes / GB), Math.round(p.share)]), [
  ["photos", 200, 20],
  ["videos", 100, 10],
  ["rejects", 120, 12],
  ["other", 380, 38],
]);
assert.deepEqual(spaceParts(sizes, null).map((p) => [p.key, p.share]), [["photos", 0], ["videos", 0], ["rejects", 0]], "no disk size: no other files");
assert.equal(spaceParts(sizes, { free: 999 * GB, total: 1000 * GB })[3].bytes, 0, "never less than nothing");
assert.deepEqual(mostRejects(sizes).map((e) => e.event), [3, 2, 5, 6]);

// The Rejected filter's size follows each decision.
const p = (verdict: string, mb: number) => ({ verdict, size: mb * 1e6 });
assert.equal(rejectBytes([[p("reject", 40), p("keep", 38)], [p("undecided", 36), p("reject", 41)]]), 81e6);
assert.equal(rejectBytes([]), 0);
console.log("space: ok");
