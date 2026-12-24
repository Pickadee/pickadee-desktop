// One question at a time, tested under node by ui/tests/latest.test.ts. The search asks on
// each pause in typing; asked all at once, the answers nobody waits for any more would hold back the
// one that counts.

/** Runs what it is given one at a time. While one runs, only the last one asked waits: it runs next,
 * and those asked before it never do. */
export class Latest {
  private running = false;
  private next: (() => Promise<void>) | null = null;

  ask(run: () => Promise<void>) {
    this.next = run;
    if (!this.running) void this.go();
  }

  /** What waits is not asked any more; what runs goes on. */
  drop() {
    this.next = null;
  }

  private async go() {
    this.running = true;
    while (this.next) {
      const run = this.next;
      this.next = null;
      try {
        await run();
      } catch {
        // Each question says its own failure; the next one is still asked.
      }
    }
    this.running = false;
  }
}
