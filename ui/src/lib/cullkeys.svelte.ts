// The Cull screen's pile keys (plan cull-two-piles): the selection (Shift+click a range from the
// last tile clicked, Ctrl+click one, a reason's tick its group), K and X on it, and Enter on the
// burst. Cull hands it what it needs through `PilesHost`; the state lives here so the screen stays
// readable as the lens and the inspector grow.

import * as api from "./api";
import type { Change, PhotoSummary } from "./api";
import { keepOnlyChanges, moveChanges, rangeIds, rejectAllChanges, shownPile, type PileTile } from "./cull";

export interface PilesHost {
  /** The frame on screen. */
  current(): number | null;
  /** The burst on screen as tiles, sharpest eye first. */
  tiles(): PileTile[];
  /** The burst's ids in the order the piles show them (Keep, then Reject by group). */
  shownIds(): number[];
  /** The first frame of the next burst the filter shows; null on the last one. */
  next(): number | null;
  /** The engine's suggested reasons for a frame (X's reasons start from them). */
  engineReasons(id: number): string[];
  go(id: number): void;
  /** The next photo the filter shows, once the one on screen is decided (or says it was the last). */
  advance(): void;
  /** The frames' changes go to the catalog as one action: one Ctrl+Z takes them all back. */
  decideAll(changes: [number, Change][]): void;
  /** Runs `job` after the decisions already on their way, and returns its result. */
  enqueue<T>(job: () => Promise<T>): Promise<T>;
  /** The photos an action changed are read back, with the card's counts. */
  changed(photos: PhotoSummary[]): void;
  refreshAssessments(): void;
  note(text: string, error: boolean): void;
}

/** How long Enter waits after it moved to a new burst, so a held or doubled Enter stops there. */
const SETTLE_MS = 300;

export class PileKeys {
  /** Frames picked in the piles: K and X move them all. */
  selected = $state(new Set<number>());
  /** The last tile clicked: a Shift+click selects from it. */
  private anchor: number | null = null;
  /** An Enter is being accepted. */
  private busy = false;
  /** Until when Enter is ignored, after it moved to a new burst (performance.now()). */
  private settle = 0;
  private host: PilesHost;

  constructor(host: PilesHost) {
    this.host = host;
  }

  /** Clears the selection (Esc, another burst). */
  clear() {
    this.selected = new Set();
    this.anchor = null;
  }

  /** A tile clicked: Shift selects the range from the last one clicked, Ctrl adds or takes one; a
   * plain click selects nothing. The clicked frame shows either way. */
  pick(id: number, e: MouseEvent) {
    if (e.shiftKey) this.selected = new Set(rangeIds(this.host.shownIds(), this.anchor ?? this.host.current() ?? id, id));
    else if (e.ctrlKey || e.metaKey) {
      const next = new Set(this.selected);
      if (!next.delete(id)) next.add(id);
      this.selected = next;
    } else this.selected = new Set();
    this.anchor = id;
    this.host.go(id);
  }

  /** A reason's tick (or Select all): selects the group, or clears it when it is all selected. */
  group(ids: number[]) {
    const next = new Set(this.selected);
    if (ids.every((id) => next.has(id))) for (const id of ids) next.delete(id);
    else for (const id of ids) next.add(id);
    this.selected = next;
  }

  /**
   * K and X: the selection, or the frame on screen, moves to Keep or to Reject, as one undoable
   * action. X gives the engine's reasons when it has some, else "not-picked" in a burst
   * (moveChanges); a frame already decided into that pile is left as it is. A selection clears and
   * the frame on screen stays; the frame on screen alone is decided and the next photo shows.
   */
  move(to: "keep" | "reject") {
    if (this.selected.size) {
      this.send([...this.selected], to);
      this.selected = new Set();
      return;
    }
    this.moveCurrent(to);
  }

  /**
   * The inspector's Keep K and Reject X (and K and X with nothing selected): the frame on screen
   * moves as K and X move it, then the next photo shows; the selection stays.
   */
  moveCurrent(to: "keep" | "reject") {
    const current = this.host.current();
    if (current === null) return;
    this.send([current], to);
    this.host.advance();
  }

  /**
   * Shift+K and the inspector's "Keep only this": the frame on screen is kept and the rest of its
   * burst rejected, as one undoable action (keepOnlyChanges), then the next burst shows; on the last
   * one it says so. The selection clears.
   */
  keepOnly() {
    const current = this.host.current();
    const tiles = this.host.tiles();
    if (current === null || tiles.length < 2) return this.moveCurrent("keep");
    const changes = keepOnlyChanges(current, tiles, (x) => this.host.engineReasons(x));
    if (changes.length) this.host.decideAll(changes);
    this.clear();
    const next = this.host.next();
    if (next === null) this.host.note("Last burst: press Cull done when ready.", false);
    else this.host.go(next);
  }

  /**
   * Shift+X and the inspector's "Reject all": every frame of the burst on screen is rejected, as one
   * undoable action (rejectAllChanges), then the next burst shows; on the last one it says so. A
   * single is rejected as X rejects it. The selection clears.
   */
  rejectAll() {
    const tiles = this.host.tiles();
    if (tiles.length < 2) return this.moveCurrent("reject");
    const changes = rejectAllChanges(tiles, (x) => this.host.engineReasons(x));
    if (changes.length) this.host.decideAll(changes);
    this.clear();
    const next = this.host.next();
    if (next === null) this.host.note("Last burst: press Cull done when ready.", false);
    else this.host.go(next);
  }

  private send(ids: number[], to: "keep" | "reject") {
    const changes = moveChanges(ids, to, this.host.tiles(), (x) => this.host.engineReasons(x));
    if (changes.length) this.host.decideAll(changes);
  }

  /**
   * Enter: the burst's undecided frames take the piles their tiles show, as one undoable action,
   * then the next burst shows. The ids, the piles and the burst to go to are taken at the key press.
   * An Enter while one is being accepted and one just after it moved on are
   * ignored, so one press never skips a burst. It moves on only if the frame on screen is still in
   * the accepted burst; on the last burst it says so. A refusal (frames still measured, or the
   * piles changed since) is said, and the piles are read again. Returns null once accepted, else why not.
   */
  async enter(): Promise<string | null> {
    if (this.busy || performance.now() < this.settle) return "The last burst was only just accepted.";
    const tiles = this.host.tiles();
    if (tiles.length === 0) return "No burst is on screen.";
    const ids = tiles.map((t) => t.id);
    const piles = tiles.map(shownPile);
    const next = this.host.next();
    this.busy = true;
    try {
      const changed = await this.host.enqueue(() => api.acceptBurst(ids, piles));
      this.host.changed(changed);
      const current = this.host.current();
      if (current === null || !ids.includes(current)) return null;
      if (next === null) {
        this.clear();
        this.host.note("Last burst: press Cull done when ready.", false);
      } else {
        this.host.go(next);
        this.settle = performance.now() + SETTLE_MS;
      }
      return null;
    } catch (e) {
      const why = e instanceof Error ? e.message : String(e);
      this.host.note(why, true);
      this.host.refreshAssessments();
      return why;
    } finally {
      this.busy = false;
    }
  }
}
