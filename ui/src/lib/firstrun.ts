// The first run's rules and words (plan shell-a), apart from FirstRun.svelte: the progress bar,
// what stops each step's Continue, the Library step's line about the folder shown, the photo
// beside each step, and the Ready step's heading, line and bar from the NAS reading.
import type { LibraryProbe, NasStatus, Settings } from "./api";
// The `.ts` path lets the UI tests load it under node, as they load this file.
import { isoOf } from "./iso.ts";

// format.ts's count and plural, kept here so the UI tests can run this file under node.
const count = (n: number) => n.toLocaleString("en-GB");
const plural = (n: number, one: string) => `${count(n)} ${n === 1 ? one : `${one}s`}`;

/** The progress bar's steps. The welcome comes before them (step 0); Ready is the last (4). */
export const STEPS = ["Library", "This computer", "Culling", "Ready"] as const;

/** Each segment of the bar at `step`. */
export function segments(step: number): ("done" | "cur" | "todo")[] {
  return STEPS.map((_, i) => (i + 1 < step ? "done" : i + 1 === step ? "cur" : "todo"));
}

/** A full Windows path: a drive and its root (`D:\`, `D:/`) or a network share (`\\NAS\…`). A
 * relative one would land beside wherever Pickadee was started. */
export const isFullPath = (p: string) => /^([A-Za-z]:[\\/]|[\\/]{2}[^\\/])/.test(p.trim());

/** The app's words for a folder that isn't a full path (config::check_folders). */
export const LIBRARY_PATH = String.raw`Type the library folder's full path, from its drive (E:\…) or its network share (\\…).`;
export const DATA_PATH = String.raw`Type the data folder's full path on this computer, from its drive (D:\…).`;

/** Why `step`'s Continue can't go on with `s`, or null. An unreachable library doesn't stop it:
 * the NAS may be asleep, and Pickadee looks again every 10 minutes. */
export function problem(step: number, s: Settings): string | null {
  if (step === 1) {
    if (!s.library.trim()) return "Type the folder that holds your events.";
    if (!s.data.trim()) return "Type a folder on this computer for Pickadee's catalog.";
    if (!isFullPath(s.library)) return LIBRARY_PATH;
    if (!isFullPath(s.data)) return DATA_PATH;
  }
  if (step === 3 && isoOf(s.iso_cutoff) === null) return "The ISO cut-off is a whole number from 100.";
  return null;
}

/** The Library step's line about the folder shown: typed and not checked yet, being checked, or
 * what the check found ("ok" has a tick, "warn" is orange, "wait" faint). */
export function foundLine(p: LibraryProbe | "checking" | "unchecked" | null): { text: string; tone: "ok" | "warn" | "wait" } | null {
  if (p === null) return null;
  if (p === "unchecked") return { text: "Not checked yet: press Enter", tone: "wait" };
  if (p === "checking") return { text: "Checking…", tone: "wait" };
  if (!p.reachable) return { text: "Can't reach this folder", tone: "warn" };
  return { text: p.folders === 0 ? "No event folders yet" : plural(p.folders, "event folder"), tone: "ok" };
}

/** The photos beside the steps, in `ui/public/firstrun/`, one per step in turn. The panel is
 * taller than wide, so each landscape frame is cropped around `focus` (its `object-position`: the
 * kingfisher perches near the left edge). Without the file, the panel is plain (FirstRun.svelte). */
export const PHOTOS = [
  { file: "leopard.jpg", caption: "Leopard · Tanzania", focus: "50% 50%" },
  { file: "egret.jpg", caption: "Egret fishing · Shenzhen", focus: "40% 50%" },
  { file: "kingfisher.jpg", caption: "Common kingfisher", focus: "18% 50%" },
] as const;

export const photoOf = (step: number) => PHOTOS[step % PHOTOS.length];

/** The Ready step from the NAS reading: its heading, its line, and how far the reading is (0 to
 * 1; null: no bar). `nas` is null until the first report after the first run ended. */
export function readyOf(nas: NasStatus | null): { title: string; text: string; warn: boolean; done: number | null } {
  const reading = "Pickadee is reading your events.";
  if (!nas || nas.looking) return { title: reading, text: "Looking for event folders in your library…", warn: false, done: null };
  if (nas.offline)
    return {
      title: "Pickadee can't reach your library.",
      text: "It looks again every 10 minutes, and when you press Look again in Settings. Your events show as soon as it answers.",
      warn: true,
      done: null,
    };
  if (nas.reading || nas.eventsLeft > 0) {
    const total = Math.max(1, nas.eventsTotal);
    const read = Math.max(0, Math.min(total, nas.eventsTotal - nas.eventsLeft));
    const r = nas.reading;
    const part = r && r.total > 0 ? Math.min(1, r.done / r.total) : 0;
    const now = r ? ` · ${r.name} now` : "";
    return {
      title: reading,
      text: `${count(read)} of ${count(total)} read${now}. Open any event and it goes to the front of the queue.`,
      warn: false,
      done: Math.min(1, (read + part) / total),
    };
  }
  if (nas.found > 0)
    return {
      title: "Your events are in.",
      text: `Pickadee has read ${plural(nas.found, "event")} from your library. Open one to start culling.`,
      warn: false,
      done: nas.eventsTotal > 0 ? 1 : null,
    };
  return { title: "Your library has no events yet.", text: "Insert a card and Pickadee makes the first one.", warn: false, done: null };
}
