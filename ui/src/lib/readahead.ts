// What Cull reads ahead while the user looks at a photo (plan 2026-12-15-raw-read-ahead): the raws
// the user is likely to reach next, most likely first. The app keeps as many of them decoded as its
// memory budget holds, in this order, so the list can be longer than what fits.

import { matches, nextIndex, type Filter } from "./cull.ts";

type Photo = Parameters<typeof matches>[0] & { id: number };

/** At most this many raws are asked for: more than any memory budget holds of full-size raws. */
export const RAW_AHEAD = 48;
/** The camera's JPEGs asked for (the app keeps 60). */
export const PREVIEWS_AHEAD = 40;
/** Photos ahead in the arrows' order, read whatever their burst. */
export const STEPS_AHEAD = 10;

export interface ReadAhead {
  /** Raws, most urgent first; the photo on screen is not in it. */
  raws: number[];
  /** The camera's JPEGs: the next photos first, then the raws' others. */
  previews: number[];
}

/**
 * The read-ahead for the photo at `index` of `order` (the arrows' order) under `filter`:
 * 1. the next photo, and a compare's pinned photo, which is on screen too;
 * 2. the rest of its burst, the frames after it first, then those before it, nearest first, all of
 *    them whatever the filter (the burst rail shows every frame);
 * 3. the next `STEPS_AHEAD` photos the arrows reach;
 * 4. the one before;
 * 5. the other photos of its scene (`scene`, in capture order), those after it first.
 */
export function readAhead(
  order: Photo[],
  index: number,
  filter: Filter,
  burst: Photo[],
  scene: number[],
  pin: number | null,
): ReadAhead {
  if (index < 0 || index >= order.length) return { raws: [], previews: [] };
  const current = order[index].id;
  const steps: number[] = [];
  for (let i = index, n = 0; n < STEPS_AHEAD; n++) {
    const next = nextIndex(order, i, 1, filter);
    if (next === i) break;
    steps.push(order[next].id);
    i = next;
  }
  const before = nextIndex(order, index, -1, filter);
  const at = burst.findIndex((p) => p.id === current);
  const after = at < 0 ? [] : burst.slice(at + 1).map((p) => p.id);
  const earlier = at < 0 ? burst.map((p) => p.id) : burst.slice(0, at).map((p) => p.id).reverse();
  const inScene = scene.indexOf(current);
  const sceneAfter = inScene < 0 ? scene : [...scene.slice(inScene + 1), ...scene.slice(0, inScene).reverse()];
  const raws = unique(
    [
      ...steps.slice(0, 1),
      ...(pin !== null ? [pin] : []),
      ...after,
      ...earlier,
      ...steps,
      ...(before !== index ? [order[before].id] : []),
      ...sceneAfter,
    ],
    current,
    RAW_AHEAD,
  );
  return { raws, previews: unique([...steps, ...raws], current, PREVIEWS_AHEAD) };
}

/** `ids` once each, in order, without `current`, at most `max`. */
function unique(ids: number[], current: number, max: number): number[] {
  const seen = new Set([current]);
  const out: number[] = [];
  for (const id of ids) {
    if (out.length >= max) break;
    if (seen.has(id)) continue;
    seen.add(id);
    out.push(id);
  }
  return out;
}
