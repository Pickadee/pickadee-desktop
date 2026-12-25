// "Rescan folders" on an open event (EventBar): the folder is
// listed again, a note says what changed for a few seconds, and the screen reads its photos again.
import * as api from "./api";
import type { EventCard, RescanSummary } from "./api";
import { rescanLine } from "./events";
import { tabs } from "./tabs.svelte";

class Rescan {
  running = $state(false);
  note: { text: string; error: boolean } | null = $state(null);
  private timer: ReturnType<typeof setTimeout> | undefined;

  /** Null once done, else why not (the note says it too). */
  async run(id: number, done: (c: EventCard, s: RescanSummary) => void): Promise<string | null> {
    if (this.running) return "A folder is being read already.";
    this.running = true;
    this.note = null;
    clearTimeout(this.timer);
    try {
      const s = await api.rescanEvent(id);
      this.note = { text: rescanLine(s), error: false };
      const c = await api.eventCard(id);
      tabs.refresh(id, c);
      done(c, s);
      return null;
    } catch (e) {
      this.note = { text: String(e), error: true };
      return this.note.text;
    } finally {
      this.running = false;
      this.timer = setTimeout(() => (this.note = null), this.note?.error ? 9000 : 6000);
    }
  }
}

export const rescan = new Rescan();
