import assert from "node:assert/strict";
import { ALL_FILTERS, KEPT_FILTERS, coverOf, defaultGridFilter, gridCounts, gridTiles, handoffOf, openingView, progressOf, sceneMap, sceneSections, showOf, singleTiles, tagsOf, type GridFilter } from "../src/lib/grid.ts";

const ph = (id: number, verdict: string, reasons: string[] = []) => ({ id, verdict, reasons }) as any;
const tile = (id: number) => ({ id, name: `${id}.ARW`, iso: 3200, dxo: "auto", stars: 0, dng: null }) as any;

// The hand-off lists: this event's waiting keepers, and the keepers in Lightroom.
const lists = {
  waitingDxo: [{ event: 7, title: "", day: "", photos: [tile(1)] }, { event: 8, title: "", day: "", photos: [tile(50)] }],
  waitingLightroom: [{ event: 7, title: "", day: "", photos: [tile(4), { ...tile(6), dng: "x-DxO.dng" }] }],
  inLightroomIds: [9],
  // 4 was sent and has no DNG; 6 was sent and has its DNG; 9 was sent and is in the editor.
  exportedIds: [4, 6, 9],
} as any;
const h = handoffOf(lists, 7);
assert.equal(h.stage.get(1), "dxo");
assert.equal(h.stage.get(50), undefined, "another event's waiting keeper");
assert.equal(h.stage.get(4), "ready");
assert.equal(h.stage.get(9), "lr");
assert.deepEqual([...h.dng], [6]);
assert.deepEqual([...h.exported], [4, 6, 9]);
assert.equal(handoffOf({ ...lists, exportedIds: undefined }, 7).exported.size, 0, "a list from before exports were kept");
assert.equal(handoffOf(null, 7).stage.size, 0);

// Tags only once done: DxO once its DNG is back, Lr once in Lightroom; nothing while waiting, and
// none for a keeper read from a sidecar.
const tags = (id: number, v = "keep") => tagsOf(id, v, h).map((t) => t.text).join(" ");
assert.equal(tags(1), "", "waiting for DxO");
assert.equal(tags(4), "", "ready for Lightroom, no DNG");
assert.equal(tags(6), "Denoised");
assert.equal(tags(9), "Edited");
assert.equal(tags(2), "", "a keeper not confirmed by hand");
assert.equal(tags(1, "reject"), "");

// How far a keeper got, in one word: every keeper is in exactly one of the four.
assert.equal(progressOf(1, h), "unexported", "waiting for the denoiser");
assert.equal(progressOf(4, h), "exported", "sent, with no DNG, not in the editor");
assert.equal(progressOf(6, h), "denoised", "its DNG wins over having been sent");
assert.equal(progressOf(9, h), "edited", "the editor wins over both");
assert.equal(progressOf(2, h), "unexported", "kept from a sidecar, on no list, never sent");
assert.equal(progressOf(7, handoffOf({ ...lists, exportedIds: [7] }, 7)), "exported", "sent, on no hand-off list");

// A burst's cover: its keeper, else the pick, else its first undecided frame.
assert.equal(coverOf([ph(1, "reject"), ph(2, "undecided"), ph(3, "keep")], 2), 3);
assert.equal(coverOf([ph(1, "reject"), ph(2, "undecided"), ph(3, "undecided")], 3), 3);
assert.equal(coverOf([ph(1, "reject"), ph(2, "undecided")], null), 2);
assert.equal(coverOf([ph(1, "reject")], null), 1);

// The event: a burst with two keepers, a single keeper in Lightroom, an undecided burst, a reject single.
const groups = [
  [ph(1, "keep"), ph(2, "reject", ["not-picked"]), ph(4, "keep")],
  [ph(9, "keep")],
  [ph(10, "undecided"), ph(11, "undecided")],
  [ph(12, "reject", ["soft"])],
];
const pick = (b: number) => (b === 2 ? 11 : null);
const REASONS = ["soft", "missed-focus", "not-picked"];
const show = (f: GridFilter, open: number[] = []) =>
  gridTiles(groups, f, new Set(open), h, pick, REASONS).map((t) => `${t.id}${t.role === "member" ? "m" : ""}${t.badge ? "/" + t.badge : ""}${t.open ? "o" : ""}`);

// Kept: every keeper, the first of a burst with the stack's badge.
assert.deepEqual(show("kept"), ["1/3", "4", "9"]);
// Opened, the stack's other frames follow its keepers, on its plate.
assert.deepEqual(show("kept", [0]), ["1/3o", "4o", "2mo", "9"]);
// All bursts: one tile per burst; the undecided burst's cover is the engine's pick.
assert.deepEqual(show("all"), ["1/3", "9", "11/2", "12"]);
assert.deepEqual(show("all", [2]), ["1/3", "9", "11/2o", "10mo", "12"]);
// A single never opens.
assert.deepEqual(show("all", [1]), show("all"));
// Rejected: by reason in the given order (soft before not-picked), then capture order.
assert.deepEqual(show("rejects"), ["12", "2"]);
// Under Kept: the keepers that got that far only.
assert.deepEqual(show("unexported"), ["1/3"]);
assert.deepEqual(show("exported"), ["4/3"]);
assert.deepEqual(show("denoised"), []);
assert.deepEqual(show("edited"), ["9"]);

// A rating: the keepers with that many stars and up, in bursts and in singles.
const rated = [[{ ...ph(1, "keep"), stars: 2 }, { ...ph(2, "keep"), stars: 4 }], [{ ...ph(3, "keep"), stars: 5 }], [{ ...ph(5, "keep"), stars: 0 }]];
const at = (n: number) => gridTiles(rated, "kept", new Set(), h, () => null, REASONS, n).map((t) => t.id);
assert.deepEqual(at(0), [1, 2, 3, 5]);
assert.deepEqual(at(3), [2, 3]);
assert.deepEqual(at(5), [3]);
assert.deepEqual(singleTiles(rated, "kept", h, () => null, REASONS, 4).map((t) => t.id), [2, 3]);

// Undecided: the engine's pick of each burst left to decide (no keeper, a frame undecided).
assert.deepEqual(show("sug"), ["11/2"]);

assert.deepEqual(gridCounts(groups, h), { sug: 1, kept: 3, all: 7, rejects: 2, unexported: 1, exported: 1, denoised: 0, edited: 1 });
// The title bar's three marks, and what is under two of them.
assert.deepEqual(ALL_FILTERS.map(([, l]) => l), ["All", "Undecided"]);
assert.deepEqual(KEPT_FILTERS.map(([, l]) => l), ["All", "Unexported", "Exported", "Denoised", "Edited"]);
assert.deepEqual((["all", "sug", "kept", "unexported", "exported", "denoised", "edited", "rejects"] as GridFilter[]).map(showOf), ["all", "all", "kept", "kept", "kept", "kept", "kept", "rejected"]);

// The grid opens on Kept once there are keepers, on Undecided for a new event, else on All bursts.
assert.equal(defaultGridFilter(groups), "kept");
assert.equal(defaultGridFilter([[ph(1, "undecided")]]), "sug");
assert.equal(defaultGridFilter([[ph(1, "reject")]]), "all");
// Cull opens on the grid, unless a photo was asked for.
assert.equal(openingView(null), "grid");
assert.equal(openingView(42), "photo");

// Singles: every photo on its own under All bursts; the filter's tiles without stacks otherwise.
assert.deepEqual(singleTiles(groups, "all", h, pick, REASONS).map((t) => t.id), [1, 2, 4, 9, 10, 11, 12]);
assert.deepEqual(singleTiles(groups, "kept", h, pick, REASONS).map((t) => `${t.id}${t.badge ? "/" + t.badge : ""}`), ["1", "4", "9"]);

// Scenes: tiles by scene (each photo's scene from its burst), in the scenes' order, empty ones left out.
const sc = (key: string, bursts: number[]) => ({ key, label: key, bursts, from: "", to: "", movedIn: 0, anchor: 0 });
const scenes = [sc("kite", [20]), sc("egret", [10, 30]), sc("empty", [40])];
const map = sceneMap(scenes, new Map([[10, [1, 2, 4]], [20, [9]], [30, [10, 11]], [40, [12]]]));
assert.equal(map.get(11), "egret");
const tilesAll = gridTiles(groups, "all", new Set(), h, pick, REASONS);
assert.deepEqual(sceneSections(tilesAll, scenes, map).map((s) => [s.scene?.key, s.tiles.map((t) => t.id)]), [["kite", [9]], ["egret", [1, 11]], ["empty", [12]]]);
// Under Kept the empty scene's reject doesn't show, and neither does the scene; a photo in no scene comes last.
const kept = gridTiles(groups, "kept", new Set(), h, pick, REASONS);
const kiteOnly = sceneMap(scenes.slice(0, 1), new Map([[20, [9]]]));
assert.deepEqual(sceneSections(kept, scenes.slice(0, 1), kiteOnly).map((s) => [s.scene?.key ?? null, s.tiles.map((t) => t.id)]), [["kite", [9]], [null, [1, 4]]]);

console.log("grid: ok");
