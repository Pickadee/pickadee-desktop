// Cull's panel sizes as state, saved in this viewer's localStorage (a per-viewer convenience: a
// private window or cleared site data starts from the defaults). See layout.ts.

import { DEFAULTS, LAYOUT_VERSION, sanitize, type CullLayout } from "./layout";

const KEY = "pickadee.cull.layout";

function load(): CullLayout {
  try {
    return sanitize(JSON.parse(localStorage.getItem(KEY) ?? "null"));
  } catch {
    return { ...DEFAULTS };
  }
}

export const layout = $state<CullLayout>(load());

/** Saves the sizes (after a drag ends, not on every move). */
export function saveLayout() {
  try {
    localStorage.setItem(KEY, JSON.stringify({ v: LAYOUT_VERSION, ...layout }));
  } catch {
    // no storage: the sizes last until the app closes
  }
}

/** One size back to its default (a double-click on its edge). */
export function resetSize<K extends "rail" | "insp" | "tile">(key: K) {
  layout[key] = DEFAULTS[key];
  saveLayout();
}
