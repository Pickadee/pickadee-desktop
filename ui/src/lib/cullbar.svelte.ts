// What the open event shows outside Cull's own markup: the title bar names the
// event (EventBar.svelte), and the column at the left (ViewColumn.svelte) switches its view and what
// it shows. Cull puts its event, its view, what it shows and its counts here while it is on screen.
// A tab switch makes a new Cull before the old one goes, so a Cull only takes back its own (`release`).
import type { EventCard, RegionSet } from "./api";
import type { Show } from "./cull";
import type { Sighting } from "./threatened";

export type CullView = "photo" | "grid" | "videos";

/** A finer choice under All or Kept: its key, its word and how many it shows. */
export type SubFilter = [key: string, label: string, n: number];

export interface CullBarHost {
  readonly card: EventCard | null;
  readonly view: CullView;
  readonly show: Show;
  /** How many photos (or clips) each choice shows. */
  readonly counts: Record<Show, number>;
  /** The finer choices under the one picked (Grid: Undecided under All, Unexported... under Kept). */
  readonly subs: SubFilter[];
  /** The finer choice on, if one is. */
  readonly sub: string | null;
  /** The least rating shown, 0 for any. */
  readonly stars: number;
  /** The event's threatened sightings. */
  readonly threatened: Sighting[];
  openPhoto(id: number): void;
  setView(v: CullView): void;
  pick(show: Show): void;
  pickSub(key: string): void;
  pickStars(n: number): void;
  regionChanged(r: RegionSet): void;
  rescanned(c: EventCard): void;
}

class CullBar {
  host: CullBarHost | null = $state.raw(null);
  /** The last region change: the picker says how many photos it renamed. */
  region: RegionSet | null = null;
  /** Whose bar it is, outside Svelte's state: in the old Cull's onDestroy, `host` still reads as the
   * old one, which blanked the bar and the column of the event just opened. */
  #holder: CullBarHost | null = null;

  take(host: CullBarHost) {
    this.#holder = this.host = host;
  }
  release(host: CullBarHost) {
    if (this.#holder === host) this.#holder = this.host = null;
  }
}

export const cullBar = new CullBar();
