// What the app's commands (appcommands.ts) act on, and the one door to every command: `run`. The
// shell's stores do most of it; a screen fills in its own part while it shows (`fill`), Cull too.
import * as api from "./api";
import type { EventCard } from "./api";
import { APP_LIST, type AppHost, type DrawerHost, type EventsHost, type LifeListHost, type Place, type ReportHost, type SettingsHost, type SetupHost } from "./appcommands";
import { card } from "./card.svelte";
import { command, type CullHost, runCommand } from "./commands";
import { cullBar } from "./cullbar.svelte";
import { drive } from "./importing";
import { models } from "./models.svelte";
import type { Params } from "./registry";
import { relinking } from "./relinking.svelte";
import { removal } from "./removal.svelte";
import { rescan } from "./rescan.svelte";
import { ACCENTS, router, type SettingsSection } from "./router.svelte";
import { type Chip, search } from "./search.svelte";
import { shell } from "./shell.svelte";
import { sideEvents } from "./sideevents.svelte";
import { tabs } from "./tabs.svelte";
import { update } from "./update.svelte";

/** Events' part has the cards it shows, and takes the event made from a folder. */
export interface EventsPart extends EventsHost {
  card(event: number): EventCard | undefined;
  refresh(): Promise<void>;
  /** A folder became this event: it opens. */
  added(event: number): void;
}
interface Parts {
  cull: CullHost;
  events: EventsPart;
  drawer: DrawerHost;
  lifeList: LifeListHost;
  settings: SettingsHost;
  report: ReportHost;
  setup: SetupHost;
  search: { focus(): void };
}
const parts: { [K in keyof Parts]?: Parts[K] } = {};

/** A screen's part, until the function returned is called (for onMount or $effect). */
export function fill<K extends keyof Parts>(key: K, part: Parts[K]): () => void {
  parts[key] = part;
  // A tab switch makes the new Cull before the old one goes.
  return () => {
    if (parts[key] === part) delete parts[key];
  };
}

const done = async (job: Promise<unknown>): Promise<null> => (await job, null);
const slotOf = (path: string) => card.slots.find((s) => drive(s.path) === drive(path));

/** Goes somewhere: Settings closes if the screen changed. */
function go(job: () => void) {
  const [screen, event] = [router.screen, router.event];
  job();
  if (router.screen !== screen || router.event !== event) router.closeSettings();
}

/** Does it with the event's card: at once with one on screen, so the focus is still where it was. */
async function withCard(event: number, job: (c: EventCard) => void): Promise<null> {
  const here = cullBar.host?.card;
  job((here?.id === event ? here : (parts.events?.card(event) ?? tabs.cards[event])) ?? (await api.eventCard(event)));
  return null;
}

const app: AppHost = {
  get view(): Place {
    return parts.setup ? "setup" : router.screen;
  },
  get veiled() {
    return shell.veiled;
  },
  get settingsOpen() {
    return router.settingsOpen;
  },
  get event() {
    return tabs.active;
  },
  get open() {
    return tabs.ordered;
  },
  accents: ACCENTS.map((a) => a.color),
  get events() {
    return parts.events ?? null;
  },
  get drawer() {
    return parts.drawer ?? null;
  },
  get lifeList() {
    return parts.lifeList ?? null;
  },
  get settings() {
    return parts.settings ?? null;
  },
  get report() {
    return parts.report ?? null;
  },
  get setup() {
    return parts.setup ?? null;
  },
  get results() {
    return search.page?.kind === "query";
  },
  get updateReady() {
    return update.report?.state === "ready" && !update.restarting;
  },
  get removing() {
    return removal.asking?.id ?? null;
  },

  goEvents: () => go(() => tabs.home()),
  goLifeList: (at) => go(() => (at ? router.lifeList(at.place, at.species, true) : router.go("lifelist"))),
  openPack(place, pack) {
    router.closeSettings();
    router.openPack(place, pack);
  },
  async openEvent(event, photo) {
    router.closeSettings();
    return (await tabs.open(event, photo)) ? null : "Pickadee couldn't read that event.";
  },
  openRejects(event) {
    router.rejectsOf = event;
    router.closeSettings();
    tabs.open(event);
  },
  closeEvent: (event) => tabs.close(event),
  cycle: (dir) => go(() => tabs.cycle(dir)),
  jump: (place) => go(() => tabs.jump(place)),
  toggleSidebar: () => shell.toggleFold(),
  toggleOpenEvents: () => sideEvents.toggle(),
  openSettings: (section) => router.settings((section as SettingsSection | null) ?? router.settingsSection),
  closeSettings: () => router.closeSettings(),

  focusSearch: () => parts.search?.focus(),
  async find(text) {
    // Typed in the field already: its answers so far are used.
    if (search.query.trim() !== text.trim()) {
      await search.loadEvents();
      search.type(text);
    }
    search.close();
    router.closeSettings();
    search.showQuery();
    return null;
  },
  findSpecies(species) {
    const page = search.page?.kind === "query" ? search.page.animals.items : [];
    search.showSpecies(species, [...search.animals.items, ...page].find((r) => r.key === species) ?? null);
  },
  resultsPart: (part) => search.chip(part as Chip),
  resultsOf: (event) => search.rescope(event),

  async rename(event, name) {
    const c = await api.renameEvent(event, name);
    tabs.refresh(c.id, c);
    if (cullBar.host?.card?.id === event) cullBar.host.regionChanged({ card: c, changed: 0 });
    return null;
  },
  async region(event, countries) {
    const r = await api.setEventRegion(event, countries);
    cullBar.region = r;
    if (cullBar.host?.card?.id === event) cullBar.host.regionChanged(r);
    return null;
  },
  rescan: (event) =>
    rescan.run(event, (c) => {
      if (cullBar.host?.card?.id === event) cullBar.host.rescanned(c);
    }),
  openFolder: (event) => done(api.openEventFolder(event)),
  async analyse(event) {
    try {
      await api.openEvent(event);
    } finally {
      await parts.events?.refresh();
    }
    return null;
  },
  askRemove: (event) => withCard(event, (c) => removal.ask(c)),
  remove: () => done(removal.remove(removal.asking!)),
  keepEvent: () => removal.cancel(),
  bringBack: (event) => done(removal.bringBack(event)),

  locate: (event) => withCard(event, (c) => relinking.ask(c)),
  async relink(event, folder) {
    await api.relinkTo(event, folder);
    relinking.changed().catch(() => {});
    return null;
  },
  answerOffer: (offer, take) => done((take ? api.acceptOffer(offer) : api.refuseOffer(offer)).then(() => relinking.changed())),
  undoRelink: (relink) => done(api.undoRelink(relink).then(() => relinking.changed())),
  closeRelinks: (upTo) => done(api.closeFollowed(upTo).then(() => relinking.changed())),
  async addEvent(folder) {
    const event = await api.addFolderEvent(folder);
    if (parts.events) parts.events.added(event);
    else {
      shell.recount();
      tabs.open(event);
    }
    return null;
  },
  lookAgain: () => done(api.lookAgain()),

  hasCard: (path) => slotOf(path) !== undefined,
  openCard(path) {
    const s = slotOf(path)!;
    if (card.phase(s) !== "choose" || shell.drawerOpen) card.show(s.path);
    else if (s.scan) shell.importCard = s.path;
    else return s.error ?? "That card isn't read yet.";
    tabs.home();
    return null;
  },
  readCard: (path) => slotOf(path)!.read(),
  async stopCard(path) {
    const s = slotOf(path)!;
    if (!card.importing(s)) return "That card isn't importing.";
    await card.stop(s);
    return null;
  },

  downloadModels: () => models.download(),
  pauseModels: () => models.pause(),
  modelsFolder: (download) => models.choose(download),
  checkForUpdate: () => update.check(),
  restartToUpdate: () => update.restart(),
  openArticle: (url) => done(api.openWikipedia(url)),
};

/** Runs any command by its id, Cull's or the app's. Null once it ran, else why it didn't. */
export async function run(id: string, params?: Params): Promise<string | null> {
  if (!command(id)) return APP_LIST.run(app, id, params);
  return parts.cull ? runCommand(parts.cull, id, params) : "No event is on screen.";
}
