// The title bar's library chip, in words: whether the library folder the user chose answers. It
// names no kind of storage (the user, 22 Nov 2026). Kept pure so it can be tested.
import type { StorageStatus } from "./api";
import { fillOf, fillText, type Level } from "./space.ts";
import { size } from "./format.ts";

export interface StorageChip {
  text: string;
  /** The dot's colour: green online, orange offline, grey while the first look runs. */
  state: "online" | "offline" | "checking";
  title: string;
  /** Why it is away and since when, for the panel; null while it answers. */
  away: string | null;
  /** How full its disk is, for the bar: the colour's level, or null away, where the fill
   * is the last one seen. No bar when the disk's size isn't known. */
  fill: { pct: number; level: Level | null } | null;
  /** "1.05 TB free", only once it is worth reading: from yellow on, while the folder answers. */
  free: string | null;
}

/** "4 min", "2 h", "under a minute". */
export function lasted(ms: number): string {
  const min = Math.floor(ms / 60_000);
  if (min < 1) return "under a minute";
  if (min < 60) return `${min} min`;
  return `${Math.floor(min / 60)} h`;
}

export function storageChip(s: StorageStatus | null, now: number): StorageChip {
  if (!s || !s.root || (s.state !== "online" && s.state !== "offline")) {
    return { text: "Library…", state: "checking", title: "Looking at the library folder…", away: null, fill: null, free: null };
  }
  const fill = fillOf(s.disk);
  const since = s.sinceMs === null ? "" : `, for ${lasted(now - s.sinceMs)}`;
  if (s.state === "online") {
    return {
      text: "Library",
      state: "online",
      title: s.disk && fill ? `Library: ${fillText(s.disk)}` : `${s.root} answers${since}.`,
      away: null,
      fill: fill && { pct: fill.pct, level: fill.level },
      free: s.disk && fill && fill.level !== "ok" ? `${size(s.disk.free)} free` : null,
    };
  }
  const away = `${s.root}: ${s.reason ?? "it doesn't answer"}${since}.`;
  const title =
    `${away} ` +
    (s.disk && fill ? `When last seen: ${fillText(s.disk)}. ` : "") +
    "Photos already seen still show from Pickadee's caches, and your decisions are kept; " +
    "moves, imports and writes wait until it is back.";
  return { text: "Library offline", state: "offline", title, away, fill: fill && { pct: fill.pct, level: null }, free: null };
}
