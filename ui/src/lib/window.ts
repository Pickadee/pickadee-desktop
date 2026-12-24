// Cull's grid builds only the rows near the screen (fast-events stage A, spec §5.4): rows within
// two screens of the visible ones are tiles, the rest is padding of their height. This is its
// arithmetic, as the grid lays out: columns as CSS `repeat(auto-fill, minmax(min, 1fr))` makes
// them with GAP px between, each tile 3:2, so a row is two thirds of a column's width. No
// imports, so the tests run it under node.

/** The gap between tiles, px (TileRows' `.ggrid`). */
export const GAP = 6;
/** Screens of rows built above and below the visible ones. */
export const AROUND = 2;
/** Tiles built before the grid's width is known (its first frame). */
export const FIRST = 48;

export interface Rows {
  cols: number;
  /** A tile's height, px. */
  tile: number;
  /** From one row's top to the next one's, px. */
  pitch: number;
}

/** How a grid `width` px wide lays out tiles at least `min` px wide. */
export function rowsOf(width: number, min: number, gap = GAP): Rows {
  const cols = Math.max(1, Math.floor((width + gap) / (min + gap)));
  const tile = ((width - gap * (cols - 1)) / cols) * (2 / 3);
  return { cols, tile, pitch: tile + gap };
}

export interface Window {
  /** The tiles built: from `from` up to, not including, `to`. */
  from: number;
  to: number;
  /** The space above and below them, px. */
  before: number;
  after: number;
}

/**
 * The tiles of `n` to build for a grid starting `top` px down its scroller, scrolled to `scroll`,
 * in a view `view` px tall: every row within `around` screens of the view.
 */
export function windowOf(n: number, r: Rows, top: number, scroll: number, view: number, around = AROUND): Window {
  if (r.tile <= 0) return { from: 0, to: Math.min(n, FIRST), before: 0, after: 0 };
  const rows = Math.ceil(n / r.cols);
  const height = Math.max(0, rows * r.pitch - (r.pitch - r.tile));
  const clamp = (v: number) => Math.min(rows, Math.max(0, v));
  const first = clamp(Math.floor((scroll - around * view - top) / r.pitch));
  const last = clamp(Math.ceil((scroll + view + around * view - top) / r.pitch));
  if (last <= first) return { from: 0, to: 0, before: height, after: 0 };
  return { from: first * r.cols, to: Math.min(n, last * r.cols), before: first * r.pitch, after: (rows - last) * r.pitch };
}

export interface Built {
  /**
   * The runs of tiles built, in order, each whole rows (the grid's last row may be short). `space`
   * is the height of the spacer before it, px: a row of the grid spanning every column, so with the
   * grid's gaps either side it stands for the rows between the runs. 0 for the first run.
   */
  parts: { from: number; to: number; space: number }[];
  /** The space above the first run and below the last, px. */
  before: number;
  after: number;
}

/**
 * The window `w` with the rows of tiles `keep` built too, wherever they are (the focused tile and
 * the selected one, so neither is taken from under the user as the grid scrolls): the rows
 * between are spacers, so the grid's height stays the same.
 */
export function withRows(n: number, r: Rows, w: Window, keep: number[], gap = GAP): Built {
  const one = (): Built => ({ parts: w.to > w.from ? [{ from: w.from, to: w.to, space: 0 }] : [], before: w.before, after: w.after });
  // Before the grid's width is known, the first tiles only.
  if (r.tile <= 0) return one();
  const rows = Math.ceil(n / r.cols);
  const runs: [number, number][] = [];
  if (w.to > w.from) runs.push([Math.floor(w.from / r.cols), Math.ceil(w.to / r.cols)]);
  for (const i of keep) if (i >= 0 && i < n) runs.push([Math.floor(i / r.cols), Math.floor(i / r.cols) + 1]);
  if (!runs.length) return one();
  runs.sort((a, b) => a[0] - b[0]);
  const merged: [number, number][] = [];
  for (const [a, b] of runs) {
    const last = merged.at(-1);
    if (last && a <= last[1]) last[1] = Math.max(last[1], b);
    else merged.push([a, b]);
  }
  return {
    parts: merged.map(([a, b], k) => ({ from: a * r.cols, to: Math.min(n, b * r.cols), space: k ? (a - merged[k - 1][1]) * r.pitch - gap : 0 })),
    before: merged[0][0] * r.pitch,
    after: (rows - merged.at(-1)![1]) * r.pitch,
  };
}

/** The scrollTop that brings tile `i` to the middle of the view. */
export function scrollFor(i: number, r: Rows, top: number, view: number): number {
  const row = Math.floor(i / r.cols);
  return Math.max(0, top + row * r.pitch + r.tile / 2 - view / 2);
}
