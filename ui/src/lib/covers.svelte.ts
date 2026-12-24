// Covers that couldn't be read try again when the NAS comes back (plan shell-a): a found event's
// cover is read from the NAS, so while it sleeps the covers fail and show their plain box
// (Cover.svelte). When a `nas-scan` says the NAS answers again after one that said it didn't,
// `retry` goes up, and every cover that failed before asks again. One listener for the app's life.
import * as api from "./api";
import type { NasStatus } from "./api";

class Covers {
  /** Goes up each time the NAS answers again after being out of reach. */
  retry = $state(0);
  private offline = false;
  /** A scan has said where the NAS stands (newer than the status asked for on start). */
  private heard = false;
  private started = false;

  /** Starts listening, once; every Cover calls it. The status is asked for once the listener is
   * in place, so a scan sent while it was being set up can't be missed. */
  start() {
    if (this.started) return;
    this.started = true;
    api
      .on<NasStatus>("nas-scan", (s) => {
        if (this.offline && !s.offline) this.retry++;
        this.offline = s.offline;
        this.heard = true;
      })
      .catch(() => {})
      .then(() => api.nasStatus())
      .then((s) => {
        if (!this.heard) this.offline = s.offline;
      })
      .catch(() => {});
  }
}

export const covers = new Covers();
