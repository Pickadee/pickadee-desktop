// "Add a folder" (spec §5.1): the words the folder dialog shows for a folder of the library and
// what it would be as an event.
import type { EventRef, FolderPick } from "./api";
import { longDay } from "./format.ts";

/** “Ecuador”, or the event's first day when it has no name. */
export const refTitle = (r: EventRef) => (r.name.trim() ? `“${r.name}”` : longDay(r.firstDay));

/** The event the folder would be: "Ecuador · Mon 1 Apr 2019", or the day alone when its name is a
 * date only. A name without a date gets its days from its photos once they are read. */
export function pickTitle(p: FolderPick): string {
  const when = p.dated ? longDay(p.day) : "dated by its photos";
  return p.name.trim() ? `${p.name} · ${when}` : when;
}

/** The line under it: what happens, or why it can't. */
export function pickNote(p: FolderPick): string {
  if (p.refusal) return p.refusal;
  const base = "Its photos stay where they are: nothing in it is moved or renamed.";
  return p.splits ? `Its photos in ${refTitle(p.splits)} become this event's, with their decisions. ${base}` : base;
}
