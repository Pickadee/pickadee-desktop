// Cull's grid view: the whole event in one view, bursts as stacks. The title bar's marks
// pick All, Kept or Rejected, the same three as in the photo view and the videos. All is
// the whole event, kept and rejected (by bursts: one tile per burst, its cover the keeper, else the
// engine's pick, else its first undecided frame; by singles: every photo), and its Undecided the
// engine's pick of each burst left to decide (no keeper yet), to keep or reject fast; Kept every
// kept photo, the first keeper of a burst carrying the stack's badge, and under it how far they
// got; Rejected every reject, by reason. An open stack shows its other frames after it. Each
// keeper's tags say how far it got, once done (Denoised, Edited): no app is named (the user,
// 22 Nov 2026). Pure, so it can be tested (ui/tests/grid.test.ts).

import type { HandoffLists, PhotoSummary, Scene } from "./api";
import type { Show } from "./cull";
import type { GridGroup } from "./layout";

export type GridFilter = "sug" | "kept" | "all" | "rejects" | Progress;

/**
 * How far a keeper got, the furthest wins: in the editor, its denoised version is back, sent with
 * Export to, or none of those yet.
 */
export type Progress = "unexported" | "exported" | "denoised" | "edited";

/** Under All: the whole event, or only the bursts left to decide. */
export const ALL_FILTERS: [GridFilter, string][] = [
  ["all", "All"],
  ["sug", "Undecided"],
];

/** Under Kept: how far its keepers got. Every keeper is in exactly one of the four. */
export const KEPT_FILTERS: [GridFilter, string][] = [
  ["kept", "All"],
  ["unexported", "Unexported"],
  ["exported", "Exported"],
  ["denoised", "Denoised"],
  ["edited", "Edited"],
];

/** The filter shows keepers (Kept, or one of those under it). */
export const keptOn = (f: GridFilter) => KEPT_FILTERS.some(([k]) => k === f);

/** Which of the title bar's marks a grid filter is under. */
export const showOf = (f: GridFilter): Show => (keptOn(f) ? "kept" : f === "rejects" ? "rejected" : "all");

/** Where a confirmed keeper stands: to denoise, to edit, or in the editor. */
export type Stage = "dxo" | "ready" | "lr";

export interface Handoff {
  stage: Map<number, Stage>;
  /** Keepers whose DNG is back from the denoiser. */
  dng: Set<number>;
  /** Keepers sent to a program with Export to. */
  exported: Set<number>;
}

/**
 * Each confirmed keeper's stage, from the hand-off lists: the event's waiting lists, and the keepers
 * in the editor (of every event). A keeper on none was kept from a sidecar, not confirmed by hand: it
 * goes nowhere, and has no tags.
 */
export function handoffOf(l: Pick<HandoffLists, "waitingDxo" | "waitingLightroom" | "inLightroomIds" | "exportedIds"> | null, event: number): Handoff {
  const out: Handoff = { stage: new Map(), dng: new Set(), exported: new Set() };
  if (!l) return out;
  for (const g of l.waitingDxo) if (g.event === event) for (const t of g.photos) out.stage.set(t.id, "dxo");
  for (const g of l.waitingLightroom)
    if (g.event === event)
      for (const t of g.photos) {
        out.stage.set(t.id, "ready");
        if (t.dng) out.dng.add(t.id);
      }
  for (const id of l.inLightroomIds ?? []) out.stage.set(id, "lr");
  for (const id of l.exportedIds ?? []) out.exported.add(id);
  return out;
}

/**
 * How far a keeper got: edited (in the editor), else denoised (its DNG is back), else exported (sent
 * with Export to), else unexported. One kept from a sidecar, on no list and never sent, is
 * unexported as far as Pickadee knows.
 */
export const progressOf = (id: number, h: Handoff): Progress =>
  h.stage.get(id) === "lr" ? "edited" : h.dng.has(id) ? "denoised" : h.exported.has(id) ? "exported" : "unexported";

export interface Tag {
  text: "Denoised" | "Edited";
  title: string;
}

/**
 * A keeper's tags, each only once done: Denoised once its DNG is back, Edited once it is in the
 * editor. Nothing marks a keeper still waiting (the user's call, 22 Nov 2026).
 */
export function tagsOf(id: number, verdict: string, h: Handoff): Tag[] {
  const s = h.stage.get(id);
  if (verdict !== "keep" || !s) return [];
  const out: Tag[] = [];
  if (h.dng.has(id)) out.push({ text: "Denoised", title: "Denoised: its DNG is found" });
  if (s === "lr") out.push({ text: "Edited", title: "In the editor" });
  return out;
}

type Photo = Pick<PhotoSummary, "id" | "verdict" | "reasons"> & { stars?: number };

export interface GridTile {
  id: number;
  /** Its burst, by index. */
  burst: number;
  /** cover: a burst's tile (All, Suggested); keeper; member: a frame of an open stack; reject (Rejected). */
  role: "cover" | "keeper" | "member" | "reject";
  /** The stack's frame count on its badge; 0 for no badge. */
  badge: number;
  /** How many of the burst's frames are kept (a cover's "2 kept"). */
  kept: number;
  /** The burst's stack is open: its tiles sit on one plate. */
  open: boolean;
}

/** A burst's cover: its first keeper, else the engine's pick, else its first undecided frame, else its first. */
export function coverOf(g: Photo[], pick: number | null): number {
  return (g.find((p) => p.verdict === "keep") ?? g.find((p) => p.id === pick) ?? g.find((p) => p.verdict === "undecided") ?? g[0]).id;
}

/**
 * The grid's tiles for filter `f`. `open` holds the bursts whose stacks are open; `pickOf` gives a
 * burst's pick (or null); `reasons` is the order the rejects go in (by their first reason, those
 * without one last, then in capture order). Keepers show from `minStars` stars up.
 */
export function gridTiles(
  groups: Photo[][],
  f: GridFilter,
  open: ReadonlySet<number>,
  h: Handoff,
  pickOf: (burst: number) => number | null,
  reasons: readonly string[],
  minStars = 0,
): GridTile[] {
  const out: GridTile[] = [];
  if (f === "rejects") {
    const place = (p: Photo) => {
      const i = reasons.findIndex((r) => p.reasons.includes(r));
      return i < 0 ? reasons.length : i;
    };
    const rej = groups.flatMap((g, b) => g.filter((p) => p.verdict === "reject").map((p, at) => ({ p, b, at })));
    rej.sort((x, y) => place(x.p) - place(y.p) || x.b - y.b || x.at - y.at);
    return rej.map(({ p, b }) => ({ id: p.id, burst: b, role: "reject", badge: 0, kept: 0, open: false }));
  }
  if (f === "sug") {
    groups.forEach((g, b) => {
      if (!leftToDecide(g)) return;
      out.push({ id: coverOf(g, pickOf(b)), burst: b, role: "cover", badge: g.length > 1 ? g.length : 0, kept: 0, open: false });
    });
    return out;
  }
  groups.forEach((g, b) => {
    const isOpen = open.has(b) && g.length > 1;
    const kept = g.filter((p) => p.verdict === "keep").length;
    const badge = g.length > 1 ? g.length : 0;
    const members = (shown: number[]) =>
      isOpen && g.forEach((p) => !shown.includes(p.id) && out.push({ id: p.id, burst: b, role: "member", badge: 0, kept, open: true }));
    if (f === "all") {
      const id = coverOf(g, pickOf(b));
      out.push({ id, burst: b, role: "cover", badge, kept, open: isOpen });
      members([id]);
      return;
    }
    const keepers = g.filter((p) => p.verdict === "keep" && (f === "kept" || progressOf(p.id, h) === f) && (p.stars ?? 0) >= minStars);
    if (keepers.length === 0) return;
    keepers.forEach((p, i) => out.push({ id: p.id, burst: b, role: "keeper", badge: i === 0 ? badge : 0, kept, open: isOpen }));
    members(keepers.map((p) => p.id));
  });
  return out;
}

/** A burst left to decide: no keeper yet, and a frame still undecided. */
const leftToDecide = (g: Photo[]) => !g.some((p) => p.verdict === "keep") && g.some((p) => p.verdict === "undecided");

/** The grid's groupings, in the bar's order. */
export const GRID_GROUPS: [GridGroup, string][] = [
  ["scenes", "Scenes"],
  ["bursts", "Bursts"],
  ["singles", "Singles"],
];

/**
 * Singles: every photo the filter shows on its own, no stacks. Under All that is every photo
 * of the event; under the others, their tiles without the stack badges.
 */
export function singleTiles(
  groups: Photo[][],
  f: GridFilter,
  h: Handoff,
  pickOf: (burst: number) => number | null,
  reasons: readonly string[],
  minStars = 0,
): GridTile[] {
  if (f === "all") return groups.flatMap((g, b) => g.map((p) => ({ id: p.id, burst: b, role: "member" as const, badge: 0, kept: 0, open: false })));
  return gridTiles(groups, f, new Set(), h, pickOf, reasons, minStars).map((t) => ({ ...t, badge: 0, open: false }));
}

export interface SceneSection<T> {
  /** Null for the photos in no scene (not in a burst, or not grouped yet). */
  scene: Scene | null;
  tiles: T[];
}

/** The tiles by scene, in the scenes' order (`sceneOf`: photo id to scene key); a scene the filter
 * leaves empty isn't shown; photos in no scene come last. */
export function sceneSections<T extends { id: number }>(tiles: T[], scenes: Scene[], sceneOf: ReadonlyMap<number, string>): SceneSection<T>[] {
  const by = new Map<string | null, T[]>();
  for (const t of tiles) {
    const k = sceneOf.get(t.id) ?? null;
    const list = by.get(k);
    if (list) list.push(t);
    else by.set(k, [t]);
  }
  const out: SceneSection<T>[] = scenes.flatMap((s) => (by.get(s.key)?.length ? [{ scene: s, tiles: by.get(s.key)! }] : []));
  if (by.get(null)?.length) out.push({ scene: null, tiles: by.get(null)! });
  return out;
}

/** Each photo's scene key, from the scenes' bursts and each burst's photos. */
export function sceneMap(scenes: Scene[], burstPhotos: ReadonlyMap<number, number[]>): Map<number, string> {
  const out = new Map<number, string>();
  for (const s of scenes) for (const b of s.bursts) for (const p of burstPhotos.get(b) ?? []) out.set(p, s.key);
  return out;
}

/** Each filter's count: bursts left to decide, kept photos, every photo, rejects, and how far the event's keepers got. */
export function gridCounts(groups: Photo[][], h: Handoff): Record<GridFilter, number> {
  const all = groups.flat();
  const kept = all.filter((p) => p.verdict === "keep");
  const at = (s: Progress) => kept.filter((p) => progressOf(p.id, h) === s).length;
  return {
    sug: groups.filter(leftToDecide).length,
    kept: kept.length,
    all: all.length,
    rejects: all.filter((p) => p.verdict === "reject").length,
    unexported: at("unexported"),
    exported: at("exported"),
    denoised: at("denoised"),
    edited: at("edited"),
  };
}

/** What the event's rejected photos take on disk, marked or already moved. */
export const rejectBytes = (groups: { verdict: string; size: number }[][]): number =>
  groups.reduce((n, g) => n + g.reduce((m, p) => (p.verdict === "reject" ? m + p.size : m), 0), 0);

/** The filter the grid opens on: Kept once the event has keepers, else Undecided (a new event), else
 * All. */
export const defaultGridFilter = (groups: Photo[][]): GridFilter =>
  groups.some((g) => g.some((p) => p.verdict === "keep")) ? "kept" : groups.some(leftToDecide) ? "sug" : "all";

/** The view a Cull opens in: the grid, unless a photo was asked for (from the life list, Search, …). */
export const openingView = (focus: number | null): "grid" | "photo" => (focus === null ? "grid" : "photo");
