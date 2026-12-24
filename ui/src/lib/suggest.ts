// The Keep cut-off and the stars' scores as Settings edits them. Free of imports, so the UI
// tests can run it under node. The engine applies them (crates/pickadee-engine, `Choice`).

/** The scores for 2, 3, 4 and 5 stars when the user first turns them on. */
export const STARS_START = [40, 60, 80, 95];

/** A percent as typed: a whole number from 0 to 100, else null. */
export function percentOf(v: string): number | null {
  return /^\d{1,3}$/.test(v.trim()) && Number(v) <= 100 ? Number(v) : null;
}

/** `from` with its star `i` at `v`: a star never asks for less than the one below it, so the ones
 * below come down to `v` and the ones above go up to it. */
export function starsWith(from: number[], i: number, v: number): number[] {
  return from.map((x, k) => (k < i ? Math.min(x, v) : k > i ? Math.max(x, v) : v));
}
