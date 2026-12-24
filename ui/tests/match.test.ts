import assert from "node:assert/strict";
import { animalQuery, fileLine, flatItems, matchEvents, matchPacks, photoLine, sightingsByEvent, step } from "../src/lib/match.ts";

const ev = (id: number, name: string, firstDay: string, lastDay = firstDay) => ({
  id,
  name,
  folder: `\\\\nas\\events\\${firstDay.slice(0, 7)}_${name}`,
  firstDay,
  lastDay,
  region: { codes: [] },
});
const events = [
  ev(1, "Cormorants Kasai", "2026-10-12"),
  ev(2, "Pyrénées vultures", "2026-06-01", "2026-06-03"),
  ev(3, "Mangrove egrets", "2026-05-23"),
  ev(4, "", "2026-01-02"),
];

// Events: every word, case and accents folded, in the name, folder or dates.
assert.deepEqual(matchEvents(events, "pyrenees", 4).map((e) => e.id), [2]);
assert.deepEqual(matchEvents(events, "KASAI cormorants", 4).map((e) => e.id), [1], "every word, any order");
assert.deepEqual(matchEvents(events, "kasai egrets", 4), [], "every word must match");
assert.deepEqual(matchEvents(events, "12 oct", 4).map((e) => e.id), [1], "dates as written");
assert.deepEqual(matchEvents(events, "2026", 2).length, 2, "cut at the limit");
assert.deepEqual(matchEvents(events, "   ", 4), [], "nothing for blank");

// The life list query for the dropdown and the page.
assert.deepEqual(animalQuery("héron", 4), {
  scope: "world",
  show: "seen",
  group: null,
  text: "héron",
  confirmedOnly: false,
  newOnly: false,
  sort: "recent",
  offset: 0,
  limit: 4,
});

// The keyboard order: events, animals, photos, then See all (only with photos).
const items = flatItems([{ id: 7 }], [{ key: "ardea-alba" }], [{ photo: 12, event: 3 }], [{ photo: 30, event: 7 }]);
assert.deepEqual(items, [
  { kind: "event", id: 7 },
  { kind: "animal", key: "ardea-alba" },
  { kind: "photo", photo: 12, event: 3 },
  { kind: "photo", photo: 30, event: 7 },
  { kind: "all" },
]);
assert.deepEqual(
  flatItems([], [{ key: "ardea-alba" }], [{ photo: 31, event: 7 }], [{ photo: 30, event: 7 }], [{ scope: "FR", id: "herons" }]).map((i) => i.kind),
  ["animal", "pack", "photo", "photo", "all"],
  "packs between the animals and the files",
);
assert.equal(fileLine({ eventName: "Egrets", camera: "ILCE-6700", lens: null }), "Egrets · ILCE-6700");
assert.equal(photoLine({ state: "done", items: [], error: null }, "DSC04812", false, 1), null, "a file's name, found");
assert.deepEqual(flatItems([{ id: 7 }], [], [], []), [{ kind: "event", id: 7 }], "no See all without photos");

// Arrows wrap through "nothing highlighted" (-1).
assert.equal(step(-1, 1, 3), 0);
assert.equal(step(2, 1, 3), -1);
assert.equal(step(-1, -1, 3), 2);
assert.equal(step(0, -1, 3), -1);
assert.equal(step(-1, 1, 0), -1, "nothing to move through");

// The photos group's line.
const g = (state: "idle" | "busy" | "done" | "error", n = 0, error: string | null = null) => ({ state, items: Array(n).fill(0), error });
assert.equal(photoLine(g("busy"), "a fish", false), "Looking at photos…");
assert.equal(photoLine(g("busy"), "a fish", true), "Loading the search model, a few seconds…");
assert.equal(photoLine(g("busy", 3), "a fish", false), null, "the last answer's tiles stay until the next");
assert.equal(photoLine(g("done"), "a lion", false), "No photo looks like “a lion”.");
assert.equal(photoLine(g("done", 3), "a fish", false), null);
assert.equal(photoLine(g("idle"), "", false), null);
assert.equal(
  photoLine(g("error", 0, "loading the scene search model: reading siglip2-b16-384.json: The system cannot find the file specified. (os error 2)"), "x", false),
  "Photo search needs the scene model (Settings › Engine and models).",
);
assert.equal(photoLine(g("error", 0, "disk on fire"), "x", false), "Search didn't work: disk on fire");

// Sightings by event, in the order given (latest first).
const s = (photo: number, event: number, day: string) => ({ photo, event, eventName: `E${event}`, day, verdict: "keep", stars: 0, inRejects: false, byHand: false });
assert.deepEqual(
  sightingsByEvent([s(1, 9, "2026-10-12"), s(2, 9, "2026-10-12"), s(3, 4, "2026-05-23")]).map((x) => [x.event, x.name, x.photos.length]),
  [
    [9, "E9", 2],
    [4, "E4", 1],
  ],
);

console.log("match: ok");

// Packs: the start of a word of the title or a scientific family.
const packs = [
  { title: "Bee-eaters, rollers and hoopoes", families: ["Meropidae"], scope: "FR", id: "bee-eaters" },
  { title: "Kingfishers", families: ["Alcedinidae"], scope: "FR", id: "kingfishers" },
  { title: "Elephants, rhinos and hippos", families: ["Elephantidae"], scope: "world", id: "elephants" },
];
const packIds = (q: string, limit?: number) => matchPacks(packs, q, limit).map((p) => p.id);
assert.deepEqual(packIds("kingfisher"), ["kingfishers"]);
assert.deepEqual(packIds("ALCEDINIDAE"), ["kingfishers"], "a scientific family");
assert.deepEqual(packIds("bee-eaters"), ["bee-eaters"], "with its hyphen");
assert.deepEqual(packIds("rollers bee"), ["bee-eaters"], "every word, any order");
assert.deepEqual(packIds("fish"), [], "not the middle of a word");
assert.deepEqual(packIds("kingfisher with a fish"), []);
assert.deepEqual(packIds(" "), []);
assert.deepEqual(packIds("e", 1), ["bee-eaters"], "cut at the limit");
