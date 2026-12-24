// "Rescan folders" on an open event (EventBar): the folder is
// listed again, a note says what changed for a few seconds, and the screen reads its photos again.
import * as api from "./api";
import type { EventCard, RescanSummary } from "./api";
import { rescanLine } from "./events";
import { tabs } from "./tabs.svelte";

export class Rescan {
  running = $state(false);
  note: { text: string; error: boolean } | null = $state(null);
  private timer: ReturnType<typeof setTimeout> | undefined;

  async run(id: number, done: (c: EventCard, s: RescanSummary) => void) {
    if (this.running) return;
    this.running = true;
    this.note = null;
    clearTimeout(this.timer);
    try {
      const s = await api.rescanEvent(id);
      this.note = { text: rescanLine(s), error: false };
      const c = await api.eventCard(id);
      tabs.refresh(id, c);
      done(c, s);
    } catch (e) {
      this.note = { text: String(e), error: true };
    } finally {
      this.running = false;
      this.timer = setTimeout(() => (this.note = null), this.note?.error ? 9000 : 6000);
    }
  }
}
