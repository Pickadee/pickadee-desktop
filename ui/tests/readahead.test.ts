import assert from "node:assert/strict";
import { test } from "node:test";
import { RAW_AHEAD, readAhead } from "../src/lib/readahead.ts";

const photo = (id: number, verdict: "keep" | "reject" | "undecided" = "undecided") => ({
  id,
  verdict,
  stars: 0,
  iso: null,
  location: null,
  dxo: "",
});

// Three bursts: 1-4, 5-6, 7-30.
const bursts = [[1, 2, 3, 4], [5, 6], Array.from({ length: 24 }, (_, i) => i + 7)].map((b) => b.map((id) => photo(id)));
const order = bursts.flat();
const at = (id: number) => order.findIndex((p) => p.id === id);

test("the next photo first, then the rest of the burst, then ten steps ahead, then the one before", () => {
  const { raws } = readAhead(order, at(2), "all", bursts[0], [], null);
  assert.deepEqual(raws, [3, 4, 1, 5, 6, 7, 8, 9, 10, 11, 12]);
});

test("a compare's pin comes right after the next photo", () => {
  const { raws } = readAhead(order, at(2), "all", bursts[0], [], 20);
  assert.deepEqual(raws.slice(0, 3), [3, 20, 4]);
});

test("the scene's other photos come last, those after the photo first", () => {
  const scene = [1, 2, 3, 4, 5, 6];
  const { raws } = readAhead(order, at(5), "all", bursts[1], scene, null);
  // Next 6, burst done, ten ahead 7..15 (6 already in), the one before 4, then the scene: 6, 1, 2, 3 left.
  assert.deepEqual(raws, [6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 4, 3, 2, 1]);
});

test("every frame of the burst, whatever the filter; the steps follow the filter", () => {
  const b = [photo(1, "keep"), photo(2, "reject"), photo(3, "keep"), photo(4, "reject")];
  const list = [...b, photo(5, "keep"), photo(6, "reject")];
  const { raws } = readAhead(list, 0, "keepers", b, [], null);
  assert.deepEqual(raws, [3, 2, 4, 5]);
});

test("never more than the cap, never the photo on screen", () => {
  const scene = order.map((p) => p.id);
  const big = Array.from({ length: 100 }, (_, i) => photo(i + 100));
  const { raws, previews } = readAhead(big, 0, "all", big, scene, null);
  assert.equal(raws.length, RAW_AHEAD);
  assert.ok(!raws.includes(100) && !previews.includes(100));
  assert.deepEqual(previews.slice(0, 10), [101, 102, 103, 104, 105, 106, 107, 108, 109, 110]);
});

test("nothing for no photo", () => {
  assert.deepEqual(readAhead(order, -1, "all", [], [], null), { raws: [], previews: [] });
});
