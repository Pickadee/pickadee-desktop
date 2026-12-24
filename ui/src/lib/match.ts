// The one search's pure parts (spec 2026-11-18-unified-search-design.md), tested under node by
// ui/tests/match.test.ts: which events match, the life list query, the dropdown's keyboard order,
// the photos group's line, and a species' photos by event.
import type { DexQuery, DexSighting } from "./api";
import { fold, type Listed } from "./events.ts";
import { dayRange } from "./format.ts";

/** One group of the dropdown or the page. */
export interface Group<T> {
  state: "idle" | "busy" | "done" | "error";
  items: T[];
  error: string | null;
}

/** What the arrows move through, in order. */
export type Item = { kind: "event"; id: number } | { kind: "animal"; key: string } | { kind: "pack"; scope: string; id: string } | { kind: "photo"; photo: number; event: number } | { kind: "all" };

/** The events where every word of `query` is in the name, folder or dates ("12 Oct 2026"),
 * case and accents folded; the first `limit`, in the order given (newest first). */
export function matchEvents<T extends Listed & { lastDay: string }>(events: T[], query: string, limit: number): T[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const text = (e: T) => fold([e.name, e.folder.split(/[\\/]/).pop() ?? "", dayRange(e.firstDay, e.lastDay)].join(" "));
  return events.filter((e) => {
    const t = text(e);
    return words.every((w) => t.includes(w));
  }).slice(0, limit);
}

/** The packs where every word of `query` starts a word of the title or a scientific family,
 * case and accents folded ("ant" is antbirds, not elephants); the first `limit`, in the order given. */
export function matchPacks<T extends { title: string; families: string[] }>(packs: T[], query: string, limit = Infinity): T[] {
  const split = (t: string) => fold(t).split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  const words = split(query);
  if (words.length === 0) return [];
  return packs
    .filter((p) => {
      const of = split([p.title, ...p.families].join(" "));
      return words.every((w) => of.some((o) => o.startsWith(w)));
    })
    .slice(0, limit);
}

/** The life list page for species seen anywhere whose names hold `text`, latest seen first (what the
 * app's `search_animals` answers from its own copy; the mock asks its life list). */
export function animalQuery(text: string, limit: number): DexQuery {
  return { scope: "world", show: "seen", group: null, text, confirmedOnly: false, newOnly: false, sort: "recent", offset: 0, limit };
}

/** What a file found is, under its name: its event, camera and lens. */
export function fileLine(f: { eventName: string; camera: string | null; lens: string | null }): string {
  return [f.eventName, f.camera, f.lens].filter(Boolean).join(" · ");
}

/** The dropdown's items in keyboard order; See all comes last, and only when photos show. */
export function flatItems(
  events: { id: number }[],
  animals: { key: string }[],
  files: { photo: number; event: number }[],
  photos: { photo: number; event: number }[],
  packs: { scope: string; id: string }[] = [],
): Item[] {
  return [
    ...events.map((e): Item => ({ kind: "event", id: e.id })),
    ...animals.map((a): Item => ({ kind: "animal", key: a.key })),
    ...packs.map((p): Item => ({ kind: "pack", scope: p.scope, id: p.id })),
    ...files.map((p): Item => ({ kind: "photo", photo: p.photo, event: p.event })),
    ...photos.map((p): Item => ({ kind: "photo", photo: p.photo, event: p.event })),
    ...(photos.length > 0 ? [{ kind: "all" } as Item] : []),
  ];
}

/** The highlight after an arrow: `d` is 1 (down) or -1 (up); -1 is "nothing", between the last
 * item and the first. */
export function step(at: number, d: 1 | -1, n: number): number {
  if (n === 0) return -1;
  return ((at + 1 + d + (n + 1)) % (n + 1)) - 1;
}

/** The photos group's last line, or null when its tiles say it all, or when the query is a file's
 * (`files` found) and no photo looks like it. `loading`: the model is still loading at start (the
 * engine status' `sceneLoading`). */
export function photoLine(g: Group<unknown>, query: string, loading: boolean, files = 0): string | null {
  if (g.state === "busy" && g.items.length > 0) return null;
  if (g.state === "busy") return loading ? "Loading the search model, a few seconds…" : "Looking at photos…";
  if (g.state === "error") {
    const e = g.error ?? "";
    if (/loading the scene search model/.test(e) && /os error 2|cannot find|not found|no such file/i.test(e))
      return "Photo search needs the scene model (Settings › Engine and models).";
    return `Search didn't work: ${e}`;
  }
  if (g.state === "done" && g.items.length === 0 && query && files === 0) return `No photo looks like “${query}”.`;
  return null;
}

/** A species' photos by event, in the order given (the life list's: latest first). */
export function sightingsByEvent(sightings: DexSighting[]): { event: number; name: string; day: string; photos: DexSighting[] }[] {
  const out: { event: number; name: string; day: string; photos: DexSighting[] }[] = [];
  for (const s of sightings) {
    const g = out.find((x) => x.event === s.event);
    if (g) g.photos.push(s);
    else out.push({ event: s.event, name: s.eventName, day: s.day, photos: [s] });
  }
  return out;
}
