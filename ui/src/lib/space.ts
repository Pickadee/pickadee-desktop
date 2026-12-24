// How full the library's disk is, whether a card fits on it, and what the events
// and their rejects take: the limits and the words, in one place, so the title bar, its
// panel and the import drawer say the same. Kept pure so it can be tested.
import type { CardScan, Disk, EventSize, LibrarySizes } from "./api";
import { size } from "./format.ts";

/** Yellow from 85% full, red from 95% (the user, 14 Dec 2026). */
export const LOW_AT = 0.85;
export const FULL_AT = 0.95;
/** What an import leaves free whatever the card holds; the same figure as `KEEP_FREE` in
 * pickadee-ingest's room.rs, which picks the files that go. */
export const KEEP_FREE = 500_000_000;
/** An event's card shows what its rejects take from here up: less isn't worth a clean-up. */
export const REJECTS_SHOWN_FROM = 1e9;

export type Level = "ok" | "low" | "full";

/** The status colour of a level: green and red as everywhere, yellow between. */
export const LEVEL_COLOR: Record<Level, string> = { ok: "var(--ok)", low: "var(--low)", full: "var(--reject)" };

export interface Fill {
  /** The part used, 0 to 1. */
  share: number;
  /** "88" for 88.3%: rounded down, so "94%" is never red nor "95%" yellow. */
  pct: number;
  level: Level;
}

const levelOf = (share: number): Level => (share >= FULL_AT ? "full" : share >= LOW_AT ? "low" : "ok");

/** How full the disk is; null when its size isn't known. */
export function fillOf(disk: Disk | null | undefined): Fill | null {
  if (!disk || disk.total <= 0) return null;
  const share = Math.min(1, Math.max(0, 1 - disk.free / disk.total));
  return { share, pct: Math.floor(share * 100 + 1e-9), level: levelOf(share) };
}

/** "1.05 TB free, 88% full". */
export function fillText(disk: Disk): string {
  return `${size(disk.free)} free, ${fillOf(disk)?.pct ?? 0}% full`;
}

/** A disk's size, with no more figures than it needs: "9.0 TB", "500 GB". */
export function diskSize(bytes: number): string {
  return bytes >= 999.5e9 ? `${(bytes / 1e12).toFixed(1)} TB` : `${Math.round(bytes / 1e9)} GB`;
}

export interface Room {
  /** "1.05 TB free". */
  free: string;
  /** "991.7 GB left after", or "17.4 GB short". */
  after: string;
  /** The card doesn't fit: only some of it goes. */
  short: boolean;
  /** Not even the best photo: the disk has nothing to give. */
  none: boolean;
  /** The disk's colour once the card is in. */
  level: Level;
  /** The bar, in percent of the disk: what is used before this card, then this card. */
  used: number;
  card: number;
}

/** The card on the library's disk, before it is imported; null when the disk gives no size, or the
 * card has nothing new. `ahead`: what the cards importing before it have still to copy there
 * (`bytesAhead`), taken as used already. */
export function roomFor(scan: Pick<CardScan, "newBytes" | "neededBytes">, disk: Disk | null | undefined, ahead = 0): Room | null {
  const need = scan.neededBytes ?? scan.newBytes;
  const fill = fillOf(disk);
  if (!disk || !fill || need <= 0) return null;
  const free = Math.max(0, disk.free - ahead);
  const short = need + KEEP_FREE > free;
  // Within what is kept free the card is short of that only.
  const missing = need > free ? need - free : need + KEEP_FREE - free;
  const used = (1 - Math.min(1, free / disk.total)) * 100;
  return {
    free: `${size(disk.free)} free`,
    after: short ? `${size(missing)} short` : `${size(free - need)} left after`,
    short,
    none: disk.free <= KEEP_FREE,
    level: short ? "full" : levelOf(1 - (free - need) / disk.total),
    used,
    card: Math.min(100 - used, (need / disk.total) * 100),
  };
}

export interface SpacePart {
  key: "photos" | "videos" | "rejects" | "other";
  name: string;
  bytes: number;
  /** Of the whole disk, in percent; 0 when the disk's size isn't known. */
  share: number;
}

/** What the disk is filled with: photos and videos without their rejects, the rejects, and every
 * other file on it (only when the disk gives its size). */
export function spaceParts(sizes: LibrarySizes, disk: Disk | null | undefined): SpacePart[] {
  const share = (bytes: number) => (disk && disk.total > 0 ? (bytes / disk.total) * 100 : 0);
  const part = (key: SpacePart["key"], name: string, bytes: number): SpacePart => ({ key, name, bytes, share: share(bytes) });
  const parts = [part("photos", "Photos", sizes.photos), part("videos", "Videos", sizes.videos), part("rejects", "Rejects", sizes.rejects)];
  if (disk && disk.total > 0) {
    parts.push(part("other", "Other files", Math.max(0, disk.total - disk.free - librarySize(sizes))));
  }
  return parts;
}

/** Everything the events take. */
export const librarySize = (s: LibrarySizes): number => s.photos + s.videos + s.rejects;

/** The events whose rejects take the most, most first; none under REJECTS_SHOWN_FROM. */
export const mostRejects = (s: LibrarySizes, n = 4): EventSize[] =>
  s.events
    .filter((e) => e.rejects >= REJECTS_SHOWN_FROM)
    .sort((a, b) => b.rejects - a.rejects || a.event - b.event)
    .slice(0, n);
