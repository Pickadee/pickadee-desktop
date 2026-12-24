// The next photo prepared ahead (plan 2026-12-15-raw-read-ahead, step 3): once the photo on screen
// shows its raw, the next photo's sensor data is taken from the host's memory into the page, so the
// key that goes to it shows its raw without the copy across. One photo only: each holds 50 to
// 120 MB. No imports, so the tests run it under node.

/** How often a frame not in the host's memory yet is asked for again, and how many times. */
export const RETRY_MS = 250;
export const TRIES = 40;

export const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export class Ahead<F> {
  private id: number | null = null;
  private frame: F | null = null;
  /** Goes up at each change: a load for an older one gives its frame back. */
  private turn = 0;

  /**
   * `load(id)`: the frame from the host's memory, null when it isn't there yet. `release`: gives a
   * frame back to the host.
   */
  private load: (id: number) => Promise<F | null>;
  private release: (frame: F) => void;
  private wait: (ms: number) => Promise<void>;

  constructor(load: (id: number) => Promise<F | null>, release: (frame: F) => void, wait: (ms: number) => Promise<void> = sleep) {
    this.load = load;
    this.release = release;
    this.wait = wait;
  }

  /** Prepares photo `id` (null: none): asked now, and again until the host has it decoded. */
  want(id: number | null) {
    if (id === this.id) return;
    this.drop();
    this.id = id;
    if (id === null) return;
    const turn = this.turn;
    void (async () => {
      for (let i = 0; i < TRIES && turn === this.turn; i++) {
        const frame = await this.load(id).catch(() => null);
        if (turn !== this.turn) {
          if (frame !== null) this.release(frame);
          return;
        }
        if (frame !== null) {
          this.frame = frame;
          return;
        }
        await this.wait(RETRY_MS);
      }
    })();
  }

  /** Photo `id`'s frame if it is ready here: the caller's from now on (to release). Else null. */
  take(id: number): F | null {
    if (id !== this.id || this.frame === null) return null;
    const frame = this.frame;
    this.frame = null;
    this.id = null;
    this.turn++;
    return frame;
  }

  /** Lets go of what is prepared or being prepared. */
  drop() {
    this.turn++;
    if (this.frame !== null) this.release(this.frame);
    this.frame = null;
    this.id = null;
  }

  /** What is held, for the tests. */
  get held(): number | null {
    return this.frame === null ? null : this.id;
  }
}
