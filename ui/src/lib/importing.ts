// What an import says of itself, the same words in the drawer, in the card's box
// and beside it: where a card stands, what it brings, and how far it is. Pure.
import type { CardClear, CardScan, ImportDone, ImportProgress, ImportQueue } from "./api";
import { count, media, plural } from "./format.ts";

/** Where a card stands: its import set up, waiting for the card before it, copying, being cleared,
 * or over with its result to see. */
export type Phase = "choose" | "waiting" | "copying" | "clearing" | "done";

export interface CardImport {
  path: string;
  scan: CardScan | null;
  progress: ImportProgress | null;
  clearing: CardClear | null;
  done: ImportDone | null;
  /** Import was pressed, and the app has not said yet where the card stands. */
  starting: boolean;
}

export function phaseOf(c: CardImport, queue: ImportQueue): Phase {
  if (c.done) return "done";
  if (c.clearing) return "clearing";
  if (c.progress || queue.running === c.path) return "copying";
  if (queue.waiting.includes(c.path)) return "waiting";
  if (c.starting) return queue.running === null ? "copying" : "waiting";
  return "choose";
}

/** What the cards importing or waiting before the card at `path` have still to copy to the library:
 * they take their room on the disk first. */
export function bytesAhead(cards: CardImport[], queue: ImportQueue, path: string): number {
  let bytes = 0;
  for (const c of cards) {
    const phase = c.path === path ? "choose" : phaseOf(c, queue);
    if (phase !== "copying" && phase !== "waiting") continue;
    bytes += c.progress ? Math.max(0, c.progress.bytesTotal - c.progress.bytesDone) : (c.scan?.neededBytes ?? 0);
  }
  return bytes;
}

/** "E:" for "E:\". */
export const drive = (path: string) => path.replace(/[\\/]+$/, "");

/** What the card brings: "1,184 photos and 26 videos". */
export function brings(c: CardImport): string {
  if (c.progress) return media(c.progress.files, c.progress.videos);
  if (c.scan && c.scan.newPhotos + c.scan.newVideos > 0) return media(c.scan.newPhotos, c.scan.newVideos);
  // Nothing new to copy: the card is only checked and cleared.
  return c.clearing ? plural(c.clearing.files, "file") : "Starting the import…";
}

/** One section's count: "Copied", "758 of 1,184 photos", 64 %, and the box's "426 photos left". */
export interface Count {
  label: "Copied" | "Cleared";
  text: string;
  pct: number;
  left: string;
}

const part = (label: Count["label"], done: number, of: number, one: string, left: (n: number) => string): Count => ({
  label,
  text: `${count(done)} of ${plural(of, one)}`,
  pct: of > 0 ? Math.floor((done / of) * 100) : 0,
  left: left(of - done),
});

/** How far the card is, in photos, as the analysis counts them; the videos copy after the photos,
 * and then the count is theirs. The file being copied or checked isn't counted yet. */
export function countOf(c: CardImport): Count {
  if (c.clearing) return part("Cleared", Math.max(0, c.clearing.file - 1), c.clearing.files, "file", (n) => `${count(n)} to clear`);
  const p = c.progress;
  if (p && p.video > 0) return part("Copied", p.video - 1, p.videos, "video", (n) => `${plural(n, "video")} left`);
  const of = p?.files ?? c.scan?.newPhotos ?? 0;
  return part("Copied", Math.max(0, (p?.file ?? 0) - 1), of, "photo", (n) => `${plural(n, "photo")} left`);
}
