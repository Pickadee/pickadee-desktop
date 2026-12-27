// Cull's panel sizes (the column of bursts, the details, the frames under the photo): dragged by the
// user, remembered per viewer, put back by a double-click. The frames' width sets their strip's
// height, so dragging the strip's edge makes the frames larger.
// Pure helpers, tested in ui/tests/layout.test.ts; the store is layout.svelte.ts.

export interface CullLayout {
  /** The column's width (its views, filters and bursts), px; null follows the window (`railWidth`) until the user drags it. */
  rail: number | null;
  /** The details' width, px. */
  insp: number;
  /** A frame's width in the strip, px; its height is two thirds of it. */
  tile: number;
  /** The column, the frames and the details, hidden by their own buttons. The photo's column
   * and the details stay folded until the user opens them, and then stay open. */
  railHidden: boolean;
  /** The column in the grid, which has its own state. */
  gridRailHidden: boolean;
  /** The column in the videos, open until the user folds it: it holds their only list. */
  clipRailHidden: boolean;
  stripHidden: boolean;
  inspHidden: boolean;
  /** Cull shows the picks grid (hand-off spec 2026-11-18 §5) instead of the photo and its piles. */
  picks: boolean;
  /** The grid view's tile size: small, medium or large. */
  gridSize: GridSize;
  /** The grid's grouping: scenes, bursts (one stack each) or singles (every photo on its own). */
  gridGroup: GridGroup;
}

export type GridSize = "s" | "m" | "l";
export type GridGroup = "scenes" | "bursts" | "singles";
/** Each grid tile size's least width, px (the tiles share the row's width). */
export const GRID_SIZES: Record<GridSize, number> = { s: 120, m: 176, l: 260 };

export const DEFAULTS: CullLayout = { rail: null, insp: 232, tile: 120, railHidden: true, gridRailHidden: false, clipRailHidden: false, stripHidden: false, inspHidden: true, picks: false, gridSize: "m", gridGroup: "scenes" };

/** The layout the sizes were saved for: those of an older one (a 232 px rail; a column without
 * its filters) are left out. Before 4, an open column or details could be the default and not
 * the user's choice: they start folded. */
export const LAYOUT_VERSION = 4;
const SIZES_SINCE = 3;

/** How far each size may go. */
export const LIMITS = {
  rail: [112, 220],
  insp: [220, 420],
  tile: [84, 300],
} as const;

export const clamp = (v: number, [lo, hi]: readonly [number, number]) => Math.min(hi, Math.max(lo, v));

/** The sidebar's width, px: dragged by its edge, a double-click puts the default back. */
export const SIDE_DEFAULT = 248;
export const SIDE_LIMITS = [200, 400] as const;
/** A saved sidebar width (a string from localStorage, or a dragged number), held to its limits. */
export function sideWidth(raw: unknown): number {
  const n = typeof raw === "string" && raw.trim() !== "" ? Number(raw) : raw;
  return typeof n === "number" && Number.isFinite(n) ? Math.round(clamp(n, SIDE_LIMITS)) : SIDE_DEFAULT;
}

/** A stored layout, made safe: unknown or out-of-range values fall back or are clamped. */
export function sanitize(raw: unknown): CullLayout {
  const o = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  const current = o.v === LAYOUT_VERSION || o.v === SIZES_SINCE;
  const opened = (k: "railHidden" | "inspHidden") => o.v === LAYOUT_VERSION && o[k] === false;
  const num = (k: keyof typeof LIMITS) => (current && typeof o[k] === "number" && Number.isFinite(o[k]) ? clamp(o[k] as number, LIMITS[k]) : null);
  return {
    rail: num("rail"),
    insp: num("insp") ?? DEFAULTS.insp,
    tile: num("tile") ?? DEFAULTS.tile,
    railHidden: !opened("railHidden"),
    gridRailHidden: o.gridRailHidden === true,
    clipRailHidden: o.clipRailHidden === true,
    stripHidden: o.stripHidden === true,
    inspHidden: !opened("inspHidden"),
    picks: o.picks === true,
    gridSize: o.gridSize === "s" || o.gridSize === "l" ? o.gridSize : "m",
    gridGroup: o.gridGroup === "bursts" || o.gridGroup === "singles" ? o.gridGroup : "scenes",
  };
}

/** The column's width before the user drags it: 124 px, 116 in a window under 1280 (its filters' words fit). */
export const railWidth = (rail: number | null, window: number) => rail ?? (window < 1280 ? 116 : 124);

/** What the strip takes around its frames, px: the marks over them, its padding and its scrollbar. */
export const STRIP_CHROME = 44;
/** The strip's height for frames `tile` px wide, and the frames' width for a strip of that height. */
export const stripHeight = (tile: number) => Math.round((tile * 2) / 3) + STRIP_CHROME;
export const tileOfStrip = (height: number) => Math.round(((height - STRIP_CHROME) * 3) / 2);

/** The frames' width a window leaves: the photo keeps `floor` px of the `room` it shares with the strip. */
export function tileFor(wanted: number, room: number, floor = 240): number {
  return Math.max(LIMITS.tile[0], Math.min(wanted, tileOfStrip(room - floor)));
}
