// The open events (the sidebar lists them under Events, plan shell-a; the store keeps its old
// name): which events are open, in order, and which one is on screen. They are saved in the
// catalog and come back when Pickadee starts. An open event shows in Cull, which opens at
// its checkpoint; the other screens show none. Only one event screen exists at a time: switching
// events closes the screen on show (it saves its checkpoint) and opens the other one at its own.
import * as api from "./api";
import type { EventCard } from "./api";
import { newestOpen } from "./library";
import { EVENT_SCREENS, router } from "./router.svelte";

class Tabs {
  /** Open events, in the order they were opened (as saved). */
  list: number[] = $state([]);
  /** Their cards, for titles. */
  cards: Record<number, EventCard> = $state({});
  /** The saved open events have been read; until then nothing is saved over them. */
  restored = $state(false);

  /** Open events as the sidebar shows them, newest shoot first: Ctrl+Tab and Ctrl+1–9 follow it. */
  get ordered(): number[] {
    return newestOpen(this.list, this.cards);
  }

  /** The event on screen, when an event screen is showing. */
  get active(): number | null {
    return EVENT_SCREENS.includes(router.screen) ? router.event : null;
  }

  /** Reads the open events saved last time; shows the one that was on screen if home is showing. */
  async restore() {
    try {
      const saved = await api.openTabs();
      for (const c of saved.events) this.cards[c.id] = c;
      // Keep any event opened meanwhile (a check URL), after the saved ones.
      this.list = [...saved.events.map((c) => c.id), ...this.list.filter((id) => !saved.events.some((c) => c.id === id))];
      if (saved.active !== null && router.screen === "home") this.show(saved.active);
    } finally {
      this.restored = true;
    }
  }

  /** Opens `event` (added at the end of the open events, or already there) at its checkpoint, or at
   * `photo` if given (the life list opens a photo this way). Whether the event could be read. */
  async open(event: number, photo?: number): Promise<boolean> {
    const since = performance.now();
    router.focus = photo ?? null;
    const known = this.list.includes(event);
    if (!known) this.list = [...this.list, event];
    this.show(event, since);
    return known || this.refresh(event);
  }

  /** Updates an open event's card: the one given (a screen already fetched it), else a fresh one.
   * False when it couldn't be read. */
  async refresh(event: number, card?: EventCard): Promise<boolean> {
    try {
      const c = card ?? (await api.eventCard(event));
      if (this.list.includes(event)) this.cards[event] = c;
      return true;
    } catch {
      return false;
    }
  }

  /** Shows the open event in Cull. */
  show(event: number, since: number = performance.now()) {
    router.go("cull", event, since);
  }

  /** All events: the home screen. */
  home() {
    router.go("home", null);
  }

  /** Closes an open event; if it was on screen, the next one shows, else the previous, else home. */
  close(event: number) {
    const shown = this.ordered;
    const i = shown.indexOf(event);
    if (i < 0) return;
    const since = performance.now();
    const wasActive = this.active === event;
    this.list = this.list.filter((id) => id !== event);
    delete this.cards[event];
    if (!wasActive) return;
    const rest = shown.filter((id) => id !== event);
    const next = rest[i] ?? rest[i - 1];
    if (next !== undefined) this.show(next, since);
    else this.home();
  }

  /** Ctrl+Tab and Ctrl+Shift+Tab: the next or previous open event, All events first. */
  cycle(dir: 1 | -1) {
    const since = performance.now();
    const all: (number | null)[] = [null, ...this.ordered];
    const next = all[(all.indexOf(this.active) + dir + all.length) % all.length];
    if (next === null) this.home();
    else this.show(next, since);
  }

  /** Ctrl+1 to Ctrl+9: 1 is All events, 2 the first open event, 9 the last. */
  jump(n: number) {
    const since = performance.now();
    if (n === 1) return this.home();
    const shown = this.ordered;
    const id = n === 9 ? shown[shown.length - 1] : shown[n - 2];
    if (id !== undefined) this.show(id, since);
  }
}

export const tabs = new Tabs();
