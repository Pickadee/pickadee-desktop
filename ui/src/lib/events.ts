// Home's list of events (plan nas-events): the search over names and countries, the year groups,
// and the line about the NAS's events.

// Kept free of value imports so the UI tests can run it under node: format.ts's count and plural.
const count = (n: number) => n.toLocaleString("en-GB");
const plural = (n: number, one: string) => `${count(n)} ${n === 1 ? one : `${one}s`}`;

/** What the search and the groups need of an event card. */
export interface Listed {
  name: string;
  folder: string;
  firstDay: string;
  region: { codes: string[] };
}

/** Lower case, accents dropped: "Pyrénées" finds "pyrenees". */
export const fold = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** The events whose name, folder or countries (codes or names) hold `query`. */
export function search<T extends Listed>(events: T[], query: string, countryNames: Record<string, string> = {}): T[] {
  const q = fold(query.trim());
  if (!q) return events;
  const text = (e: T) =>
    fold([e.name, e.folder.split(/[\\/]/).pop() ?? "", ...e.region.codes, ...e.region.codes.map((c) => countryNames[c] ?? "")].join(" "));
  return events.filter((e) => text(e).includes(q));
}

/** The events by the year of their first day, in the order given (the catalog's: newest first). */
export function byYear<T extends Listed>(events: T[]): { year: string; events: T[] }[] {
  const out: { year: string; events: T[] }[] = [];
  for (const e of events) {
    const year = e.firstDay.slice(0, 4);
    const last = out[out.length - 1];
    if (last && last.year === year) last.events.push(e);
    else out.push({ year, events: [e] });
  }
  return out;
}

/** When the NAS was last read: the newest `readAt` of the events, as an ISO time (UTC), or null
 * before any read. The app's `nas_last_read` gives the same from the catalog (Settings). */
export function lastRead(events: { readAt?: string | null }[]): string | null {
  let best: number | null = null;
  for (const e of events) {
    const t = e.readAt ? Date.parse(e.readAt) : NaN;
    if (!Number.isNaN(t) && (best === null || t > best)) best = t;
  }
  return best === null ? null : new Date(best).toISOString();
}

/** What "Rescan folders" changed (nas.rs's `ReadReport`). `moved` counts every photo found at
 * another path, `toRejects` and `outOfRejects` among them; `fromEvents` came from other events and
 * `renamed` have another file name, all with what was decided of them; `merged` photos were in the
 * catalog twice (the note doesn't say so); `copies` are files left out, a photo of the event having
 * another name there too; `conflicts` are decisions the user set in Pickadee that a rejects folder now
 * contradicts (they stay). */
export interface RescanSummary {
  moved: number;
  toRejects: number;
  outOfRejects: number;
  fromEvents: number;
  renamed: number;
  merged: number;
  copies: number;
  added: number;
  missing: number;
  returned: number;
  conflicts: number;
  /** Clips found, gone and back (the folder's video files). */
  videosAdded: number;
  videosMoved: number;
  videosMissing: number;
  videosReturned: number;
}

/** The rescan's note: "12 moved to _Rejects · 3 new · 1 missing", or "No changes". */
export function rescanLine(s: RescanSummary): string {
  const elsewhere = s.moved - s.toRejects - s.outOfRejects;
  const parts = [
    s.toRejects > 0 ? `${count(s.toRejects)} moved to _Rejects` : "",
    s.outOfRejects > 0 ? `${count(s.outOfRejects)} moved out of _Rejects` : "",
    elsewhere > 0 ? `${count(elsewhere)} moved` : "",
    s.fromEvents > 0 ? `${count(s.fromEvents)} from ${s.fromEvents === 1 ? "another event" : "other events"}` : "",
    s.renamed > 0 ? `${count(s.renamed)} renamed` : "",
    s.added > 0 ? `${count(s.added)} new` : "",
    s.missing > 0 ? `${count(s.missing)} missing` : "",
    s.returned > 0 ? `${count(s.returned)} back` : "",
    s.videosMoved > 0 ? `${count(s.videosMoved)} ${s.videosMoved === 1 ? "video" : "videos"} moved` : "",
    s.videosAdded > 0 ? `${count(s.videosAdded)} new ${s.videosAdded === 1 ? "video" : "videos"}` : "",
    s.videosMissing > 0 ? `${count(s.videosMissing)} ${s.videosMissing === 1 ? "video" : "videos"} missing` : "",
    s.videosReturned > 0 ? `${count(s.videosReturned)} ${s.videosReturned === 1 ? "video" : "videos"} back` : "",
    s.copies > 0 ? `${count(s.copies)} ${s.copies === 1 ? "copy" : "copies"} left out` : "",
    s.conflicts > 0 ? `${s.conflicts === 1 ? "1 decision" : `${count(s.conflicts)} decisions`} of yours kept` : "",
  ].filter(Boolean);
  return parts.length ? parts.join(" · ") : "No changes";
}

export interface NasLine {
  warn: boolean;
  text: string;
}

/** What the NAS lines need of `nasStatus()`. */
type Nas = { reading: { name: string; done: number; total: number } | null; eventsLeft: number; eventsTotal: number; offline: boolean; looking: boolean } | null;

/** What the NAS reading does, by `nasLine`'s rules but only the state, for a status line screen
 * readers announce: it changes when the state does, not with each event read. Empty when idle. */
export function nasState(nas: Nas): string {
  if (!nas) return "";
  if (nas.offline) return "The library isn't reachable";
  if (nas.reading || nas.eventsLeft > 0) return "Reading your library's events";
  if (nas.looking) return "Looking for events in the library";
  return "";
}

/** The line under the events' title: reading, looking, or the NAS out of reach; null when idle. */
export function nasLine(nas: Nas): NasLine | null {
  if (!nas) return null;
  if (nas.offline) return { warn: true, text: "The library isn't reachable; its events show what Pickadee last read." };
  if (nas.reading || nas.eventsLeft > 0) {
    const at = Math.max(1, Math.min(nas.eventsTotal, nas.eventsTotal - nas.eventsLeft + 1));
    const r = nas.reading;
    const photos = r && r.total > 0 ? `, ${count(r.done)} of ${plural(r.total, "new photo")}` : "";
    return { warn: false, text: `Reading your library's events: ${count(at)} of ${count(nas.eventsTotal)}${r ? ` · ${r.name}${photos}` : ""}` };
  }
  if (nas.looking) return { warn: false, text: "Looking for events in the library…" };
  return null;
}
