import assert from "node:assert/strict";
import { type Built, FIRST, GAP, rowsOf, scrollFor, windowOf, withRows } from "../src/lib/window.ts";

// As CSS auto-fill lays out a 1160 px grid of 176 px tiles: 6 columns of 188.3 px, rows 125.6 px.
const r = rowsOf(1160, 176);
assert.equal(r.cols, 6);
assert.ok(Math.abs(r.tile - 125.56) < 0.01, String(r.tile));
assert.equal(r.pitch, r.tile + GAP);
assert.equal(rowsOf(357, 176).cols, 1, "two columns need 358 px");
assert.equal(rowsOf(358, 176).cols, 2);

// 2,600 photos in a 620 px view: a few hundred tiles at most, wherever it is scrolled, and the
// spaces and rows built always add up to the whole grid's height.
const n = 2600;
const view = 620;
const rows = Math.ceil(n / r.cols);
const height = rows * r.pitch - GAP;
for (const scroll of [0, 5000, 20000, height - view]) {
  const w = windowOf(n, r, 0, scroll, view);
  assert.ok(w.to - w.from <= 200, `${w.to - w.from} tiles at ${scroll}`);
  assert.equal(w.from % r.cols, 0, "whole rows");
  const built = Math.ceil((w.to - w.from) / r.cols);
  assert.ok(Math.abs(w.before + built * r.pitch - GAP + w.after - height) < 1e-6, `height at ${scroll}`);
}

// Every photo can be reached: scrolled to it, its tile is built and on screen.
for (let i = 0; i < n; i++) {
  const top = 40;
  const s = scrollFor(i, r, top, view);
  const w = windowOf(n, r, top, s, view);
  assert.ok(i >= w.from && i < w.to, `tile ${i} built`);
  const y = top + Math.floor(i / r.cols) * r.pitch;
  assert.ok(y >= s && y + r.tile <= s + view, `tile ${i} on screen`);
}

// A scene's grid far below the view builds nothing and keeps its height.
const far = windowOf(120, r, 100_000, 0, view);
assert.deepEqual([far.from, far.to, far.after], [0, 0, 0]);
assert.equal(far.before, Math.ceil(120 / r.cols) * r.pitch - GAP);
// Before its width is known (its first frame), the first tiles only.
assert.deepEqual(windowOf(n, rowsOf(0, 176), 0, 0, 0), { from: 0, to: FIRST, before: 0, after: 0 });

// The focused and the selected tiles' rows are built wherever the grid is scrolled, and the grid
// keeps its height: the space above, the runs (whole rows, with the gap between rows), the
// spacers (each a grid row of its own, so with a gap after it) and the space below add up.
const heightOf = (b: Built) => {
  const rowsBuilt = b.parts.reduce((s, p) => s + Math.ceil((p.to - p.from) / r.cols), 0);
  const spacers = b.parts.slice(1).reduce((s, p) => s + p.space + GAP, 0);
  return b.before + rowsBuilt * r.pitch - GAP + spacers + b.after;
};
const covers = (b: Built, i: number) => b.parts.some((p) => i >= p.from && i < p.to);
for (const scroll of [0, 5000, 20000, height - view]) {
  const w = windowOf(n, r, 0, scroll, view);
  for (const keep of [[], [0], [n - 1], [1300], [0, n - 1], [w.from, w.to - 1], [w.to, w.from - 1], [w.to + r.cols * 3, 17]]) {
    const b = withRows(n, r, w, keep);
    const at = `scroll ${scroll}, keep ${keep}`;
    assert.ok(Math.abs(heightOf(b) - height) < 1e-6, `height at ${at}`);
    for (const i of keep) if (i >= 0 && i < n) assert.ok(covers(b, i), `tile ${i} built at ${at}`);
    for (let i = w.from; i < w.to; i++) assert.ok(covers(b, i), `window tile ${i} still built at ${at}`);
    for (const [k, p] of b.parts.entries()) {
      assert.equal(p.from % r.cols, 0, `whole rows at ${at}`);
      if (k < b.parts.length - 1) assert.equal(p.to % r.cols, 0, `whole rows at ${at}`);
      if (k) {
        assert.ok(p.from > b.parts[k - 1].to, `runs apart and in order at ${at}`);
        assert.ok(p.space >= r.tile - 1e-9, `a spacer is at least a row at ${at}`);
      } else assert.equal(p.space, 0);
    }
    // A tile's row sits where the whole grid puts it: the rows above it, built or spacer, are
    // whole pitches.
    for (const i of keep.filter((i) => i >= 0 && i < n)) {
      let y = b.before;
      for (const [k, p] of b.parts.entries()) {
        if (k) y += p.space + GAP;
        if (i < p.to) {
          y += (Math.floor(i / r.cols) - p.from / r.cols) * r.pitch;
          break;
        }
        y += Math.ceil((p.to - p.from) / r.cols) * r.pitch;
      }
      assert.ok(Math.abs(y - Math.floor(i / r.cols) * r.pitch) < 1e-6, `tile ${i} in its place at ${at}`);
    }
  }
  // Nothing to keep, or only tiles in the window: the window as it was, one run.
  assert.deepEqual(withRows(n, r, w, []), { parts: [{ from: w.from, to: w.to, space: 0 }], before: w.before, after: w.after });
  assert.deepEqual(withRows(n, r, w, [w.from + 1]), withRows(n, r, w, []));
}
// A row next to the window joins it: no spacer of nothing.
const w0 = windowOf(n, r, 0, 0, view);
assert.equal(withRows(n, r, w0, [w0.to]).parts.length, 1);
assert.equal(withRows(n, r, w0, [w0.to + r.cols]).parts.length, 2);
// A scene's grid far below the view builds only the kept row, at its place.
const kept = withRows(120, r, far, [61]);
assert.deepEqual(kept.parts, [{ from: 60, to: 66, space: 0 }]);
assert.equal(kept.before, 10 * r.pitch);
assert.ok(Math.abs(heightOf(kept) - (Math.ceil(120 / r.cols) * r.pitch - GAP)) < 1e-6);
// The last row, short, kept: it ends at the last tile.
const short = withRows(125, r, windowOf(125, r, 0, 0, 100, 0), [124]);
assert.deepEqual([short.parts.length, short.parts[1].from, short.parts[1].to, short.after], [2, 120, 125, 0]);
// Before the width is known: the first tiles, nothing kept.
assert.deepEqual(withRows(n, rowsOf(0, 176), windowOf(n, rowsOf(0, 176), 0, 0, 0), [2000]).parts, [{ from: 0, to: FIRST, space: 0 }]);
console.log("window: ok");
