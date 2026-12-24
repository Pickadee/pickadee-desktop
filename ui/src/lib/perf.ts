// The perf log (fast-newest-events spec §4): how long screens and pictures took, as the user saw
// them, posted to the host's `POST /perf` (one JSON line each in the data folder's cache\logs,
// see perf.rs). The host checks each measure; the log is best effort, and outside the app nothing
// is sent. No imports, so the tests run it under node. A measure never says which event or photo.

export type What = "screen" | "grid" | "preview" | "raw" | "inset";

export interface Measure {
  what: What;
  ms: number;
  /** `memory` or `library` for a picture (stages B and C add `pack` and `window`); `catalog` for a
   * screen or grid (stage A adds `snapshot`). */
  source: string;
  screen?: string;
  /** How many photos the screen or grid has. */
  n?: number;
}

const inApp = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** A screen change's clock: started when the router changes screen, read when that screen drew. */
export class ScreenClock {
  private started: { screen: string; event: number | null; at: number } | null = null;

  start(screen: string, event: number | null, now: number) {
    this.started = { screen, event, at: now };
  }

  /** The time since `start` for this screen and event, once; null when it isn't the one started. */
  drawn(screen: string, event: number | null, now: number): number | null {
    const s = this.started;
    if (!s || s.screen !== screen || s.event !== event) return null;
    this.started = null;
    return now - s.at;
  }
}

/** The app's one screen clock: `router.go` starts it, the screens read it. */
export const screens = new ScreenClock();

/** The JSON the host gets: the measure, its time to a tenth of a millisecond. */
export function body(m: Measure): string {
  return JSON.stringify({ ...m, ms: Math.round(m.ms * 10) / 10 });
}

/** Posts one measure to the host. */
export async function record(m: Measure) {
  if (!inApp) return;
  try {
    await fetch("http://pickadee.localhost/perf", { method: "POST", body: body(m) });
  } catch {
    // The log is best effort.
  }
}

/** Resolves once the next frame has been painted. */
export function painted(): Promise<void> {
  return new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
}

/** Where a screen's or grid's data came from: the catalog, or what the page kept (`snapshot`). */
export type DrawnFrom = "catalog" | "snapshot";

/** The screen has drawn with its data: records how long since the router changed to it, once per
 * change (a later call for the same change, as the catalog's after a snapshot's, records nothing). */
export async function screenDrawn(screen: string, event: number | null, n?: number, source: DrawnFrom = "catalog") {
  await painted();
  const ms = screens.drawn(screen, event, performance.now());
  if (ms !== null) record({ what: "screen", ms, source, screen, n });
}

/** An event's grid has drawn its first tiles: records how long since `since` (Cull's start), unless
 * `still` says the screen has gone meanwhile. */
export async function gridDrawn(n: number, since: number, still: () => boolean = () => true, source: DrawnFrom = "catalog") {
  await painted();
  if (!still()) return;
  record({ what: "grid", ms: performance.now() - since, source, n });
}
