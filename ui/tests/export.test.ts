import assert from "node:assert/strict";
import { askText, askTitle, exportLabel, footerLabel, quickPrograms, quickTitle, rowNote, sentText, shownKeepers, switchSide, versionFor } from "../src/lib/export.ts";

const program = (name: string, uses: number, original = false) => ({ id: name.toLowerCase(), name, chosen: false, denoiser: false, original, decided: original, uses });
const list = [program("Adobe Lightroom", 5), program("DxO PureRAW 6", 3, true), program("Fast RAW Viewer", 0), program("Photos", 3), program("Photos Legacy", 0)];

// Quick actions: the two used most, most used first; a tie keeps the list's order; none unused.
assert.deepEqual(quickPrograms(list).map((p) => p.name), ["Adobe Lightroom", "DxO PureRAW 6"]);
assert.deepEqual(quickPrograms(list, 3).map((p) => p.name), ["Adobe Lightroom", "DxO PureRAW 6", "Photos"]);
assert.deepEqual(quickPrograms([program("A", 0), program("B", 0)]), [], "before the first export: none");
assert.deepEqual(quickPrograms([program("A", 0), program("B", 1)]).map((p) => p.name), ["B"]);

assert.equal(exportLabel(1), "Export to");
assert.equal(exportLabel(3), "Export 3 to");
assert.equal(footerLabel(1), "Export 1 to", "the footer always counts");
assert.equal(footerLabel(32), "Export 32 to");
assert.equal(footerLabel(0), "Export to");

// Which version a program gets: the switch once touched, else its own memory, else denoised.
assert.equal(versionFor(list[0], null), "denoised");
assert.equal(versionFor(list[1], null), "original", "remembered for the program");
assert.equal(versionFor(list[1], "denoised"), "denoised", "the switch, touched, wins");
assert.equal(versionFor(list[0], "original"), "original");
assert.equal(switchSide(null), "denoised");
assert.equal(switchSide("original"), "original");

// A row says Original only when it differs from what the switch shows, and only when it matters.
assert.equal(rowNote(list[1], null, 2), "Original");
assert.equal(rowNote(list[0], null, 2), "");
assert.equal(rowNote(list[1], "original", 2), "", "the switch shows Original already");
assert.equal(rowNote(list[1], "denoised", 2), "", "the switch, touched, wins");
assert.equal(rowNote(list[1], null, 0), "", "no denoised version among the photos: nothing to say");

assert.equal(quickTitle(list[0], 3, 2), "Export 3 to Adobe Lightroom");
assert.equal(quickTitle(list[1], 3, 2), "Export 3 to DxO PureRAW 6 (originals)");
assert.equal(quickTitle(list[1], 1, 1), "Export to DxO PureRAW 6 (original)");
assert.equal(quickTitle(list[1], 3, 0), "Export 3 to DxO PureRAW 6");

assert.equal(askTitle(2, 3), "2 of 3 photos are already denoised");
assert.equal(askTitle(3, 3), "These 3 photos are already denoised");
assert.equal(askTitle(1, 1), "This photo is already denoised");
assert.equal(askText("DxO PureRAW 6", 2), "DxO PureRAW 6 would get their denoised versions.");
assert.equal(askText("DxO PureRAW 6", 1), "DxO PureRAW 6 would get its denoised version.");

assert.equal(sentText({ sent: 3, denoised: 0, left: 0 }, "Adobe Lightroom"), "Exported 3 to Adobe Lightroom.");
assert.equal(sentText({ sent: 3, denoised: 2, left: 0 }, "Adobe Lightroom"), "Exported 3 to Adobe Lightroom: 2 denoised, 1 original.");
assert.equal(sentText({ sent: 2, denoised: 2, left: 0 }, "Adobe Lightroom"), "Exported 2 to Adobe Lightroom: denoised.");
assert.equal(sentText({ sent: 300, denoised: 0, left: 45 }, "Photos"), "Exported 300 to Photos. 45 more didn't fit: export them next.");

// With nothing selected the footer exports the keepers shown, under Kept and its filters only.
const photos = [
  { id: 1, verdict: "keep", location: "event" },
  { id: 2, verdict: "keep", location: "event" },
  { id: 3, verdict: "undecided", location: "event" },
  { id: 4, verdict: "reject", location: "rejects" },
  { id: 5, verdict: "keep", location: "rejects" },
];
const progress = (id: number) => (id === 2 ? "edited" : id === 6 ? "exported" : "unexported");
assert.deepEqual(shownKeepers(photos, "kept", progress), [1, 2]);
assert.deepEqual(shownKeepers(photos, "unexported", progress), [1]);
assert.deepEqual(shownKeepers(photos, "exported", progress), []);
assert.deepEqual(shownKeepers([...photos, { id: 6, verdict: "keep", location: "event" }], "exported", progress), [6]);
assert.deepEqual(shownKeepers(photos, "edited", progress), [2]);
assert.deepEqual(shownKeepers(photos, "denoised", progress), []);
assert.deepEqual(shownKeepers(photos, "all", progress), [], "the whole event never goes by one click");
assert.deepEqual(shownKeepers(photos, "sug", progress), []);
assert.deepEqual(shownKeepers(photos, "rejects", progress), []);
// With a rating picked, only the keepers on screen go.
const starred = photos.map((p) => ({ ...p, stars: p.id === 2 ? 4 : 1 }));
assert.deepEqual(shownKeepers(starred, "kept", progress, 3), [2]);
assert.deepEqual(shownKeepers(starred, "unexported", progress, 3), []);
console.log("export ok");
