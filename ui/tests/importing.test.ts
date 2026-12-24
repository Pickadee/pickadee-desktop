// What an import says of itself:
// node --experimental-strip-types ui/tests/importing.test.ts
import assert from "node:assert/strict";
import test from "node:test";
import type { CardClear, CardScan, ImportDone, ImportProgress } from "../src/lib/api.ts";
import { brings, bytesAhead, countOf, drive, phaseOf, type CardImport } from "../src/lib/importing.ts";

const none: CardImport = { path: "E:\\", scan: null, progress: null, clearing: null, done: null, starting: false };
const scan = { path: "E:\\", newPhotos: 1184, newVideos: 26 } as CardScan;
const copying = (file: number, video = 0) => ({ card: "E:\\", file, files: 1184, video, videos: 26 }) as ImportProgress;
const clearing = (file: number) => ({ card: "E:\\", file, files: 1210 }) as CardClear;
const idle = { running: null, waiting: [] };

test("where a card stands", () => {
  const running = { running: "E:\\", waiting: ["F:\\"] };
  assert.equal(phaseOf(none, idle), "choose");
  assert.equal(phaseOf({ ...none, starting: true }, idle), "copying");
  assert.equal(phaseOf(none, running), "copying", "its turn came, before its first file");
  assert.equal(phaseOf({ ...none, progress: copying(1) }, running), "copying");
  assert.equal(phaseOf({ ...none, progress: copying(1184), clearing: clearing(1) }, running), "clearing");
  assert.equal(phaseOf({ ...none, path: "F:\\" }, running), "waiting");
  assert.equal(phaseOf({ ...none, path: "G:\\", starting: true }, running), "waiting", "pressed while another imports");
  assert.equal(phaseOf({ ...none, path: "G:\\" }, running), "choose");
  assert.equal(phaseOf({ ...none, done: {} as ImportDone }, idle), "done");
});

test("the photos copied are those before the one being copied", () => {
  const c = { ...none, scan, progress: copying(759) };
  assert.deepEqual(countOf(c), { label: "Copied", text: "758 of 1,184 photos", pct: 64, left: "426 photos left" });
  assert.equal(brings(c), "1,184 photos and 26 videos");
  assert.deepEqual(countOf({ ...none, scan }), { label: "Copied", text: "0 of 1,184 photos", pct: 0, left: "1,184 photos left" });
  assert.equal(countOf({ ...c, progress: copying(1184) }).left, "1 photo left");
});

test("the cards ahead take their room on the disk first", () => {
  const queue = { running: "E:\\", waiting: ["F:\\"] };
  const bytes = (path: string, neededBytes: number) => ({ ...none, path, scan: { ...scan, path, neededBytes } });
  const e = { ...bytes("E:\\", 100), progress: { ...copying(759), bytesDone: 60, bytesTotal: 90 } };
  const cards = [e, bytes("F:\\", 20), bytes("G:\\", 5), bytes("H:\\", 7)];
  assert.equal(bytesAhead(cards, queue, "G:\\"), 50, "what E has left, and F; H isn't importing");
  assert.equal(bytesAhead([{ ...cards[0], progress: null }, ...cards.slice(1)], queue, "G:\\"), 120, "E before its first file");
  assert.equal(bytesAhead([{ ...e, clearing: clearing(1) }, cards[2]], { ...queue, waiting: [] }, "G:\\"), 0, "E is in the library");
  assert.equal(bytesAhead(cards, idle, "G:\\"), 30, "only E says it copies");
  assert.equal(bytesAhead([cards[2]], idle, "G:\\"), 0);
});

test("then the videos, then the clear, each on its own count", () => {
  assert.deepEqual(countOf({ ...none, progress: copying(1184, 3) }), { label: "Copied", text: "2 of 26 videos", pct: 7, left: "24 videos left" });
  const c = { ...none, progress: copying(1184, 26), clearing: clearing(413) };
  assert.deepEqual(countOf(c), { label: "Cleared", text: "412 of 1,210 files", pct: 34, left: "798 to clear" });
});

test("a card with nothing new to copy is only cleared", () => {
  assert.equal(brings({ ...none, clearing: clearing(1) }), "1,210 files");
  assert.equal(drive("E:\\"), "E:");
  assert.equal(drive("/Volumes/CARD"), "/Volumes/CARD");
});
