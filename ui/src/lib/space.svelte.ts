// What the events and their rejects take on disk (space.rs), shared by the events' cards, the event
// header and the library's panel: read from the catalog when one of them asks, at most every 2 s,
// and kept meanwhile, so a screen opens with the last figures. They stand while the library is away.
import * as api from "./api";
import type { EventSize, LibrarySizes } from "./api";

const EVERY = 2000;

class Space {
  /** The figures as last read; null until then. */
  sizes: LibrarySizes | null = $state.raw(null);
  private readonly byEvent = $derived(new Map((this.sizes?.events ?? []).map((e) => [e.event, e])));
  private reading = false;
  private again = false;

  of(event: number): EventSize | undefined {
    return this.byEvent.get(event);
  }

  /** Reads them again. Asked while a read runs or just after one, once more when its time comes. */
  refresh() {
    if (this.reading) {
      this.again = true;
      return;
    }
    this.reading = true;
    api
      .librarySizes()
      .then((s) => (this.sizes = s))
      // The last figures stay.
      .catch(() => {})
      .finally(() =>
        setTimeout(() => {
          this.reading = false;
          if (!this.again) return;
          this.again = false;
          this.refresh();
        }, EVERY),
      );
  }
}

export const space = new Space();
