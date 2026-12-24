// How long an import has run, how long it has left and the hour it will be done, the clear
// after the copy included: the bytes left to copy and to clear, over the speed of the last few
// minutes. Pure: the caller gives the time (card.svelte.ts feeds it the import's events, and ticks
// it every second, so a stall counts too).

/** The speed is the average since the start, then over about this long (s): a stall of some seconds
 * barely moves it, a card that really slows down shows within a few minutes. */
export const SPEED_OVER = 180;
/** No time left before the import has run this long (s). */
export const READY_AFTER = 10;
/** Nothing moved for this long (s), as when the library stops answering: no estimate holds. */
export const STALLED_AFTER = 60;
/** The computer slept, or the page was held up, when two looks are this far apart (s): that time
 * says nothing of the speed. */
const GAP = 20;

/** Where an import is: bytes done since it began (copied, then cleared) and bytes left. */
export interface Feed {
  /** Since the import began, ms. */
  elapsed: number;
  done: number;
  /** Still to copy and to clear. */
  left: number;
  /** When the copy was over, ms since the import began; null while it copies. */
  copied: number | null;
  /** The file being read in one go (the clear's), in bytes: the bar moves through it at the
   * speed so far. 0 when `done` follows the bytes. */
  file?: number;
}

/** What the time bar shows. Times are words ("17 min"), hours "15:03". */
export interface ImportTime {
  /** Since the import began; null while the card waits its turn. */
  passed: string | null;
  /** Null without an estimate. For a waiting card, how long it takes. */
  left: string | null;
  /** The hour a waiting card starts. */
  start: string | null;
  finish: string | null;
  /** The time passed, in % of the import's. */
  pct: number;
  /** The whole sentence. */
  say: string;
}

/** "17 min", "1 h 52 min", "<1 min". */
export function minutes(ms: number): string {
  const m = Math.round(ms / 60_000);
  if (m < 1) return "<1 min";
  if (m < 60) return `${m} min`;
  return m % 60 === 0 ? `${m / 60} h` : `${Math.floor(m / 60)} h ${m % 60} min`;
}

/** "15:03", this computer's time. */
export function hour(at: number): string {
  return new Date(at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
}

/** The words round the time bar, as a copy's in Windows or macOS: over it, under its start and under
 * its end. `sure` is false while there is no time to show. */
export function wordsOf(t: ImportTime | null): { head: string; begin: string; end: string; sure: boolean } {
  const end = t?.finish ? `Done at ${t.finish}` : "";
  if (t && t.passed === null)
    return {
      head: t.start ? `Starts at ${t.start}` : "Waits for the card before it",
      begin: t.left ? `Takes ${t.left}` : "",
      end,
      sure: t.start !== null,
    };
  return {
    head: t?.left ? `${t.left} left` : "Working out the time left…",
    begin: t?.passed ? `${t.passed} elapsed` : "",
    end,
    sure: !!t?.left,
  };
}

/** "<1 min" as it is read out. */
const spoken = (words: string) => words.replace("<1 min", "less than a minute");

export class Eta {
  /** Bytes per ms. */
  private rate = 0;
  private last: Feed | null = null;
  /** When `last` came, and when the speed was last looked at (page time, ms). */
  private at = 0;
  private lookedAt = 0;
  private counted = 0;
  private movedAt = 0;
  /** The finish shown (page time): it moves only when the estimate is really off it, so the hour
   * doesn't flicker and the time left counts down. */
  private finish: number | null = null;

  /** Since the import began, ms. */
  private elapsed(now: number): number {
    return this.last ? this.last.elapsed + (now - this.at) : 0;
  }

  /** What is done of the file being read in one go: as far as the speed says, never all of it. */
  private within(now: number): number {
    const file = this.last?.file ?? 0;
    return Math.min(file * 0.95, this.rate * (now - this.at));
  }

  private look(now: number, done: number) {
    const dt = now - this.lookedAt;
    if (dt <= 0) return;
    if (done > this.counted) this.movedAt = now;
    if (dt < GAP * 1000) {
      const over = Math.max(dt, Math.min(SPEED_OVER * 1000, this.elapsed(now)));
      this.rate = Math.max(0, this.rate + ((done - this.counted) / dt - this.rate) * (dt / over));
    } else this.movedAt = now;
    this.lookedAt = now;
    this.counted = done;
  }

  /** The import moved (an event came). */
  feed(now: number, f: Feed) {
    if (this.last === null) {
      // The first look: the average since the import began, or since the clear did when its copy
      // was never seen (`done` is then only what is cleared).
      this.last = f;
      this.at = this.lookedAt = this.movedAt = now;
      this.counted = f.done;
      const over = f.elapsed - (f.copied ?? 0);
      this.rate = over > 0 ? f.done / over : 0;
    } else {
      // The same file of the clear again: it goes on where it was.
      this.last = f;
      this.at = now;
      this.look(now, f.done);
    }
    this.settle(now);
  }

  /** A second went by, with or without an event. */
  tick(now: number) {
    if (!this.last) return;
    this.look(now, this.last.done + this.within(now));
    this.settle(now);
  }

  /** The bytes left over the speed, ms; null while no estimate holds. */
  private estimate(now: number): number | null {
    if (!this.last || this.elapsed(now) < READY_AFTER * 1000 || this.rate <= 0) return null;
    if (now - this.movedAt > STALLED_AFTER * 1000) return null;
    return Math.max(0, this.last.left - this.within(now)) / this.rate;
  }

  private settle(now: number) {
    const left = this.estimate(now);
    if (left === null) this.finish = null;
    else {
      const to = now + left;
      const off = Math.max(20_000, left * 0.05);
      if (this.finish === null || this.finish < now || Math.abs(to - this.finish) > off) this.finish = to;
    }
  }

  /** The finish shown, and the speed in bytes per ms: what the cards after this one need. */
  get ends(): { at: number; rate: number } | null {
    return this.finish === null ? null : { at: this.finish, rate: this.rate };
  }

  times(now: number): ImportTime {
    const ran = this.elapsed(now);
    const passed = minutes(ran);
    if (this.finish === null)
      return { passed, left: null, start: null, finish: null, pct: 0, say: `${spoken(passed)} elapsed, working out the time left` };
    const left = Math.max(0, this.finish - now);
    const words = { passed, left: minutes(left), finish: hour(this.finish) };
    return {
      ...words,
      start: null,
      pct: Math.min(100, (ran / Math.max(1, ran + left)) * 100),
      say: `${spoken(passed)} elapsed, ${spoken(words.left)} left, done about ${words.finish}`,
    };
  }
}

/** When each waiting card starts and ends, in their order: after the running card's finish, each
 * taking its bytes (to copy and to clear) at the running card's speed. Nulls without an estimate. */
export function waits(ends: { at: number; rate: number } | null, bytes: number[]): { time: ImportTime; finish: number | null }[] {
  let at = ends?.at ?? null;
  return bytes.map((b) => {
    if (at === null || !ends || ends.rate <= 0)
      return { finish: null, time: { passed: null, left: null, start: null, finish: null, pct: 0, say: "Waits for the card before it" } };
    const took = b / ends.rate;
    const start = hour(at);
    at += took;
    const finish = hour(at);
    return { finish: at, time: { passed: null, left: minutes(took), start, finish, pct: 0, say: `Starts about ${start}, takes ${spoken(minutes(took))}, done about ${finish}` } };
  });
}
