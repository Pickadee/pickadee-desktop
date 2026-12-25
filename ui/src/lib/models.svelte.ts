// The models' download: read once, then kept up to date by the `models-status` event, as
// lib/update.svelte.ts does for updates.
import * as api from "./api";
import type { ModelsReport } from "./api";

class ModelsWatch {
  report: ModelsReport | null = $state(null);
  /** Why the folder chosen can't be used. */
  error: string | null = $state(null);
  private users = 0;
  private stop: (() => void) | null = null;

  /** Follows the download until the last watcher stops; returns its stop (for onMount). */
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

  download = () => this.ask(() => api.downloadModels().then(() => null));
  pause = () => this.ask(() => api.pauseModels().then(() => null));

  /** Another folder: with the models in it already, or (`download`) to download them to. */
  choose = (download: boolean) =>
    this.ask(async () => {
      const r = await api.chooseModelsFolder(download);
      if (!r) return "No folder was chosen.";
      this.report = r;
      return null;
    });

  /** Null once done, else why not; a failure also shows. */
  private async ask(job: () => Promise<string | null>): Promise<string | null> {
    this.error = null;
    try {
      return await job();
    } catch (e) {
      return (this.error = String(e));
    }
  }

  private follow(): () => void {
    let live = true;
    let changed = false;
    const sub = api.on<ModelsReport>("models-status", (r) => {
      if (!live) return;
      changed = true;
      this.report = r;
    });
    sub
      .then(() => api.modelsStatus())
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

export const models = new ModelsWatch();
