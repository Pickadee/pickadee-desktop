// What the Events page sorts and filters by (plan shell-a): its filter chips, Continue,
// Getting started, and the page as a whole (libraryView). Pure functions over event cards, kept
// free of value imports so the UI tests can run them under node (the search comes in as a
// function). `isEmpty` lives here; api.ts re-exports it.
import type { Checkpoint, EngineStatus, EventCard, NasStatus, StepState } from "./api";

/** An event of Pickadee's own with nothing imported into it yet: it has no folder either. */
export const isEmpty = (e: Pick<EventCard, "photos" | "videos" | "origin">) => e.origin === "imported" && e.photos === 0 && e.videos === 0;

export type Filter = "all" | "progress" | "unculled" | "missing";

/** The filter chips, in their order. */
export const EVENT_FILTERS: [Filter, string][] = [
  ["all", "All"],
  ["progress", "In progress"],
  ["unculled", "Not culled"],
  // Shown only while an event is missing (Home).
  ["missing", "Not found"],
];

const stepOf = (c: EventCard, step: StepState["step"]) => c.flow.find((s) => s.step === step);

/** The step the event is at: the current one, else one running in the background (Analyse). */
export const stepNow = (c: EventCard): StepState | undefined =>
  c.flow.find((s) => s.status === "current") ?? c.flow.find((s) => s.status === "running");

/** Something is under way: the event has photos and a step current or running. A found event not
 * opened yet has its Cull step current at 0 (flow.rs) with nothing started: not until it's opened. */
const underway = (c: EventCard) => c.photos > 0 && stepNow(c) !== undefined && !(c.origin === "found" && !c.analyse);
/** Culled: marked done, or every photo decided (there is no Cull done since 22 Nov 2026). */
const culled = (c: EventCard) => {
  const s = stepOf(c, "cull");
  return s?.status === "done" || (c.photos > 0 && (s?.progress ?? 0) >= 1);
};

/** An event's progress on its card: its Cull step's "38 of 87 decided" and the share decided. */
export const decidedOf = (c: EventCard): { text: string; share: number } => {
  const s = stepOf(c, "cull");
  return { text: s?.count ?? "", share: s?.progress ?? 0 };
};

export function matches(c: EventCard, f: Filter): boolean {
  switch (f) {
    case "all":
      return true;
    case "progress":
      return underway(c);
    case "unculled":
      return !isEmpty(c) && !culled(c);
    case "missing":
      return c.missing;
  }
}

// The sort keeps the order given (the catalog's) between equal days.
const newestFirst = (a: EventCard, b: EventCard) => (b.lastDay < a.lastDay ? -1 : b.lastDay > a.lastDay ? 1 : 0);

/** The open events as the sidebar lists them: the newest shoot first, as Home lists events (the
 * user, 16 Dec 2026; they used to stay in the order they were opened). An event whose card isn't
 * read yet goes last; equal days keep the order they were opened in. */
/** The key that shows the open event at `i` in the newest-first list of `n` (Ctrl+1 is All events,
 * Ctrl+2 to Ctrl+8 the first seven, Ctrl+9 the last), or null when none does. */
export function openKey(i: number, n: number): string | null {
  if (i === n - 1 && n > 7) return "Ctrl+9";
  return i < 7 ? `Ctrl+${i + 2}` : null;
}

export function newestOpen(list: readonly number[], cards: Readonly<Record<number, EventCard>>): number[] {
  const known = list.filter((id) => cards[id] !== undefined);
  return [...known.sort((a, b) => newestFirst(cards[a], cards[b])), ...list.filter((id) => cards[id] === undefined)];
}

/** Up to three events to continue: the checkpoint's first, then the newest. None gone from the library. */
export function continueList(events: EventCard[], resume: Checkpoint | null): EventCard[] {
  const open = events.filter((c) => underway(c) && !c.missing).sort(newestFirst);
  const first = resume ? open.find((c) => c.id === resume.event) : undefined;
  return (first ? [first, ...open.filter((c) => c !== first)] : open).slice(0, 3);
}

export interface LibraryView {
  /** How many events each chip holds, over the whole library. */
  counts: Record<Filter, number>;
  /** The events the filter and the search leave. */
  shown: EventCard[];
  /** How many the filter holds before the search: the M of "N events of M". */
  of: number;
  /** Continue's cards: only on the whole library, not on a search or a filter. */
  continuing: EventCard[];
}

/** The Events page for a filter and a search (`search` narrows a list by the query: events.ts). */
export function libraryView(
  events: EventCard[],
  o: { filter: Filter; query: string; resume: Checkpoint | null },
  search: (list: EventCard[], query: string) => EventCard[],
): LibraryView {
  const counts = Object.fromEntries(EVENT_FILTERS.map(([f]) => [f, events.filter((e) => matches(e, f)).length])) as Record<Filter, number>;
  const browsing = o.filter === "all" && !o.query.trim();
  const shown = search(o.filter === "all" ? events : events.filter((e) => matches(e, o.filter)), o.query);
  const continuing = browsing ? continueList(events, o.resume) : [];
  return { counts, shown, of: counts[o.filter], continuing };
}

/** The engine checks out: a detector and a species model, or idle with nothing waiting (it hasn't
 * started this session, so nothing is known to be missing). */
export function engineChecked(s: Pick<EngineStatus, "state" | "device" | "detector" | "speciesModel"> | null): boolean {
  if (!s) return false;
  if (s.detector && s.speciesModel) return true;
  return s.device === null && (s.state === "idle" || s.state === "stopped");
}

/** Getting started may show: the NAS's status is read and Pickadee isn't listing it (a first look at
 * start could still find an existing user's events), and the engine's status is settled (read,
 * and not starting or restarting). Before that it would tick its items wrong for a moment. */
export function gettingStartedReady(nas: Pick<NasStatus, "looking"> | null, engine: Pick<EngineStatus, "state"> | null): boolean {
  return nas !== null && !nas.looking && engine !== null && (engine.state === "running" || engine.state === "idle" || engine.state === "stopped");
}

/** Getting started's four items, each true once done. The NAS counts as connected when the catalog
 * already holds events found there, whatever the NAS says now. */
export function gettingStarted(
  events: EventCard[],
  nas: Pick<NasStatus, "offline" | "found"> | null,
  engine: Pick<EngineStatus, "state" | "device" | "detector" | "speciesModel"> | null,
): { nas: boolean; engine: boolean; cull: boolean; rejects: boolean } {
  return {
    nas: (nas !== null && !nas.offline && nas.found > 0) || events.some((e) => e.origin === "found"),
    engine: engineChecked(engine),
    cull: events.some((c) => (stepOf(c, "cull")?.progress ?? 0) > 0),
    rejects: events.some((c) => stepOf(c, "rejects")?.status === "done"),
  };
}
