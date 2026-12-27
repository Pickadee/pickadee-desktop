import assert from "node:assert/strict";
import {
  afterDecision,
  cycleFilter,
  filterCounts,
  starFilter,
  starsOf,
  filterStart,
  filterOfShow,
  showOfFilter,
  burstDone,
  controlTakesKey,
  eyeAt,
  eyeState,
  moveChanges,
  keepOnlyChanges,
  rejectAllChanges,
  bySharpness,
  groupPile,
  photoBursts,
  insetLeft,
  mergeAssessments,
  moveReasons,
  nextTileMode,
  pileCounts,
  isMeasuring,
  pileTile,
  rangeIds,
  sameEye,
  shownPile,
  takesTyping,
  uprightBox,
  BY_YOU,
  groupOf,
  type PileTile,
  matches,
  nextBurst,
  nextIndex,
  picks,
  suggestionLabel,
  suggestionMark,
  type Filter,
} from "../src/lib/cull.ts";

const p = (id: number, verdict: string, stars = 0, iso = 800, dxo = "auto", location = "event") =>
  ({ id, verdict, stars, iso, dxo, location }) as any;

const list = [p(1, "keep", 5), p(2, "undecided"), p(3, "reject"), p(4, "keep", 2), p(5, "undecided")];

// Filters.
const ids = (f: Filter) => list.filter((x) => matches(x, f)).map((x) => x.id);
assert.deepEqual(ids("all"), [1, 2, 3, 4, 5]);
assert.deepEqual(ids("keepers"), [1, 4]);
assert.deepEqual(ids("rejects"), [3]);
assert.deepEqual(ids("stars2"), [1, 4], "a rating and up, among the kept");
assert.deepEqual(ids("stars3"), [1]);

// The rail's stars: one picks that rating and up, the same one again goes back to Kept.
assert.equal(starFilter("all", 3), "stars3");
assert.equal(starFilter("stars3", 3), "keepers");
assert.equal(starFilter("stars3", 4), "stars4");
assert.deepEqual([starsOf("all"), starsOf("keepers"), starsOf("stars4")], [0, 0, 4]);

// Navigation skips photos the filter hides.
assert.equal(nextIndex(list, 0, +1, "keepers"), 3);
assert.equal(nextIndex(list, 3, +1, "keepers"), 3, "stays at the last match");
assert.equal(nextIndex(list, 3, -1, "keepers"), 0);
assert.equal(nextIndex(list, 0, +1, "all"), 1);

// The segments' counts: how many photos each filter shows.
const counts = filterCounts(list);
assert.deepEqual([counts.all, counts.keepers, counts.rejects, counts.stars3, counts.stars5], [5, 2, 1, 1, 1]);

// A filter picked on the rail starts at the event's first photo it shows; All stays put.
assert.equal(filterStart(list, 3, "all"), 3);
assert.equal(filterStart(list, 3, "keepers"), 0, "a pass starts at the first keeper, not the one on screen");
assert.equal(filterStart(list, 0, "rejects"), 2);
assert.equal(filterStart([p(1, "keep")], 0, "rejects"), -1, "none shown");

// F and Shift+F go round the segments: All, Kept, Rejected; a rating counts as Kept.
assert.equal(cycleFilter("all", 1), "keepers");
assert.equal(cycleFilter("all", -1), "rejects");
assert.equal(cycleFilter("rejects", 1), "all");
assert.equal(cycleFilter("stars4", 1), "rejects");

// After a decision: the next photo the filter shows.
assert.equal(afterDecision(list, 0, "all"), 1);
assert.equal(afterDecision(list, 4, "all"), null, "the last photo");
assert.equal(afterDecision(list, 3, "keepers"), null, "a review pass ends at its last photo");
assert.equal(afterDecision(list, 0, "keepers"), 3);

// Bursts: the next one with a photo the filter shows, and that photo.
const bursts = [[p(1, "keep", 5)], [p(2, "keep"), p(3, "keep")], [p(4, "keep"), p(5, "undecided")]];
assert.deepEqual(nextBurst(bursts, 0, +1, "all"), [1, 0]);
assert.deepEqual(nextBurst([[p(1, "keep")], [p(2, "undecided")], [p(3, "reject")]], 0, +1, "rejects"), [2, 0], "skips a burst with no reject");
assert.equal(nextBurst(bursts, 2, +1, "all"), null);
assert.deepEqual(nextBurst(bursts, 2, -1, "stars5"), [0, 0]);

// The suggestion box's label and the filmstrip's mark (Cull.dc.html).
const labels = [["soft-eye", "Soft eye"], ["cut-off", "Cut off"], ["no-subject", "No subject"]] as const;
const sug = (verdict: "keep" | "reject" | "unsure", reasons: string[], stars = 0) => ({ verdict, reasons, stars, why: [] });
assert.equal(suggestionLabel(sug("keep", [], 4), labels), "Keep ★★★★");
assert.equal(suggestionLabel(sug("keep", []), labels), "Keep", "no stars unless Stars by sharpness is on");
assert.equal(suggestionLabel(sug("reject", ["soft-eye", "cut-off"]), labels), "Reject · Soft eye, Cut off");
assert.equal(suggestionLabel(sug("unsure", ["no-subject"]), labels), "Unsure · No subject");
assert.equal(suggestionLabel(sug("reject", ["eye-hidden"]), labels), "Reject · eye-hidden", "an unknown reason shows its key");
assert.equal(suggestionMark(sug("keep", [], 3)), "★★★");
assert.equal(suggestionMark(sug("reject", ["soft-eye"])), "Reject?");
assert.equal(suggestionMark(sug("unsure", ["cut-off"])), "?");
assert.equal(suggestionMark(null), "");

// ----- Two piles ---------------------------------------------------------------------------------
const t = (id: number, pile: "keep" | "reject", reasons: string[], rank: number | null): PileTile =>
  ({ id, pile, reasons, rank, verdict: "undecided" }) as PileTile;
const burst = [t(1, "reject", ["not-picked"], 4), t(2, "keep", [], 1), t(3, "reject", ["not-picked"], 2), t(4, "reject", ["soft-eye"], 3), t(5, "reject", ["not-picked"], 5)];
// File names that run against the ids (and 9 before 10: the numbers count, not the letters).
const FILES: Record<number, string> = { 1: "DSC00012.ARW", 2: "DSC00011.ARW", 3: "DSC00010.ARW", 4: "DSC00013.ARW", 5: "DSC9.ARW", 6: "dsc00008.arw" };
const file = (x: PileTile) => FILES[x.id] ?? `DSC${String(x.id).padStart(5, "0")}.ARW`;
const piles = groupPile(burst, ["soft", "missed-focus", "soft-eye", "not-picked"], file);
assert.deepEqual(piles.keep.map((x) => x.id), [2]);
assert.deepEqual(piles.groups.map((g) => [g.reason, g.tiles.map((x) => x.id)]), [
  ["not-picked", [5, 3, 1]], // by file name, whatever the rank
  ["soft-eye", [4]],
]);
// Keep is by file name too.
const kept = groupPile([t(1, "keep", [], 2), t(2, "keep", [], 1), t(6, "keep", [], 3)], [], file);
assert.deepEqual(kept.keep.map((x) => x.id), [6, 2, 1]);
// A frame decided by hand sits in its decided pile.
const decided = groupPile([{ ...t(1, "reject", ["not-picked"], 4), verdict: "keep" }], ["not-picked"], file);
assert.deepEqual(decided.keep.map((x) => x.id), [1]);
assert.equal(shownPile(t(1, "keep", [], 1)), "keep");
assert.equal(shownPile({ ...t(1, "keep", [], 1), verdict: "reject" }), "reject");
assert.equal(shownPile({ ...t(1, "reject", [], 1), verdict: "keep" }), "keep");
// A reject with no reason is grouped under "none", last; an unknown reason comes after the known ones.
const odd = groupPile([t(1, "reject", [], null), t(2, "reject", ["weird"], null), t(3, "reject", ["soft"], null), t(4, "reject", ["not-picked"], 1)], ["soft", "missed-focus"], file);
assert.deepEqual(odd.groups.map((g) => g.reason), ["not-picked", "soft", "weird", "none"]);
// X: the engine's reasons, else not-picked in a burst, else none.
assert.deepEqual(moveReasons(["soft-eye"], true), ["soft-eye"]);
assert.deepEqual(moveReasons([], true), ["not-picked"]);
assert.deepEqual(moveReasons([], false), []);
assert.equal(nextTileMode("frame"), "eye");
assert.equal(nextTileMode("eye"), "subject");
assert.equal(nextTileMode("subject"), "frame");
assert.deepEqual(rangeIds([3, 1, 5, 4], 1, 4), [1, 5, 4]);
assert.deepEqual(rangeIds([3, 1, 5, 4], 4, 1), [1, 5, 4]);
assert.deepEqual(rangeIds([3, 1, 5, 4], 9, 5), [5]); // the anchor isn't shown
// The eye a tile centres on: the mark, else the measured eye, else none.
assert.deepEqual(eyeAt({ eye: [0.1, 0.2] }, { eye: [0.5, 0.5] }), [0.1, 0.2]);
assert.deepEqual(eyeAt({ eye: null }, { eye: [0.5, 0.5] }), [0.5, 0.5]);
assert.equal(eyeAt({ eye: null }, { eye: null }), null);
assert.equal(eyeAt({ eye: null }, null), null);

// A frame as a tile: the engine's pile while undecided, its own once decided; unmeasured ones in Keep.
const engine = (pile: "keep" | "reject", reasons: string[], rank: number | null) =>
  ({ status: "done" as const, assessment: { suggestion: { reasons }, pile, rank } });
const ph = (id: number, verdict: string, reasons: string[] = []) => ({ id, verdict, reasons });
assert.deepEqual(pileTile(ph(1, "undecided"), engine("reject", ["not-picked"], 2)), {
  id: 1, verdict: "undecided", pile: "reject", reasons: ["not-picked"], rank: 2,
});
const handKept = pileTile(ph(2, "keep"), engine("reject", ["not-picked"], 3));
assert.deepEqual([shownPile(handKept), handKept.reasons, handKept.byHand], ["keep", [], true]);
const handRejected = pileTile(ph(3, "reject", ["soft"]), engine("keep", [], 1));
assert.deepEqual([shownPile(handRejected), handRejected.reasons, handRejected.byHand], ["reject", ["soft"], true]);
// Decided into the engine's own pile (Enter, or K on the pick): no hand mark.
assert.equal(pileTile(ph(5, "keep"), engine("keep", [], 1)).byHand, undefined);
assert.equal(pileTile(ph(6, "reject", ["not-picked"]), engine("reject", ["not-picked"], 2)).byHand, undefined);
assert.equal(pileTile(ph(7, "keep"), undefined).byHand, undefined, "no engine pile to move out of");
// X on the pick: "Rejected by you", last, whatever reasons the catalog has; reasons are untouched.
const xPick = pileTile(ph(8, "reject", ["not-picked"]), engine("keep", [], 1));
assert.deepEqual([groupOf(xPick), xPick.reasons], [BY_YOU, ["not-picked"]]);
const mixed = groupPile(
  [xPick, pileTile(ph(9, "undecided"), engine("reject", ["not-picked"], 3)), pileTile(ph(10, "reject"), engine("reject", ["soft"], 4))],
  ["soft", "not-picked"],
  file,
);
assert.deepEqual(mixed.groups.map((g) => [g.reason, g.tiles.map((x) => x.id)]), [["not-picked", [9]], ["none", [10]], [BY_YOU, [8]]]);
for (const waiting of [undefined, { status: "waiting" as const, assessment: null }, { status: "failed" as const, assessment: null }])
  assert.equal(shownPile(pileTile(ph(4, "undecided"), waiting)), "keep", "not measured: never in Reject");
const counted = new Map([[1, engine("keep", [], 1)], [2, engine("reject", ["not-picked"], 2)], [3, engine("reject", ["soft-eye"], 3)]]);
// Frame 4 has no result yet: it is measuring, in neither pile.
assert.deepEqual(pileCounts([ph(1, "undecided"), ph(2, "undecided"), ph(3, "keep"), ph(4, "undecided")], counted), {
  keep: 2,
  reject: 1,
  measuring: 1,
  done: false,
});
assert.deepEqual(pileCounts([ph(1, "keep"), ph(2, "reject")], counted), { keep: 1, reject: 1, measuring: 0, done: true });
assert.equal(isMeasuring("undecided", undefined), true, "no result yet");
assert.equal(isMeasuring("undecided", { status: "waiting", assessment: null }), true);
assert.equal(isMeasuring("undecided", { status: "failed", assessment: null }), false, "couldn't be measured: stays in Keep");
assert.equal(isMeasuring("keep", undefined), false, "decided by the user: in its pile");

// The bursts rail's tick (spec §2.6): every frame decided, or Enter decided all but frames the
// engine couldn't measure (they stay undecided). Read from the catalog, so a reload keeps it.
{
  const st = (status: "done" | "failed" | "waiting") => ({ status });
  const a = new Map([[1, st("done")], [2, st("failed")], [3, st("waiting")], [4, st("failed")]]);
  assert.equal(burstDone([ph(1, "keep"), ph(2, "reject")], a), true, "all decided");
  assert.equal(burstDone([ph(1, "keep"), ph(2, "undecided")], a), true, "Enter left the unmeasured one undecided");
  assert.equal(burstDone([ph(1, "reject"), ph(2, "undecided"), ph(4, "undecided")], a), true, "two unmeasured ones");
  assert.equal(burstDone([ph(1, "undecided"), ph(2, "keep")], a), false, "a measured frame still undecided");
  assert.equal(burstDone([ph(3, "undecided"), ph(1, "keep")], a), false, "a frame still waiting for the engine");
  assert.equal(burstDone([ph(2, "undecided"), ph(4, "undecided")], a), false, "nothing decided yet: Enter wasn't pressed");
  assert.equal(burstDone([ph(2, "undecided")], a), false, "an unmeasured single left alone");
  assert.equal(burstDone([ph(9, "undecided"), ph(1, "keep")], a), false, "no result at all is not a failure");
  assert.equal(pileCounts([ph(1, "keep"), ph(2, "undecided")], new Map([[2, { status: "failed" as const, assessment: null }]])).done, true);
}

// K and X (and the inspector's Keep and Reject): X's reasons, and a frame already in that pile left alone.
{
  const tiles = [
    { id: 1, verdict: "undecided" as const },
    { id: 2, verdict: "reject" as const },
    { id: 3, verdict: "keep" as const },
    { id: 4, verdict: "undecided" as const },
  ];
  const engineSays = (id: number) => (id === 4 ? ["soft-eye"] : []);
  assert.deepEqual(moveChanges([1], "reject", tiles, engineSays), [[1, { kind: "reasons", reasons: ["not-picked"] }]], "no engine reasons in a burst: not-picked, never no reason");
  assert.deepEqual(moveChanges([4], "reject", tiles, engineSays), [[4, { kind: "reasons", reasons: ["soft-eye"] }]], "the engine's reasons");
  assert.deepEqual(moveChanges([2], "reject", tiles, engineSays), [], "already rejected: its reasons (picked in the inspector) stay");
  assert.deepEqual(moveChanges([3], "keep", tiles, engineSays), [], "already kept: its stars stay");
  assert.deepEqual(
    moveChanges([1, 2, 3, 4], "reject", tiles, engineSays),
    [[1, { kind: "reasons", reasons: ["not-picked"] }], [3, { kind: "reasons", reasons: ["not-picked"] }], [4, { kind: "reasons", reasons: ["soft-eye"] }]],
    "a selection: only the frames not rejected yet",
  );
  assert.deepEqual(moveChanges([1, 2, 3], "keep", tiles, engineSays), [[1, { kind: "verdict", verdict: "keep" }], [2, { kind: "verdict", verdict: "keep" }]]);
  const single = [{ id: 7, verdict: "undecided" as const }];
  assert.deepEqual(moveChanges([7], "reject", single, () => []), [[7, { kind: "verdict", verdict: "reject" }]], "a single: no reason");
  assert.deepEqual(moveChanges([7], "reject", single, () => ["cut-off"]), [[7, { kind: "reasons", reasons: ["cut-off"] }]]);
  assert.deepEqual(moveChanges([], "reject", tiles, engineSays), [], "nothing on screen: nothing sent");
  // A whole selection is one list, sent as one action (one Ctrl+Z), in the order selected.
  const moved = moveChanges([4, 1, 3], "reject", tiles, engineSays);
  assert.deepEqual(moved.map(([id]) => id), [4, 1, 3]);

  // Shift+K: keep this one, reject the rest (a keeper before is rejected too; a reject keeps its reasons).
  assert.deepEqual(
    keepOnlyChanges(1, tiles, engineSays),
    [
      [1, { kind: "verdict", verdict: "keep" }],
      [3, { kind: "reasons", reasons: ["not-picked"] }],
      [4, { kind: "reasons", reasons: ["soft-eye"] }],
    ],
  );
  assert.deepEqual(
    keepOnlyChanges(3, tiles, engineSays),
    [
      [1, { kind: "reasons", reasons: ["not-picked"] }],
      [4, { kind: "reasons", reasons: ["soft-eye"] }],
    ],
    "already kept: its stars stay",
  );
  assert.deepEqual(keepOnlyChanges(9, tiles, engineSays), [], "not in the burst: nothing sent");
}

// The inset goes in the corner away from the animal, in the upright picture.
const right: [number, number, number, number] = [0.5, 0.2, 0.9, 0.6];
assert.equal(insetLeft(right, 1), true);
assert.equal(insetLeft(right, 3), false, "turned 180°, the animal is on the left");
assert.equal(insetLeft([0.1, 0.0, 0.4, 0.3], 6), true, "high in the stored image is right once turned 90° clockwise");
assert.equal(insetLeft([0.1, 0.0, 0.4, 0.3], 8), false);
assert.equal(insetLeft(null, 1), false);
assert.deepEqual(uprightBox([0.25, 0.5, 0.75, 1], 6), [0, 0.25, 0.5, 0.75]);
assert.deepEqual(uprightBox([0.25, 0.5, 0.75, 1], 8), [0.5, 0.25, 1, 0.75]);
assert.deepEqual(uprightBox([0.25, 0.5, 0.75, 1], 3), [0.25, 0, 0.75, 0.5]);

// The screen's keys leave typing alone, but not a checkbox or a button.
assert.equal(takesTyping({ tagName: "INPUT", type: "text" }), true);
assert.equal(takesTyping({ tagName: "INPUT", type: "search" }), true);
assert.equal(takesTyping({ tagName: "INPUT", type: "number" }), true);
assert.equal(takesTyping({ tagName: "INPUT" }), true, "an input without a type is a text field");
assert.equal(takesTyping({ tagName: "TEXTAREA" }), true);
assert.equal(takesTyping({ tagName: "SELECT" }), true);
assert.equal(takesTyping({ tagName: "DIV", isContentEditable: true }), true);
assert.equal(takesTyping({ tagName: "INPUT", type: "checkbox" }), false);
assert.equal(takesTyping({ tagName: "BUTTON" }), false);
assert.equal(takesTyping(null), false);

// Enter and Space go to a button, link or control reached with the keyboard (Tab), outside the
// tiles; after a mouse click, on a tile, or on the page itself, they are the screen's.
{
  const f = (tagName: string, byKeyboard: boolean, inTile = false, type?: string) => ({ tagName, type, byKeyboard, inTile });
  assert.equal(controlTakesKey(f("BUTTON", true), "Enter"), true, "Tab to Cull done, then Enter");
  assert.equal(controlTakesKey(f("BUTTON", true), " "), true);
  assert.equal(controlTakesKey(f("A", true), "Enter"), true);
  assert.equal(controlTakesKey(f("BUTTON", false), "Enter"), false, "clicked with the mouse: Enter decides the burst");
  assert.equal(controlTakesKey(f("BUTTON", true, true), "Enter"), false, "a tile is the screen's, however it was reached");
  assert.equal(controlTakesKey(f("BUTTON", false, true), " "), false);
  assert.equal(controlTakesKey(f("BODY", true), "Enter"), false, "nothing focused");
  assert.equal(controlTakesKey(f("DIV", true), "Enter"), false);
  assert.equal(controlTakesKey(f("INPUT", true, false, "checkbox"), " "), true, "Space ticks a reason");
  assert.equal(controlTakesKey(f("INPUT", true, false, "checkbox"), "Enter"), false, "Enter does nothing on a tick: still the burst's");
  assert.equal(controlTakesKey(f("INPUT", true, false, "range"), "Enter"), true);
  assert.equal(controlTakesKey(f("SELECT", true), "Enter"), true);
  assert.equal(controlTakesKey(null, "Enter"), false);
}

// An eye that didn't change (both none, or the same point within float noise) saves nothing.
assert.equal(sameEye(null, null), true);
assert.equal(sameEye([0.62, 0.36], [0.62, 0.36]), true);
assert.equal(sameEye([0.62, 0.36], [(0.62 * 3000) / 3000 + 1e-12, 0.36]), true, "a round trip through pixels");
assert.equal(sameEye([0.62, 0.36], null), false);
assert.equal(sameEye(null, [0.62, 0.36]), false);
assert.equal(sameEye([0.62, 0.36], [0.6213, 0.36]), false, "4 pixels of 3000");
assert.equal(eyeState([0.62, 0.36], [0.62, 0.36], false), "sharp");
assert.equal(eyeState([0.62, 0.36], [0.62, 0.36], true), "soft", "a moved eye, once measured there");
assert.equal(eyeState([0.7, 0.36], [0.62, 0.36], true), null, "moved: the result is still the old place's");
assert.equal(eyeState([0.7, 0.36], null, null), null, "marked, never measured");

// Re-measuring keeps the previous result: a tile doesn't jump to Keep while its eye is measured again.
{
  type A = { photo: number; status: string; assessment: { pile: string } | null; remeasuring?: boolean; held?: boolean };
  const done = (photo: number, pile: string): A => ({ photo, status: "done", assessment: { pile } });
  const waiting = (photo: number): A => ({ photo, status: "waiting", assessment: null });
  const prev = new Map<number, A>([
    [1, done(1, "reject")],
    [2, { photo: 2, status: "failed", assessment: null }],
    [4, done(4, "keep")],
  ]);
  const m = mergeAssessments(prev, [waiting(1), waiting(2), waiting(3), done(4, "reject")]);
  assert.deepEqual(m.get(1), { ...done(1, "reject"), remeasuring: true }, "the earlier result, flagged");
  assert.deepEqual(m.get(2), waiting(2), "a failed one had nothing to keep");
  assert.deepEqual(m.get(3), waiting(3), "never measured: waiting, as it comes");
  assert.deepEqual(m.get(4), done(4, "reject"), "a new result replaces the old");
  // Still waiting on the next read: still the earlier result; once measured, the new one, unflagged.
  const again = mergeAssessments(m, [waiting(1)]);
  assert.deepEqual(again.get(1), { ...done(1, "reject"), remeasuring: true });
  assert.equal(again.size, 1, "photos no longer listed are dropped");
  assert.deepEqual(mergeAssessments(again, [done(1, "keep")]).get(1), done(1, "keep"));
  // A re-measure that fails replaces the old result, unflagged: the tile says it wasn't measured.
  const failed: A = { photo: 1, status: "failed", assessment: null };
  assert.deepEqual(mergeAssessments(again, [failed]).get(1), failed);

  // The whole burst holds while one of its frames is measured again: the engine ranks the others
  // without it meanwhile (another frame would become the pick and jump to Keep for a moment).
  const bursts = photoBursts([[10, 11, 12], [20]]);
  const before = new Map<number, A>([
    [10, done(10, "reject")],
    [11, done(11, "keep")],
    [12, done(12, "reject")],
    [20, done(20, "keep")],
  ]);
  const during = mergeAssessments(before, [done(10, "reject"), waiting(11), done(12, "keep"), done(20, "reject")], bursts);
  assert.deepEqual(during.get(11), { ...done(11, "keep"), remeasuring: true });
  assert.deepEqual(during.get(12), { ...done(12, "reject"), held: true }, "the would-be pick stays where it was");
  assert.deepEqual(during.get(10), { ...done(10, "reject"), held: true });
  assert.deepEqual(during.get(20), done(20, "reject"), "another burst isn't held");
  // Read again while it still waits: still held; a frame with nothing before it comes as it is.
  const still = mergeAssessments(during, [done(10, "keep"), waiting(11), done(12, "keep"), waiting(13), done(20, "reject")], photoBursts([[10, 11, 12, 13], [20]]));
  assert.deepEqual(still.get(12), { ...done(12, "reject"), held: true });
  assert.deepEqual(still.get(13), waiting(13));
  // Measured: every frame takes the new result, unflagged.
  const after = mergeAssessments(still, [done(10, "keep"), done(11, "reject"), done(12, "keep"), done(13, "reject")], bursts);
  assert.deepEqual([...after.values()], [done(10, "keep"), done(11, "reject"), done(12, "keep"), done(13, "reject")]);
  // Flagged locally once the mark is saved (the result hasn't been read again yet): held the same way.
  const local = new Map(before).set(11, { ...done(11, "keep"), remeasuring: true });
  assert.deepEqual(mergeAssessments(local, [done(10, "reject"), done(11, "keep"), done(12, "keep")], bursts).get(12), done(12, "keep"), "measured already: nothing to hold");
}

console.log("cull ok");

// The picks grid (hand-off spec 2026-11-18 §5): per burst, the engine's pick if it suggests keeping
// it; each single the engine suggests keeping; undecided only; the most suggested stars, then
// the bursts' picks before the singles, then capture order.
{
  const s = (verdict: "keep" | "reject" | "unsure", stars: number) => ({ verdict, stars, reasons: [], why: [] });
  const a = (verdict: "keep" | "reject" | "unsure", stars: number, pick = false) =>
    ({ status: "done", assessment: { suggestion: s(verdict, stars), pick } }) as any;
  const ph = (id: number, verdict = "undecided") => ({ id, verdict }) as any;
  const groups = [
    [ph(1), ph(2), ph(3)], // burst: 2 is the pick
    [ph(4)], // single keep
    [ph(5), ph(6)], // burst: its pick is unsure
    [ph(7, "keep"), ph(8)], // burst: its pick already decided
    [ph(9)], // single reject
    [ph(10), ph(11)], // burst: no assessment yet
  ];
  const assess = new Map<number, any>([
    [1, a("keep", 0)], [2, a("keep", 0, true)], [3, a("reject", 0)],
    [4, a("keep", 0)],
    [5, a("unsure", 0, true)], [6, a("reject", 0)],
    [7, a("keep", 0, true)], [8, a("keep", 0)],
    [9, a("reject", 0)],
  ]);
  assert.deepEqual(picks(groups, assess), [2, 4]);
  // A single shot before two bursts: their picks still come first, in capture order without stars,
  // the one with more stars first with Stars by sharpness on.
  const early = [[ph(20)], [ph(21), ph(22)], [ph(23), ph(24)]];
  const order = (first: number, second: number) =>
    picks(early, new Map<number, any>([[20, a("keep", 0)], [21, a("reject", 0)], [22, a("keep", first, true)], [23, a("keep", second, true)], [24, a("keep", 0)]]));
  assert.deepEqual(order(0, 0), [22, 23, 20]);
  assert.deepEqual(order(3, 5), [23, 22, 20]);
}

// The title bar's marks and the photo view's filters: All, Kept and Rejected there and back, a
// rating being among the kept.
{
  for (const s of ["all", "kept", "rejected"] as const) assert.equal(showOfFilter(filterOfShow(s)), s);
  assert.equal(showOfFilter("stars3"), "kept");
  assert.equal(showOfFilter(starFilter("all", 4)), "kept", "a star picked from All shows the kept");
}

// A burst's frames sharpest eye first, unmeasured ones after in their own order.
{
  const eyes = new Map<string, number | null>([["a", 0.4], ["b", null], ["c", 1], ["d", 0.4], ["e", null]]);
  assert.deepEqual(bySharpness(["a", "b", "c", "d", "e"], (x) => eyes.get(x)!), ["c", "a", "d", "b", "e"]);
  const t = (id: number, pile: "keep" | "reject") => ({ id, verdict: "undecided" as const, pile, reasons: [], rank: null });
  const eye = new Map([[1, 0.5], [2, 1], [3, 0.8], [4, 0.2]]);
  const g = groupPile([t(1, "keep"), t(2, "keep"), t(3, "reject"), t(4, "reject")], [], (x) => `DSC${x.id}`, (x) => eye.get(x.id) ?? null);
  assert.deepEqual(g.keep.map((x) => x.id), [2, 1], "Keep sharpest first");
  assert.deepEqual(g.groups.flatMap((x) => x.tiles).map((x) => x.id), [3, 4], "Reject sharpest first");
}
// Shift+X rejects every frame of the burst, a reject already decided left as it is.
{
  const tiles = [
    { id: 1, verdict: "keep" as const },
    { id: 2, verdict: "undecided" as const },
    { id: 3, verdict: "reject" as const },
  ];
  const changes = rejectAllChanges(tiles, (id) => (id === 2 ? ["soft"] : []));
  assert.deepEqual(changes, [
    [1, { kind: "reasons", reasons: ["not-picked"] }],
    [2, { kind: "reasons", reasons: ["soft"] }],
  ]);
}

// A hidden unreadable file is under no filter, so the arrows skip it and counts leave it out.
{
  const list = [
    { verdict: "keep", stars: 1 },
    { verdict: "undecided", stars: 0, gone: true },
    { verdict: "reject", stars: 0 },
  ] as Parameters<typeof matches>[0][];
  assert.equal(nextIndex(list, 0, 1, "all"), 2);
  assert.equal(filterCounts(list).all, 2);
}
