import assert from "node:assert/strict";
import { test } from "node:test";
import { coordinates, sightings, threatOf } from "../src/lib/threatened.ts";

const names = { "chinese egret": "VU", "black-faced spoonbill": "EN" };
const frame = (id: number, species: string | null, verdict = "undecided") => ({ id, species, verdict, captured: null, orientation: 1 });

test("a photo or a burst is marked by its keyword, ignoring case", () => {
  assert.equal(threatOf(names, frame(1, "Chinese Egret")), "VU");
  assert.equal(threatOf(names, frame(1, "Little egret")), null);
  assert.equal(threatOf(names, frame(1, null)), null);
  assert.equal(threatOf(names, frame(1, null), frame(2, "Black-faced spoonbill")), "EN");
});

test("one sighting per burst and species, its kept frame first", () => {
  const got = sightings(names, [
    [frame(1, "Chinese egret"), frame(2, "Chinese egret", "keep"), frame(3, "Black-faced spoonbill")],
    [frame(4, "Little egret", "keep")],
    [frame(5, "Chinese egret", "reject")],
  ]);
  assert.deepEqual(got.map((s) => [s.photo, s.status]), [[2, "VU"], [3, "EN"], [5, "VU"]]);
  assert.equal(coordinates([22.49, -114.0291234]), "22.4900, -114.0291");
});
