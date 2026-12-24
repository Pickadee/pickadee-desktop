// Removing an event from Pickadee (spec §10.1; the user's choice of 2026-11-19: hide it). The event
// header's and a Home card's "Remove from Pickadee" ask here; the dialog (RemoveDialog, in App)
// confirms. Once removed, every list drops it at once: its open event closes (Home shows if it was
// on screen), the title bar's search forgets it, the sidebar counts again, and Home and the life
// list read their lists again (`version`). Its photos, decisions and files stay; Settings brings it
// back.
import * as api from "./api";
import type { EventCard } from "./api";
import { router } from "./router.svelte";
import { search } from "./search.svelte";
import { shell } from "./shell.svelte";
import { tabs } from "./tabs.svelte";

class Removal {
  /** The event the confirmation asks about. */
  asking: EventCard | null = $state(null);
  /** Counts removals and returns: Home and the life list read their lists again when it moves. */
  version = $state(0);

  ask(card: EventCard) {
    this.asking = card;
    shell.removeOpen = true;
  }

  cancel() {
    this.asking = null;
    shell.removeOpen = false;
  }

  /** Removes the event; a failure is thrown for the dialog to show. */
  async remove(card: EventCard) {
    await api.removeEvent(card.id);
    this.cancel();
    // Home first when it was on screen, so closing it opens no neighbour on the way.
    if (tabs.active === card.id || router.event === card.id) tabs.home();
    await tabs.close(card.id);
    search.forget(card.id);
    shell.recount();
    this.version++;
  }

  /** Settings' "Bring back". */
  async bringBack(event: number) {
    await api.bringBackEvent(event);
    shell.recount();
    this.version++;
  }
}

export const removal = new Removal();
