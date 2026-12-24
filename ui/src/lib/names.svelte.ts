// The species names' languages in their order, for everything that names a species:
// read from the settings when the app starts, and set by Settings as it saves a change. The rules
// are in names.ts.
import { LANGS, orderOf, type Lang } from "./names";

export const speciesNames = $state<{ order: Lang[] }>({ order: [...LANGS] });

/** Applies the order saved in the settings (`species_names`). */
export function applyNames(saved: unknown) {
  speciesNames.order = orderOf(saved);
}
