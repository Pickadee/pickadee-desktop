// Settings > Library, Local copies (the canvas's SettingsLocalCopies and LocalCopiesStates
// boards): the size the newest events' copies may take on this computer, and what they take now.

export interface LocalCopiesUse {
  /** Bytes the copies take now: pictures and raws. */
  bytes: number;
  /** The disk has less than the floor free (10 GB): no more are kept. */
  lowDisk: boolean;
}

/** The size field's bounds, in GB. */
export const GB_MIN = 1;
export const GB_MAX = 999;

/** What the row shows beside the size: the bar's share of it, "6.2 GB in use", and the warning. */
export function copiesLine(use: LocalCopiesUse, gb: number): { share: number; text: string; warn: string | null } {
  const used = use.bytes / 1e9;
  const share = gb > 0 ? Math.min(1, used / gb) : 0;
  const text = `${used === 0 ? "0" : used < 10 ? used.toFixed(1) : Math.round(used).toString()} GB in use`;
  return { share, text, warn: use.lowDisk ? "Disk almost full" : null };
}

/** The size typed, as a whole number of GB in bounds; null for anything else. */
export function gbOf(v: unknown): number | null {
  const n = typeof v === "number" ? v : Number(String(v ?? "").trim());
  if (!Number.isInteger(n) || n < GB_MIN || n > GB_MAX) return null;
  return n;
}
