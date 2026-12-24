// Wording and small rules of the life list (plan life-list), shared by its screen and the mock,
// and of the species guide (plan species-guide): the detail's How to tell it and About.
import type { CountryName, DexGroup, DexPack, DexShow, DexSort, Iucn, MemberView, SpeciesNames } from "./api";

export const GROUP_LABELS: Record<DexGroup, string> = {
  birds: "Birds",
  mammals: "Mammals",
  reptiles: "Reptiles",
  amphibians: "Amphibians",
  dragonflies: "Dragonflies",
  other: "Other",
};

/** Each segment's sort when it is picked: Left to see starts with the most observed. */
export const DEFAULT_SORT: Record<DexShow, DexSort> = { seen: "number", left: "observed", all: "number" };

export const SORT_LABELS: Record<DexSort, string> = {
  number: "Number",
  observed: "Most observed",
  recent: "Recently seen",
  name: "Name",
};

/** "940", "18.4k", "29k", "1.2M". */
export function compact(n: number): string {
  if (n < 1000) return String(n);
  const [value, unit] = n < 1e6 ? [n / 1e3, "k"] : [n / 1e6, "M"];
  const text = value >= 100 ? Math.round(value).toString() : value.toFixed(1).replace(/\.0$/, "");
  return `${text}${unit}`;
}

/** "1 observation", "940 observations", "18.4k observations". */
export const observations = (n: number) => `${compact(n)} ${n === 1 ? "observation" : "observations"}`;

/** "#0042" padded to the digits of the list's size; "—" for a species no list numbers. */
export function dexNumber(n: number | null, size: number): string {
  if (n === null) return "—";
  return `#${String(n).padStart(String(Math.max(size, n)).length, "0")}`;
}

/** A share as a width for a progress bar, never 0 for something seen. */
export function share(seen: number, known: number): string {
  if (known <= 0 || seen <= 0) return "0%";
  return `${Math.max(1.5, Math.min(100, (seen / known) * 100)).toFixed(2)}%`;
}

// ----- The packs -----------------------------------------------------------------------

/** Every regular card is collected; rare ones never count against it. */
export const packDone = (p: DexPack) => p.regular > 0 && p.collected === p.regular;

/** The packs as the screen shows them: complete, then the furthest along, then those with only a rare
 * card, then the ones not started, each in the order given. */
export function packOrder(packs: DexPack[]): DexPack[] {
  const at = (p: DexPack) => (p.collected > 0 ? 1 + p.collected / p.regular : p.rareCollected > 0 ? 1 : 0);
  return [...packs].sort((a, b) => at(b) - at(a));
}

// ----- The species guide ------------------------------------------------------------------------

/** The IUCN Red List categories, as the chip's title spells them. */
export const IUCN_NAMES: Record<Iucn, string> = {
  LC: "Least Concern",
  NT: "Near Threatened",
  VU: "Vulnerable",
  EN: "Endangered",
  CR: "Critically Endangered",
  EW: "Extinct in the Wild",
  EX: "Extinct",
  DD: "Data Deficient",
};

/** "From Wikipedia's Description"; "From Wikipedia" when the section has no heading. */
export const fromWikipedia = (section: string | null) => (section ? `From Wikipedia's ${section}` : "From Wikipedia");

/** The detail's scope is a country: look-alikes not listed there say "Not here". */
export const isCountry = (scope: string) => scope !== "world" && scope !== "none";

/** The heading over the look-alike groups. */
export const confusedTitle = (inCountry: boolean) => (inCountry ? "Easily confused here with" : "Easily confused with");

/** The heading over related species, shown when the species is in no group. */
export const relatedTitle = (inCountry: boolean) => (inCountry ? "Related species here" : "Related species");

/** What a member's row marks: the tick when seen anywhere, "Not here" (in a country scope only:
 * in the world, `here` means some country lists it), and the label read out for both. */
export function memberMarks(m: Pick<MemberView, "seen" | "here" | "this">, inCountry: boolean): { seen: boolean; notHere: boolean; label: string } {
  const notHere = inCountry && !m.here;
  const label = [m.this ? "This species" : "", m.seen ? "You've seen it" : "", notHere ? "Not here" : ""].filter(Boolean).join(" · ");
  return { seen: m.seen, notHere, label };
}

/** A group's countries, in the world scope: "In France and Spain", "In China, Hong Kong, Taiwan,
 * Japan and 7 more"; "Everywhere" for a group with none. */
export function whereLine(where: CountryName[], max = 4): string {
  const names = where.map((c) => c.name);
  if (names.length === 0) return "Everywhere";
  if (names.length === 1) return `In ${names[0]}`;
  if (names.length <= max) return `In ${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
  return `In ${names.slice(0, max).join(", ")} and ${names.length - max} more`;
}
