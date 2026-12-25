// The command list of everything outside Cull (commands.ts has Cull's): the shell, Events, the
// import, the Life list, Search, Settings and the first setup. The rules: AGENTS.md, Commands.
// It acts on an `AppHost` (app.svelte.ts). What only a screen can do is a part of it that the screen
// fills in while it shows: `events`, `drawer`, `lifeList`, `settings`, `report`, `setup`.

import type { DexGroup, DexShow, DexSort } from "./api";
import { ISO_MAX } from "./iso.ts";
import type { Screen } from "./leaving";
import type { Filter } from "./library";
import { GB_MAX, GB_MIN } from "./localcopies.ts";
import type { Lang } from "./names.ts";
import { type Command as Base, CommandList, type Param } from "./registry.ts";

/** Where the window is; "setup" is the first setup, which has no other screen beside it. */
export type Place = Screen | "setup";
type Said = Promise<string | null>;
type Part = "library" | "handoff";

/** Events (Home.svelte). */
export interface EventsHost {
  filter(f: Filter): void;
  find(text: string): void;
  addFolder(): void;
  hideGuide(): void;
}
/** The import drawer, on one card (ImportPanel.svelte). */
export interface DrawerHost {
  start(): Said;
  close(): void;
  /** Why not. */
  hide(): string | null;
  /** The days the card's new files are from. */
  days(): readonly string[];
  join(day: string, on: boolean): string | null;
  name(day: string, name: string): string | null;
  into(day: string, event: number | null): string | null;
}
/** The Life list (LifeList.svelte). */
export interface LifeListHost {
  readonly places: readonly string[];
  readonly species: string | null;
  scope(place: string): void;
  show(show: DexShow): void;
  group(group: DexGroup | null): void;
  sort(sort: DexSort): void;
  find(text: string): void;
  confirmed(on: boolean): void;
  newOnly(on: boolean): void;
  select(species: string): void;
  /** Null: every pack. Returns why not. */
  pack(pack: string | null): string | null;
  move(to: "left" | "right" | "up" | "down"): void;
  canBack(): boolean;
  back(): void;
  close(): void;
  focusSearch(): void;
  readAgain(): Said;
}
/** Settings, while it is open and read (Settings.svelte). */
export interface SettingsHost {
  accent(color: string): Said;
  names(order: Lang[]): Said;
  /** In percent; null leaves the stars to the user. */
  suggest(change: { keep_from?: number; stars_from?: number[] | null }): Said;
  iso(iso: number): Said;
  localCopies(gb: number): Said;
  turn(what: "write_sidecars" | "import_videos" | "clear_card_after_import", on: boolean | undefined): Said;
  folders(part: Part, folders: Record<string, string>): Said;
}
/** Settings' problem report (SettingsPrivacy.svelte). */
export interface ReportHost {
  readonly shown: boolean;
  open(): Said;
  back(): void;
  copy(): Said;
  save(): Said;
}
/** The first setup (FirstRun.svelte). */
export interface SetupHost {
  next(): Said;
  /** Why not. */
  back(): string | null;
  models(on: boolean): void;
  folder(which: "library" | "data", path: string): Said;
  browse(which: "library" | "data"): Said;
  iso(iso: number): Said;
  accent(color: string): Said;
}

export interface AppHost {
  readonly view: Place;
  /** A dialog or the import drawer is over the page. */
  readonly veiled: boolean;
  readonly settingsOpen: boolean;
  /** The event on screen. */
  readonly event: number | null;
  /** The open events, in the sidebar's order. */
  readonly open: readonly number[];
  readonly accents: readonly string[];
  readonly events: EventsHost | null;
  readonly drawer: DrawerHost | null;
  readonly lifeList: LifeListHost | null;
  readonly settings: SettingsHost | null;
  readonly report: ReportHost | null;
  readonly setup: SetupHost | null;
  /** Search shows the results of a query. */
  readonly results: boolean;
  readonly updateReady: boolean;
  /** The event the removal's question is about. */
  readonly removing: number | null;
  goEvents(): void;
  goLifeList(at?: { place: string; species: string }): void;
  openPack(place: string, pack: string): void;
  openEvent(event: number, photo?: number): Said;
  /** On its rejects. */
  openRejects(event: number): void;
  closeEvent(event: number): void;
  cycle(dir: 1 | -1): void;
  jump(place: number): void;
  toggleSidebar(): void;
  toggleOpenEvents(): void;
  openSettings(section: string | null): void;
  closeSettings(): void;
  focusSearch(): void;
  find(text: string): Said;
  findSpecies(species: string): void;
  resultsPart(part: string): void;
  resultsOf(event: number | null): void;
  rename(event: number, name: string): Said;
  region(event: number, countries: string[] | null): Said;
  rescan(event: number): Said;
  openFolder(event: number): Said;
  analyse(event: number): Said;
  askRemove(event: number): Said;
  remove(): Said;
  keepEvent(): void;
  bringBack(event: number): Said;
  locate(event: number): Said;
  relink(event: number, folder: string): Said;
  answerOffer(offer: number, take: boolean): Said;
  undoRelink(relink: number): Said;
  closeRelinks(upTo: number): Said;
  addEvent(folder: string): Said;
  lookAgain(): Said;
  hasCard(card: string): boolean;
  /** Why not: it isn't read yet, or couldn't be. */
  openCard(card: string): string | null;
  readCard(card: string): void;
  stopCard(card: string): Said;
  downloadModels(): Said;
  pauseModels(): Said;
  modelsFolder(download: boolean): Said;
  checkForUpdate(): Said;
  restartToUpdate(): Said;
  openArticle(url: string): Said;
}
export type AppCommand = Base<AppHost, Place>;

const ALL = ["home", "lifelist", "search", "cull"] as const;
const EVERYWHERE = [...ALL, "setup"] as const;
const text = (about: string, more: Partial<Param> = {}): Param => ({ type: "text", about, ...more });
const on = (about: string): Record<string, Param> => ({ on: { type: "boolean", about } });
const turned = (about: string): Record<string, Param> => ({ on: { type: "boolean", about: `${about}; without it, the other way`, optional: true } });
const EVENT: Record<string, Param> = { event: { type: "integer", about: "Its id; without it, the event on screen", optional: true } };
const CARD: Record<string, Param> = { card: text("The card's drive or folder, such as E:\\") };
const PERCENT = { min: 0, max: 100 };

/** A dialog has the window: only its own commands work. */
const free = (h: AppHost) => (h.veiled ? "A dialog or the import is open over the page." : null);
const inDrawer = (h: AppHost) => (h.drawer ? null : "No card is open: open one first.");
const inSettings = (h: AppHost) => (h.settings ? null : "Settings is closed: open it first.");
const inReport = (h: AppHost) => (h.report ? null : "Settings isn't on Privacy: open it there first.");
const inResults = (h: AppHost) => (h.results ? null : "No search shows its results.");
const removing = (h: AppHost) => (h.removing === null ? "No event is about to be removed." : null);
/** The event asked for, else the one on screen. */
const event = <T>(h: AppHost, p: { event?: number }, job: (event: number) => T) => {
  const id = p.event ?? h.event;
  return id === null ? "No event is on screen." : job(id);
};
const card = <T>(h: AppHost, p: { card: string }, job: (card: string) => T) => (h.hasCard(p.card) ? job(p.card) : "No such card is in.");
const day = <T>(h: AppHost, p: { day: string }, job: (d: DrawerHost) => T) =>
  h.drawer!.days().includes(p.day) ? job(h.drawer!) : `The card's new days are ${h.drawer!.days().join(", ")}.`;
const accent = (h: AppHost, p: { color: string }, job: (color: string) => Said) => (h.accents.includes(p.color) ? job(p.color) : `The accents are ${h.accents.join(", ")}.`);

export const APP: readonly AppCommand[] = [
  // ----- Getting around
  { id: "go.events", label: "All events", views: ALL, keys: { any: { "ctrl+1": {} } }, off: free, run: (h) => void h.goEvents() },
  {
    id: "go.lifeList",
    label: "Life list",
    views: ALL,
    off: free,
    run: (h) => void h.goLifeList(),
  },
  { id: "event.next", label: "Next open event", views: ALL, keys: { any: { "ctrl+Tab": {} } }, off: free, run: (h) => void h.cycle(1) },
  { id: "event.previous", label: "Previous open event", views: ALL, keys: { any: { "ctrl+shift+Tab": {} } }, off: free, run: (h) => void h.cycle(-1) },
  {
    id: "event.jump",
    label: "Open events, in order",
    views: ALL,
    params: { place: { type: "integer", about: "Its place after All events, which is 1", min: 2, max: 8 } },
    keys: { any: Object.fromEntries([2, 3, 4, 5, 6, 7, 8].map((place) => [`ctrl+${place}`, { place }])) },
    off: free,
    run(h, p) {
      if (p.place - 2 >= h.open.length) return `${h.open.length === 1 ? "1 event is" : `${h.open.length} events are`} open.`;
      h.jump(p.place);
    },
  },
  {
    id: "event.last",
    label: "The last open event",
    views: ALL,
    keys: { any: { "ctrl+9": {} } },
    off: (h) => free(h) ?? (h.open.length ? null : "No event is open."),
    run: (h) => void h.jump(9),
  },
  {
    id: "event.open",
    label: "Open an event",
    views: ALL,
    params: { event: { type: "integer", about: "Its id" }, photo: { type: "integer", about: "A photo of it to show", optional: true } },
    off: free,
    run: (h, p) => h.openEvent(p.event, p.photo),
  },
  { id: "event.openRejects", label: "Open an event on its rejects", views: ALL, params: { event: { type: "integer", about: "Its id" } }, off: free, run: (h, p) => void h.openRejects(p.event) },
  {
    // Ctrl+W closes Settings first when it is over the page.
    id: "event.close",
    label: "Close the event on screen",
    views: ALL,
    params: EVENT,
    keys: { any: { "ctrl+w": {} } },
    once: true,
    off: free,
    run(h, p) {
      if (h.settingsOpen && p.event === undefined) return void h.closeSettings();
      return event(h, p, (id) => {
        if (!h.open.includes(id)) return "That event isn't open.";
        h.closeEvent(id);
      });
    },
  },
  // It works over a dialog too: it only moves the page's edge.
  { id: "sidebar.toggle", label: "Fold or open the sidebar", views: ALL, keys: { any: { "ctrl+b": {} } }, once: true, run: (h) => void h.toggleSidebar() },
  { id: "sidebar.events", label: "Fold or open the open events", views: ALL, off: free, run: (h) => void h.toggleOpenEvents() },
  {
    id: "settings.toggle",
    label: "Settings",
    views: ALL,
    keys: { any: { "ctrl+,": {} } },
    once: true,
    off: free,
    run: (h) => void (h.settingsOpen ? h.closeSettings() : h.openSettings(null)),
  },
  {
    id: "settings.open",
    label: "Open Settings",
    views: ALL,
    params: { section: text("Which section", { of: ["general", "library", "handoff", "engine", "keys", "privacy", "about"] }) },
    off: free,
    run: (h, p) => void h.openSettings(p.section),
  },
  {
    id: "settings.close",
    label: "Close Settings",
    views: ALL,
    off: (h) => (h.settingsOpen ? null : "Settings is closed already."),
    run: (h) => void h.closeSettings(),
  },

  // ----- Search
  {
    id: "search.focus",
    label: "Search events, animals and photos",
    views: ALL,
    keys: { any: { "ctrl+k": {}, "ctrl+shift+f": {} }, home: { "/": {} }, search: { "/": {} } },
    off: free,
    run: (h) => void h.focusSearch(),
  },
  {
    id: "search.find",
    label: "Search",
    views: ALL,
    params: { text: text("Events, animals, files, or what a photo shows") },
    off: free,
    run: (h, p) => (p.text.trim() ? h.find(p.text) : "There is nothing to search for."),
  },
  { id: "search.species", label: "Every photo of a species", views: ALL, params: { species: text("Its key in the life list, its English name in lower case") }, off: free, run: (h, p) => void h.findSpecies(p.species) },
  {
    id: "search.part",
    label: "Show a part of the results",
    views: ["search"],
    params: { part: text("Which", { of: ["all", "events", "animals", "packs", "files", "photos"] }) },
    off: inResults,
    run: (h, p) => void h.resultsPart(p.part),
  },
  {
    id: "search.in",
    label: "Search in one event",
    views: ["search"],
    params: { event: { type: "integer", about: "An open event's id; without it, every event", optional: true } },
    off: inResults,
    run(h, p) {
      if (p.event !== undefined && !h.open.includes(p.event)) return "That event isn't open.";
      h.resultsOf(p.event ?? null);
    },
  },

  // ----- An event, from its card or from its menu in Cull
  {
    id: "event.rename",
    label: "Rename",
    views: ALL,
    params: { ...EVENT, name: text("Its name; an imported event's folder is renamed with it") },
    off: free,
    run: (h, p) => event(h, p, (id) => h.rename(id, p.name.trim())),
  },
  {
    id: "event.setRegion",
    label: "Set where it was shot",
    views: ALL,
    params: { ...EVENT, countries: { type: "texts", about: "Country codes, such as FR; none for no region" } },
    off: free,
    run: (h, p) => event(h, p, (id) => h.region(id, p.countries)),
  },
  { id: "event.regionFromName", label: "Use the name", views: ALL, params: EVENT, off: free, run: (h, p) => event(h, p, (id) => h.region(id, null)) },
  { id: "event.rescan", label: "Rescan the folder", views: ALL, params: EVENT, off: free, run: (h, p) => event(h, p, (id) => h.rescan(id)) },
  { id: "event.openFolder", label: "Open the folder", views: ALL, params: EVENT, off: free, run: (h, p) => event(h, p, (id) => h.openFolder(id)) },
  { id: "event.analyse", label: "Analyse", views: ALL, params: EVENT, off: free, run: (h, p) => event(h, p, (id) => h.analyse(id)) },
  // Asks first, as its button does.
  { id: "event.remove", label: "Remove from Pickadee", views: ALL, params: EVENT, off: free, run: (h, p) => event(h, p, (id) => h.askRemove(id)) },
  { id: "event.confirmRemove", label: "Yes, remove it", views: ALL, off: removing, run: (h) => h.remove() },
  { id: "event.cancelRemove", label: "Keep the event", views: ALL, off: removing, run: (h) => void h.keepEvent() },
  { id: "event.bringBack", label: "Bring back", views: ALL, params: { event: { type: "integer", about: "The removed event's id" } }, run: (h, p) => h.bringBack(p.event) },

  // ----- Folders that moved, or that aren't an event yet
  { id: "event.locate", label: "Locate folder…", views: ALL, params: EVENT, off: free, run: (h, p) => event(h, p, (id) => h.locate(id)) },
  { id: "event.relink", label: "Relink to a folder", views: ALL, params: { ...EVENT, folder: text("Where its photos are now") }, run: (h, p) => event(h, p, (id) => h.relink(id, p.folder)) },
  { id: "event.acceptOffer", label: "Relink", views: ALL, params: { offer: { type: "integer", about: "The offer's id" } }, off: free, run: (h, p) => h.answerOffer(p.offer, true) },
  { id: "event.refuseOffer", label: "Not this one", views: ALL, params: { offer: { type: "integer", about: "The offer's id" } }, off: free, run: (h, p) => h.answerOffer(p.offer, false) },
  { id: "event.undoRelink", label: "Undo a relink", views: ALL, params: { relink: { type: "integer", about: "The relink's id" } }, off: free, run: (h, p) => h.undoRelink(p.relink) },
  { id: "events.closeRelinks", label: "Close the relinked events", views: ALL, params: { upTo: { type: "integer", about: "The newest relink's id" } }, off: free, run: (h, p) => h.closeRelinks(p.upTo) },
  { id: "events.addFolder", label: "Add a folder…", views: ["home"], off: (h) => free(h) ?? (h.events ? null : "Events isn't read yet."), run: (h) => void h.events?.addFolder() },
  { id: "event.add", label: "Make a folder an event", views: ALL, params: { folder: text("A folder of the library") }, run: (h, p) => h.addEvent(p.folder) },
  { id: "events.lookAgain", label: "Look again", views: ALL, run: (h) => h.lookAgain() },

  // ----- What Events shows
  { id: "events.show", label: "Filter the events", views: ["home"], params: { show: text("Which", { of: ["all", "progress", "unculled", "missing"] }) }, off: free, run: (h, p) => void h.events?.filter(p.show) },
  { id: "events.find", label: "Search the events", views: ["home"], params: { text: text("A name or a country; empty for all") }, off: free, run: (h, p) => void h.events?.find(p.text) },
  { id: "events.hideGuide", label: "Hide Getting started", views: ["home"], off: free, run: (h) => void h.events?.hideGuide() },

  // ----- Cards and imports
  { id: "card.open", label: "Import a card…", views: ALL, params: CARD, run: (h, p) => card(h, p, (c) => h.openCard(c)) },
  { id: "card.readAgain", label: "Try again", views: ALL, params: CARD, run: (h, p) => card(h, p, (c) => void h.readCard(c)) },
  { id: "card.import", label: "Import", views: ["home"], off: inDrawer, run: (h) => h.drawer?.start() },
  { id: "card.stop", label: "Stop the import", views: ALL, params: CARD, run: (h, p) => card(h, p, (c) => h.stopCard(c)) },
  { id: "card.close", label: "Close the import", views: ["home"], off: inDrawer, run: (h) => void h.drawer?.close() },
  { id: "card.hide", label: "Keep culling", views: ["home"], off: inDrawer, run: (h) => h.drawer?.hide() },
  {
    id: "card.joinDay",
    label: "Join a day to the one before",
    views: ["home"],
    params: { day: text("The day, as 2026-10-28"), ...on("Joined, or an event of its own") },
    off: inDrawer,
    run: (h, p) => day(h, p, (d) => d.join(p.day, p.on)),
  },
  { id: "card.name", label: "Name the new event", views: ["home"], params: { day: text("Its first day, as 2026-10-28"), name: text("Its name") }, off: inDrawer, run: (h, p) => day(h, p, (d) => d.name(p.day, p.name)) },
  {
    id: "card.into",
    label: "Join to an existing event",
    views: ["home"],
    params: { day: text("The new event's first day, as 2026-10-28"), event: { type: "integer", about: "The event's id; without it, a new event", optional: true } },
    off: inDrawer,
    run: (h, p) => day(h, p, (d) => d.into(p.day, p.event ?? null)),
  },

  // ----- The Life list
  {
    id: "lifeList.place",
    label: "Show a country",
    views: ["lifelist"],
    params: { place: text("world, none for the events without a country, or a country code") },
    off: free,
    run(h, p) {
      if (!h.lifeList?.places.includes(p.place)) return `The places are ${h.lifeList?.places.join(", ")}.`;
      h.lifeList.scope(p.place);
    },
  },
  { id: "lifeList.show", label: "Seen, left to see or all", views: ["lifelist"], params: { show: text("Which species", { of: ["seen", "left", "all"] }) }, off: free, run: (h, p) => void h.lifeList?.show(p.show) },
  {
    id: "lifeList.group",
    label: "Show a group",
    views: ["lifelist"],
    params: { group: text("Which; without it, all", { of: ["birds", "mammals", "reptiles", "amphibians", "dragonflies", "other"], optional: true }) },
    off: free,
    run: (h, p) => void h.lifeList?.group(p.group ?? null),
  },
  { id: "lifeList.sort", label: "Sort the species", views: ["lifelist"], params: { by: text("How", { of: ["number", "observed", "recent", "name"] }) }, off: free, run: (h, p) => void h.lifeList?.sort(p.by) },
  { id: "lifeList.find", label: "Search the species", views: ["lifelist"], params: { text: text("A name in English, French or Chinese; empty for all") }, off: free, run: (h, p) => void h.lifeList?.find(p.text) },
  { id: "lifeList.confirmed", label: "Confirmed only", views: ["lifelist"], params: on("Only the species you confirmed on a photo"), off: free, run: (h, p) => void h.lifeList?.confirmed(p.on) },
  { id: "lifeList.newOnly", label: "New species only", views: ["lifelist"], params: on("Among the ones left to see, only those seen nowhere"), off: free, run: (h, p) => void h.lifeList?.newOnly(p.on) },
  {
    id: "lifeList.species",
    label: "Open a species",
    views: ALL,
    params: {
      species: text("Its key, its English name in lower case; without it, the one selected", { optional: true }),
      place: text("From another screen: world, or a country code", { optional: true }),
    },
    keys: { lifelist: { Enter: {} } },
    off: free,
    run(h, p) {
      const species = p.species ?? h.lifeList?.species ?? null;
      if (species === null) return "No species is selected.";
      if (!h.lifeList) return void h.goLifeList({ place: p.place ?? "world", species });
      if (p.place !== undefined && !h.lifeList.places.includes(p.place)) return `The places are ${h.lifeList.places.join(", ")}.`;
      if (p.place !== undefined) h.lifeList.scope(p.place);
      h.lifeList.select(species);
    },
  },
  { id: "lifeList.closeSpecies", label: "Close the species", views: ["lifelist"], off: free, run: (h) => void h.lifeList?.close() },
  { id: "lifeList.packs", label: "Packs", views: ["lifelist"], off: free, run: (h) => h.lifeList?.pack(null) },
  {
    id: "lifeList.pack",
    label: "Open a pack",
    views: ALL,
    params: { pack: text("Its id"), place: text("world, or a country code; without it, the one shown", { optional: true }) },
    off: free,
    run(h, p) {
      if (h.lifeList && p.place === undefined) return h.lifeList.pack(p.pack);
      h.openPack(p.place ?? "world", p.pack);
    },
  },
  { id: "lifeList.left", label: "The species before", views: ["lifelist"], keys: { lifelist: { ArrowLeft: {} } }, off: free, run: (h) => void h.lifeList?.move("left") },
  { id: "lifeList.right", label: "The next species", views: ["lifelist"], keys: { lifelist: { ArrowRight: {} } }, off: free, run: (h) => void h.lifeList?.move("right") },
  { id: "lifeList.up", label: "The species above", views: ["lifelist"], keys: { lifelist: { ArrowUp: {} } }, off: free, run: (h) => void h.lifeList?.move("up") },
  { id: "lifeList.down", label: "The species below", views: ["lifelist"], keys: { lifelist: { ArrowDown: {} } }, off: free, run: (h) => void h.lifeList?.move("down") },
  { id: "lifeList.focusSearch", label: "Search the list", views: ["lifelist"], keys: { lifelist: { "/": {} } }, off: free, run: (h) => void h.lifeList?.focusSearch() },
  {
    // Esc: the species first, then its pack.
    id: "lifeList.back",
    label: "Back",
    views: ["lifelist"],
    also: { lifelist: { Escape: {} } },
    off: (h) => free(h) ?? (h.lifeList?.canBack() ? null : "There is nothing to leave."),
    run: (h) => void h.lifeList?.back(),
  },
  { id: "lifeList.readAgain", label: "Retry", views: ["lifelist"], off: free, run: (h) => h.lifeList?.readAgain() },
  { id: "lifeList.article", label: "Open an article", views: ["lifelist"], params: { url: text("One of the species' Wikipedia articles") }, off: free, run: (h, p) => h.openArticle(p.url) },

  // ----- Settings
  { id: "settings.accent", label: "Accent", views: ALL, params: { color: text("One of the accents, as #DCAE7C") }, off: inSettings, run: (h, p) => accent(h, p, (c) => h.settings!.accent(c)) },
  {
    id: "settings.names",
    label: "Species names",
    views: ALL,
    params: { languages: { type: "texts", about: "The languages shown, the main one first", of: ["en", "fr", "zh"] } },
    off: inSettings,
    run: (h, p) => (p.languages.length && new Set(p.languages).size === p.languages.length ? h.settings?.names(p.languages) : "It takes at least one language, each once."),
  },
  { id: "settings.keepFrom", label: "Keep cut-off", views: ALL, params: { percent: { type: "integer", about: "Eye sharpness in the burst", ...PERCENT } }, off: inSettings, run: (h, p) => h.settings?.suggest({ keep_from: p.percent }) },
  {
    id: "settings.starsFrom",
    label: "Stars by sharpness",
    views: ALL,
    params: { percents: { type: "integers", about: "Where 2, 3, 4 and 5 stars start, rising; none turns it off", ...PERCENT } },
    off: inSettings,
    run(h, p) {
      const from: number[] = p.percents;
      if (from.length === 0) return h.settings?.suggest({ stars_from: null });
      return from.length === 4 && from.every((v, i) => i === 0 || v >= from[i - 1]) ? h.settings?.suggest({ stars_from: from }) : "It takes four percentages that rise, or none.";
    },
  },
  { id: "settings.isoCutoff", label: "ISO cut-off for denoising", views: ALL, params: { iso: { type: "integer", about: "Keepers at or above it are denoised first", min: 100, max: ISO_MAX } }, off: inSettings, run: (h, p) => h.settings?.iso(p.iso) },
  {
    id: "settings.libraryFolders",
    label: "Library and data folders",
    views: ALL,
    params: { library: text("The folder your events are in"), data: text("Catalog, thumbnails and backups, read when Pickadee starts") },
    off: inSettings,
    run: (h, p) => h.settings?.folders("library", p),
  },
  {
    id: "settings.editFolders",
    label: "Denoiser and editor folders",
    views: ALL,
    params: { dxo_output: text("Where the denoiser writes; empty for the event folders"), lightroom_library: text("The editor's library; empty to find it by itself") },
    off: inSettings,
    run: (h, p) => h.settings?.folders("handoff", p),
  },
  { id: "settings.localCopies", label: "Local copies", views: ALL, params: { gb: { type: "integer", about: "Room for the newest events on this computer", min: GB_MIN, max: GB_MAX } }, off: inSettings, run: (h, p) => h.settings?.localCopies(p.gb) },
  { id: "settings.sidecars", label: "Write sidecars", views: ALL, params: turned("Written or not"), off: inSettings, run: (h, p) => h.settings?.turn("write_sidecars", p.on) },
  { id: "settings.importVideos", label: "Import videos", views: ALL, params: turned("With the photos or not"), off: inSettings, run: (h, p) => h.settings?.turn("import_videos", p.on) },
  { id: "settings.clearCard", label: "Clear the card after import", views: ALL, params: turned("Cleared once checked, or left as it is"), off: inSettings, run: (h, p) => h.settings?.turn("clear_card_after_import", p.on) },
  { id: "report.open", label: "Open the problem report", views: ALL, off: inReport, run: (h) => h.report?.open() },
  { id: "report.back", label: "Back to Privacy", views: ALL, off: (h) => inReport(h) ?? (h.report?.shown ? null : "The report isn't open."), run: (h) => void h.report?.back() },
  { id: "report.copy", label: "Copy the report", views: ALL, off: (h) => inReport(h) ?? (h.report?.shown ? null : "Open the report first."), run: (h) => h.report?.copy() },
  { id: "report.save", label: "Save the report as a file", views: ALL, off: (h) => inReport(h) ?? (h.report?.shown ? null : "Open the report first."), run: (h) => h.report?.save() },

  // ----- The models and updates
  { id: "models.download", label: "Download the models", views: EVERYWHERE, run: (h) => h.downloadModels() },
  { id: "models.pause", label: "Pause the download", views: EVERYWHERE, run: (h) => h.pauseModels() },
  {
    id: "models.chooseFolder",
    label: "Use a folder…",
    views: EVERYWHERE,
    params: { download: { type: "boolean", about: "Download the models to it, instead of finding them there", optional: true } },
    run: (h, p) => h.modelsFolder(p.download ?? false),
  },
  { id: "update.check", label: "Check for an update", views: ALL, run: (h) => h.checkForUpdate() },
  { id: "update.restart", label: "Restart to update", views: ALL, off: (h) => (h.updateReady ? null : "No update is ready."), run: (h) => h.restartToUpdate() },

  // ----- The first setup
  { id: "setup.next", label: "Continue", views: ["setup"], run: (h) => h.setup?.next() },
  { id: "setup.back", label: "Back", views: ["setup"], run: (h) => h.setup?.back() },
  { id: "setup.models", label: "Download the models while I set up", views: ["setup"], params: on("Downloaded from the first step, or later"), run: (h, p) => void h.setup?.models(p.on) },
  {
    id: "setup.folder",
    label: "Choose a folder",
    views: ["setup"],
    params: { which: text("Which", { of: ["library", "data"] }), path: text("The folder; without it, Windows asks", { optional: true }) },
    run: (h, p) => (p.path === undefined ? h.setup?.browse(p.which) : h.setup?.folder(p.which, p.path)),
  },
  { id: "setup.isoCutoff", label: "ISO cut-off", views: ["setup"], params: { iso: { type: "integer", about: "Keepers at or above it are denoised first", min: 100, max: ISO_MAX } }, run: (h, p) => h.setup?.iso(p.iso) },
  { id: "setup.accent", label: "Accent", views: ["setup"], params: { color: text("One of the accents, as #DCAE7C") }, run: (h, p) => accent(h, p, (c) => h.setup!.accent(c)) },
];

export const APP_LIST = new CommandList(APP, { home: "Events", lifelist: "the Life list", search: "Search", cull: "Cull", setup: "the first setup" });

type Press = Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">;
/**
 * What a key press runs on a screen, or null. The keys of every screen all take Ctrl; on a keyboard
 * whose keys aren't Latin letters or bare digits, the key's place says which it is.
 */
export function appCommandOf(view: Place | "any", e: Press): ReturnType<typeof APP_LIST.exact> {
  if (e.altKey) return null;
  const ctrl = e.ctrlKey || e.metaKey;
  const at = (key: string) => APP_LIST.exact(view, (ctrl ? "ctrl+" : "") + (ctrl && e.shiftKey ? "shift+" : "") + key);
  const latin = /^[a-z]$/i.test(e.key);
  const place = /^(?:Key|Digit)(\w)$/.exec(e.code)?.[1].toLowerCase() ?? (e.code === "Comma" ? "," : null);
  return at(e.key.length === 1 ? e.key.toLowerCase() : e.key) ?? (ctrl && !latin && place !== null ? at(place) : null);
}
