// The cards in the readers (plan shell-a; several at once), shared by the sidebar's card boxes
// and Home's import drawer. Each card has a slot: what it holds (one scan when it comes), why it
// couldn't be read, its import (`import-progress`, `card-clear`, `import-done`) with its times
// (eta.ts), and what was typed in the drawer. Imports run one after another: `import-queue` says
// which card runs and which wait. A slot stays after its card is pulled out, until its result is
// seen. After an import its card is read again, for what is still new, and the others are counted
// again (`card-scan`): two cards can hold the same photos. `?autoimport=<card path>` (a developer
// switch, see Home) keeps to that card.
// Also the cameras plugged in by USB in a mode that can't be read (`usb-cameras`), for the
// sidebar's camera box.
import * as api from "./api";
import type { CardClear, CardScan, ImportDone, ImportProgress, ImportQueue, UsbCamera } from "./api";
import { Eta, waits, type ImportTime } from "./eta";
import { phaseOf, type Phase } from "./importing";

const wanted = typeof location === "undefined" ? null : new URLSearchParams(location.search).get("autoimport") || null;

/** What was typed or chosen in the drawer for a card, by a group's first day (see days.ts): it is
 * kept while another card shows. */
const draft = () => ({
  /** The new days joined to the one before them. */
  joined: {} as Record<string, boolean>,
  names: {} as Record<string, string>,
  /** An existing event to join; null or undefined: none. */
  joinOf: {} as Record<string, number | null>,
  reveal: {} as Record<string, boolean>,
});

/** One card. */
export class Slot {
  readonly path: string;
  /** The card is in its reader; a slot stays after it, until its result is seen. */
  inReader = $state(true);
  /** What the card holds; null while it is being read, or when it couldn't be. */
  scan: CardScan | null = $state(null);
  /** Why the card couldn't be read. */
  error: string | null = $state(null);
  /** The import running, and how it ended: `done` stays until it is seen. */
  progress: ImportProgress | null = $state(null);
  /** The clear after the import, while it checks the card's photos. */
  clearing: CardClear | null = $state(null);
  done: ImportDone | null = $state(null);
  /** Import was pressed, and the app has not said yet where the card stands; Stop was pressed. */
  starting = $state(false);
  stopping = $state(false);
  /** Why the import couldn't start. */
  refused: string | null = $state(null);
  /** The times passed and left, or when it starts while it waits; null when it isn't importing. */
  time: ImportTime | null = $state(null);
  draft = $state(draft());
  eta = new Eta();
  /** What the copy copies: the clear comes after it. */
  copyBytes = 0;
  /** Counts reads, so an older scan never lands on a newer card (A, then none, then A again). */
  seq = 0;

  constructor(path: string) {
    this.path = path;
  }

  /** Reads the card (again). */
  read() {
    const n = ++this.seq;
    this.scan = null;
    this.error = null;
    this.draft = draft();
    if (!this.inReader) return;
    api
      .scanCard(this.path)
      .then((s) => {
        if (n === this.seq) this.scan = s;
      })
      .catch((e) => {
        if (n === this.seq) this.error = String(e);
      });
  }
}

class Card {
  /** The cards in the readers. */
  list: string[] = $state([]);
  /** Cameras plugged in by USB in MTP or PTP mode: no drive, so nothing to read. */
  cameras: UsbCamera[] = $state([]);
  /** Those cards, and the ones pulled out whose import isn't over or seen yet, by drive. */
  slots: Slot[] = $state([]);
  queue: ImportQueue = $state({ running: null, waiting: [] });
  /** The card the drawer shows. */
  shown: string | null = $state(null);
  /** The user hid the drawer while a card imports ("Keep culling"): it stays hidden until a card's
   * box is clicked. */
  dismissed = $state(false);
  /** Counts the imports that ended: their events are new or grew. */
  ended = $state(0);
  private clock: ReturnType<typeof setInterval> | null = null;
  private started = false;

  slot(path: string | null): Slot | null {
    return this.slots.find((s) => s.path === path) ?? null;
  }

  phase(s: Slot): Phase {
    return phaseOf(s, this.queue);
  }

  /** A card copies, is cleared or waits its turn. */
  importing(s: Slot): boolean {
    const p = this.phase(s);
    return p === "copying" || p === "clearing" || p === "waiting";
  }

  /** Something for the drawer to show of itself: an import running or waiting, or a result. */
  get active(): boolean {
    return this.slots.some((s) => s.done !== null || this.importing(s));
  }

  /** The drawer's card: the one asked for, else the one importing, a result, or the first. */
  get current(): Slot | null {
    const by = (p: Phase) => this.slots.find((s) => this.phase(s) === p);
    return this.slot(this.shown) ?? by("clearing") ?? by("copying") ?? by("done") ?? by("waiting") ?? this.slots[0] ?? null;
  }

  /** Listens for cards and imports, once for the app's life. */
  start() {
    if (this.started) return;
    this.started = true;
    api
      .cards()
      .then((list) => this.setList(list))
      .catch(() => {});
    api.on<string[]>("cards", (list) => this.setList(list));
    api
      .usbCameras()
      .then((c) => (this.cameras = c))
      .catch(() => {});
    api.on<UsbCamera[]>("usb-cameras", (c) => (this.cameras = c));
    api.on<ImportQueue>("import-queue", (q) => {
      this.queue = q;
      for (const s of this.slots) if (s.path === q.running || q.waiting.includes(s.path)) s.starting = false;
      this.tell();
    });
    api.on<ImportProgress>("import-progress", (p) => {
      const s = this.of(p.card);
      const first = s.progress === null;
      s.progress = p;
      s.copyBytes = p.bytesTotal;
      s.eta.feed(Date.now(), { elapsed: p.elapsedMs, done: p.bytesDone, left: p.bytesTotal - p.bytesDone + p.clearBytes, copied: null });
      if (first) this.tell();
    });
    api.on<CardClear>("card-clear", (c) => {
      const s = this.of(c.card);
      const first = s.clearing === null;
      s.clearing = c;
      s.eta.feed(Date.now(), {
        elapsed: c.elapsedMs,
        done: s.copyBytes + c.bytesDone,
        left: c.bytesTotal - c.bytesDone,
        copied: c.copiedMs,
        file: c.fileBytes,
      });
      if (first) this.tell();
    });
    api.on<ImportDone>("import-done", (d) => {
      const s = this.of(d.card);
      if (this.queue.running === d.card) this.queue = { ...this.queue, running: null };
      this.rest(s);
      s.done = d;
      this.ended++;
      // The import used up the scan: read the card again for what is still new.
      s.read();
      this.tell();
    });
    api.on<CardScan>("card-scan", (scan) => {
      const s = this.slot(scan.path);
      // One being read gets its own count.
      if (s?.scan) s.scan = scan;
      this.tell();
    });
  }

  /** The slot of a card the app speaks of, made when the page hadn't heard of it yet. */
  private of(path: string): Slot {
    const known = this.slot(path);
    if (known) return known;
    const s = new Slot(path);
    s.inReader = this.list.includes(path);
    this.slots = [...this.slots, s].sort((a, b) => a.path.localeCompare(b.path));
    return s;
  }

  private setList(list: string[]) {
    this.list = wanted ? list.filter((p) => p === wanted) : list;
    for (const s of this.slots) {
      if (s.inReader && !this.list.includes(s.path)) {
        s.inReader = false;
        s.read();
      }
    }
    for (const path of this.list) {
      const s = this.slot(path);
      if (s?.inReader) continue;
      const slot = s ?? this.of(path);
      slot.inReader = true;
      slot.read();
    }
    this.tidy();
  }

  /** The slots with neither a card nor anything to tell go. */
  private tidy() {
    if (this.slots.some((s) => !this.kept(s))) this.slots = this.slots.filter((s) => this.kept(s));
  }

  private kept(s: Slot): boolean {
    // One waiting for its turn left the queue with its card.
    return s.inReader || s.done !== null || s.progress !== null || s.clearing !== null || this.queue.running === s.path;
  }

  /** Back to a card that isn't importing. */
  private rest(s: Slot) {
    s.progress = null;
    s.clearing = null;
    s.starting = false;
    s.stopping = false;
    s.refused = null;
    s.time = null;
    s.eta = new Eta();
    s.copyBytes = 0;
  }

  /** Starts a card's import, or puts it after the cards importing already. */
  async import(s: Slot, choices: api.Choice[]) {
    s.done = null;
    s.refused = null;
    s.starting = true;
    try {
      await api.startImport(s.path, choices);
    } catch (e) {
      s.starting = false;
      s.refused = String(e);
    }
  }

  /** Stop, or Don't import while the card waits. */
  async stop(s: Slot) {
    if (this.phase(s) !== "waiting") s.stopping = true;
    await api.cancelImport(s.path);
  }

  /** The times shown, once a second and when a card's place changes. */
  private tell() {
    const now = Date.now();
    const running = this.slots.find((s) => s.done === null && (s.progress !== null || s.clearing !== null));
    if (running) {
      running.eta.tick(now);
      running.time = running.eta.times(now);
    }
    const waiting = this.queue.waiting.map((p) => this.slot(p)).filter((s) => s !== null);
    const bytes = waiting.map((s) => (s.scan ? s.scan.newBytes + s.scan.clearBytes : 0));
    const times = waits(running?.eta.ends ?? null, bytes);
    waiting.forEach((s, i) => (s.time = times[i].time));
    for (const s of this.slots) if (s !== running && !waiting.includes(s)) s.time = null;
    if (running && this.clock === null) this.clock = setInterval(() => this.tell(), 1000);
    if (!running && this.clock !== null) {
      clearInterval(this.clock);
      this.clock = null;
    }
  }

  /** The drawer shows this card (its box was clicked, or its button in the drawer). */
  show(path: string) {
    this.shown = path;
    this.dismissed = false;
  }

  /** The drawer closed: a result it showed is seen, and it stays closed while other cards import. */
  closed() {
    const s = this.current;
    if (s?.done) {
      s.done = null;
      this.tidy();
    }
    this.shown = null;
    this.dismissed = this.active;
  }
}

export const card = new Card();
