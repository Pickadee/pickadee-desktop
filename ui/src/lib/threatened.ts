// Threatened sightings: which photos are of a species the IUCN Red List calls Vulnerable,
// Endangered or Critically Endangered, by their species keyword. No DOM here.

export type ThreatStatus = "VU" | "EN" | "CR";

/** The status by species name in lower case, as `threatened_species` gives it. */
export type Threatened = Readonly<Record<string, string>>;

type Named = { species: string | null };

/** The status of the first threatened species among `photos` (a photo, or a burst's frames). */
export function threatOf(names: Threatened, ...photos: readonly Named[]): ThreatStatus | null {
  for (const p of photos) {
    const status = p.species ? names[p.species.trim().toLowerCase()] : undefined;
    if (status) return status as ThreatStatus;
  }
  return null;
}

export interface Sighting {
  photo: number;
  species: string;
  status: ThreatStatus;
  captured: string | null;
  orientation: number;
}

/** One sighting per burst and threatened species: its first kept frame, else its first. */
export function sightings(
  names: Threatened,
  groups: readonly (readonly (Named & { id: number; verdict: string; captured: string | null; orientation: number })[])[],
): Sighting[] {
  return groups.flatMap((frames) => {
    const seen = new Map<string, Sighting>();
    for (const p of [...frames].sort((a, b) => Number(b.verdict === "keep") - Number(a.verdict === "keep"))) {
      const status = threatOf(names, p);
      if (status && !seen.has(p.species!.toLowerCase()))
        seen.set(p.species!.toLowerCase(), { photo: p.id, species: p.species!, status, captured: p.captured, orientation: p.orientation });
    }
    return [...seen.values()];
  });
}

/** Where a sighting was, for the list: the photo's GPS, to about 10 m. */
export const coordinates = ([lat, lon]: readonly [number, number]) => `${lat.toFixed(4)}, ${lon.toFixed(4)}`;
