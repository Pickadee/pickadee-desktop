// The threatened species the catalog knows of, read when an event opens.
import * as api from "./api";
import type { Threatened } from "./threatened";

class ThreatenedSpecies {
  names: Threatened = $state.raw({});

  async load() {
    try {
      this.names = await api.threatenedSpecies();
    } catch {
      // No marks: nothing else depends on them.
    }
  }
}

export const threatened = new ThreatenedSpecies();
