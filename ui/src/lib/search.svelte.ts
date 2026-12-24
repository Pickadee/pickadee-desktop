// The one search (spec 2026-11-18-unified-search-design.md): the title bar's field, its dropdown
// (events, animals, files by name, camera and lens, photos) and the results page. Kept while the user goes to Cull and back.
// Events, animals and files match on every keystroke, photos on the shortest pause, one question at a time;
// an answer to an older query is dropped (`asked`).
import * as api from "./api";
import type { DexDetail, DexPack, DexRow, EventCard, FileHit, SceneHit } from "./api";
import { Latest } from "./latest";
import { matchEvents, matchPacks, type Group, type Item } from "./match";
import { router } from "./router.svelte";
import { tabs } from "./tabs.svelte";

/** How many of each the dropdown shows. */
export const DROP = { events: 4, animals: 4, packs: 3, files: 4, photos: 8 } as const;
/** How many events and animals the results page lists. */
const PAGE = 50;
/** How many files it lists: more than these is a camera or a lens, not a file. */
export const FILES = 200;
/** A pause between two letters, not the end of the sentence: the photos follow the typing. */
const PHOTO_WAIT = 50;

/** `searched`: frames looked at; `waiting`: bursts the engine hasn't looked at yet, as the last
 * answer said (the engine status says it live in the app). */
export type PhotoGroup = Group<SceneHit> & { searched: number; waiting: number };
export type Chip = "all" | "events" | "animals" | "packs" | "files" | "photos";
/** A pack of the life list, and the name of the place it is counted in. */
export type PackHit = DexPack & { place: string };

export interface QueryPage {
  kind: "query";
  query: string;
  /** The photos' scope: one open event, or null for every event. */
  event: number | null;
  chip: Chip;
  events: EventCard[];
  animals: Group<DexRow>;
  packs: PackHit[];
  files: Group<FileHit>;
  photos: PhotoGroup;
}
export interface SpeciesPage {
  kind: "species";
  key: string;
  row: DexRow | null;
  detail: DexDetail | null;
  error: string | null;
}

const idle = <T>(): Group<T> => ({ state: "idle", items: [], error: null });
const idlePhotos = (): PhotoGroup => ({ ...idle<SceneHit>(), searched: 0, waiting: 0 });
const failed = (e: unknown) => ({ state: "error" as const, items: [], error: String(e) });

class Search {
  query = $state("");
  /** The dropdown shows. */
  open = $state(false);
  /** The highlighted item in `flatItems` order, -1 for none. */
  highlight = $state(-1);
  events: Group<EventCard> = $state.raw(idle());
  animals: Group<DexRow> = $state.raw(idle());
  packs: PackHit[] = $state.raw([]);
  files: Group<FileHit> = $state.raw(idle());
  photos: PhotoGroup = $state.raw(idlePhotos());
  /** What the results page shows; null before anything was asked. */
  page: QueryPage | SpeciesPage | null = $state.raw(null);

  /** Every event, read when the bar takes the focus. */
  private list: EventCard[] = [];
  /** Why the events couldn't be read, the last time they were asked for. */
  private listError: string | null = null;
  /** The packs of the scope the life list was last on, then the world's others. */
  private packList: PackHit[] = [];
  private asked = 0;
  private pageAsked = 0;
  private photosAsked = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private animalsAsk = new Latest();
  private filesAsk = new Latest();
  private photosAsk = new Latest();

  /** The events, read again (imports add some). A failure shows on the events group's
   * line while no events were ever read; the other groups still work. */
  async loadEvents() {
    api.searchReady().catch(() => {}); // the animals' own answer says what is wrong
    this.loadPacks().catch(() => {}); // and so for the packs, from the same list
    try {
      this.list = (await api.home()).events;
      this.listError = null;
    } catch (e) {
      this.listError = String(e);
    }
    if (this.query.trim()) this.setEvents(this.matched(this.query.trim()));
  }

  private async loadPacks() {
    const { code, name } = router.lifeScope;
    const [there, world] = await Promise.all([code === "world" ? [] : api.lifeListPacks(code), api.lifeListPacks("world")]);
    const ids = new Set(there.map((p) => p.id));
    this.packList = [...there.map((p) => ({ ...p, place: name })), ...world.filter((p) => !ids.has(p.id)).map((p) => ({ ...p, place: "World" }))];
    if (this.highlight >= this.events.items.length + this.animals.items.length) this.highlight = -1;
    this.packs = matchPacks(this.packList, this.query, DROP.packs);
    if (this.page?.kind === "query") this.page = { ...this.page, packs: matchPacks(this.packList, this.page.query) };
  }

  /** An event was removed from Pickadee: it leaves the dropdown and the results page at once (the
   * next focus reads the events again anyway). */
  forget(event: number) {
    this.list = this.list.filter((e) => e.id !== event);
    if (this.events.items.some((e) => e.id === event)) this.setEvents({ ...this.events, items: this.events.items.filter((e) => e.id !== event) });
    const drop = <T extends { event: number }>(g: Group<T>): Group<T> => ({ ...g, items: g.items.filter((p) => p.event !== event) });
    if (this.files.items.some((p) => p.event === event)) this.setFiles(drop(this.files));
    if (this.photos.items.some((p) => p.event === event)) this.setPhotos({ ...this.photos, ...drop(this.photos) });
    const p = this.page;
    if (p?.kind === "query") {
      this.page = {
        ...p,
        event: p.event === event ? null : p.event,
        events: p.events.filter((e) => e.id !== event),
        files: drop(p.files),
        photos: { ...p.photos, ...drop(p.photos) },
      };
    }
  }

  /** The dropdown's events for `text`, or the error that kept them from being read. */
  private matched(text: string): Group<EventCard> {
    if (this.listError !== null && this.list.length === 0) return { state: "error", items: [], error: this.listError };
    return { state: "done", items: matchEvents(this.list, text, DROP.events), error: null };
  }

  // A group replaced moves every item after it: a highlight there no longer points at the item
  // the user chose, so it goes. One on an earlier group stays (the groups come in keyboard order).
  private setEvents(g: Group<EventCard>) {
    this.events = g;
    this.highlight = -1;
  }
  private setAnimals(g: Group<DexRow>) {
    if (this.highlight >= this.events.items.length) this.highlight = -1;
    this.animals = g;
  }
  private setFiles(g: Group<FileHit>) {
    if (this.highlight >= this.events.items.length + this.animals.items.length + this.packs.length) this.highlight = -1;
    this.files = g;
  }
  private setPhotos(g: PhotoGroup) {
    if (this.highlight >= this.events.items.length + this.animals.items.length + this.packs.length + this.files.items.length) this.highlight = -1;
    this.photos = g;
  }

  /** The dropdown closed (Esc, the focus went): nothing stays highlighted for a later Enter. */
  close() {
    this.open = false;
    this.highlight = -1;
  }

  /** The field's text changed. */
  type(q: string) {
    this.query = q;
    this.highlight = -1;
    const text = q.trim();
    this.open = text !== "";
    this.packs = matchPacks(this.packList, text, DROP.packs);
    const mine = ++this.asked;
    clearTimeout(this.timer);
    if (!text) {
      this.animalsAsk.drop();
      this.filesAsk.drop();
      this.photosAsk.drop();
      this.events = idle();
      this.animals = idle();
      this.files = idle();
      this.photos = idlePhotos();
      return;
    }
    this.events = this.matched(text);
    // The last answers stay until the new ones, a moment later: emptied at each letter, the list
    // would jump. Nothing in them is highlighted, so Enter opens the results page, never an old item.
    this.animals = { state: "busy", items: this.animals.items, error: null };
    this.files = { state: "busy", items: this.files.items, error: null };
    this.photos = { ...this.photos, state: "busy", error: null };
    this.animalsAsk.ask(async () => {
      try {
        const page = await api.searchAnimals(text, DROP.animals);
        if (mine === this.asked) this.setAnimals({ state: "done", items: page.rows, error: null });
      } catch (e) {
        if (mine === this.asked) this.setAnimals(failed(e));
      }
    });
    this.filesAsk.ask(async () => {
      try {
        const items = await api.searchFiles(text, null, DROP.files);
        if (mine === this.asked) this.setFiles({ state: "done", items, error: null });
      } catch (e) {
        if (mine === this.asked) this.setFiles(failed(e));
      }
    });
    this.timer = setTimeout(
      () =>
        this.photosAsk.ask(async () => {
          try {
            const r = await api.sceneSearch(text, null);
            if (mine === this.asked) this.setPhotos({ state: "done", items: r.hits, error: null, searched: r.searched, waiting: r.waiting });
          } catch (e) {
            if (mine === this.asked) this.setPhotos({ ...failed(e), searched: 0, waiting: this.photos.waiting });
          }
        }),
      PHOTO_WAIT,
    );
  }

  /** An item of the dropdown was picked (Enter or a click); undefined is Enter on nothing. */
  pick(item: Item | undefined) {
    this.close();
    router.closeSettings();
    if (!item || item.kind === "all") this.showQuery();
    else if (item.kind === "event") tabs.open(item.id);
    else if (item.kind === "photo") tabs.open(item.event, item.photo);
    else if (item.kind === "pack") router.openPack(item.scope, item.id);
    else {
      const key = item.key;
      this.showSpecies(key, this.animals.items.find((r) => r.key === key) ?? null);
    }
  }

  /** The results page on the field's text. The dropdown's photos (every event) are reused. */
  showQuery() {
    const query = this.query.trim();
    if (!query) return;
    const mine = ++this.pageAsked;
    const page: QueryPage = {
      kind: "query",
      query,
      event: null,
      chip: "all",
      events: matchEvents(this.list, query, PAGE),
      animals: { ...idle<DexRow>(), state: "busy" },
      packs: matchPacks(this.packList, query),
      files: { ...idle<FileHit>(), state: "busy" },
      photos: this.photos.state === "done" ? this.photos : { ...idlePhotos(), state: "busy", waiting: this.photos.waiting },
    };
    this.page = page;
    router.go("search");
    api
      .searchAnimals(query, PAGE)
      .then((p) => this.patchQuery(mine, { animals: { state: "done", items: p.rows, error: null } }))
      .catch((e) => this.patchQuery(mine, { animals: failed(e) }));
    this.searchFiles(mine, query, null);
    if (page.photos.state === "busy") this.searchPhotos(mine, query, null);
  }

  /** The page's scope changed: the files and the photos again, in it. */
  rescope(event: number | null) {
    const p = this.page;
    if (p?.kind !== "query") return;
    this.patchQuery(this.pageAsked, { event, photos: { ...p.photos, state: "busy" } });
    this.searchFiles(this.pageAsked, p.query, event);
    this.searchPhotos(this.pageAsked, p.query, event);
  }

  chip(chip: Chip) {
    this.patchQuery(this.pageAsked, { chip });
  }

  /** The results page on one species' photos. */
  showSpecies(key: string, row: DexRow | null) {
    const mine = ++this.pageAsked;
    this.page = { kind: "species", key, row, detail: null, error: null };
    router.closeSettings();
    router.go("search");
    api
      .lifeListEntry(key, "world")
      .then((d) => {
        if (mine === this.pageAsked && this.page?.kind === "species")
          this.page = { ...this.page, row: d?.row ?? this.page.row, detail: d, error: d ? null : "This species isn't in the life list any more." };
      })
      .catch((e) => {
        if (mine === this.pageAsked && this.page?.kind === "species") this.page = { ...this.page, error: String(e) };
      });
  }

  /** The page's files, of the scope it still has when they come. */
  private searchFiles(mine: number, query: string, event: number | null) {
    const patch = (files: Group<FileHit>) => {
      if (this.page?.kind === "query" && this.page.event === event) this.patchQuery(mine, { files });
    };
    api
      .searchFiles(query, event, FILES)
      .then((items) => patch({ state: "done", items, error: null }))
      .catch((e) => patch(failed(e)));
  }

  /** The page's photos; a later scope drops the answer to an earlier one (`photosAsked`). */
  private searchPhotos(mine: number, query: string, event: number | null) {
    const n = ++this.photosAsked;
    const patch = (photos: PhotoGroup) => {
      if (n === this.photosAsked) this.patchQuery(mine, { photos });
    };
    api
      .sceneSearch(query, event)
      .then((r) => patch({ state: "done", items: r.hits, error: null, searched: r.searched, waiting: r.waiting }))
      .catch((e) => patch({ ...failed(e), searched: 0, waiting: this.photos.waiting }));
  }

  private patchQuery(mine: number, change: Partial<QueryPage>) {
    if (mine === this.pageAsked && this.page?.kind === "query") this.page = { ...this.page, ...change };
  }
}

export const search = new Search();
