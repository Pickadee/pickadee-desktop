import assert from "node:assert/strict";
import { analysisOf, chipOf, engineLines, shortName } from "../src/lib/engine.ts";

// The words for the engine (plan shell-a): the title bar's chip, and Settings' Engine and models
// rows. The chip's text, title and warning are pinned as they were before they moved here.

const NVIDIA = "ANGLE (NVIDIA, NVIDIA GeForce GTX 1050 Ti with Max-Q Design (0x00001C8C) Direct3D11 vs_5_0 ps_5_0, D3D11)";
const BASIC = "ANGLE (Microsoft, Microsoft Basic Render Driver (0x0000008C) Direct3D11 vs_5_0 ps_5_0, D3D11)";

// ----- shortName: the device in a renderer string. --------------------------------------------

assert.deepEqual(shortName(NVIDIA), { name: "GTX 1050 Ti", nvidia: true });
assert.deepEqual(shortName("NVIDIA GeForce GTX 1050 Ti with Max-Q Design"), { name: "GTX 1050 Ti", nvidia: true }, "the engine's device name");
assert.deepEqual(shortName("NVIDIA GeForce RTX 4070"), { name: "RTX 4070", nvidia: true });
assert.deepEqual(shortName(BASIC), { name: "Microsoft Basic Render Driver", nvidia: false });
assert.deepEqual(shortName("ANGLE (Intel, Intel(R) UHD Graphics 630 (0x00003E9B) Direct3D11 vs_5_0 ps_5_0, D3D11)"), {
  name: "Intel UHD Graphics 630",
  nvidia: false,
});
assert.deepEqual(shortName("No WebGL"), { name: "No WebGL", nvidia: false });
assert.deepEqual(shortName(""), { name: "Unknown GPU", nvidia: false });

// ----- The statuses. --------------------------------------------------------------------------

const base = {
  state: "idle",
  device: null,
  detector: null,
  detectorError: null,
  eyeModels: [] as string[],
  eyeErrors: [] as string[],
  speciesModel: null,
  speciesError: null,
  sceneModel: null,
  sceneError: null,
  sceneWaiting: 0,
  sceneLoading: false,
  analysed: 0,
  total: 0,
  restarts: 0,
  engineVersion: "facts-7",
};
type Status = Parameters<typeof chipOf>[0];
const status = (s: Partial<typeof base> & Record<string, unknown>) => ({ ...base, ...s }) as unknown as Status;

const gpu = { provider: "directMl", name: "NVIDIA GeForce GTX 1050 Ti with Max-Q Design", nvidia: true, reason: null };
const ready = status({
  state: "running",
  device: gpu,
  detector: "yolo11s-640",
  eyeModels: ["learned-eye 2026-12-24"],
  speciesModel: "bioclip-2",
  sceneModel: "siglip2-b16-384",
});
const glNvidia = { ...shortName(NVIDIA), renderer: NVIDIA };
const glBasic = { ...shortName(BASIC), renderer: BASIC };

// ----- chipOf: the title bar's chip. ----------------------------------------------------------

// Nothing read yet, or everything analysed: idle, with why.
assert.deepEqual(chipOf(null, null), {
  text: "Engine idle",
  warn: false,
  title: "Every photo is analysed. The engine starts when new photos arrive.",
});
assert.deepEqual(chipOf(status({ state: "idle" }), glNvidia), {
  text: "Engine idle",
  warn: false,
  title: `Every photo is analysed. The engine starts when new photos arrive.\nRaw viewing: ${NVIDIA}`,
});

// Starting, restarting, or running before it said where: no device yet, no lines.
for (const state of ["starting", "restarting", "running"]) assert.deepEqual(chipOf(status({ state }), null), { text: "Engine starting…", warn: false, title: undefined }, state);

// Everything loaded on the NVIDIA card.
assert.deepEqual(chipOf(ready, glNvidia), {
  text: "Engine on GTX 1050 Ti",
  warn: false,
  title: ["Detector: yolo11s-640", "Eyes: learned-eye 2026-12-24", "Species: bioclip-2", "Search: siglip2-b16-384", `Raw viewing: ${NVIDIA}`].join("\n"),
});
// Without the search model it warns, and says why.
const noScene = chipOf(status({ ...ready, sceneModel: null, sceneError: "models\\scene is empty" }), glNvidia);
assert.equal(noScene.warn, true);
assert.ok(noScene.title?.includes("No search model: models\\scene is empty"), noScene.title);

// Raw viewing on the processor warns.
const basic = chipOf(ready, glBasic);
assert.equal(basic.text, "Engine on GTX 1050 Ti");
assert.equal(basic.warn, true);
assert.ok(basic.title?.endsWith(`Raw viewing: ${BASIC}, on the processor: slower`), basic.title);

// On the CPU, with why, and nothing loaded: every gap is a line, and it warns.
const cpu = chipOf(
  status({
    state: "running",
    device: { provider: "cpu", name: "CPU", nvidia: false, reason: "DirectML failed: no adapter" },
    detectorError: "models\\detect is empty",
    eyeErrors: ["learned-eye 2026-12-24: file missing"],
  }),
  null,
);
assert.deepEqual(cpu, {
  text: "Engine on CPU",
  warn: true,
  title: [
    "DirectML failed: no adapter",
    "No detector: models\\detect is empty",
    "An eye model didn't load: learned-eye 2026-12-24: file missing",
    "No species model: unknown reason",
    "No search model: unknown reason",
  ].join("\n"),
});

// The graphics card failed in the middle of an analysis: every model loaded again on the
// CPU, the chip says where it runs and its title why, also while the CPU's worker starts.
for (const state of ["restarting", "running"]) {
  const switched = chipOf(status({ ...ready, state, device: { provider: "cpu", name: "CPU", nvidia: false, reason: "The graphics card ran out of memory" } }), glNvidia);
  assert.equal(switched.text, "Engine on CPU", state);
  assert.equal(switched.warn, true);
  assert.ok(switched.title?.startsWith("The graphics card ran out of memory\n"), switched.title);
}

// Any graphics card will do: another brand warns of nothing, and the engine's note on it isn't shown.
const INTEL = "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)";
const intel = chipOf(
  status({ ...ready, device: { provider: "directMl", name: "Intel(R) Iris(R) Xe Graphics", nvidia: false, reason: "no NVIDIA card found" } }),
  { ...shortName(INTEL), renderer: INTEL },
);
assert.equal(intel.warn, false);
assert.ok(!intel.title?.includes("NVIDIA"), intel.title);
// The processor warns even without a reason line.
assert.equal(chipOf(status({ ...ready, device: { provider: "cpu", name: "CPU", nvidia: false, reason: null } }), glNvidia).warn, true);

// Missing models only count once the worker has a device: before, nothing is missing yet.
assert.equal(chipOf(status({ state: "idle", eyeErrors: ["stale"] }), null).title, "Every photo is analysed. The engine starts when new photos arrive.");

// ----- engineLines: what Settings' rows show. --------------------------------------------------

const lines = engineLines(ready, glBasic);
assert.deepEqual(
  lines.map((l) => [l.about, l.detail, l.warn]),
  [
    ["detector", "yolo11s-640", false],
    ["eyes", "learned-eye 2026-12-24", false],
    ["species", "bioclip-2", false],
    ["scene", "siglip2-b16-384", false],
    ["raw", "On the processor, more slowly", true],
  ],
);
// A warning keeps its whole text as its detail.
const warned = engineLines(status({ state: "running", device: gpu, detectorError: "no file" }), null);
assert.deepEqual(
  warned.filter((l) => l.warn).map((l) => [l.about, l.detail]),
  [
    ["detector", "No detector: no file"],
    ["species", "No species model: unknown reason"],
    ["scene", "No search model: unknown reason"],
  ],
);
// The chip's title is the lines' text, in order.
assert.equal(chipOf(ready, glBasic).title, lines.map((l) => l.text).join("\n"));

// ----- analysisOf: how far the analysis is. ------------------------------------------

// Nothing waiting, or no status yet: nothing to show.
assert.equal(analysisOf(null), null);
assert.equal(analysisOf(status({ state: "idle" })), null);
// Photos waiting: the count, the share rounded down, and the words for the chip's title.
assert.deepEqual(analysisOf(status({ state: "running", analysed: 412, total: 1184 })), {
  analysed: 412,
  total: 1184,
  pct: 34,
  title: "Analysing: 412 of 1,184 photos",
});
// A stretch that has just started.
assert.deepEqual(analysisOf(status({ analysed: 0, total: 60000 })), { analysed: 0, total: 60000, pct: 0, title: "Analysing: 0 of 60,000 photos" });
// An import in progress: the total holds the photos still to copy, so the share is of the whole card.
assert.equal(analysisOf(status({ analysed: 300, total: 1184 }))?.pct, 25);
// One photo short of the end is 99 %, never 100.
assert.equal(analysisOf(status({ analysed: 1183, total: 1184 }))?.pct, 99);
// A photo that failed counts as dealt with: the engine counts it analysed, and the count ends.
assert.equal(analysisOf(status({ analysed: 0, total: 0 })), null, "the last photo failed: nothing waits");
// One photo: the drawer shows it, the title bar (5 at least) doesn't.
assert.equal(analysisOf(status({ analysed: 0, total: 1 }))?.title, "Analysing: 0 of 1 photo");
assert.equal(analysisOf(status({ analysed: 0, total: 1 }), 5), null);
assert.equal(analysisOf(status({ analysed: 0, total: 4 }), 5), null);
assert.equal(analysisOf(status({ analysed: 2, total: 5 }), 5)?.pct, 40);
// A count ahead of its total (a status caught between two changes) never passes 100 %.
assert.deepEqual(analysisOf(status({ analysed: 9, total: 7 })), { analysed: 7, total: 7, pct: 100, title: "Analysing: 7 of 7 photos" });

console.log("engine tests passed");
