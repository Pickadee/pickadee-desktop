// In-app updates: read once, then kept up to date by the `update-status` event
// (update.rs sends it on every change), as lib/storage.svelte.ts does for the library.
import * as api from "./api";
import type { UpdateReport } from "./api";

class UpdateWatch {
  report: UpdateReport | null = $state(null);
  /** "Restart to update" was clicked: Pickadee is about to close. */
  restarting = $state(false);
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

  /** Null once looked, else why not. */
  async check(): Promise<string | null> {
    try {
      this.report = await api.checkForUpdate();
      return null;
    } catch (e) {
      return String(e);
    }
  }

  async restart(): Promise<string | null> {
    this.restarting = true;
    try {
      await api.restartToUpdate();
      return null;
    } catch (e) {
      this.restarting = false;
      return String(e);
    }
  }

  private follow(): () => void {
    let live = true;
    let changed = false;
    const sub = api.on<UpdateReport>("update-status", (r) => {
      if (!live) return;
      changed = true;
      this.report = r;
    });
    sub
      .then(() => api.updateStatus())
      .then((r) => {
        if (live && !changed) this.report = r;
      })
      .catch(() => {});
    return () => {
      live = false;
      sub.then((off) => off()).catch(() => {});
    };
  }
}

export const update = new UpdateWatch();
