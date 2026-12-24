import assert from "node:assert/strict";
import { search } from "../src/lib/events.ts";
import {
  continueList,
  engineChecked,
  gettingStarted,
  gettingStartedReady,
  isEmpty,
  libraryView,
  matches,
  newestOpen,
  openKey,
  stepNow,
  type Filter,
} from "../src/lib/library.ts";

// The Events page (plan shell-a): its filters, Continue and Getting started.

type Status = "done" | "current" | "waiting" | "running";
const ORDER = ["import", "analyse", "cull", "rejects"] as const;

/** An event's steps: each named one as given, the rest done. */
function flow(given: Partial<Record<(typeof ORDER)[number], Status>>, cull = 0) {
  return ORDER.map((step) => {
    const status: Status = given[step] ?? "done";
    const progress = status === "done" ? 1 : step === "cull" ? cull : 0;
    return { step, name: step[0].toUpperCase() + step.slice(1), status, count: `${step} count`, open: true, progress };
  });
}

const culling = (p: number) => flow({ cull: "current", rejects: "waiting" }, p);
const analysing = flow({ analyse: "running", cull: "current", rejects: "waiting" });
const finished = flow({});
const rejectsLeft = flow({ rejects: "current" });
const waiting = flow({ import: "current", analyse: "waiting", cull: "waiting", rejects: "waiting" });
// A found event: Import done, its Cull current at 0, analysed once opened (see flow.rs).
const foundNew = flow({ analyse: "waiting", cull: "current", rejects: "waiting" });
const foundOpened = flow({ analyse: "running", cull: "current", rejects: "waiting" });

let next = 1;
function ev(name: string, lastDay: string, steps: ReturnType<typeof flow>, o: Record<string, unknown> = {}) {
  return {
    id: next++,
    name,
    folder: `\\\\nas\\events\\${name}`,
    firstDay: lastDay,
    lastDay,
    days: 1,
    photos: 100,
    keepers: 0,
    videos: 0,
    cover: null,
    coverOrientation: 1,
    flow: steps,
    region: { codes: [], source: "none", why: null },
    origin: "imported",
    writes: true,
    analyse: true,
    missing: false,
    readAt: null,
    ...o,
  } as any;
}

const egrets = ev("Mangrove egrets", "2026-05-23", culling(0.44));
const kingfisher = ev("Kingfisher", "2026-09-25", culling(0.56));
const safari = ev("Safari", "2026-02-24", rejectsLeft);
const grebe = ev("Little grebe", "2026-02-14", finished);
const pyrenees = ev("Pyrenees", "2026-10-28", analysing);
const sriLanka = ev("Sri Lanka", "2026-04-11", foundNew, { origin: "found", writes: false, analyse: false });
const camargue = ev("Camargue", "2024-03-10", foundOpened, { origin: "found", writes: true });
const finland = ev("Finland bears", "2022-07-21", foundOpened, { origin: "found", writes: false, missing: true });
const notRead = ev("Gambia", "2019-12-01", foundNew, { origin: "found", writes: false, analyse: false, photos: 0 });
// Pickadee's own, with nothing imported yet.
const maiPo = ev("Mai Po", "2026-10-30", waiting, { photos: 0 });
const all = [maiPo, pyrenees, kingfisher, egrets, sriLanka, safari, grebe, camargue, finland, notRead];

const names = (list: { name: string }[]) => list.map((e) => e.name);
const only = (f: Filter) => names(all.filter((e) => matches(e, f)));

// ----- The filters. ------------------------------------------------------------------------------

assert.equal(only("all").length, all.length);
// In progress: photos and a step current or running. A found event not opened yet has its Cull
// current at 0 (flow.rs), but nothing is under way there: it isn't in progress until opened.
assert.deepEqual(only("progress"), ["Pyrenees", "Kingfisher", "Mangrove egrets", "Safari", "Camargue", "Finland bears"]);
// Not culled: something to cull, and the Cull step isn't done (found events not opened included).
assert.deepEqual(only("unculled"), ["Pyrenees", "Kingfisher", "Mangrove egrets", "Sri Lanka", "Camargue", "Finland bears", "Gambia"]);

// ----- Continue: the checkpoint's event first, then the newest; three at most. ------------------

assert.deepEqual(names(continueList(all, { event: egrets.id } as any)), ["Mangrove egrets", "Pyrenees", "Kingfisher"]);
assert.deepEqual(names(continueList(all, { event: safari.id } as any)), ["Safari", "Pyrenees", "Kingfisher"], "an older checkpoint still leads");
assert.deepEqual(names(continueList(all, null)), ["Pyrenees", "Kingfisher", "Mangrove egrets"]);
// A checkpoint on an event with nothing left to do, or one gone from the NAS, doesn't lead.
assert.deepEqual(names(continueList(all, { event: grebe.id } as any)), ["Pyrenees", "Kingfisher", "Mangrove egrets"]);
assert.deepEqual(names(continueList(all, { event: finland.id } as any)), ["Pyrenees", "Kingfisher", "Mangrove egrets"]);
// Missing, empty and never-opened events are never in it.
assert.deepEqual(names(continueList([finland, maiPo, sriLanka, camargue], null)), ["Camargue"]);
assert.deepEqual(continueList([], null), []);
assert.deepEqual(names(continueList([safari, egrets], { event: 999 } as any)), ["Mangrove egrets", "Safari"], "fewer than three");
// The same last day: the order given (the catalog's).
const twinA = ev("Twin A", "2026-07-01", culling(0.2));
const twinB = ev("Twin B", "2026-07-01", culling(0.2));
assert.deepEqual(names(continueList([twinA, twinB], null)), ["Twin A", "Twin B"]);
assert.deepEqual(names(continueList([twinB, twinA], null)), ["Twin B", "Twin A"]);

// ----- The step an event is at: the current one, else one running in the background. -----------

assert.equal(stepNow(egrets)?.step, "cull");
assert.equal(stepNow(pyrenees)?.step, "cull", "the current step before Analyse running");
assert.equal(stepNow(ev("Importing", "2026-11-01", flow({ analyse: "running", cull: "waiting", rejects: "waiting" })))?.step, "analyse");
assert.equal(stepNow(grebe), undefined);

// ----- Getting started. ---------------------------------------------------------------------------

const engine = (o: Record<string, unknown>) =>
  ({ state: "running", device: null, detector: null, speciesModel: null, ...o }) as any;
const gpu = { provider: "directMl", name: "GTX 1050 Ti", nvidia: true, reason: null };

// The engine: a detector and a species model, or idle with nothing waiting (it hasn't started, so
// nothing is known to be missing).
assert.equal(engineChecked(engine({ device: gpu, detector: "yolo11s-640", speciesModel: "bioclip-2" })), true);
assert.equal(engineChecked(engine({ state: "idle", device: gpu, detector: "yolo11s-640", speciesModel: "bioclip-2" })), true);
assert.equal(engineChecked(engine({ state: "idle" })), true);
assert.equal(engineChecked(engine({ state: "stopped" })), true, "stopped with nothing to do: idle");
assert.equal(engineChecked(engine({ device: gpu, detector: "yolo11s-640" })), false, "no species model");
assert.equal(engineChecked(engine({ state: "idle", device: gpu, speciesModel: "bioclip-2" })), false, "it started and has no detector");
assert.equal(engineChecked(engine({ state: "starting" })), false);
assert.equal(engineChecked(engine({ state: "" })), false, "not read yet");
assert.equal(engineChecked(null), false);

const nas = (o: Record<string, unknown> = {}) => ({ reading: null, eventsLeft: 0, eventsTotal: 40, offline: false, looking: false, found: 40, ...o }) as any;
const ready = engine({ device: gpu, detector: "yolo11s-640", speciesModel: "bioclip-2" });

// A fresh library: found events only, nothing culled.
assert.deepEqual(gettingStarted([sriLanka, notRead, maiPo], nas(), ready), { nas: true, engine: true, cull: false, rejects: false });
// Culling one burst: some Cull step has progress.
assert.deepEqual(gettingStarted([sriLanka, egrets], nas(), ready), { nas: true, engine: true, cull: true, rejects: false });
// Some event's Rejects step is done.
assert.deepEqual(gettingStarted(all, nas(), ready), { nas: true, engine: true, cull: true, rejects: true });
// The NAS: reachable, with events found.
assert.equal(gettingStarted([], nas({ offline: true }), ready).nas, false);
assert.equal(gettingStarted([], nas({ found: 0 }), ready).nas, false);
assert.equal(gettingStarted([], null, ready).nas, false);
assert.equal(gettingStarted([], nas(), null).engine, false);
// Found events in the catalog: the NAS was connected, whatever it says now (an existing user's
// first start of this version, the NAS not listed yet or out of reach).
assert.equal(gettingStarted([sriLanka], nas({ offline: true }), ready).nas, true);
assert.equal(gettingStarted([sriLanka], nas({ looking: true, found: 0 }), ready).nas, true);
assert.equal(gettingStarted([sriLanka], null, ready).nas, true);
assert.equal(gettingStarted([egrets, maiPo], nas({ found: 0 }), ready).nas, false, "Pickadee's own events only");

// It shows only once the NAS's status is known and Pickadee isn't listing it (a first look could still
// find an existing user's events), and the engine's status is settled (read, and not starting).
assert.equal(gettingStartedReady(nas(), ready), true);
assert.equal(gettingStartedReady(nas({ offline: true }), ready), true, "out of reach is known too");
assert.equal(gettingStartedReady(nas({ reading: { event: 1, name: "Camargue", done: 3, total: 9 }, eventsLeft: 4 }), ready), true, "reading, not looking");
assert.equal(gettingStartedReady(null, ready), false, "the NAS's status not read yet");
assert.equal(gettingStartedReady(nas({ looking: true }), ready), false, "listing the NAS");
assert.equal(gettingStartedReady(nas(), null), false, "the engine's status not read yet");
assert.equal(gettingStartedReady(nas(), engine({ state: "" })), false, "the engine not under way yet");
assert.equal(gettingStartedReady(nas(), engine({ state: "starting" })), false);
assert.equal(gettingStartedReady(nas(), engine({ state: "restarting" })), false);
assert.equal(gettingStartedReady(nas(), engine({ state: "idle" })), true);
assert.equal(gettingStartedReady(nas(), engine({ state: "stopped" })), true);
assert.equal(gettingStartedReady(nas(), engine({ state: "running" })), true);

// ----- An empty event: Pickadee's own, nothing imported. -------------------------------------------

assert.equal(isEmpty({ photos: 0, videos: 0, origin: "imported" }), true);
assert.equal(isEmpty({ photos: 3, videos: 0, origin: "imported" }), false);
assert.equal(isEmpty({ photos: 0, videos: 2, origin: "imported" }), false, "a card of clips only is imported");
assert.equal(isEmpty({ photos: 0, videos: 0, origin: "found" }), false, "a found one has its folder");

// ----- The page as Home shows it (libraryView). ----------------------------------------------------

const find = (list: any[], q: string) => search(list, q);
const view = (filter: Filter, query = "", events: any[] = all) => libraryView(events, { filter, query, resume: { event: egrets.id } as any }, find);

// The whole library: Continue shows.
const whole = view("all");
assert.deepEqual(names(whole.continuing), ["Mangrove egrets", "Pyrenees", "Kingfisher"]);
assert.deepEqual(names(whole.shown), names(all));
assert.equal(whole.of, all.length);
assert.deepEqual(whole.counts, { all: 10, progress: 6, unculled: 7, missing: 1 });

// A filter or a search: no Continue.
assert.deepEqual(view("progress").continuing, []);
const found = view("all", " mai ");
assert.deepEqual(found.continuing, []);
assert.deepEqual(names(found.shown), ["Mai Po"]);
assert.equal(found.of, all.length);

// A search and a filter combine: "N events of M", M being the filter's.
const both = view("progress", "e");
assert.deepEqual(names(both.shown), names(all.filter((e) => matches(e, "progress") && /e/i.test(e.name))));
assert.equal(both.of, 6);
assert.deepEqual(names(view("unculled", "lanka").shown), ["Sri Lanka"]);
assert.deepEqual(view("progress", "lanka").shown, []);

// The open events, newest shoot first; an unread card goes last; equal days keep the opening order.
{
  const old = ev("Old", "2026-03-01", foundNew);
  const fresh = ev("Fresh", "2026-12-10", foundNew);
  const twinA = ev("Twin A", "2026-06-05", foundNew);
  const twinB = ev("Twin B", "2026-06-05", foundNew);
  const cards = { [old.id]: old, [fresh.id]: fresh, [twinA.id]: twinA, [twinB.id]: twinB } as unknown as Parameters<typeof newestOpen>[1];
  assert.deepEqual(newestOpen([old.id, 999, twinA.id, fresh.id, twinB.id], cards), [fresh.id, twinA.id, twinB.id, old.id, 999]);
  assert.deepEqual(newestOpen([], cards), []);
}

// Their keys: Ctrl+2 to Ctrl+8 the first seven, Ctrl+9 the last.
assert.deepEqual([0, 1, 2].map((i) => openKey(i, 3)), ["Ctrl+2", "Ctrl+3", "Ctrl+4"]);
assert.equal(openKey(6, 7), "Ctrl+8");
assert.equal(openKey(7, 9), null);
assert.equal(openKey(8, 9), "Ctrl+9");
assert.equal(openKey(7, 8), "Ctrl+9");

console.log("library ok");
