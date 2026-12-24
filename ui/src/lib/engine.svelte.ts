// The engine's status for everything that shows it (the title bar's chip, Settings' Engine and
// models and About, the first run, Getting started): read once, then kept up to date by the
// `engine-status` event, which the app sends on every change (engine.rs's `set_status` is the only
// place the status changes). No polling, so nothing runs while the window is hidden in the tray.
// The words for it are in engine.ts.
import * as api from "./api";
import type { EngineStatus } from "./api";

class EngineWatch {
  /** The status as last read or sent; null until then. */
  status: EngineStatus | null = $state(null);
  /** The first read has ended, whether or not it worked, or a change has come. */
  loaded = $state(false);
  private users = 0;
  private stop: (() => void) | null = null;

  /** Follows the status until the last watcher stops; returns its stop (for onMount). */
  watch(): () => void {
    if (this.users++ === 0) this.stop = this.follow();
    let stopped = false;
    return () => {
      if (stopped) return;
      stopped = true;
      if (--this.users === 0) {
        this.stop?.();
        this.stop = null;
      }
    };
  }

  /** Listens first, then reads: a change between the two can't be missed. A change sent after the
   * listener is in place is at least as new as the read, so once one has come the read's answer is
   * dropped. */
  private follow(): () => void {
    let live = true;
    let changed = false;
    const sub = api.on<EngineStatus>("engine-status", (s) => {
      if (!live) return;
      changed = true;
      this.status = s;
      this.loaded = true;
    });
    sub
      .then(() => api.engineStatus())
      .then((s) => {
        if (live && !changed) this.status = s;
      })
      .catch(() => {})
      .finally(() => {
        if (live) this.loaded = true;
      });
    return () => {
      live = false;
      sub.then((off) => off()).catch(() => {});
    };
  }
}

export const engine = new EngineWatch();
