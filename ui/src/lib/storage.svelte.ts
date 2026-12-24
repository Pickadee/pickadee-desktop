// Whether the library folder (the events folder on the NAS) answers, for the title bar's chip and
// what refuses while it is away: read once, then kept up to date by the `storage-status` event
// (storage.rs sends it on every change). No polling here: the app looks at the NAS itself.
import * as api from "./api";
import type { StorageStatus } from "./api";

class StorageWatch {
  /** The status as last read or sent; null until then. */
  status: StorageStatus | null = $state(null);
  private users = 0;
  private stop: (() => void) | null = null;

  /** The NAS doesn't answer (known; never while the first look runs). */
  get offline(): boolean {
    return this.status?.state === "offline";
  }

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

  /** Looks at the folder and its disk again now (the chip's click, the import drawer); resolves once
   * `status` has what it found, at most 4 s later. */
  async look(): Promise<void> {
    try {
      this.status = await api.libraryDisk();
    } catch {
      // The last status stays.
    }
  }

  /** Listens first, then reads, as the engine's watch does: a change sent once the listener is in
   * place is at least as new as the read, so it wins. */
  private follow(): () => void {
    let live = true;
    let changed = false;
    const sub = api.on<StorageStatus>("storage-status", (s) => {
      if (!live) return;
      changed = true;
      this.status = s;
    });
    sub
      .then(() => api.storageStatus())
      .then((s) => {
        if (live && !changed) this.status = s;
      })
      .catch(() => {});
    return () => {
      live = false;
      sub.then((off) => off()).catch(() => {});
    };
  }
}

export const storage = new StorageWatch();
