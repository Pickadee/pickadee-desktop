// The import's times: node --experimental-strip-types ui/tests/eta.test.ts
import assert from "node:assert/strict";
import test from "node:test";
import { Eta, hour, minutes, waits, wordsOf, type Feed } from "../src/lib/eta.ts";

const MB = 1e6;
const at = (h: number, m: number, s = 0) => new Date(2026, 11, 14, h, m, s).getTime();

/** An import run second by second: `mbs(t)` is its speed at second t. It copies `copy` bytes, then
 * clears `clear` (as the app tells it: bytes 4 times a second, the clear file by file). */
class Run {
  eta = new Eta();
  t = 0;
  copied = 0;
  cleared = 0;
  copiedAt: number | null = null;
  private from: number;
  private copy: number;
  private clear: number;
  private mbs: (t: number) => number;
  private file: number;
  constructor(from: number, copy: number, clear: number, mbs: (t: number) => number, file = 40 * MB) {
    [this.from, this.copy, this.clear, this.mbs, this.file] = [from, copy, clear, mbs, file];
  }
  get now() {
    return this.from + this.t * 1000;
  }
  get over() {
    return this.copied >= this.copy && this.cleared >= this.clear;
  }
  go(seconds: number, each?: () => void) {
    for (let i = 0; i < seconds * 4 && !this.over; i++) {
      const step = this.mbs(this.t) * MB * 0.25;
      this.t += 0.25;
      const before = this.cleared;
      if (this.copied < this.copy) this.copied = Math.min(this.copy, this.copied + step);
      else {
        this.copiedAt ??= this.t * 1000;
        this.cleared = Math.min(this.clear, this.cleared + step);
      }
      const clearing = this.copied >= this.copy;
      const files = Math.floor(this.cleared / this.file) * this.file;
      const f: Feed = {
        elapsed: this.t * 1000,
        done: this.copied + (clearing ? files : 0),
        left: this.copy - this.copied + this.clear - (clearing ? files : 0),
        copied: this.copiedAt,
        file: clearing ? this.file : 0,
      };
      // Nothing moves, or a file of the clear is still being read: no event comes.
      const told = step > 0 && (!clearing || before === 0 || Math.floor(before / this.file) !== Math.floor(this.cleared / this.file));
      if (told) this.eta.feed(this.now, f);
      if (this.t % 1 === 0) {
        this.eta.tick(this.now);
        each?.();
      }
    }
  }
  /** The finish shown, off the true one by this many seconds. */
  off(end: number) {
    return this.eta.ends === null ? NaN : Math.abs(this.eta.ends.at - (this.from + end * 1000)) / 1000;
  }
}

test("times read as words", () => {
  assert.equal(minutes(20_000), "<1 min");
  assert.equal(minutes(17 * 60_000), "17 min");
  assert.equal(minutes(59.6 * 60_000), "1 h");
  assert.equal(minutes(112 * 60_000), "1 h 52 min");
  assert.equal(hour(at(15, 3)), "15:03");
  assert.equal(hour(at(0, 7)), "00:07");
});

test("the first seconds have the time elapsed, and no time left yet", () => {
  const r = new Run(at(14, 41), 58_600 * MB, 0, () => 86);
  assert.equal(r.eta.times(r.now).left, null, "before anything came");
  r.go(8);
  const t = r.eta.times(r.now);
  assert.deepEqual([t.passed, t.left, t.finish, t.pct], ["<1 min", null, null, 0]);
  assert.equal(t.say, "less than a minute elapsed, working out the time left");
  assert.deepEqual(wordsOf(t), { head: "Working out the time left…", begin: "<1 min elapsed", end: "", sure: false });
  assert.deepEqual(wordsOf(null), { head: "Working out the time left…", begin: "", end: "", sure: false });
  r.go(4);
  assert.equal(r.eta.times(r.now).left, "11 min");
});

test("a steady copy: the hour holds still and the time left counts down to it", () => {
  // 60 GB at 100 MB/s: 10 minutes, from 14:41.
  const r = new Run(at(14, 41), 60_000 * MB, 0, () => 100);
  const hours = new Set<string>();
  r.go(600, () => {
    const t = r.eta.times(r.now);
    if (t.finish) hours.add(t.finish);
  });
  assert.deepEqual([...hours], ["14:51"]);
  const half = new Run(at(14, 41), 60_000 * MB, 0, () => 100);
  half.go(300);
  const t = half.eta.times(half.now);
  assert.deepEqual([t.passed, t.left, t.finish], ["5 min", "5 min", "14:51"]);
  assert.ok(Math.abs(t.pct - 50) < 1, `${t.pct}`);
  assert.equal(t.say, "5 min elapsed, 5 min left, done about 14:51");
  assert.deepEqual(wordsOf(t), { head: "5 min left", begin: "5 min elapsed", end: "Done at 14:51", sure: true });
});

test("a speed that changes with each file doesn't move the hour", () => {
  const r = new Run(at(14, 41), 60_000 * MB, 0, (t) => (Math.floor(t) % 2 ? 60 : 140));
  let moves = 0;
  let last: number | null = null;
  r.go(500, () => {
    const now = r.eta.ends?.at ?? null;
    if (last !== null && now !== last) moves++;
    last = now;
  });
  assert.ok(moves <= 3, `moved ${moves} times`);
  assert.ok(r.off(600) < 25, `${r.off(600)} s off`);
});

test("a short stall moves the finish little more than the stall itself", () => {
  // 10 s without a byte, 5 minutes into a 20-minute copy.
  const r = new Run(at(14, 0), 120_000 * MB, 0, (t) => (t >= 300 && t < 310 ? 0 : 100));
  r.go(310);
  assert.ok(r.off(1210) < 75, `${r.off(1210)} s off`);
  r.go(120);
  assert.ok(r.off(1210) < 60, `${r.off(1210)} s off`);
});

test("a stall that lasts has no time left, and it comes back with the copy", () => {
  const r = new Run(at(14, 0), 120_000 * MB, 0, (t) => (t >= 300 && t < 400 ? 0 : 100));
  r.go(390);
  assert.equal(r.eta.times(r.now).left, null);
  assert.deepEqual(wordsOf(r.eta.times(r.now)), { head: "Working out the time left…", begin: "7 min elapsed", end: "", sure: false });
  r.go(400);
  assert.notEqual(r.eta.times(r.now).left, null);
  assert.ok(r.off(1300) < 70, `${r.off(1300)} s off`);
});

test("a card that slows down for good shows it within minutes", () => {
  const r = new Run(at(14, 0), 120_000 * MB, 0, (t) => (t < 300 ? 100 : 50));
  r.go(300 + 400);
  // 30 GB in 300 s, then 90 GB at 50 MB/s: 2,100 s.
  assert.ok(r.off(2100) < 200, `${r.off(2100)} s off`);
  r.go(400);
  assert.ok(r.off(2100) < 60, `${r.off(2100)} s off`);
});

test("the clear is in the finish from the start", () => {
  // 11 min 21 s to copy and as long to clear: the board's card.
  const r = new Run(at(14, 41), 58_600 * MB, 58_600 * MB, () => 86);
  const whole = (2 * 58_600) / 86;
  r.go(300);
  let t = r.eta.times(r.now);
  assert.ok(r.off(whole) < 30, `${r.off(whole)} s off`);
  assert.deepEqual([t.passed, t.left, t.finish], ["5 min", "18 min", "15:03"]);
  // While it clears, file by file, the hour holds.
  r.go(600);
  t = r.eta.times(r.now);
  assert.ok(r.off(whole) < 30, `${r.off(whole)} s off`);
  assert.ok(t.pct > 60 && t.pct < 70, `${t.pct}`);
});

test("photos then big clips: a clip cleared in one go doesn't stall the estimate", () => {
  // Files of 6 GB in the clear: a minute each without an event.
  const r = new Run(at(14, 0), 36_000 * MB, 36_000 * MB, () => 100, 6_000 * MB);
  r.go(360 + 200);
  assert.ok(r.off(720) < 40, `${r.off(720)} s off`);
});

test("a finish after midnight is an hour like another", () => {
  const r = new Run(at(23, 50), 120_000 * MB, 0, () => 100);
  r.go(60);
  assert.deepEqual([r.eta.times(r.now).left, r.eta.times(r.now).finish], ["19 min", "00:10"]);
});

test("a computer that slept keeps its speed", () => {
  const r = new Run(at(14, 0), 120_000 * MB, 0, () => 100);
  r.go(300);
  const before = r.eta.ends!.rate;
  const later = r.now + 3_600_000;
  r.eta.tick(later);
  assert.equal(r.eta.ends!.rate, before);
  assert.equal(r.eta.times(later).finish, hour(later + (90_000 * MB) / before));
});

test("an import already under way when the page opens starts from its average", () => {
  const eta = new Eta();
  eta.feed(at(14, 46), { elapsed: 300_000, done: 27_300 * MB, left: 90_000 * MB, copied: null });
  const t = eta.times(at(14, 46));
  assert.deepEqual([t.passed, t.left, t.finish], ["5 min", "16 min", "15:02"]);
});

test("one first heard of during its clear counts the clear's own speed", () => {
  // 682 s of copy it knows nothing of, then 14.8 GB cleared in 172 s, 43.8 GB left.
  const eta = new Eta();
  eta.feed(at(14, 55), { elapsed: 854_000, done: 14_800 * MB, left: 43_800 * MB, copied: 682_000, file: 36 * MB });
  const t = eta.times(at(14, 55));
  assert.deepEqual([t.passed, t.left, t.finish], ["14 min", "8 min", "15:03"]);
});

test("waiting cards start one after another at the running card's speed", () => {
  const [f, g] = waits({ at: at(15, 3), rate: (100 * MB) / 1000 }, [54_000 * MB, 6_000 * MB]);
  assert.deepEqual([f.time.start, f.time.finish, f.time.left, f.time.pct], ["15:03", "15:12", "9 min", 0]);
  assert.equal(f.time.say, "Starts about 15:03, takes 9 min, done about 15:12");
  assert.deepEqual(wordsOf(f.time), { head: "Starts at 15:03", begin: "Takes 9 min", end: "Done at 15:12", sure: true });
  assert.deepEqual([g.time.start, g.time.finish], ["15:12", "15:13"]);
  const [none] = waits(null, [54_000 * MB]);
  assert.deepEqual([none.time.start, none.time.finish, none.finish], [null, null, null]);
  assert.deepEqual(wordsOf(none.time), { head: "Waits for the card before it", begin: "", end: "", sure: false });
});
