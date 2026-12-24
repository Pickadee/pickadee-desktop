// Which `/shared` request a sensor frame belongs to. The host posts the frame, then answers the
// request 200; its metadata says only the photo (shared.rs), so two requests for the same photo
// (A, B, back to A while A's read is on its way) can't tell their frames apart. They don't need to:
// both are the same raw. A frame goes to a request of its photo that was answered 200, the first
// waiting; one that comes before its answer is held until then; one that no request of its photo
// can take any more (each answered 204, 409 or an error) is released, never kept. No imports, so
// the tests run it under node.

export class Frames<F> {
  /** Requests of each photo not answered yet. */
  private asking = new Map<number, number>();
  /** Frames come before their request's answer. */
  private held = new Map<number, F[]>();
  /** Requests answered 200 whose frame hasn't come yet, first first. */
  private waiting = new Map<number, ((frame: F) => void)[]>();

  private release: (frame: F) => void;

  constructor(release: (frame: F) => void) {
    this.release = release;
  }

  /** A request for photo `id` is sent. */
  ask(id: number) {
    this.asking.set(id, (this.asking.get(id) ?? 0) + 1);
  }

  /** A frame of photo `id` came. */
  arrive(id: number, frame: F) {
    const queue = this.waiting.get(id);
    const done = queue?.shift();
    if (queue && !queue.length) this.waiting.delete(id);
    if (done) return done(frame);
    if (!this.asking.get(id)) return this.release(frame);
    this.held.set(id, [...(this.held.get(id) ?? []), frame]);
  }

  /** The request was answered 200: its frame, now if it came already. */
  take(id: number): Promise<F> {
    this.answered(id);
    const held = this.held.get(id);
    const frame = held?.shift();
    if (held && !held.length) this.held.delete(id);
    if (frame !== undefined) return Promise.resolve(frame);
    return new Promise((resolve) => this.waiting.set(id, [...(this.waiting.get(id) ?? []), resolve]));
  }

  /** The request was answered without a frame (204, 409, an error). */
  drop(id: number) {
    this.answered(id);
    if (this.asking.get(id)) return;
    for (const frame of this.held.get(id) ?? []) this.release(frame);
    this.held.delete(id);
  }

  private answered(id: number) {
    const left = (this.asking.get(id) ?? 1) - 1;
    if (left > 0) this.asking.set(id, left);
    else this.asking.delete(id);
  }

  /** Frames held and requests waiting, for the tests. */
  get pending(): { held: number; waiting: number } {
    let held = 0;
    let waiting = 0;
    for (const f of this.held.values()) held += f.length;
    for (const w of this.waiting.values()) waiting += w.length;
    return { held, waiting };
  }
}
