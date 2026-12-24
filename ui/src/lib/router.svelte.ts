// Which screen is showing, for which event: Events ("home"), the life list, search, and an event's
// Cull (the hand-off and the rejects live in Cull's grid since 22 Nov 2026). Settings is
// no screen (plan shell-a): a flag opens it as a layer over whichever screen shows, at one of its
// sections.

import { leftEvent, type Screen } from "./leaving";
import { leftEvent as tellLeftEvent } from "./api";
import { screens } from "./perf";

export { EVENT_SCREENS, type Screen } from "./leaving";

/** Settings' sections, in their order. */
export const SETTINGS_SECTIONS = ["general", "library", "handoff", "engine", "keys", "privacy", "about"] as const;
export type SettingsSection = (typeof SETTINGS_SECTIONS)[number];

class Router {
  screen: Screen = $state("home");
  event: number | null = $state(null);
  /** A photo to select when Cull opens (from the life list, Search); taken once, then null. */
  focus: number | null = $state(null);
  /** An event whose Cull opens, or goes, to its Rejected filter (from the library's panel); taken
   * once, then null. */
  rejectsOf: number | null = $state(null);
  /** A scope and species for the life list to open on (from Search); taken
   * once, then null. `seenHere` picks the segment the species is in: Seen, else Left to see. */
  dex: { scope: string; entry: string; seenHere: boolean } | null = $state(null);
  /** A pack for the life list to open on (from Search), in "world" or a country code; taken
   * once, then null. */
  pack: { scope: string; id: string } | null = $state(null);
  /** The scope the life list was last on: a pack in the search counts its cards there. */
  lifeScope = { code: "world", name: "World" };
  /** Settings shows as a layer over the screen. */
  settingsOpen = $state(false);
  settingsSection: SettingsSection = $state("general");

  /** `since` is when the user acted (tabs reads catalog data first); the screen clock starts there,
   * and only when the screen or event really changes. */
  go(screen: Screen, event: number | null = this.event, since: number = performance.now()) {
    if (screen !== this.screen || event !== this.event) screens.start(screen, event, since);
    // Leaving an event: Training may be asked to retrain (left_event decides, in the background).
    const left = leftEvent({ screen: this.screen, event: this.event }, { screen, event });
    if (left !== null) tellLeftEvent(left).catch(() => {});
    this.screen = screen;
    this.event = event;
  }

  /** The life list on a scope ("world" or a country code), at one species. */
  lifeList(scope: string, entry: string, seenHere = false) {
    this.dex = { scope, entry, seenHere };
    this.go("lifelist");
  }

  /** The life list on a scope, at one of its packs. */
  openPack(scope: string, id: string) {
    this.pack = { scope, id };
    this.go("lifelist");
  }

  /** Opens Settings at `section`. */
  settings(section: SettingsSection = "general") {
    this.settingsSection = section;
    this.settingsOpen = true;
  }

  /** The gear and Ctrl+,: opens Settings where it was last, or closes it. */
  toggleSettings() {
    this.settingsOpen = !this.settingsOpen;
  }

  closeSettings() {
    this.settingsOpen = false;
  }
}

export const router = new Router();

/** The accents Settings and the first run offer: the bulbul's wing first (the Plumage theme),
 * then two warm ones that sit with it. Sky and Lime went with the eye mark. */
export const ACCENTS = [
  { color: "#DCAE7C", name: "Wing" },
  { color: "#F4B740", name: "Amber" },
  { color: "#FF9F6E", name: "Coral" },
];

/** The accent to show for a saved one: itself when Settings still offers it, else the wing (a
 * config saved before Plumage may hold Sky or Lime). */
export function accentOf(color: string): string {
  const c = (color ?? "").toUpperCase();
  return ACCENTS.some((a) => a.color === c) ? c : ACCENTS[0].color;
}

/** Applies the accent colour from Settings. */
export function applyAccent(color: string) {
  document.documentElement.style.setProperty("--accent", accentOf(color));
}
