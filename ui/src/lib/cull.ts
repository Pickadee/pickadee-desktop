// The Cull and Rejects screens' rules, kept pure so they can be tested.

import type { Change, PhotoAssessment, PhotoSummary, Suggestion } from "./api";

/**
 * What the bursts rail shows (the user, 22 Nov 2026): every photo, the kept or the rejected; or the
 * kept with N stars and up (the rail's stars). No Undecided, no Unsure.
 */
export type Filter = "all" | "keepers" | "rejects" | "stars1" | "stars2" | "stars3" | "stars4" | "stars5";

/** Each filter with its name and its short label on the rail. The first three are its segments. */
export const FILTERS: [Filter, string, string][] = [
  ["all", "All", "All"],
  ["keepers", "Kept", "Kept"],
  ["rejects", "Rejected", "Rejected"],
  ["stars1", "1★ and up", "1★+"],
  ["stars2", "2★ and up", "2★+"],
  ["stars3", "3★ and up", "3★+"],
  ["stars4", "4★ and up", "4★+"],
  ["stars5", "5★", "5★"],
];

/** The title bar's marks, which F goes through in the photo view. */
export const SHOWS: Filter[] = ["all", "keepers", "rejects"];

/** What every view of an event can show, in the same words: the photo, the grid and the videos. */
export type Show = "all" | "kept" | "rejected";
export const SHOW_NAMES: [Show, string][] = [
  ["all", "All"],
  ["kept", "Kept"],
  ["rejected", "Rejected"],
];
/** The mark a photo view's filter is under: a rating is among the kept. */
export const showOfFilter = (f: Filter): Show => (f === "all" ? "all" : f === "rejects" ? "rejected" : "kept");
export const filterOfShow = (s: Show): Filter => (s === "all" ? "all" : s === "rejected" ? "rejects" : "keepers");

/** The minimum rating a filter asks for, 0 for none. */
export const starsOf = (f: Filter): number => (f.startsWith("stars") ? Number(f.slice(5)) : 0);

/** A star on the rail picked: that rating and up, or none again when it was already the one. */
export const starFilter = (f: Filter, n: number): Filter => (starsOf(f) === n ? "keepers" : (`stars${n}` as Filter));

export const isFilter = (f: string): f is Filter => FILTERS.some(([k]) => k === f);

type Photo = Pick<PhotoSummary, "verdict" | "stars"> & {
  /** The engine's suggested verdict, when it has one. */
  suggested?: Suggestion["verdict"] | null;
  /** A file Pickadee can't read, while those are hidden: no filter shows it. */
  gone?: boolean;
};

export function matches(p: Photo, f: Filter): boolean {
  if (p.gone) return false;
  switch (f) {
    case "all":
      return true;
    case "keepers":
      return p.verdict === "keep";
    case "rejects":
      return p.verdict === "reject";
    default:
      return p.verdict === "keep" && p.stars >= starsOf(f);
  }
}

/** The next index in `dir` that the filter shows, or `from` when there is none. */
export function nextIndex(list: Photo[], from: number, dir: 1 | -1, f: Filter): number {
  for (let i = from + dir; i >= 0 && i < list.length; i += dir) if (matches(list[i], f)) return i;
  return from;
}

/**
 * The burst after (or before) burst `from` that has a photo the filter shows, as
 * [burst index, photo index within the burst]; null when there is none.
 */
export function nextBurst<P extends Photo>(bursts: P[][], from: number, dir: 1 | -1, f: Filter): [number, number] | null {
  for (let b = from + dir; b >= 0 && b < bursts.length; b += dir) {
    const i = bursts[b].findIndex((p) => matches(p, f));
    if (i >= 0) return [b, i];
  }
  return null;
}

/** How many photos each filter shows, for the counts on its chip. */
export function filterCounts(list: Photo[]): Record<Filter, number> {
  const out = Object.fromEntries(FILTERS.map(([k]) => [k, 0])) as Record<Filter, number>;
  for (const p of list) for (const [k] of FILTERS) if (matches(p, k)) out[k]++;
  return out;
}

/**
 * Where a filter picked on the rail starts a pass: the photo on screen for All, else the event's
 * first photo the filter shows; -1 when it shows none.
 */
export function filterStart(list: Photo[], at: number, f: Filter): number {
  return f === "all" ? at : list.findIndex((p) => matches(p, f));
}

/** The segment after `f` on the rail (F), or before it (Shift+F), round the end; a star filter
 * counts as Kept. */
export function cycleFilter(f: Filter, dir: 1 | -1): Filter {
  const i = SHOWS.indexOf(starsOf(f) ? "keepers" : f);
  return SHOWS[(i + dir + SHOWS.length) % SHOWS.length];
}

/**
 * The photo to show once the one at `from` is decided (K, X, Space, a star): the next one the
 * filter shows, as → goes; null when there is none.
 */
export function afterDecision(list: Photo[], from: number, f: Filter): number | null {
  const next = nextIndex(list, from, 1, f);
  return next !== from ? next : null;
}

/** Why the engine couldn't analyse a photo, in plain words, from what it said (`PhotoAssessment.error`). */
export function failureText(error: string | null | undefined): string {
  if (!error) return "Pickadee couldn't analyse this photo.";
  if (error.startsWith("the engine stopped")) return "The engine stopped on this photo: it crashed, or took over two minutes.";
  if (error.startsWith("reading ")) return "Pickadee couldn't read the file: was its drive away?";
  if (error.startsWith("decoding ")) return "Pickadee couldn't decode this raw file.";
  if (error.includes("not a Bayer image")) return "This raw isn't one Pickadee can measure.";
  return `Pickadee couldn't analyse this photo: ${error}`;
}

/** The suggestion box's label ("Keep", "Keep ★★★★" with Stars by sharpness on, "Reject · Soft eye", "Unsure · Cut off"). */
export function suggestionLabel(s: Suggestion, labels: readonly (readonly [string, string])[]): string {
  const name = (r: string) => labels.find(([k]) => k === r)?.[1] ?? r;
  if (s.verdict === "keep") return s.stars ? `Keep ${"★".repeat(s.stars)}` : "Keep";
  const reasons = s.reasons.map(name).join(", ");
  return s.verdict === "reject" ? `Reject · ${reasons}` : `Unsure · ${reasons}`;
}

/** The filmstrip's mark for an undecided frame: its stars, "Reject?" or "?". */
export function suggestionMark(s: Suggestion | null): string {
  if (!s) return "";
  return s.verdict === "keep" ? "★".repeat(s.stars) : s.verdict === "reject" ? "Reject?" : "?";
}

// ----- Two piles: Keep and Reject, the Reject pile grouped by reason ---------------------------

export type TileMode = "frame" | "eye" | "subject";

/** What a pile tile needs of a frame: its decision and the engine's pile, reasons and rank. */
export interface PileTile {
  id: number;
  verdict: "undecided" | "keep" | "reject";
  pile: "keep" | "reject";
  reasons: string[];
  rank: number | null;
  /** The Reject group it shows in when not its first reason (`BY_YOU`); for display only. */
  group?: string;
  /** Decided by hand into the other pile than the engine's. */
  byHand?: boolean;
}

/** The Reject group of frames the user rejected out of the engine's Keep pile (X on the pick). */
export const BY_YOU = "by-you";

/** The pile a frame shows in: its decision once made, else the engine's. */
export const shownPile = (x: PileTile) => (x.verdict === "keep" ? "keep" : x.verdict === "reject" ? "reject" : x.pile);

/** The Reject group a tile shows in: `group`, else its first reason, else "none". */
export const groupOf = (x: PileTile) => x.group ?? x.reasons[0] ?? "none";

/**
 * A burst's frames, sharpest eye first: `eye` is a frame's eye sharpness (the engine's eye
 * against the burst's sharpest), null when it has none measured; those come after the measured ones,
 * in the order given. The sort is stable, so equal eyes keep their order.
 */
export function bySharpness<T>(frames: T[], eye: (x: T) => number | null): T[] {
  const measured = frames.filter((x) => eye(x) !== null);
  const rest = frames.filter((x) => eye(x) === null);
  return [...measured.sort((a, b) => eye(b)! - eye(a)!), ...rest];
}

/**
 * The Keep pile, and the Reject pile by group (`groupOf`): `not-picked` first, then the others in
 * `order` (unknown ones after them), "none" for no reason, and `BY_YOU` last. Keep and each group
 * are sharpest eye first when `eye` is given (`bySharpness`), else in file name order
 * (`name`: the camera's name, its numbers counted as numbers), which also settles equal eyes; a close
 * call wears its badge where it falls.
 */
export function groupPile<T extends PileTile>(
  tiles: T[],
  order: readonly string[],
  name: (x: T) => string,
  eye?: (x: T) => number | null,
): { keep: T[]; groups: { reason: string; tiles: T[] }[] } {
  const byName = (a: T, b: T) => name(a).localeCompare(name(b), "en", { numeric: true, sensitivity: "base" });
  const named = [...tiles].sort(byName);
  const sorted = eye ? bySharpness(named, eye) : named;
  const keep = sorted.filter((x) => shownPile(x) === "keep");
  const rej = sorted.filter((x) => shownPile(x) === "reject");
  const place = (r: string) =>
    r === "not-picked" ? -1 : r === BY_YOU ? order.length + 2 : r === "none" ? order.length + 1 : order.includes(r) ? order.indexOf(r) : order.length;
  const reasons = [...new Set(rej.map(groupOf))].sort((a, b) => place(a) - place(b));
  return { keep, groups: reasons.map((reason) => ({ reason, tiles: rej.filter((x) => groupOf(x) === reason) })) };
}

/** X's reasons: the engine's, else not-picked in a burst, else none. */
export const moveReasons = (engine: string[], inBurst: boolean) => (engine.length ? engine : inBurst ? ["not-picked"] : []);

/**
 * K and X (and the inspector's Keep and Reject) on `ids`: the change each frame gets, in order.
 * Keep is the verdict; Reject is X's reasons (`moveReasons`), or the bare verdict when there are
 * none. A frame already decided into that pile is left out, so X never overwrites the reasons
 * picked for a reject, nor K a keeper's stars. `tiles` is the burst on screen.
 */
export function moveChanges(
  ids: number[],
  to: "keep" | "reject",
  tiles: Pick<PileTile, "id" | "verdict">[],
  engineReasons: (id: number) => string[],
): [number, Change][] {
  const inBurst = tiles.length > 1;
  const out: [number, Change][] = [];
  for (const id of ids) {
    if (tiles.find((t) => t.id === id)?.verdict === to) continue;
    const reasons = moveReasons(engineReasons(id), inBurst);
    out.push([id, to === "keep" ? { kind: "verdict", verdict: "keep" } : reasons.length ? { kind: "reasons", reasons } : { kind: "verdict", verdict: "reject" }]);
  }
  return out;
}

/**
 * Shift+K, "keep this one, reject the rest": `id` moves to Keep and every other frame of the burst
 * to Reject, as K and X move them (`moveChanges`: a keeper keeps its stars, a reject its reasons; a
 * frame kept before is rejected now). Empty when `id` isn't in the burst.
 */
export function keepOnlyChanges(
  id: number,
  tiles: Pick<PileTile, "id" | "verdict">[],
  engineReasons: (id: number) => string[],
): [number, Change][] {
  if (!tiles.some((t) => t.id === id)) return [];
  const rest = tiles.filter((t) => t.id !== id).map((t) => t.id);
  return [...moveChanges([id], "keep", tiles, engineReasons), ...moveChanges(rest, "reject", tiles, engineReasons)];
}

/**
 * Shift+X, "reject the whole burst": every frame of the burst moves to Reject as X moves it
 * (`moveChanges`: a reject keeps its reasons, a keeper is rejected with the engine's or not-picked).
 */
export function rejectAllChanges(
  tiles: Pick<PileTile, "id" | "verdict">[],
  engineReasons: (id: number) => string[],
): [number, Change][] {
  return moveChanges(tiles.map((t) => t.id), "reject", tiles, engineReasons);
}

export const nextTileMode = (m: TileMode): TileMode => (({ frame: "eye", eye: "subject", subject: "frame" }) as const)[m];

/** The ids from `a` to `b` inclusive, in the order shown; just `b` when `a` isn't shown. */
export function rangeIds(shown: number[], a: number, b: number): number[] {
  const [i, j] = [shown.indexOf(a), shown.indexOf(b)].sort((x, y) => x - y);
  return i < 0 ? [b] : shown.slice(i, j + 1);
}

/** Each photo's burst (its index in `bursts`, lists of photo ids), for `mergeAssessments`. */
export function photoBursts(bursts: number[][]): Map<number, number> {
  return new Map(bursts.flatMap((ids, i) => ids.map((id): [number, number] => [id, i])));
}

/**
 * The engine's results read again, by photo (stale-while-revalidate). A photo the engine is
 * measuring again ("waiting", its result cleared because its eye mark came, went or was undone)
 * keeps the result it had, flagged `remeasuring`, so its tile stays in its pile with its rank
 * and eye share until the new result arrives (done, or failed). Meanwhile the engine
 * ranks the rest of its burst without it, so every other frame of that burst (`bursts`: photo to
 * burst) keeps its previous result too, flagged `held`. A photo that never had a result (or whose
 * last one failed) is taken as it comes; photos no longer listed are dropped.
 */
export function mergeAssessments<A extends { photo: number; status: string; assessment: unknown; remeasuring?: boolean; held?: boolean }>(
  prev: Map<number, A>,
  next: A[],
  bursts: Map<number, number> = new Map(),
): Map<number, A> {
  const out = new Map<number, A>();
  for (const a of next) {
    const before = prev.get(a.photo);
    if (a.status === "waiting" && before !== undefined && before.assessment !== null) {
      const { held: _held, ...rest } = before;
      out.set(a.photo, { ...rest, remeasuring: true } as A);
    } else out.set(a.photo, a);
  }
  const busy = new Set([...out.values()].filter((a) => a.remeasuring).flatMap((a) => bursts.get(a.photo) ?? []));
  for (const [photo, a] of out) {
    const b = bursts.get(photo);
    const before = prev.get(photo);
    if (b === undefined || !busy.has(b) || a.remeasuring || !before || before.assessment === null) continue;
    const { remeasuring: _remeasuring, ...rest } = before;
    out.set(photo, { ...rest, held: true } as A);
  }
  return out;
}

/**
 * Whether two eyes (fractions of the stored image, or none) are the same: both none, or the same
 * point within float noise (a point through pixels and back). Saving such an eye changes nothing.
 */
export const sameEye = (a: [number, number] | null, b: [number, number] | null) =>
  a === null || b === null ? a === b : Math.abs(a[0] - b[0]) < 1e-9 && Math.abs(a[1] - b[1]) < 1e-9;

/** The eye a tile and its crop centre on: the user's mark, else the engine's measured eye; null when neither. */
export const eyeAt = (photo: { eye: [number, number] | null }, facts: { eye: [number, number] | null } | null) => photo.eye ?? facts?.eye ?? null;

/** What the eye box says: the engine's result, only if it was `measured` where the eye is now (`at`); null until then. */
export const eyeState = (at: [number, number] | null, measured: [number, number] | null, soft: boolean | null): "sharp" | "soft" | null =>
  soft === null || at === null || !sameEye(at, measured) ? null : soft ? "soft" : "sharp";

/**
 * The picks grid's photos (hand-off spec 2026-11-18 §5): of each burst its pick, of each single the
 * photo itself, when the engine suggests keeping it and the user hasn't decided it. Ordered by the
 * suggested stars when there are some (Stars by sharpness), then the bursts' picks before the singles,
 * then capture order.
 */
export function picks(
  groups: Pick<PhotoSummary, "id" | "verdict">[][],
  assess: Map<number, { assessment: { pick: boolean; suggestion: Pick<Suggestion, "verdict" | "stars"> } | null }>,
): number[] {
  const out: { id: number; stars: number; single: number; at: number }[] = [];
  groups.forEach((g, at) => {
    const best = g.length > 1 ? g.find((p) => assess.get(p.id)?.assessment?.pick) : g[0];
    const a = best && assess.get(best.id)?.assessment;
    if (best && a && best.verdict === "undecided" && a.suggestion.verdict === "keep") {
      out.push({ id: best.id, stars: a.suggestion.stars, single: g.length > 1 ? 0 : 1, at });
    }
  });
  return out.sort((x, y) => y.stars - x.stars || x.single - y.single || x.at - y.at).map((x) => x.id);
}

type Assessed = Pick<PhotoAssessment, "status"> & {
  assessment: { suggestion: Pick<Suggestion, "reasons">; pile: "keep" | "reject"; rank: number | null } | null;
};

/**
 * A frame as a pile tile: once decided, its verdict and its own reasons; while undecided, the
 * engine's pile, reasons and rank. A frame the engine hasn't measured yet (or couldn't)
 * shows in Keep, never in Reject. A frame decided into the other pile than the engine's is marked
 * `byHand`, and one rejected out of the engine's Keep pile shows in the `BY_YOU` group (its reasons,
 * the catalog's, stay as they are). The Cull piles and the bursts rail both count with it.
 */
export function pileTile(p: Pick<PhotoSummary, "id" | "verdict" | "reasons">, a: Assessed | null | undefined): PileTile {
  const verdict = p.verdict === "keep" || p.verdict === "reject" ? p.verdict : "undecided";
  const x = a?.assessment ?? null;
  const tile: PileTile = {
    id: p.id,
    verdict,
    pile: x?.pile ?? "keep",
    reasons: verdict === "undecided" ? (x?.suggestion.reasons ?? []) : verdict === "reject" ? p.reasons : [],
    rank: x?.rank ?? null,
  };
  if (x && verdict !== "undecided" && verdict !== x.pile) tile.byHand = true;
  if (x && verdict === "reject" && x.pile === "keep") tile.group = BY_YOU;
  return tile;
}

/** What `controlTakesKey` needs of the focused element. */
export interface Focused {
  tagName?: string;
  type?: string;
  /**
   * Reached with the keyboard: a Tab press moved the focus to it, and it matches `:focus-visible`.
   * Not after a mouse click. (`:focus-visible` alone can't tell at keydown: in WebView2, as in
   * Chromium, a button clicked with the mouse matches it as soon as any key is pressed.)
   */
  byKeyboard: boolean;
  /** It is one of the piles' tiles, or inside one. */
  inTile: boolean;
}

/**
 * Whether Enter or Space goes to the focused element instead of the screen: a button, link or form
 * control reached with the keyboard, outside the piles' tiles. After a mouse click the focus stays
 * on what was clicked, and Enter there is still the screen's (the burst is done), never a second
 * click. A tile is the screen's however it was reached. A checkbox or radio keeps Enter for the
 * screen: Enter does nothing on one.
 */
export function controlTakesKey(f: Focused | null | undefined, key: "Enter" | " "): boolean {
  if (!f || !f.byKeyboard || f.inTile) return false;
  const tag = (f.tagName ?? "").toUpperCase();
  if (tag === "INPUT") return key === " " || !["checkbox", "radio"].includes((f.type ?? "text").toLowerCase());
  return ["BUTTON", "A", "SELECT", "TEXTAREA", "SUMMARY"].includes(tag);
}

/**
 * Whether a key press's target takes typing (a text field, a list, an editable area): the screen's
 * keys leave it alone. A checkbox or a button is not one, so K, X and Enter still work on them.
 */
export function takesTyping(t: { tagName?: string; type?: string; isContentEditable?: boolean } | null | undefined): boolean {
  if (!t) return false;
  if (t.isContentEditable) return true;
  const tag = (t.tagName ?? "").toUpperCase();
  if (tag === "TEXTAREA" || tag === "SELECT") return true;
  if (tag !== "INPUT") return false;
  return !["checkbox", "radio", "button", "submit", "reset", "range", "color", "file", "image"].includes((t.type ?? "text").toLowerCase());
}

/**
 * Whether a burst is done on the bursts rail (spec §2.6: once Enter has been pressed on it or all
 * its frames are decided): every frame is decided, or at least one is and every frame still
 * undecided is one the engine couldn't measure (Enter leaves those undecided). It is read from the
 * decisions and the engine's results, so it holds after a reload.
 */
export function burstDone(photos: Pick<PhotoSummary, "id" | "verdict">[], assess: Map<number, Pick<PhotoAssessment, "status">>): boolean {
  const open = photos.filter((p) => p.verdict === "undecided");
  return open.length === 0 || (open.length < photos.length && open.every((p) => assess.get(p.id)?.status === "failed"));
}

/** How many of a burst's frames show in each pile, and whether it is done (`burstDone`). */
/**
 * An undecided frame the engine hasn't measured yet (no result, and it didn't fail): Cull shows it
 * in a Measuring lane, in neither pile, so a burst being analysed doesn't look like all keepers. A
 * frame the engine couldn't read stays in Keep (Enter leaves it undecided).
 */
export const isMeasuring = (verdict: PileTile["verdict"], a: Assessed | null | undefined) =>
  verdict === "undecided" && !a?.assessment && a?.status !== "failed";

export function pileCounts(photos: Pick<PhotoSummary, "id" | "verdict" | "reasons">[], assess: Map<number, Assessed>) {
  let keep = 0;
  let measuring = 0;
  for (const p of photos) {
    const a = assess.get(p.id);
    const t = pileTile(p, a);
    if (isMeasuring(t.verdict, a)) measuring++;
    else if (shownPile(t) === "keep") keep++;
  }
  return { keep, reject: photos.length - keep - measuring, measuring, done: burstDone(photos, assess) };
}

type Box = [number, number, number, number];

/** A box (x0, y0, x1, y1, fractions of the stored image) in the upright picture, for EXIF orientation `o`. */
export function uprightBox(b: Box, o: number): Box {
  switch (o) {
    case 3:
      return [1 - b[2], 1 - b[3], 1 - b[0], 1 - b[1]];
    case 6:
      return [1 - b[3], b[0], 1 - b[1], b[2]];
    case 8:
      return [b[1], 1 - b[2], b[3], 1 - b[0]];
    default:
      return b;
  }
}

/** The eye inset goes in a tile's left corner when the animal's box is centred right of the upright picture's middle. */
export function insetLeft(box: Box | null, orientation: number): boolean {
  if (!box) return false;
  const [x0, , x1] = uprightBox(box, orientation);
  return (x0 + x1) / 2 > 0.5;
}
