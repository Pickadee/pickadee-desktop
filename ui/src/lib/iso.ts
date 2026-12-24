// The ISO cut-off for DxO (spec §5.2): the one rule Settings and the first run check it with.
// Free of imports, so the UI tests can run it under node.

/** The highest ISO cut-off kept; above it, this. */
export const ISO_MAX = 409_600;

/** The ISO cut-off as typed: a whole number from 100 (409,600 at most), else null. */
export function isoOf(v: unknown): number | null {
  const n = typeof v === "string" ? (v.trim() === "" ? NaN : Number(v)) : v;
  if (typeof n !== "number" || !Number.isInteger(n) || n < 100) return null;
  return Math.min(ISO_MAX, n);
}
