import assert from "node:assert/strict";
import type { DexPack } from "../src/lib/api.ts";
import {
  compact,
  confusedTitle,
  dexNumber,
  fromWikipedia,
  isCountry,
  IUCN_NAMES,
  memberMarks,
  observations,
  packDone,
  packOrder,
  relatedTitle,
  share,
  whereLine,
} from "../src/lib/dex.ts";

// Observations: whole numbers under a thousand, then one decimal of k or M.
assert.equal(compact(940), "940");
assert.equal(compact(1000), "1k");
assert.equal(compact(18_446), "18.4k");
assert.equal(compact(29_368), "29.4k");
assert.equal(compact(150_000), "150k");
assert.equal(compact(1_234_567), "1.2M");
assert.equal(observations(1), "1 observation");
assert.equal(observations(61), "61 observations");
assert.equal(observations(29_368), "29.4k observations");

// Numbers padded to the list's size: 861 in France, 28,406 in the world.
assert.equal(dexNumber(42, 861), "#042");
assert.equal(dexNumber(42, 28_406), "#00042");
assert.equal(dexNumber(1203, 861), "#1203", "never cut");
assert.equal(dexNumber(null, 861), "—");

assert.equal(share(0, 861), "0%");
assert.equal(share(1, 28_406), "1.50%", "a sliver for one species");
assert.equal(share(6, 6), "100.00%");

// The species guide (plan species-guide).
// IUCN: every category the notes give has its full name, for the chip's title.
assert.equal(IUCN_NAMES.VU, "Vulnerable");
assert.equal(IUCN_NAMES.LC, "Least Concern");
assert.equal(IUCN_NAMES.EW, "Extinct in the Wild");
assert.deepEqual(Object.keys(IUCN_NAMES).sort(), ["CR", "DD", "EN", "EW", "EX", "LC", "NT", "VU"]);

// Wikipedia's description, standing in for missing notes.
assert.equal(fromWikipedia("Description"), "From Wikipedia's Description");
assert.equal(fromWikipedia("Identification"), "From Wikipedia's Identification");
assert.equal(fromWikipedia(null), "From Wikipedia");

// Headings: "here" only in a country.
assert.equal(isCountry("FR"), true);
assert.equal(isCountry("world"), false);
assert.equal(isCountry("none"), false);
assert.equal(confusedTitle(true), "Easily confused here with");
assert.equal(confusedTitle(false), "Easily confused with");
assert.equal(relatedTitle(true), "Related species here");
assert.equal(relatedTitle(false), "Related species");

// A member's marks: the tick when seen anywhere; "Not here" only in a country scope, since in the
// world `here` means some country lists it.
assert.deepEqual(memberMarks({ seen: true, here: true, this: false }, true), { seen: true, notHere: false, label: "You've seen it" });
assert.deepEqual(memberMarks({ seen: false, here: false, this: false }, true), { seen: false, notHere: true, label: "Not here" });
assert.deepEqual(memberMarks({ seen: false, here: false, this: false }, false), { seen: false, notHere: false, label: "" });
assert.equal(memberMarks({ seen: true, here: true, this: true }, true).label, "This species · You've seen it");
assert.equal(memberMarks({ seen: true, here: false, this: false }, true).label, "You've seen it · Not here");

// A group's countries in the world scope.
const c = (code: string, name: string) => ({ code, name });
assert.equal(whereLine([]), "Everywhere");
assert.equal(whereLine([c("FR", "France")]), "In France");
assert.equal(whereLine([c("FR", "France"), c("ES", "Spain")]), "In France and Spain");
assert.equal(whereLine([c("CN", "China"), c("HK", "Hong Kong"), c("TW", "Taiwan"), c("JP", "Japan")]), "In China, Hong Kong, Taiwan and Japan");
assert.equal(
  whereLine(["China", "Hong Kong", "Taiwan", "Japan", "South Korea", "Vietnam"].map((n, i) => c(String(i), n))),
  "In China, Hong Kong, Taiwan, Japan and 2 more",
);

console.log("dex ok");

// Packs: complete when every regular card is collected, whatever the rare ones.
const pack = (id: string, collected: number, regular: number, rareCollected = 0): DexPack => ({
  id, title: id, group: "birds", families: [], scope: "FR", regular, collected, rare: 5, rareCollected, gold: 0, best: [],
});
assert.equal(packDone(pack("a", 3, 3)), true, "rare cards missing don't count against it");
assert.equal(packDone(pack("a", 2, 3, 5)), false, "nor do they stand in for a regular one");
assert.equal(packDone(pack("a", 0, 0, 1)), false, "nothing regular to complete");
assert.deepEqual(
  packOrder([pack("none", 0, 4), pack("rare", 0, 4, 1), pack("half", 2, 4), pack("other", 0, 9), pack("all", 1, 1)]).map((p) => p.id),
  ["all", "half", "rare", "none", "other"],
);
