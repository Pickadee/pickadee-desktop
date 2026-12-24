// Relinking what moved outside the app: the event "Locate folder…" asks about (a card on Events, or
// the event's menu in Cull; the dialog is in App), and reading everything again once an event's
// folder changed: Home (`version`), the open tabs' cards, Cull's event and the sidebar's count.
import { tick } from "svelte";
import * as api from "./api";
import type { EventCard } from "./api";
import { cullBar } from "./cullbar.svelte";
import { shell } from "./shell.svelte";
import { tabs } from "./tabs.svelte";

class Relinking {
  asking: EventCard | null = $state(null);
  /** Counts relinks, undos and refusals: Home reads its list again when it moves. */
  version = $state(0);
  /** What had the focus when the dialog opened. */
  private from: HTMLElement | null = null;

  ask(card: EventCard) {
    this.from = document.activeElement as HTMLElement | null;
    this.asking = card;
    shell.locateOpen = true;
  }

  /** The dialog goes: the focus goes back where it was, else (the card's button gone) to Events'
   * search field or Cull's event name. */
  async close() {
    this.asking = null;
    shell.locateOpen = false;
    await tick();
    const to = this.from?.isConnected ? this.from : document.querySelector<HTMLElement>("input[aria-label='Search events'], .eb-name");
    to?.focus();
  }

  async changed() {
    // The button that opened the dialog goes with the card's new state: not where the focus returns.
    this.from = null;
    this.version++;
    shell.recount();
    const { events } = await api.home();
    // Two events that became one: the one gone closes.
    for (const id of [...tabs.list]) {
      const c = events.find((e) => e.id === id);
      if (c) tabs.refresh(id, c);
      else tabs.close(id);
    }
    const host = cullBar.host;
    const open = events.find((e) => e.id === host?.card?.id);
    if (open) host?.rescanned(open);
  }
}

export const relinking = new Relinking();
