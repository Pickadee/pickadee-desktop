// The import panel's rules (spec §6.3): a Join link sits between neighbouring new days (next to
// each other in the list, not necessarily in the calendar); joined days become one event. Days
// that already belong to an event go back into it and aren't offered.

import type { Choice, DaySummary } from "./api";

/** The days not yet in an event, in list order: the ones the panel offers. */
export function newDays(days: DaySummary[]): DaySummary[] {
  return days.filter((d) => d.event === null);
}

/**
 * New days grouped by the Join links. `joins` indexes the new days only: `joins[i]` is the Join
 * link above new day i, joining it to new day i - 1 (`joins[0]` has no day above it and is unused).
 */
export function groupDays(days: DaySummary[], joins: boolean[]): DaySummary[][] {
  const groups: DaySummary[][] = [];
  newDays(days).forEach((day, i) => {
    if (i > 0 && joins[i]) groups[groups.length - 1].push(day);
    else groups.push([day]);
  });
  return groups;
}

/**
 * What a group typed into, keyed by its first day, when its first day `from` joins the group
 * above (first day `into`): the joined group keeps `into`'s value, or takes `from`'s when it has
 * none, so a name typed before joining is never lost.
 */
export function carryOnJoin<T>(byGroup: Record<string, T>, from: string, into: string, empty: (v: T) => boolean): void {
  if (!(from in byGroup)) return;
  if (!(into in byGroup) || empty(byGroup[into])) byGroup[into] = byGroup[from];
  delete byGroup[from];
}

/** One choice per group: its name, or the existing event it joins. */
export function choicesFor(groups: DaySummary[][], names: string[], joinTo: (number | null)[]): Choice[] {
  return groups.map((g, i) => ({ days: g.map((d) => d.day), name: (names[i] ?? "").trim(), join: joinTo[i] ?? null }));
}
