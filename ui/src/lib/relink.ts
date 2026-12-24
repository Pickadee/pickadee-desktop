// Relinking what moved outside the app: the words of the card, the Locate folder foot, the line on
// Events and Settings' tally. Free of value imports so the UI tests can run it under node.
import type { LibraryCheck, LocateCheck } from "./api";

const count = (n: number) => n.toLocaleString("en-GB");
const plural = (n: number, one: string) => `${count(n)} ${n === 1 ? one : `${one}s`}`;

/** For slow questions: each call starts a new one, and its answer is wanted while no later one has
 * started. */
export function latest(): () => () => boolean {
  let asked = 0;
  return () => {
    const mine = ++asked;
    return () => mine === asked;
  };
}

/** A folder as shown: relative to the library when inside it, else whole. */
export function inLibrary(folder: string, library: string): string {
  const root = library.replace(/[\\/]+$/, "");
  const inside = root !== "" && folder.toLowerCase().startsWith(root.toLowerCase()) && /^[\\/]/.test(folder.slice(root.length));
  return inside ? folder.slice(root.length + 1) : folder;
}

/** Under "Moved to …?" on a card. */
export const offerLine = (o: { matched: number; total: number }) =>
  `${count(o.matched)} of its ${plural(o.total, "photo")} ${o.matched === 1 ? "is" : "are"} in it`;

export interface Foot {
  title: string;
  note: string;
  tone: "text" | "ok" | "muted";
  /** The note says why it can't be relinked here. */
  refused: boolean;
  /** Relink is on. */
  can: boolean;
}

/** Locate folder's two lines for the folder on show; `null`: it isn't counted. */
export function footLines(check: LocateCheck | "looking" | null): Foot {
  const off: Foot = { title: "", note: "", tone: "muted", refused: false, can: false };
  if (check === null) return off;
  if (check === "looking") return { ...off, title: "Looking for its photos…" };
  const { photos, photosTotal, videos, videosTotal, joins, refusal } = check;
  // An event of videos only is counted by its videos.
  const clips = photosTotal === 0 && videosTotal > 0;
  const [n, of, one] = clips ? [videos, videosTotal, "video"] : [photos, photosTotal, "photo"];
  const all = n > 0 && n === of;
  const title = n === 0 ? `None of its ${one}s are here` : all ? `All ${plural(of, one)} found` : `${count(n)} of ${plural(of, one)} found`;
  const foot: Foot = { ...off, title, tone: n === 0 ? "muted" : all && !joins && !refusal ? "ok" : "text", can: n > 0 };
  if (refusal) return { ...foot, note: refusal, refused: true, can: false };
  if (n === 0) return foot;
  if (joins) return { ...foot, note: `${joins} has this folder already: the two become one event` };
  if (all) return { ...foot, note: !clips && videos > 0 ? `${plural(videos, "video")} too` : "" };
  return { ...foot, note: `${count(of - n)} ${of - n === 1 ? "isn’t" : "aren’t"} in this folder` };
}

/** The line on Events after events followed their folders: its bold words, the rest, and the one
 * event's folder. */
export function followedLine(followed: { name: string; folder: string }[]): { strong: string; rest: string; folder: string | null } | null {
  if (followed.length === 0) return null;
  if (followed.length === 1) return { strong: followed[0].name, rest: "is now in", folder: followed[0].folder };
  return { strong: plural(followed.length, "event"), rest: "followed their folders", folder: null };
}

export interface TallyRow {
  kind: "same" | "elsewhere" | "missing";
  strong: string;
  rest: string;
  /** The events not found, the first five. */
  names: string;
}

/** What Settings says of another library folder; nothing for a catalog without events. */
export function tallyRows({ total, same, elsewhere, missing }: LibraryCheck): TallyRow[] {
  if (total === 0) return [];
  const row = (kind: TallyRow["kind"], strong: string, rest: string, names = ""): TallyRow => ({ kind, strong, rest, names });
  if (same === total) return [row("same", total === 1 ? "1 event" : `All ${plural(total, "event")}`, "in the same place")];
  if (same === 0 && elsewhere === 0) return [row("missing", `None of your ${plural(total, "event")}`, total === 1 ? "is in this folder" : "are in this folder")];
  const more = missing.length - 5;
  const names = missing.slice(0, 5).join(", ") + (more > 0 ? ` and ${count(more)} more` : "");
  return [
    ...(same > 0 ? [row("same", plural(same, "event"), "in the same place")] : []),
    ...(elsewhere > 0 ? [row("elsewhere", plural(elsewhere, "event"), "found elsewhere in this folder")] : []),
    ...(missing.length > 0 ? [row("missing", plural(missing.length, "event"), "not found", names)] : []),
  ];
}

/** No event is in that folder. */
export const noneFound = (c: LibraryCheck) => c.total > 0 && c.same === 0 && c.elsewhere === 0;
