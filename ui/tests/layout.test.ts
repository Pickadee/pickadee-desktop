// Cull's panel sizes (layout.ts): stored sizes made safe, the column's width, the frames' room.
import assert from "node:assert/strict";
import { DEFAULTS, LAYOUT_VERSION, LIMITS, railWidth, sanitize, SIDE_DEFAULT, sideWidth, stripHeight, tileFor, tileOfStrip } from "../src/lib/layout.ts";

const v = LAYOUT_VERSION;

// The sidebar's saved width: nothing or junk is the default; a width is held to 200..400 and rounded.
assert.equal(sideWidth(null), SIDE_DEFAULT);
assert.equal(sideWidth(""), SIDE_DEFAULT);
assert.equal(sideWidth("wide"), SIDE_DEFAULT);
assert.equal(sideWidth("300"), 300);
assert.equal(sideWidth(301.6), 302);
assert.equal(sideWidth(90), 200);
assert.equal(sideWidth("900"), 400);

// Nothing stored, or junk: the defaults.
assert.deepEqual(sanitize(null), DEFAULTS);
assert.deepEqual(sanitize("x"), DEFAULTS);
assert.deepEqual(sanitize({ v, rail: "wide", insp: NaN, tile: Infinity }), DEFAULTS);

// Out of range: clamped. The column and the details are open only when stored so.
assert.deepEqual(sanitize({ v, rail: 5, insp: 9999, tile: 150, railHidden: false, inspHidden: "no" }), {
  ...DEFAULTS,
  rail: LIMITS.rail[0],
  insp: LIMITS.insp[1],
  tile: 150,
  railHidden: false,
});
// Saved before 4: the sizes stay, but an open panel may not have been the user's choice.
assert.deepEqual(sanitize({ v: 3, tile: 150, railHidden: false, inspHidden: false }), { ...DEFAULTS, tile: 150 });
// The grid's column: shown until the user hides it.
assert.equal(sanitize({ v }).gridRailHidden, false);
assert.equal(sanitize({ v, gridRailHidden: true }).gridRailHidden, true);
// The videos' too, on its own.
assert.equal(sanitize({ v, railHidden: true, gridRailHidden: true }).clipRailHidden, false);
assert.equal(sanitize({ v, clipRailHidden: true }).clipRailHidden, true);
// Sizes saved for the layout before this one are left out; what was hidden, and the grid's, stay.
assert.deepEqual(sanitize({ rail: 232, insp: 330, tile: 150, piles: 400, keep: 0.5, stripHidden: true, gridSize: "l" }), { ...DEFAULTS, stripHidden: true, gridSize: "l" });

// The grid's tile size: small, medium (the default) or large.
assert.equal(sanitize({ gridSize: "l" }).gridSize, "l");
assert.equal(sanitize({ gridSize: "huge" }).gridSize, "m");
// Group by: scenes unless the user chose bursts or singles.
assert.equal(sanitize({}).gridGroup, "scenes");
assert.equal(sanitize({ gridGroup: "singles" }).gridGroup, "singles");
assert.equal(sanitize({ gridGroup: "days" }).gridGroup, "scenes");

// The picks grid (hand-off spec 2026-11-18 §5): off unless stored as true.
assert.equal(sanitize({}).picks, false);
assert.equal(sanitize({ picks: "yes" }).picks, false);
assert.equal(sanitize({ picks: true }).picks, true);

// Until dragged, the column follows the window; dragged, it stays.
assert.equal(railWidth(null, 1440), 124);
assert.equal(railWidth(null, 1024), 116);
assert.equal(railWidth(150, 1024), 150);

// The strip's height and its frames' width, there and back, so a drag doesn't drift.
for (const t of [84, 120, 150, 300]) assert.equal(tileOfStrip(stripHeight(t)), t);

// The photo keeps its floor; the frames give way, never under their least.
assert.equal(tileFor(120, 850), 120, "room for both");
assert.equal(tileFor(300, 420), tileOfStrip(180), "a short window: smaller frames");
assert.equal(tileFor(120, 200), LIMITS.tile[0]);
assert.equal(tileFor(120, Infinity), 120, "before the window is measured");

console.log("layout: ok");
