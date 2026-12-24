/** Export to: the words and rules the menu, the footer and the photo view's button share. */

import type { ExportProgram, ExportResult, ExportVersion } from "./api";

/** How many programs are quick actions. */
export const QUICK = 2;

/**
 * The quick actions: the programs exported to most often, most used first; none before the first
 * export. Programs used equally often keep the list's order (by name).
 */
export function quickPrograms(programs: readonly ExportProgram[], n = QUICK): ExportProgram[] {
  return programs
    .filter((p) => p.uses > 0)
    .map((p, i) => ({ p, i }))
    .sort((a, b) => b.p.uses - a.p.uses || a.i - b.i)
    .slice(0, n)
    .map((x) => x.p);
}

/** "Export to", or "Export 3 to" for several photos. */
export const exportLabel = (n: number) => (n > 1 ? `Export ${n} to` : "Export to");

/** The footer's button: "Export 12 to", the count always there; "Export to" with nothing to export. */
export const footerLabel = (n: number) => (n > 0 ? `Export ${n} to` : "Export to");

/**
 * The version a program gets: the switch's side once the user touched it (`chose`), else what is
 * remembered for the program, else the denoised.
 */
export const versionFor = (p: Pick<ExportProgram, "original">, chose: ExportVersion | null): ExportVersion =>
  chose ?? (p.original ? "original" : "denoised");

/** The side of the switch that shows on: the user's, else Denoised. */
export const switchSide = (chose: ExportVersion | null): ExportVersion => chose ?? "denoised";

/**
 * What a program's row says beside its name: "Original" when it gets the other version than the
 * switch shows (it remembers Original and the user hasn't touched the switch), so what goes is
 * never hidden. Nothing when no photo has a denoised version.
 */
export function rowNote(p: Pick<ExportProgram, "original">, chose: ExportVersion | null, denoised: number): string {
  return denoised > 0 && versionFor(p, chose) !== switchSide(chose) ? "Original" : "";
}

/** A quick action's tooltip: "Export 3 to Adobe Lightroom", with "(originals)" when that is what goes. */
export function quickTitle(p: Pick<ExportProgram, "name" | "original">, n: number, denoised: number): string {
  const what = denoised > 0 && p.original ? (n > 1 ? " (originals)" : " (original)") : "";
  return `${exportLabel(n)} ${p.name}${what}`;
}

/** The warning's title: how many of the photos are already denoised. */
export function askTitle(denoised: number, total: number): string {
  if (total === 1) return "This photo is already denoised";
  if (denoised === total) return `These ${total} photos are already denoised`;
  return `${denoised} of ${total} photos are already denoised`;
}

/** The warning's line: what the program would get. */
export const askText = (name: string, denoised: number) => `${name} would get ${denoised === 1 ? "its denoised version" : "their denoised versions"}.`;

/**
 * The line after an export: "Exported 3 to Adobe Lightroom: 2 denoised, 1 original." The versions
 * are said only when some went denoised; photos one launch didn't take are said too.
 */
export function sentText(r: Pick<ExportResult, "sent" | "denoised" | "left">, name: string): string {
  const versions = r.denoised > 0 ? (r.denoised === r.sent ? ": denoised" : `: ${r.denoised} denoised, ${r.sent - r.denoised} original`) : "";
  const left = r.left > 0 ? ` ${r.left} more didn't fit: export them next.` : "";
  return `Exported ${r.sent} to ${name}${versions}.${left}`;
}

/** The line after an eBird export: "eBird checklist saved: 2 species." */
export function ebirdText(r: { species: number; leftOut: number }): string {
  return `eBird checklist saved: ${r.species} species.${r.leftOut > 0 ? ` ${r.leftOut} not a bird it knows, left out.` : ""}`;
}

/** The line after cropped JPEGs: "3 crops saved. 1 with no animal found, left out." */
export function croppedText(r: { written: number; noAnimal: number; failed: string[] }): string {
  const none = r.noAnimal > 0 ? ` ${r.noAnimal} with no animal found, left out.` : "";
  const failed = r.failed.length ? ` ${r.failed.length} not saved: ${r.failed.join("; ")}` : "";
  return `${r.written} ${r.written === 1 ? "crop" : "crops"} saved.${none}${failed}`;
}

type Kept = { id: number; verdict: string; location: string; stars?: number };

/**
 * What the footer's export acts on with nothing selected: the keepers the grid shows, so only under
 * Kept and its filters (`progress` says which of them a keeper is under), from `minStars` stars up.
 * Under All and Undecided nothing: exporting keeps, so the whole event mustn't go by one click.
 */
export function shownKeepers(photos: readonly Kept[], filter: string, progress: (id: number) => string, minStars = 0): number[] {
  if (!["kept", "unexported", "exported", "denoised", "edited"].includes(filter)) return [];
  return photos
    .filter((p) => p.verdict === "keep" && p.location === "event" && (p.stars ?? 0) >= minStars && (filter === "kept" || progress(p.id) === filter))
    .map((p) => p.id);
}
