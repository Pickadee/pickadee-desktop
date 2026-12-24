import assert from "node:assert/strict";
import { SETTLE_MS, settledRaw } from "../src/lib/viewer/settle.ts";

const asked: string[] = [];
const waited: number[] = [];
/** The host: raw 7 is decoded in memory; any other comes from the library. */
const load = async (id: number, onlyMemory: boolean) => {
  asked.push(`${id} ${onlyMemory ? "memory" : "library"}`);
  if (id === 7) return `raw ${id}`;
  return onlyMemory ? null : `raw ${id}`;
};
const wait = async (ms: number) => {
  waited.push(ms);
};

// A raw already in memory shows at once: no wait, no library read.
assert.equal(await settledRaw(7, () => true, load, wait), "raw 7");
assert.deepEqual([asked, waited], [["7 memory"], []]);

// A photo that stays: asked of the library once it has stayed SETTLE_MS.
asked.length = 0;
assert.equal(await settledRaw(3, () => true, load, wait), "raw 3");
assert.deepEqual([asked, waited], [["3 memory", "3 library"], [SETTLE_MS]]);
assert.equal(SETTLE_MS, 120);

// A held arrow key: ten photos 30 ms apart, each gone before it settled. No library read at all.
asked.length = 0;
let onScreen = 0;
const passing = [];
for (let id = 10; id < 20; id++) {
  onScreen = id;
  // The next photo comes before this one's wait ends.
  passing.push(settledRaw(id, () => onScreen === id, load, async () => void (onScreen = id + 1)));
}
assert.deepEqual(await Promise.all(passing), Array(10).fill(null));
assert.ok(!asked.some((a) => a.endsWith("library")), asked.join(", "));

// The host stopped the read (409): nothing, and no error. Still on screen, it is asked once more
// after SETTLE_MS, and no more.
asked.length = 0;
waited.length = 0;
const stopped = async (id: number, onlyMemory: boolean) => {
  asked.push(`${id} ${onlyMemory ? "memory" : "library"}`);
  return null;
};
assert.equal(await settledRaw(4, () => true, stopped, wait), null);
assert.deepEqual([asked, waited], [["4 memory", "4 library", "4 library"], [SETTLE_MS, SETTLE_MS]]);

// Stopped, then read on the second asking: the raw shows.
asked.length = 0;
let tries = 0;
const second = async (id: number, onlyMemory: boolean) => {
  asked.push(`${id} ${onlyMemory ? "memory" : "library"}`);
  return onlyMemory || tries++ === 0 ? null : `raw ${id}`;
};
assert.equal(await settledRaw(5, () => true, second, wait), "raw 5");
assert.deepEqual(asked, ["5 memory", "5 library", "5 library"]);

// Stopped because the user did move on: not asked again.
asked.length = 0;
let shown = 6;
const movedOn = async (id: number, onlyMemory: boolean) => {
  asked.push(`${id} ${onlyMemory ? "memory" : "library"}`);
  if (!onlyMemory) shown = 7;
  return null;
};
assert.equal(await settledRaw(6, () => shown === 6, movedOn, wait), null);
assert.deepEqual(asked, ["6 memory", "6 library"]);

// Gone during the wait before the second asking: not asked again either.
asked.length = 0;
shown = 8;
assert.equal(await settledRaw(8, () => shown === 8, stopped, async () => void (asked.length === 2 && (shown = 9))), null);
assert.deepEqual(asked, ["8 memory", "8 library"]);
console.log("settle: ok");
