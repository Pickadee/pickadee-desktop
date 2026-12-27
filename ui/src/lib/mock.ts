// Mock backend for building screens in a plain browser. `?scenario=card` shows a detected card,
// `?scenario=importing` an import in progress, `?scenario=done` a finished one, `?scenario=empty`
// a first start with no events (`?scenario=empty-card` with the card in), `?scenario=fresh` the
// NAS's events with nothing imported or culled yet (Getting started at 2 of 4); `?screen=import` opens the import panel for the mock
// card. By default three events are under way: the egrets and the kingfisher being culled, the
// safari's rejects to confirm.
// `?scenario=tabs` starts with events 1, 2 and 3 open in tabs, 1 on screen; `?scenario=tabs8`
// adds two older events and starts with all eight open, the egrets (1) last and on screen;
// `?scenario=tabs-home` has events 1, 2 and Mai Po (no photo yet) open, with All events on screen.
// `?scenario=card` is also the sidebar's card box (plan shell-a); `?scenario=card-empty` has a card
// with nothing new, `?scenario=card-error` one Pickadee can't read, `?scenario=card-reading` one whose
// scan never ends; `?scenario=importing` shows it importing, and `?scenario=import-finishes` has an
// import that copies its photos for about 20 s at a speed that wanders, then its 26 clips for about
// 7 s, clears the card as long again, then ends. The import's speed: `importing` copies at a
// Medium 86 MB/s, `importing-fast` at 190, `importing-slow-usb2` at 32 with the reader on a USB 2
// port, `importing-slow-card` at 24 with the card the slow side, `importing-slow-library` at 41 with
// the library the slow side. `?scenario=importing-videos` is copying the card's clips, after its
// photos; `importing-start` has just begun (no times yet), `importing-keep` won't clear the card.
// Two cards: `?scenario=cards` has both ready to import, and Import, Stop and Don't import
// work, the copy running some 30 times faster than a real one; `cards-importing` copies one while the
// other waits, `cards-fresh` while the other is ready to import, `cards-clearing` clears one while
// the other waits, `cards-done` shows the first one's result while the second copies. `cards-pulled`
// is `cards-importing` whose waiting card is pulled out after 4 s, the one importing after 8 s, and
// both come back after 12 s.
// Clearing the card after an import: `?scenario=clearing` is in the middle of it; `?scenario=done`
// ends with one photo kept on the card, `done-all` with every photo cleared, `done-problem` with
// the clear stopped (the card removed), `done-off` with the setting off (Safe to eject),
// `done-left` with some of the card left on it for want of room.
// The life list (plan life-list) is in `mockdex.ts`: `?scenario=dex-empty` has no species yet,
// `?scenario=dex-error` no country lists. So is the species guide (plan species-guide), with
// `?scenario=notes-offline` and `notes-loading`.
// A camera plugged in by USB in a mode that can't be read: `?scenario=camera` is an
// A1 II in MTP mode (its maker has Mass Storage), `?scenario=camera-reader` a Canon (no Mass
// Storage: a card reader), `?scenario=camera-card` the A1 II with a card in the reader as well.
// `?scenario=engine-cpu`: the graphics card failed in the middle of an analysis, which goes on on the
// CPU.
// Relinking what moved outside the app: `?scenario=relink` has six events, one that followed its
// folder, one not found, one offered a folder and one whose drive isn't connected (events 201 to
// 206; `?screen=cull&event=202` is the one not found). `relink-many`: 31 followed. Locate folder:
// under 2026, "Hills and views" has 352 of the 360 photos, "All of it" all and 2 videos, "Counting"
// never answers, "ElmPark2" is an event already, any other none. Settings > Library, another folder
// typed: `relink` finds some elsewhere and two nowhere, `relink-same` all in place,
// `relink-checking` never ends, `relink-none-found` (or a path with "Music") none,
// `relink-unreachable` can't be read.
// `?scenario=rescan`: "Rescan folders" on the egrets finds a subfolder renamed to `_Rejects`
// (`?scenario=rescan-offline`: the folder can't be reached); see `rescanEgrets`.
// Renaming an event in its menu works on the mock's events; under `?scenario=rename-busy` a file in the
// folder is open.
// `?firstrun` opens on the first run (plan shell-a; `?firstrun=<step>` on step 0 to 4): its
// Library check finds the NAS's 40 folders in the mock's library and can't reach any other folder
// (nor that one under `?scenario=nas-offline`), and the NAS is being read, as in
// `?scenario=nas-reading`.

import * as dex from "./mockdex";
import { animalQuery } from "./match";
import { lastRead } from "./events";
import { applyVideo, type VideoChange } from "./videos";
import { DATA_PATH, isFullPath, LIBRARY_PATH } from "./firstrun";
import type {
  DexQuery,
  Assessment,
  BurstSummary,
  Scene,
  CardScan,
  Change,
  Country,
  Disk,
  EventCard,
  EventRef,
  EventRegion,
  ExportProgram,
  ExportPrograms,
  ExportResult,
  ExportVersion,
  FactsView,
  FolderListing,
  FolderPick,
  Guess,
  HandoffGroup,
  HandoffLists,
  HomeData,
  LibraryCheck,
  LibrarySizes,
  LocateCheck,
  LocateListing,
  PhotoAssessment,
  PhotoSummary,
  Settings,
  SpeciesNames,
  StepState,
  StorageStatus,
  Suggestion,
  VideoSummary,
} from "./api";

const params = new URLSearchParams(location.search);
const scenario = params.get("scenario") ?? "";
/** `?big=<n>`: the egrets' event grows to n photos, its bursts again and again an hour apart, for
 * the grid's checks at the newest events' size (fast-events stage A). */
const BIG = Math.max(0, Number(params.get("big")) || 0);
const cardIn =
  [
    "card",
    "card-other",
    "importing",
    "importing-fast",
    "importing-slow-usb2",
    "importing-slow-card",
    "importing-slow-library",
    "importing-videos",
    "importing-start",
    "importing-keep",
    "clearing",
    "done",
    "done-all",
    "done-problem",
    "done-off",
    "done-left",
    "card-empty",
    "card-error",
    "card-reading",
    "import-finishes",
    "empty-card",
    "cards",
    "cards-importing",
    "cards-pulled",
    "cards-fresh",
    "cards-clearing",
    "cards-done",
    "camera-card",
  ].includes(scenario) || params.get("screen") === "import";
/** How far the analysis is, analysed of total: in the import's scenarios it runs behind
 * the copy, and `?analysing=<n>` shows n of 1,184 on any screen. `import-finishes` counts on its
 * own, 14 photos every half second from the page's load, and stops a while after the import. */
const born = Date.now();
function analysisNow(): [number, number] {
  const asked = Math.floor(Number(params.get("analysing")) || 0);
  if (asked > 0) return [Math.min(asked, 1183), 1184];
  if (scenario === "import-finishes") {
    const n = Math.floor((Date.now() - born) / 500) * 14;
    return n >= 1184 ? [0, 0] : [n, 1184];
  }
  if (scenario === "importing-videos") return [968, 1184];
  if (scenario === "clearing" || scenario === "cards-clearing") return [1020, 1184];
  if (scenario === "done") return [1102, 1184];
  if (scenario === "engine-cpu") return [412, 1184];
  return scenario.startsWith("importing") || scenario === "cards-importing" || scenario === "cards-fresh" ? [412, 1184] : [0, 0];
}
function engineStatusNow() {
  const [analysed, total] = analysisNow();
  // The engine waits for the models.
  if (modelsState !== "ready")
    return { ...engineRunning(0, 0), state: "", device: null, detector: null, eyeModels: [], speciesModel: null, sceneModel: null };
  return engineRunning(analysed, total);
}
function engineRunning(analysed: number, total: number) {
  return {
    state: "running",
    device:
      scenario === "engine-cpu"
        ? { provider: "cpu", name: "CPU", nvidia: false, reason: "The graphics card ran out of memory" }
        : { provider: "directMl", name: "NVIDIA GeForce GTX 1050 Ti with Max-Q Design", nvidia: true, reason: null },
    detector: "yolo11s-640",
    detectorError: null,
    eyeModels: ["learned-eye 2026-12-24"],
    eyeErrors: [],
    speciesModel: "bioclip-2",
    speciesError: null,
    sceneModel: "siglip2-b16-384",
    sceneError: null,
    sceneWaiting: params.get("scene") === "waiting" ? 41 : 0,
    sceneLoading: params.get("scene") === "loading",
    analysed,
    total,
    restarts: scenario === "engine-cpu" ? 1 : 0,
    engineVersion: "facts-7",
  };
}
/** The cameras plugged in by USB that can't be read, as Windows names them. */
const usbCameras =
  scenario === "camera" || scenario === "camera-card"
    ? [{ name: "ILCE-1M2", id: String.raw`USB\VID_054C&PID_0EEB\A1B2C3D4E5F6`, massStorage: true }]
    : scenario === "camera-reader"
      ? [{ name: "Canon EOS R5", id: String.raw`USB\VID_04A9&PID_32F5\0123`, massStorage: false }]
      : [];
const names = ["Import", "Analyse", "Cull", "Rejects"] as const;
const keys = ["import", "analyse", "cull", "rejects"] as const;

/** An imported event's steps, at `current`. Analyse is done with `counts[1]` ("214 analysed"), else running. */
function flow(current: number, progress: number, counts: string[]): StepState[] {
  return names.map((name, i) => {
    if (i === 1) {
      // Analyse runs in the background and never takes the current slot.
      return counts[1]
        ? ({ step: keys[i], name, status: "done", count: counts[1], open: false, progress: 1 } as StepState)
        : ({ step: keys[i], name, status: "running", count: "61 of 87 analysed", open: false, progress: 0.7 } as StepState);
    }
    const status = i < current ? "done" : i === current ? "current" : "waiting";
    return {
      step: keys[i],
      name,
      status,
      count: counts[i],
      open: status === "done" || status === "current",
      progress: status === "done" ? 1 : status === "current" ? progress : 0,
    } as StepState;
  });
}

/** "2026-11-10": `n` days from today. */
function dayFromToday(n: number): string {
  const t = new Date();
  const d = new Date(t.getFullYear(), t.getMonth(), t.getDate() + n);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/** What each mock event's name says (plan 2g); the others' names say nothing. */
const NAME_GUESS: Record<number, EventRegion> = {
  1: { codes: ["CN"], source: "name", why: '"Shenzhen" in the name' },
};
const guessed = (id: number): EventRegion => NAME_GUESS[id] ?? { codes: [], source: "none", why: null };

/** What an event of Pickadee's own says of its folder. */
const PICKADEE = { origin: "imported", writes: true, analyse: true, missing: false, away: false, offer: null as EventCard["offer"], readAt: null } as const;

const egrets: EventCard = {
  id: 1,
  name: "Mangrove egrets",
  folder: String.raw`\\192.0.2.127\media\events\2026-05-23_Mangrove egrets`,
  firstDay: "2026-05-23",
  lastDay: "2026-05-23",
  days: 1,
  photos: 87,
  keepers: 30,
  videos: 4,
  cover: 1,
  coverOrientation: 1,
  flow: flow(2, 38 / 87, ["87 copied, verified", "", "38 of 87 decided", "8 marked so far", "", ""]),
  region: guessed(1),
  ...PICKADEE,
};

const others: EventCard[] = (
  [
    ["Kingfisher", "2026-09-25", "2026-09-25", 214, 31],
    ["Dragonflies and egrets", "2026-08-15", "2026-08-17", 642, 58],
    ["Safari", "2026-02-19", "2026-02-24", 3412, 270],
    ["Little grebe", "2026-02-14", "2026-02-14", 176, 12],
    ["Black swans", "2026-01-11", "2026-01-11", 305, 22],
    ...(scenario === "tabs8"
      ? [
          ["Mai Po winter waders", "2025-12-20", "2025-12-21", 512, 40],
          ["Hong Kong wetlands", "2025-11-08", "2025-11-08", 230, 19],
        ]
      : []),
  ] as [string, string, string, number, number][]
).map(([name, first, last, photos, keepers], i) => {
  const days = (Date.parse(last) - Date.parse(first)) / 86_400_000 + 1;
  const analysed = `${photos} analysed`;
  return {
    id: i + 2,
    name,
    folder: `${String.raw`\\192.0.2.127\media\events`}\\${first}_${name}`,
    firstDay: first,
    lastDay: last,
    days,
    photos,
    keepers,
    // The kingfisher (event 2) has the clips of its day.
    videos: i === 0 ? 9 : 0,
    cover: i + 2,
    coverOrientation: 1,
    // The kingfisher is half culled and the safari's rejects wait to be confirmed (with the
    // egrets, three events under way, as in the mockup); the others are done.
    flow:
      i === 0
        ? flow(2, 120 / photos, [`${photos} copied, verified`, analysed, `120 of ${photos} decided`, "9 marked so far", "", ""])
        : i === 2
          ? flow(3, 0, [`${photos} copied, verified`, analysed, `${photos} of ${photos} decided`, "418 to confirm", "", ""])
          : flow(9, 1, [`${photos} copied, verified`, analysed, `${photos} of ${photos} decided`, `${photos - keepers} in _Rejects`, "", ""]),
    // The safari's countries were set by hand; the others' names say nothing.
    region: name === "Safari" ? ({ codes: ["TZ"], source: "you", why: null } as EventRegion) : guessed(i + 2),
    ...PICKADEE,
  };
});

// ----- The NAS's events (plan nas-events) -------------------------------------------------------------
// 40 folders found on the NAS across ten years, read only. `?scenario=nas-reading` is in the middle
// of the first read (the newest 13 read, the 14th being read); `?scenario=nas-offline` can't reach
// the NAS. "Finland bears" is gone from the NAS (missing); Camargue's writing is switched on.

const FOUND: [folder: string, first: string, last: string, photos: number, keepers: number, country: string][] = [
  ["2026-04_Sri Lanka", "2026-04-02", "2026-04-11", 1204, 0, "LK"],
  ["2026-03_Hokkaido cranes", "2026-03-01", "2026-03-06", 846, 12, "JP"],
  ["2026-02_Tanzania", "2026-02-03", "2026-02-12", 2311, 0, "TZ"],
  ["2026-01-11_Bali", "2026-01-11", "2026-01-11", 198, 0, "ID"],
  ["2025-12_Kruger", "2025-12-04", "2025-12-12", 1630, 41, "ZA"],
  ["2025-10_Borneo", "2025-10-08", "2025-10-17", 977, 0, "MY"],
  ["2025-08_Svalbard", "2025-08-14", "2025-08-24", 2402, 0, "SJ"],
  ["2025-06_Pantanal", "2025-06-01", "2025-06-10", 3120, 88, "BR"],
  ["2025-04_RajaAmpat", "2025-04-05", "2025-04-14", 412, 3, "ID"],
  ["2024-11_Madagascar", "2024-11-02", "2024-11-16", 1876, 0, "MG"],
  ["2024-09_Ladakh", "2024-09-10", "2024-09-19", 655, 0, "IN"],
  ["2024-07_Mongolia", "2024-07-03", "2024-07-15", 1402, 0, "MN"],
  ["2024-05_Iceland puffins", "2024-05-20", "2024-05-27", 733, 0, "IS"],
  ["2024-03_Camargue", "2024-03-08", "2024-03-10", 356, 0, "FR"],
  ["2024_Pyrenees", "2024-06-01", "2024-06-04", 284, 0, "FR"],
  ["2023-11_Sabah", "2023-11-04", "2023-11-12", 802, 0, "MY"],
  ["2023-10_Andalusia lynx", "2023-10-21", "2023-10-25", 512, 0, "ES"],
  ["2023-08_Galapagos", "2023-08-01", "2023-08-12", 2950, 0, "EC"],
  ["2023-06_Scotland ospreys", "2023-06-12", "2023-06-16", 433, 0, "GB"],
  ["2023-04_Costa Rica", "2023-04-03", "2023-04-14", 1777, 0, "CR"],
  ["Hong Kong 2023", "2023-03-14", "2023-03-19", 361, 0, "HK"],
  ["2023-02_Kenya", "2023-02-06", "2023-02-15", 2044, 0, "KE"],
  ["2022-09_Namibia", "2022-09-02", "2022-09-14", 1611, 0, "NA"],
  ["2022-07_Finland bears", "2022-07-18", "2022-07-21", 288, 0, "FI"],
  ["2022-05_Yellowstone", "2022-05-12", "2022-05-20", 1320, 0, "US"],
  ["2022-03_Danube Delta", "2022-03-26", "2022-03-30", 590, 0, "RO"],
  ["2022-01_Okavango", "2022-01-05", "2022-01-14", 2210, 0, "BW"],
  ["2021-11_Wales", "2021-11-06", "2021-11-07", 145, 0, "GB"],
  ["2021-08_Shetland", "2021-08-10", "2021-08-15", 402, 0, "GB"],
  ["2021-05_Lesvos", "2021-05-01", "2021-05-08", 718, 0, "GR"],
  ["2021-02_Thailand", "2021-02-11", "2021-02-22", 1033, 0, "TH"],
  ["2020-10_Extremadura", "2020-10-14", "2020-10-18", 467, 0, "ES"],
  ["2020-01_Japan snow monkeys", "2020-01-20", "2020-01-25", 690, 0, "JP"],
  ["2019-09_Alaska bears", "2019-09-02", "2019-09-09", 1550, 0, "US"],
  ["2019-04_Ecuador", "2019-04-08", "2019-04-20", 1288, 0, "EC"],
  ["2019_Gambia", "2019-12-01", "2019-12-08", 0, 0, "GM"],
  ["2018-07_Faroe Islands", "2018-07-11", "2018-07-15", 377, 0, "FO"],
  ["2018-03_India tigers", "2018-03-02", "2018-03-12", 1902, 0, "IN"],
  ["2017-06_Norway", "2017-06-17", "2017-06-24", 640, 0, "NO"],
  ["2017_Morocco", "2017-04-01", "2017-04-06", 233, 0, "MA"],
];
const nasReading = scenario === "nas-reading" || params.has("firstrun");
/** In `nas-reading`, the index of the event being read: those before it are read, those after not yet. */
const READING_AT = 13;

/** A found event's steps (see flow.rs's `flow_of`). */
function foundFlow(photos: number, read: boolean, analyse: boolean): StepState[] {
  const step = (step: StepState["step"], name: string, status: StepState["status"], count: string, open: boolean, progress: number): StepState => ({ step, name, status, count, open, progress });
  return [
    step("import", "Import", "done", read ? `On the NAS · ${photos === 1 ? "1 photo" : `${photos} photos`}` : "On the NAS · not read yet", true, 1),
    analyse && photos > 0
      ? step("analyse", "Analyse", "running", `0 of ${photos} analysed`, false, 0)
      : step("analyse", "Analyse", "waiting", photos > 0 ? "When you open it" : "Waiting", false, 0),
    step("cull", "Cull", "current", `0 of ${photos} decided`, true, 0),
    step("rejects", "Rejects", "waiting", "Waiting", false, 0),
  ];
}

/** A folder's day from its name before its photos are read (see found.rs's `parse_folder`). */
function folderDay(folder: string, otherwise: string): string {
  const m = folder.match(/^(\d{4})(?:-(\d{2}))?(?:-(\d{2}))?[_ -]/);
  return m ? `${m[1]}-${m[2] ?? "01"}-${m[3] ?? "01"}` : otherwise;
}

const found: EventCard[] = FOUND.map(([folder, first, last, photos, keepers, country], i) => {
  const read = !nasReading || i < READING_AT;
  const shown = read ? photos : i === READING_AT ? 120 : 0;
  const name = folder.replace(/^\d{4}(-\d{2}){0,2}[_ -]/, "");
  const day = folderDay(folder, first);
  return {
    id: 100 + i,
    name,
    folder: `${String.raw`\\192.0.2.127\media\events`}\\${folder}`,
    firstDay: read ? first : day,
    lastDay: read ? last : day,
    days: read ? (Date.parse(last) - Date.parse(first)) / 86_400_000 + 1 : 1,
    photos: shown,
    keepers: read ? keepers : 0,
    videos: 0,
    cover: shown > 0 ? 100 + i : null,
    coverOrientation: 1,
    flow: foundFlow(shown, read || i === READING_AT, false),
    region: { codes: [country], source: "name", why: `"${name}" in the name`, rule: "country" } as EventRegion,
    origin: "found",
    writes: name === "Camargue",
    analyse: false,
    missing: name === "Finland bears",
    away: false,
    offer: null,
    readAt: read ? new Date(Date.now() - (30 + i) * 60_000).toISOString() : null,
  };
});

// ----- Relinking what moved outside the app ----------------------------------------------------------
const RELINK = scenario.startsWith("relink");
type Gone = Partial<Pick<EventCard, "missing" | "away" | "offer">>;
const relinkEvents: EventCard[] = (
  [
    ["EastBayCormorant", "2026-11-15", "2026-11-15", 2023, 78, 31, {}],
    ["EastBayViewFromHill", "2026-11-07", "2026-11-07", 360, 3, 0, { missing: true }],
    ["ElmPark", "2026-09-12", "2026-09-12", 360, 0, 0, { missing: true, offer: { id: 1, folder: "2026-09_Birding", matched: 214, total: 360 } }],
    ["BoisClair", "2026-10-15", "2026-10-17", 77, 12, 0, {}],
    ["ElmParkN", "2026-11-14", "2026-11-14", 397, 1, 1, {}],
    ["RajaAmpat", "2025-04-03", "2025-04-14", 412, 0, 0, { missing: true, away: true }],
  ] as [string, string, string, number, number, number, Gone][]
).map(([name, first, last, photos, decided, keepers, gone], i) => ({
  id: 201 + i,
  name,
  folder: `${String.raw`\\192.0.2.127\media\events`}\\${first}_${name}`,
  firstDay: first,
  lastDay: last,
  days: 1,
  photos,
  keepers,
  videos: 0,
  cover: 201 + i,
  coverOrientation: 1,
  // All under Rejects done, so Getting started is done too.
  flow: foundFlow(photos, true, false).map((s): StepState =>
    s.step === "cull" ? { ...s, count: `${decided.toLocaleString("en-GB")} of ${photos.toLocaleString("en-GB")} decided`, progress: decided / photos } : s.step === "rejects" ? { ...s, status: "done" } : s,
  ),
  region: { codes: [], source: "none", why: null },
  origin: "found",
  writes: false,
  analyse: false,
  missing: false,
  away: false,
  offer: null,
  readAt: new Date(Date.now() - 30_000).toISOString(),
  ...gone,
}));
const RELINK_GB = [96, 14, 9.8, 3.1, 11, 212];

/** The followed line's events, newest first. */
let followed = !RELINK
  ? []
  : [
      ...(scenario === "relink-many"
        ? [
            ["EastBayCormorant", String.raw`2026\2026-11-15_EastBayCormorant`],
            ["ElmParkN", String.raw`2026\2026-11-14_ElmParkN`],
            ["BoisClair", String.raw`2026\2026-10-16_BoisClair`],
            ...Array.from({ length: 28 }, (_, i) => [`ElmPark ${i + 3}`, String.raw`2026\2026-08-01_ElmPark ` + (i + 3)]),
          ]
        : [["BoisClair", "2026-10-16_BoisClair-Owls"]]),
    ].map(([name, folder], i, all) => ({ id: all.length - i, event: name === "BoisClair" ? 204 : 1000 + i, name, folder }));

/** The NAS's status as Home reads it. */
const nasStatus = () =>
  scenario === "nas-offline"
    ? { reading: null, eventsLeft: 0, eventsTotal: 0, offline: true, looking: false, found: found.length }
    : nasReading
      ? { reading: { event: 100 + READING_AT, name: found[READING_AT].name, done: 120, total: 356 }, eventsLeft: found.length - READING_AT, eventsTotal: found.length, offline: false, looking: false, found: found.length }
      : { reading: null, eventsLeft: 0, eventsTotal: found.length, offline: false, looking: false, found: found.length };

const nasNow = () =>
  scenario === "empty" || scenario === "empty-card" ? { reading: null, eventsLeft: 0, eventsTotal: 0, offline: false, looking: false, found: 0 } : nasStatus();

/** Who listens to `nas-scan` (Home, the sidebar, Settings), for Look again's answer. */
const nasListeners: ((payload: unknown) => void)[] = [];

/** An event of Pickadee's own with no photo yet, as an older Pickadee could leave one. */
const maiPo: EventCard = {
  id: 22,
  name: "Mai Po",
  folder: String.raw`\\192.0.2.127\media\events\2026-10-30_Mai Po`,
  firstDay: "2026-10-30",
  lastDay: "2026-10-30",
  days: 1,
  photos: 0,
  keepers: 0,
  videos: 0,
  cover: null,
  coverOrientation: 1,
  flow: names.map((name, i): StepState => ({
    step: keys[i],
    name,
    status: i === 0 ? "current" : "waiting",
    count: ["Waiting for the card", "Waiting", "0 of 0 decided", "Waiting"][i],
    open: false,
    progress: 0,
  })),
  region: { codes: ["HK"], source: "you", why: null },
  ...PICKADEE,
};

/** The region picker's countries (a few of the 248), by name. */
const countryList: Country[] = (
  [
    ["CN", "China", 9214, "2026-05-23"],
    ["FR", "France", 4127, "2026-09-25"],
    ["HK", "Hong Kong", 2318, null],
    ["ID", "Indonesia", 8706, null],
    ["JP", "Japan", 3502, null],
    ["KE", "Kenya", 6655, null],
    ["MY", "Malaysia", 6120, null],
    ["SC", "Seychelles", 611, null],
    ["KR", "South Korea", 2543, null],
    ["ES", "Spain", 4388, null],
    ["TZ", "Tanzania", 6012, "2026-02-24"],
    ["TH", "Thailand", 6981, null],
    ["LK", "Sri Lanka", 3120, null],
    ["ZA", "South Africa", 7480, null],
    ["SJ", "Svalbard and Jan Mayen", 402, null],
    ["BR", "Brazil", 11250, null],
    ["MG", "Madagascar", 3311, null],
    ["IN", "India", 8875, null],
    ["MN", "Mongolia", 1404, null],
    ["IS", "Iceland", 512, null],
    ["EC", "Ecuador", 7902, null],
    ["GB", "United Kingdom", 4811, null],
    ["CR", "Costa Rica", 6230, null],
    ["NA", "Namibia", 2988, null],
    ["FI", "Finland", 1977, null],
    ["US", "United States", 9620, null],
    ["RO", "Romania", 2140, null],
    ["BW", "Botswana", 2402, null],
    ["GR", "Greece", 3122, null],
    ["GM", "Gambia", 1290, null],
    ["FO", "Faroe Islands", 288, null],
    ["NO", "Norway", 2433, null],
    ["MA", "Morocco", 2650, null],
  ] as [string, string, number, string | null][]
).map(([code, name, taxa, used]) => ({ code, name, taxa, used }));

// The library's disk: 9.0 TB, 88% full (yellow) by default. `?disk=ok` is green,
// `?disk=full` red, `?disk=small` has less room than the mock card needs, `?disk=none` no room at
// all, `?disk=nosize` gives no size, `?disk=edge` turns red with the card on it. `?disk=ok,small`
// has room until it is looked at again: each look (the drawer opening, Import pressed) goes one on.
const DISKS: Record<string, Disk | null> = {
  low: { free: 1.0503e12, total: 8.9996e12 },
  ok: { free: 3.2e12, total: 8.9996e12 },
  edge: { free: 4.8e11, total: 8.9996e12 },
  full: { free: 2.1e11, total: 8.9996e12 },
  small: { free: 4.12e10, total: 8.9996e12 },
  none: { free: 2e8, total: 8.9996e12 },
  nosize: null,
};
const disks = (params.get("disk") ?? "low").split(",").map((d) => (d in DISKS ? DISKS[d] : DISKS.low));
const storageNow = (disk: Disk | null): StorageStatus => {
  const root = "\\\\192.0.2.127\\media\\events";
  return params.get("storage") === "offline"
    ? { state: "offline", root, reason: "it doesn't answer", sinceMs: Date.now() - 4 * 60_000, disk }
    : { state: "online", root, reason: null, sinceMs: Date.now() - 3 * 3600_000, disk };
};
/** What the events' rejects take, in GB, by event: the egrets' come from their photos. */
const REJECTS_GB: Record<number, number> = { 102: 79.4, 4: 32.1, 104: 3.5, 107: 2.7, 3: 0.4 };
/** Every event's size: 38 MB a photo, 600 MB a clip, and the egrets' photos as they are. */
function sizesNow(): LibrarySizes {
  if (RELINK) {
    const events = relinkEvents.map((e, i) => ({ event: e.id, name: e.name, firstDay: e.firstDay, lastDay: e.lastDay, bytes: RELINK_GB[i] * 1e9, rejects: 0 }));
    const photos = events.reduce((n, e) => n + e.bytes, 0);
    return { events, photos, videos: 0, rejects: 0, recent: 1.01e12 };
  }
  const sum = (list: PhotoSummary[]) => list.reduce((n, p) => n + p.size, 0);
  const rejected = egretList.filter((p) => p.verdict === "reject");
  const events = [egrets, ...others, ...found]
    .filter((e) => !removed.has(e.id))
    .map((e) => ({
      event: e.id,
      name: e.name,
      firstDay: e.firstDay,
      lastDay: e.lastDay,
      bytes: (e.id === 1 ? sum(egretList) : e.photos * 38e6) + e.videos * 600e6,
      rejects: e.id === 1 ? sum(rejected) : (REJECTS_GB[e.id] ?? 0) * 1e9,
    }));
  const videos = [egrets, ...others, ...found].reduce((n, e) => n + e.videos * 600e6, 0);
  const rejects = events.reduce((n, e) => n + e.rejects, 0);
  return { events, photos: events.reduce((n, e) => n + e.bytes, 0) - videos - rejects, videos, rejects, recent: 1.01e12 };
}

/** A shoot day's photos from `first` to `last`, `n` of them spread between. */
function shot(first: string, last: string, n: number) {
  const [a, b] = [first, last].map((t) => Date.parse(`${t}Z`));
  const at = (i: number) => new Date(a + ((b - a) * i) / Math.max(1, n - 1)).toISOString().slice(0, 19);
  return { first, last, samples: Array.from({ length: n }, (_, i) => ({ index: 40 + i * 7, captured: at(i) })) };
}

const card: CardScan = {
  id: 1,
  path: "E:\\",
  camera: "ILCE-6700",
  photos: 1184,
  newPhotos: 1184,
  videos: 26,
  newVideos: 26,
  // The photos and the clips with their proxies and sidecars: 26 clips, 16.0 GB.
  newBytes: 1184 * 36_000_000 + 16_000_000_000,
  neededBytes: 1184 * 36_000_000 + 16_000_000_000,
  clearBytes: 1184 * 36_000_000 + 16_000_000_000,
  days: [
    { day: "2026-10-31", photos: 742, newPhotos: 742, videos: 9, newVideos: 9, bytes: 742 * 36_000_000 + 5_500_000_000, event: null, eventName: null, ...shot("2026-10-31T06:12:40", "2026-10-31T17:48:05", 8) },
    { day: "2026-11-01", photos: 442, newPhotos: 442, videos: 17, newVideos: 17, bytes: 442 * 36_000_000 + 10_500_000_000, event: null, eventName: null, ...shot("2026-11-01T22:40:00", "2026-11-02T02:10:00", 3) },
  ],
};

/** `?scenario=card-other`: a friend's A7R V card of the Kingfisher's 25 September (shot with the
 * A6700) and of the day after. The 25th is offered as a new event, joining the Kingfisher a choice. */
const cardOther: CardScan = {
  id: 2,
  path: "F:\\",
  camera: "ILCE-7RM5",
  photos: 512,
  newPhotos: 512,
  videos: 0,
  newVideos: 0,
  newBytes: 512 * 61_000_000,
  neededBytes: 512 * 61_000_000,
  clearBytes: 512 * 61_000_000,
  days: [
    {
      day: "2026-09-25",
      photos: 388,
      newPhotos: 388,
      videos: 0,
      newVideos: 0,
      bytes: 388 * 61_000_000,
      event: null,
      eventName: null,
      otherCamera: { id: 2, name: "Kingfisher", cameras: ["ILCE-6700"], cardCameras: ["ILCE-7RM5"] },
      ...shot("2026-09-25T07:05:00", "2026-09-25T11:31:00", 8),
    },
    { day: "2026-09-26", photos: 124, newPhotos: 124, videos: 0, newVideos: 0, bytes: 124 * 61_000_000, event: null, eventName: null, ...shot("2026-09-26T15:00:00", "2026-09-26T15:00:00", 1) },
  ],
};

/** The second card of the two-card scenarios. */
const cardTwo: CardScan = {
  id: 3,
  path: "F:\\",
  camera: "ILCE-6700",
  photos: 640,
  newPhotos: 640,
  videos: 0,
  newVideos: 0,
  newBytes: 640 * 36_000_000,
  neededBytes: 640 * 36_000_000,
  clearBytes: 640 * 36_000_000,
  days: [{ day: "2026-11-02", photos: 640, newPhotos: 640, videos: 0, newVideos: 0, bytes: 640 * 36_000_000, event: null, eventName: null, ...shot("2026-11-02T08:20:00", "2026-11-02T10:02:00", 5) }],
};

/** The cards whose photos are all in the library. */
const broughtIn = new Set<string>();

function scanOf(path: string): CardScan {
  const c = scenario === "card-other" ? cardOther : path === cardTwo.path ? cardTwo : card;
  if (!broughtIn.has(path)) return c;
  const days = c.days.map((d) => ({ ...d, newPhotos: 0, newVideos: 0, event: 22, eventName: "Mai Po", first: null, last: null, samples: [] }));
  return { ...c, newPhotos: 0, newVideos: 0, newBytes: 0, neededBytes: 0, days };
}

// The imports, one card after another, each event as the app sends it. A step every 250 ms moves the
// running card by what its speed copies (or clears) in that time.
const cardListeners: Record<string, ((payload: unknown) => void)[]> = {};
const CARD_EVENTS = ["cards", "import-progress", "card-clear", "import-done", "import-queue", "card-scan"];
const tellCards = (event: string, payload: unknown) => [...(cardListeners[event] ?? [])].forEach((h) => h(payload));

interface Run {
  scan: CardScan;
  /** Bytes copied, then cleared, and the time since the import began. */
  copied: number;
  cleared: number;
  ms: number;
  copiedMs: number;
  clears: boolean;
  stop: boolean;
  speed: () => { mbs: number | null; speed: string | null; slowSide: string | null };
  /** How much faster than `speed` it really goes. */
  times: number;
}
let running: Run | null = null;
let waitingCards: string[] = [];
let stepping: ReturnType<typeof setInterval> | null = null;
const tellQueue = () => tellCards("import-queue", { running: running?.scan.path ?? null, waiting: [...waitingCards] });

const steady = (mbs: number, slowSide: string | null = null) => () => ({ mbs, speed: mbs < 50 ? "slow" : mbs < 150 ? "medium" : "fast", slowSide });
/** None for the first 2 s, then Fast, Medium, and a slow spell with the card behind. */
function wandering(r: () => Run) {
  return () => {
    const t = r().ms / 1000;
    if (t < 2) return { mbs: null, speed: null, slowSide: null };
    const mbs = Math.max(4, 105 + 85 * Math.sin(t / 2.2) + 12 * Math.sin(t * 1.7));
    return steady(mbs, mbs < 50 ? "card" : null)();
  };
}

function begin(path: string, over: Partial<Run> = {}): Run {
  const run: Run = { scan: scanOf(path), copied: 0, cleared: 0, ms: 0, copiedMs: 0, clears: true, stop: false, speed: () => ({ mbs: null, speed: null, slowSide: null }), times: 1, ...over };
  if (over.speed === undefined) {
    // About 27 s for the first card's copy, and as long for its clear.
    run.speed = wandering(() => run);
    run.times = 58.6e9 / 27 / 100e6;
  }
  running = run;
  stepping ??= setInterval(step, 250);
  return run;
}

const photoName = (n: number) => `DSC${String(3753 + n).padStart(5, "0")}.ARW`;
const clipName = (n: number) => `C0${396 + n}.MP4`;

function tellRun(r: Run) {
  const { scan } = r;
  const photo = 36e6;
  const photos = scan.newPhotos * photo;
  const clip = scan.newVideos > 0 ? (scan.newBytes - photos) / scan.newVideos : 1;
  /** The file the bytes are in, 1-based: a photo, or a clip after them. */
  const at = (bytes: number) => (bytes < photos || scan.newVideos === 0 ? Math.min(scan.newPhotos, Math.floor(bytes / photo) + 1) : scan.newPhotos + Math.min(scan.newVideos, Math.floor((bytes - photos) / clip) + 1));
  const name = (n: number) => (n > scan.newPhotos ? clipName(n - scan.newPhotos) : photoName(n));
  if (r.copied < scan.newBytes) {
    const n = at(r.copied);
    const video = Math.max(0, n - scan.newPhotos);
    tellCards("import-progress", {
      card: scan.path,
      event: 1,
      file: Math.min(n, scan.newPhotos),
      files: scan.newPhotos,
      video,
      videos: scan.newVideos,
      bytesDone: r.copied,
      bytesTotal: scan.newBytes,
      current: name(n),
      ...r.speed(),
      elapsedMs: r.ms,
      clearBytes: r.clears ? scan.newBytes : 0,
    });
  } else {
    const n = at(r.cleared);
    const before = n > scan.newPhotos ? photos + (n - scan.newPhotos - 1) * clip : (n - 1) * photo;
    tellCards("card-clear", {
      card: scan.path,
      file: n,
      files: scan.newPhotos + scan.newVideos,
      current: name(n),
      bytesDone: before,
      bytesTotal: scan.newBytes,
      fileBytes: n > scan.newPhotos ? clip : photo,
      elapsedMs: r.ms,
      copiedMs: r.copiedMs,
    });
  }
}

function step() {
  const r = running;
  if (!r) return;
  r.ms += 250;
  // Its tag wanders; the copy itself holds its speed.
  const bytes = r.times === 1 ? (r.speed().mbs ?? 100) * 1e6 * 0.25 : 100e6 * r.times * 0.25;
  if (r.copied < r.scan.newBytes) {
    r.copied = Math.min(r.scan.newBytes, r.copied + bytes);
    r.copiedMs = r.ms;
  } else r.cleared += bytes;
  const over = r.copied >= r.scan.newBytes && (!r.clears || r.cleared >= r.scan.newBytes);
  if (!over && !r.stop) return tellRun(r);
  const { scan } = r;
  const whole = r.copied >= scan.newBytes;
  const photos = Math.min(scan.newPhotos, Math.floor(r.copied / 36e6));
  if (whole) broughtIn.add(scan.path);
  running = null;
  tellCards("import-done", {
    card: scan.path,
    imported: photos,
    skipped: 0,
    videosImported: whole ? scan.newVideos : 0,
    videosSkipped: 0,
    failed: [],
    stopped: whole ? null : "cancelled",
    events: [1],
    safeToEject: whole,
    cleared: over && r.clears ? scan.newPhotos : null,
    videosCleared: over && r.clears ? scan.newVideos : null,
    keptOnCard: [],
    clearStopped: null,
    photosLeft: 0,
    videosLeft: 0,
  });
  const next = waitingCards.shift();
  if (next) begin(next);
  tellQueue();
  if (next === undefined && stepping !== null) {
    clearInterval(stepping);
    stepping = null;
  }
}

function startImport(path: string) {
  if (running?.scan.path === path || waitingCards.includes(path)) throw `${path} is already importing`;
  if (running) waitingCards.push(path);
  else begin(path);
  tellQueue();
}

function cancelImport(path: string) {
  if (running?.scan.path === path) running.stop = true;
  else waitingCards = waitingCards.filter((p) => p !== path);
  tellQueue();
}

/** Puts the scenario's imports where they are, once the page listens. */
let cardsSet = false;
function setCards() {
  if (cardsSet) return;
  cardsSet = true;
  const E = card.path;
  const F = cardTwo.path;
  // An import in progress at each speed of the board.
  const speeds: Record<string, Run["speed"]> = {
    importing: steady(86),
    "importing-fast": steady(190),
    "importing-slow-usb2": steady(32, "usb2"),
    "importing-slow-card": steady(24, "card"),
    "importing-slow-library": steady(41, "library"),
    "importing-videos": steady(86),
    "importing-start": steady(86),
    "importing-keep": steady(86),
    "cards-importing": steady(86),
    "cards-pulled": steady(86),
    "cards-fresh": steady(86),
  };
  if (scenario in speeds) {
    const speed = speeds[scenario];
    const copied = scenario === "importing-videos" ? 1184 * 36e6 + 2.2 * (16e9 / 26) : scenario === "importing-start" ? 2 * 36e6 : 758 * 36e6;
    const ms = copied / 1e3 / (speed().mbs ?? 1);
    if (scenario === "cards-importing" || scenario === "cards-pulled") waitingCards = [F];
    tellRun(begin(E, { speed, copied, ms, clears: scenario !== "importing-keep" }));
  } else if (scenario === "clearing" || scenario === "cards-clearing") {
    const copiedMs = card.newBytes / 1e3 / 86;
    const cleared = 412 * 36e6;
    if (scenario === "cards-clearing") waitingCards = [F];
    tellRun(begin(E, { speed: steady(86), copied: card.newBytes, cleared, copiedMs, ms: copiedMs + cleared / 1e3 / 86 }));
  } else if (scenario === "import-finishes") {
    begin(E);
  } else if (scenario === "cards-done") {
    broughtIn.add(E);
    tellCards("import-done", { ...ending("done-all"), card: E });
    tellRun(begin(F, { speed: steady(86), copied: 120 * 36e6, ms: (120 * 36e3) / 86 }));
  } else if (scenario === "done" || scenario.startsWith("done-")) {
    if (scenario !== "done-left") broughtIn.add(E);
    tellCards("import-done", ending(scenario));
  } else return;
  tellQueue();
  if (scenario !== "cards-pulled") return;
  setTimeout(() => {
    tellCards("cards", [E]);
    cancelImport(F);
  }, 4000);
  setTimeout(() => {
    tellCards("cards", []);
    cancelImport(E);
  }, 8000);
  setTimeout(() => tellCards("cards", [E, F]), 12_000);
}

/** The import's endings: 1,196 photos on the card, 1,184 imported and 12 already there. And its 26
 * clips, all imported. */
function ending(which: string) {
  const ends: Record<string, { cleared: number | null; videosCleared: number | null; keptOnCard: string[]; clearStopped: string | null }> = {
    done: {
      cleared: 1195,
      videosCleared: 25,
      keptOnCard: [
        "E:\\DCIM\\100MSDCF\\DSC04580.ARW: is protected in the camera",
        "E:\\PRIVATE\\M4ROOT\\CLIP\\C0412.MP4: its proxy differs from its copy in the library",
      ],
      clearStopped: null,
    },
    "done-all": { cleared: 1196, videosCleared: 26, keptOnCard: [], clearStopped: null },
    "done-problem": { cleared: 412, videosCleared: 0, keptOnCard: [], clearStopped: "the card was removed" },
    "done-off": { cleared: null, videosCleared: null, keptOnCard: [], clearStopped: null },
    "done-left": { cleared: null, videosCleared: null, keptOnCard: [], clearStopped: null },
  };
  return {
    card: "E:\\",
    imported: 1184,
    skipped: 12,
    videosImported: 26,
    videosSkipped: 0,
    failed: [],
    stopped: null,
    events: [1],
    safeToEject: true,
    photosLeft: 0,
    videosLeft: 0,
    ...ends[which],
    ...(which === "done-left" ? { imported: 1130, videosImported: 0, photosLeft: 54, videosLeft: 26 } : {}),
  };
}

/** The burst (index) the engine isn't sure of: no keyword, three names to pick from. */
const UNSURE_SPECIES_BURST = 6;
const egret = (name: string, scientific: string, p: number, names?: SpeciesNames): Guess => ({
  name,
  scientific,
  family: "Ardeidae",
  order: "Pelecaniformes",
  class: "Aves",
  p,
  names: names ?? null,
});
/** The names table's entries for the mock's egrets (plan 2h); the reef heron has none. */
const NAMES: Record<string, SpeciesNames> = {
  little: { fr: "Aigrette garzette", zh: "白鹭", pinyin: "bái lù" },
  great: { fr: "Grande Aigrette", zh: "大白鹭", pinyin: "dà bái lù" },
  intermediate: { fr: "Aigrette intermédiaire", zh: "中白鹭", pinyin: "zhōng bái lù" },
  dimorphic: { fr: "Aigrette dimorphe", zh: null, pinyin: null },
};
/** A confident burst: Little egret, already written as the photos' keyword. */
const SURE_SPECIES = [
  egret("Little egret", "Egretta garzetta", 0.91, NAMES.little),
  egret("Dimorphic egret", "Egretta dimorpha", 0.05, NAMES.dimorphic),
  egret("Western reef heron", "Egretta gularis", 0.02),
];
/** The unsure burst's picker: two names with a names line, and one (the reef heron) without. */
const UNSURE_SPECIES = [
  egret("Great Egret", "Ardea alba", 0.46, NAMES.great),
  egret("Intermediate egret", "Ardea intermedia", 0.31, NAMES.intermediate),
  egret("Western reef heron", "Egretta gularis", 0.12),
];

/**
 * The egrets' 87 photos in the mockup's 11 bursts (9 bursts and 2 singles); photo 1 (DSC03933)
 * opens burst 5, where the checkpoint is. The first four bursts are decided, as in the mockup.
 * Every burst but the seventh has its species keyword (Little egret); the seventh is unsure.
 */
function egretPhotos(): PhotoSummary[] {
  const bursts: [string, number, number[]][] = [
    // start time, frames, kept frames
    ["08:42:12", 5, [0, 2, 3]],
    ["08:42:49", 10, [4]],
    ["08:42:53", 8, [0, 1, 5, 6]],
    ["08:43:03", 14, [9]],
    ["09:43:05", 8, []],
    ["09:44:26", 1, []],
    ["09:50:59", 7, []],
    ["09:58:08", 19, []],
    ["10:00:40", 10, []],
    ["10:00:45", 4, []],
    ["10:01:58", 1, []],
  ];
  const reasons = ["soft", "missed-focus", "soft-eye", "cut-off", "not-picked", "eye-closed", "obstructed"];
  const list: PhotoSummary[] = [];
  let n = 3896; // burst 5 starts at DSC03933
  bursts.forEach(([time, size, kept], b) => {
    const [h, m, s] = time.split(":").map(Number);
    for (let k = 0; k < size; k++, n++) {
      const at = new Date(2026, 4, 23, h, m, s, k * 120);
      const hms = `${String(at.getHours()).padStart(2, "0")}${String(at.getMinutes()).padStart(2, "0")}${String(at.getSeconds()).padStart(2, "0")}`;
      const decided = b < 4;
      const keep = kept.includes(k);
      list.push({
        id: b === 4 && k === 0 ? 1 : 1000 + n,
        name: `DSC0${n}.ARW`,
        original: `DSC0${n}.ARW`,
        captured: `2026-05-23T${hms.slice(0, 2)}:${hms.slice(2, 4)}:${hms.slice(4)}`,
        capturedMs: at.getTime(),
        camera: "ILCE-6700",
        lens: "FE 200-600mm F5.6-6.3 G OSS",
        iso: b === 4 ? (k < 4 ? 4000 : 5000) : 3200,
        exposure: b === 4 ? "0.0004" : "1/2500", // one time, in the two forms the catalog holds
        fNumber: 8,
        focalMm: 600,
        orientation: 1,
        af: [0.468, 0.461],
        burst: 100 + b,
        size: 34_000_000 + ((n * 7919) % 9) * 1_000_000,
        location: "event",
        verdict: decided ? (keep ? "keep" : "reject") : "undecided",
        stars: decided && keep ? 1 + ((k + b) % 4) : 0,
        reasons: decided && !keep ? [reasons[(n + b) % reasons.length]] : [],
        dxo: "auto",
        eye: null,
        species: b === UNSURE_SPECIES_BURST ? null : "Little egret",
      });
    }
  });
  list.find((p) => p.id === 1)!.verdict = "keep";
  list.find((p) => p.id === 1)!.stars = 5;
  const base = list.length;
  for (let copy = 1; list.length < BIG; copy++) {
    for (const p of list.slice(0, base)) {
      if (list.length >= BIG) break;
      list.push({
        ...p,
        id: copy * 100_000 + p.id,
        name: p.name.replace("_DSC", `_C${copy}DSC`),
        burst: p.burst! + copy * 100,
        capturedMs: p.capturedMs! + copy * 3_600_000,
      });
    }
  }
  return list;
}

const egretList = egretPhotos();
// `?scenario=threatened`: two of the egrets' bursts are a Vulnerable species.
if (scenario === "threatened")
  for (const p of egretList) if (p.burst === 100 || p.burst === 102) p.species = "Chinese egret";

/** The photos the mock's Export to sent (the hand-off lists report them as exported). */
const mockExported = new Set<number>();

/**
 * The DxO and Lightroom sections in mock mode: the egrets' keepers, split by ISO (Skip DxO takes one
 * off). `?handoff=empty` (no keepers), `nolr` (no Lightroom library), `busy` (Lightroom locked: as
 * last read), `changed` (its schema changed).
 */
function mockHandoff(): HandoffLists {
  const q = new URLSearchParams(location.search).get("handoff");
  const kept = q === "empty" ? [] : egretList.filter((p) => p.verdict === "keep");
  // The egret kept first (5★) is in Lightroom already.
  const inLr = kept.filter((p) => p.id === 1).map((p) => p.id);
  // DxO switched on: waiting for it whatever the ISO; switched off, or under the cut-off: straight to the editor.
  const on = kept.filter((p) => !inLr.includes(p.id) && p.dxo === "on");
  const straight = kept.filter((p) => !inLr.includes(p.id) && (p.dxo === "off" || (p.dxo === "auto" && (p.iso ?? 0) < 1600)));
  const keep = kept.filter((p) => !inLr.includes(p.id) && p.dxo === "auto");
  const tile = (p: (typeof egretList)[number], dng: boolean) => ({
    id: p.id, name: p.name, iso: p.iso, dxo: p.dxo as "auto" | "on" | "off", stars: p.stars,
    dng: dng ? p.name.replace(/\.ARW$/i, "-DxO_DeepPRIME XD3.dng") : null,
  });
  const group = (photos: HandoffGroup["photos"]): HandoffGroup[] =>
    photos.length ? [{ event: 1, title: "Mangrove egrets", day: "2026-05-23", photos }] : [];
  const hot = keep.filter((p, i) => (p.iso ?? 0) >= 1600 && i % 3 !== 0);
  const back = keep.filter((p, i) => (p.iso ?? 0) >= 1600 && i % 3 === 0);
  const toDxo = [...on, ...hot];
  const toLr = [...back.map((p) => tile(p, true)), ...straight.map((p) => tile(p, false))];
  return {
    waitingDxo: group(toDxo.map((p) => tile(p, false))),
    waitingLightroom: group(toLr),
    counts: { waitingDxo: toDxo.length, backFromDxoToday: back.length, waitingLightroom: toLr.length, inLightroom: 230 },
    inLightroomIds: inLr,
    // Three keepers sent before (no DNG, not in the editor), and whatever export_to sent since.
    exportedIds: [...new Set([...straight.slice(0, 3).map((p) => p.id), ...mockExported])].filter((id) => kept.some((p) => p.id === id)),
    lightroom:
      q === "nolr"
        ? { found: false, syncedAt: null, error: null, problem: "missing" }
        : q === "changed"
          ? { found: false, syncedAt: null, error: "Lightroom changed how it stores its library: `assets` has [\"docId\"]", problem: "changed" }
          : {
              found: true,
              syncedAt: new Date(Date.now() - 3 * 86400e3).toISOString(),
              error: q === "busy" ? "database is locked" : null,
              problem: q === "busy" ? "busy" : null,
            },
    unplaced: [],
    nasOffline: false,
  };
}
/** One entry per action (Enter on a burst is one): the photos as they were before it. */
const history: { undo: PhotoSummary[][]; redo: PhotoSummary[][] } = { undo: [], redo: [] };

/** The mock's version of `apply` in pickadee-library's decisions.rs. */
// ----- Export to -----------------------------------------------------------------------------------
// What a computer with a few photo programs would list. `?export=new` starts with nothing exported yet
// (no quick actions) and nothing remembered.
const EXPORT_FOUND: [string, string, boolean][] = [
  ["lightroom", "Adobe Lightroom", false],
  ["pureraw", "DxO PureRAW 6", true],
  ["fastraw", "Fast RAW Viewer", false],
];
const exportMemory = new Map<string, { uses: number; version: ExportVersion | null }>(
  new URLSearchParams(location.search).get("export") === "new"
    ? []
    : [
        ["lightroom", { uses: 5, version: null }],
        ["pureraw", { uses: 3, version: null }],
      ],
);
let exportChosen = false;
function exportList(): ExportProgram[] {
  const all: [string, string, boolean, boolean][] = EXPORT_FOUND.map(([id, name, denoiser]) => [id, name, denoiser, false]);
  if (exportChosen) all.push(["rawtherapee", "RawTherapee", false, true]);
  return all
    .sort((a, b) => a[1].toLowerCase().localeCompare(b[1].toLowerCase()))
    .map(([id, name, denoiser, chosen]) => {
      const r = exportMemory.get(id);
      return { id, name, chosen, denoiser, original: r?.version === "original", decided: (r?.version ?? null) !== null, uses: r?.uses ?? 0 };
    });
}
/** The photos of `ids` whose denoised version is back (the hand-off lists know). */
const denoisedOf = (ids: number[]) => {
  const back = new Set(mockHandoff().waitingLightroom.flatMap((g) => g.photos.filter((t) => t.dng).map((t) => t.id)));
  return ids.filter((id) => back.has(id));
};

/** As the app (commands.rs, `keep_with`): a suggestion without stars keeps the photo and leaves its stars alone. */
const keepWith = (stars: number): Change => (stars ? { kind: "stars", stars } : { kind: "verdict", verdict: "keep" });

function applyChange(p: PhotoSummary, c: Change): PhotoSummary {
  const n = { ...p, reasons: [...p.reasons] };
  if (c.kind === "verdict" && c.verdict === "keep") Object.assign(n, { verdict: "keep", reasons: [] });
  else if (c.kind === "verdict" && c.verdict === "reject") Object.assign(n, { verdict: "reject", stars: 0 });
  else if (c.kind === "clear" || c.kind === "verdict") Object.assign(n, { verdict: "undecided", stars: 0, reasons: [] });
  else if (c.kind === "stars") {
    n.stars = Math.min(5, c.stars);
    if (n.stars > 0 && n.verdict !== "keep") Object.assign(n, { verdict: "keep", reasons: [] });
  } else if (c.kind === "reasons") Object.assign(n, { verdict: "reject", stars: 0, reasons: c.reasons });
  else if (c.kind === "dxo") n.dxo = c.dxo;
  return n;
}

function replace(p: PhotoSummary): PhotoSummary {
  const i = egretList.findIndex((x) => x.id === p.id);
  if (i >= 0) egretList[i] = p;
  return p;
}

/** Whether a change changed the decision (the app logs only those). */
const decisionChanged = (a: PhotoSummary, b: PhotoSummary) =>
  a.verdict !== b.verdict || a.stars !== b.stars || a.dxo !== b.dxo || a.reasons.join("+") !== b.reasons.join("+");

/**
 * A group action (K or X on a selection, a restored group), as the app's `decide_many`: checked
 * whole before anything changes, then the photos change and the ones that did make one history
 * entry. Returns the photos given, in order.
 */
function recordGroup(changes: readonly (readonly [PhotoSummary, PhotoSummary])[]): PhotoSummary[] {
  const changed = changes.filter(([before, after]) => decisionChanged(before, after)).map(([before]) => before);
  if (changed.length) {
    history.undo.push(changed);
    history.redo = [];
  }
  return changes.map(([, after]) => replace(after));
}

/**
 * The egrets' scenes (scenes.rs's rules, by hand): the first four bursts on the mudflat, three of a
 * grey heron, three more egrets in the reeds, and an empty frame. The user's moves, by burst: to
 * another burst's scene, or out on their own ("m<n>").
 */
const SCENE_OF = ["a", "a", "a", "a", "b", "b", "b", "c", "c", "c", "d"];
const SCENE_NAME: Record<string, string> = { a: "Little egret", b: "Grey heron", c: "Little egret", d: "No animal · 10:01" };
const sceneMoves = new Map<number, number | string>();
let madeScenes = 0;
function mockScenes(): Scene[] {
  const bursts = egretBursts();
  const base = new Map(bursts.map((b, i) => [b.id, SCENE_OF[i % SCENE_OF.length]]));
  const keyOf = (id: number): string => {
    const m = sceneMoves.get(id);
    if (typeof m === "string") return m;
    if (typeof m === "number" && m !== id) return keyOf(m);
    return base.get(id)!;
  };
  const out = new Map<string, Scene>();
  for (const b of bursts) {
    const key = keyOf(b.id);
    const time = (ms: number | null) => (ms === null ? "" : new Date(ms).toTimeString().slice(0, 5));
    let s = out.get(key);
    if (!s) {
      const first = egretList.find((p) => p.id === b.photos[0]);
      s = { key, label: SCENE_NAME[key] ?? (first?.species || "New scene"), bursts: [], from: time(b.firstMs), to: "", movedIn: 0, anchor: b.photos[0] };
      out.set(key, s);
    }
    s.bursts.push(b.id);
    s.to = time(b.firstMs);
    if (typeof sceneMoves.get(b.id) === "number" && key !== base.get(b.id)) s.movedIn++;
  }
  return [...out.values()];
}
function mockMoveToScene(photos: number[], target: number | null): Scene[] {
  const burstOf = (photo: number) => egretList.find((p) => p.id === photo)?.burst ?? null;
  const to: number | string = target === null ? `m${++madeScenes}` : burstOf(target)!;
  for (const p of photos) {
    const b = burstOf(p);
    if (b !== null) sceneMoves.set(b, to);
  }
  return mockScenes();
}

function egretBursts(): BurstSummary[] {
  const out: BurstSummary[] = [];
  for (const p of egretList) {
    let b = out[out.length - 1];
    if (!b || b.id !== p.burst) {
      b = { id: p.burst!, position: out.length, photos: [], decided: 0, kept: 0, firstMs: p.capturedMs };
      out.push(b);
    }
    b.photos.push(p.id);
    b.decided += p.verdict !== "undecided" ? 1 : 0;
    b.kept += p.verdict === "keep" ? 1 : 0;
  }
  return out;
}

/** Where the mock picture's bird has its eye, as fractions of the picture (see `imageUrl`). */
const EYE: [number, number] = [372 / 600, 144 / 400];
/** The mock picture's bird, from its tail and legs to its beak, as fractions of the picture. */
const BIRD_BOX: [number, number, number, number] = [196 / 600, 128 / 400, 450 / 600, 350 / 400];

/**
 * The mock engine's order of a burst of `n` frames, by position k: the pick (k = 1), then k = 2,
 * 3, 5, 0, 6, 7 …; k = 4 has no place while it is still waiting, and comes last once measured.
 * A frame's rank is its place in this order, so short bursts have no gaps.
 */
function mockOrder(n: number, fourMeasured: boolean, failed: number | null): number[] {
  const rest = Array.from({ length: Math.max(0, n - 6) }, (_, i) => i + 6);
  return [1, 2, 3, 5, 0, ...rest, ...(fourMeasured ? [4] : [])].filter((k) => k < n && k !== failed);
}

/** The waiting frames (k = 4 of each burst of five or more) are measured about 4 s after the page loads. */
let fourMeasured = false;
/** The 7-frame burst (index 6): its last frame the engine couldn't read, so Enter leaves it undecided. */
const FAILED_BURST = 6;

/**
 * The engine's view of the egrets, in two piles as the engine makes them. In each burst the
 * second frame is the pick (Keep 4★, rank 1; the first frame of burst 5 is already decided), the
 * fourth a soft-eye check Reject, the third Unsure (it touches the frame edge, 3★, Keep pile), the
 * fifth still waiting (no rank) until about 4 s after the page loads (then a 3★ Keep, ranked
 * last), and the others 3★ Keeps: every frame no check rejects stays a keeper. Ranks follow
 * `mockOrder`. Singles are 3★ keeps in the Keep pile, unranked; the last one's eye wasn't found
 * (`NO_EYE_BURST`), so it has no eye window nor crop. Two doubts stay for the Unsure filter: the
 * single of burst index 5 is Unsure (cut off, 3★, Keep pile), and the pick of the 19-frame burst
 * (index 7) is a doubted pick (Unsure, overexposed, 4★, Keep pile, pick, rank 1). The last frame of
 * the 7-frame burst (index 6) failed: no facts, no rank. With `?jpeg` they are raws judged on the
 * camera's JPEG, with `?jpeg=small` on one too small for their sharpness.
 */
function egretAssessments(): PhotoAssessment[] {
  const bursts = new Map<number, PhotoSummary[]>();
  for (const p of egretList) bursts.set(p.burst!, [...(bursts.get(p.burst!) ?? []), p]);
  const facts = (edges: string[] = []): FactsView => ({
    detector: "yolo11s-640",
    subject: "bird",
    rule: "af",
    subjectArea: 0.18,
    subjectBox: BIRD_BOX,
    edges,
    eyeModel: "learned-eye 2026-12-24",
    eyesSeen: 1,
    eye: EYE,
    eyeWindowPx: 160,
    clippedSubject: 0.004,
    onJpeg: params.has("jpeg"),
    smallJpeg: params.get("jpeg") === "small",
  });
  const out: PhotoAssessment[] = [];
  [...bursts.values()].forEach((frames, b) => {
    const sure = b !== UNSURE_SPECIES_BURST;
    const species = { species: sure ? SURE_SPECIES : UNSURE_SPECIES, speciesConfident: sure };
    frames.forEach((p, k) => {
      const done = (suggestion: Suggestion, a: Partial<Assessment>, f = facts()) =>
        out.push({
          photo: p.id,
          status: "done",
          facts: f,
          assessment: {
            suggestion,
            subjectVsBest: null,
            eyeVsBest: null,
            eyeVsSubject: 0.6,
            subjectVsBackground: 4.8,
            eyeSoft: false,
            ...species,
            rank: null,
            pick: false,
            pile: suggestion.verdict === "reject" ? "reject" : "keep",
            ...a,
          },
        });
      const failed = b === FAILED_BURST ? frames.length - 1 : null;
      // As the app's engine: while the pick is measured again, the burst is ranked without it and
      // the next frame becomes the pick (Cull holds the burst as it was meanwhile).
      const pickAway = frames.length > 2 && remeasuring.has(frames[1].id);
      const order = mockOrder(frames.length, fourMeasured, failed);
      const rank = order.indexOf(k) + 1;
      // A frame after the pick that no check rejects stays a keeper.
      const alsoKept = (why: string[], a: Partial<Assessment>) =>
        done({ verdict: "keep", reasons: [], stars: 0, why }, { rank, ...a });
      if (frames.length === 1 && b === 5) {
        done({ verdict: "unsure", reasons: ["cut-off"], stars: 0, why: ["Subject touches the frame edge"] }, {}, facts(["top"]));
      } else if (frames.length === 1 && b === NO_EYE_BURST) {
        // The head turned away: the eye model saw no eye, so there is no eye window nor crop.
        const hidden: FactsView = { ...facts(), eyesSeen: 0, eye: null, eyeWindowPx: null };
        done({ verdict: "keep", reasons: [], stars: 0, why: ["Passes every check"] }, { eyeVsSubject: null }, hidden);
      } else if (frames.length === 1) {
        done({ verdict: "keep", reasons: [], stars: 0, why: ["Passes every check"] }, {});
      } else if (k === 1 && b === 7) {
        const why = ["Sharpest eye in the burst", "12% of the subject clipped"];
        done({ verdict: "unsure", reasons: ["overexposed"], stars: 0, why }, { subjectVsBest: 1, eyeVsBest: 1, rank: 1, pick: true });
      } else if (k === 1 || (pickAway && k === 2)) {
        done({ verdict: "keep", reasons: [], stars: 0, why: ["Sharpest subject in the burst"] }, { subjectVsBest: 1, eyeVsBest: 1, rank: 1, pick: true });
      } else if (k === 2) {
        const why = ["Eye at 81% of the pick's", "Subject touches the frame edge"];
        done({ verdict: "unsure", reasons: ["cut-off"], stars: 0, why }, { subjectVsBest: 0.84, eyeVsBest: 0.81, rank }, facts(["top"]));
      } else if (k === 3) {
        const why = ["Eye 0.02× as sharp as the body"];
        done({ verdict: "reject", reasons: ["soft-eye"], stars: 0, why }, { subjectVsBest: 0.78, eyeVsBest: 0.07, eyeVsSubject: 0.02, eyeSoft: true, rank });
      } else if (k === 4 && !fourMeasured) {
        out.push({ photo: p.id, status: "waiting", assessment: null, facts: null });
      } else if (k === failed && !analysedAgain.has(p.id)) {
        out.push({ photo: p.id, status: "failed", assessment: null, facts: null, error: "the engine stopped on this photo" });
      } else {
        const v = k === 4 ? 0.52 : Math.max(0.55, 0.92 - 0.05 * k);
        alsoKept([`Eye at ${Math.round((v - 0.03) * 100)}% of the pick's`], { subjectVsBest: v, eyeVsBest: v - 0.03 });
      }
    });
  });
  // As the app's engine: a photo with the user's eye mark is measured at the mark (a window of
  // its own when the model found no eye); one being measured again has no result meanwhile.
  return out.map((a) => {
    if (remeasuring.has(a.photo)) return { photo: a.photo, status: "waiting", assessment: null, facts: null };
    const eye = egretList.find((p) => p.id === a.photo)?.eye ?? null;
    if (a.facts?.smallJpeg && a.assessment) a.assessment = { ...a.assessment, subjectVsBest: null, eyeVsBest: null, eyeVsSubject: null, subjectVsBackground: null };
    return a.facts && eye ? { ...a, facts: { ...a.facts, eye, eyeWindowPx: a.facts.eyeWindowPx ?? 120 } } : a;
  });
}

/** The second single (10:01:58): the model found no eye, so E and a click give it one. */
const NO_EYE_BURST = 10;

/** Photos whose eye mark changed and that the mock engine is measuring again. */
const remeasuring = new Set<number>();
/** Failed photos sent back to the engine (Analyse again): measured like the others on the next read. */
const analysedAgain = new Set<number>();
const tellEngine = () => {
  for (const h of engineListeners) for (const event of [1, ...WITH_EGRETS]) h({ event });
};

/**
 * After an eye mark comes, goes, or is undone or redone, as the app: the photo's result is cleared
 * at once, with no word to Cull (which flags it itself), and the engine measures it again about
 * 3 s later and only then says so.
 */
function remeasureSoon(photo: number) {
  remeasuring.add(photo);
  assessmentList = egretAssessments();
  // Another change within the 3 s starts the measuring over.
  clearTimeout(remeasureTimers.get(photo));
  remeasureTimers.set(
    photo,
    setTimeout(() => {
      remeasureTimers.delete(photo);
      remeasuring.delete(photo);
      assessmentList = egretAssessments();
      tellEngine();
    }, 3000),
  );
}
const remeasureTimers = new Map<number, ReturnType<typeof setTimeout>>();

let assessmentList = egretAssessments();
/** Cull's "engine" listeners: told when the waiting frames have been measured, as the app's engine does. */
const engineListeners: ((payload: unknown) => void)[] = [];
const handoffListeners: ((payload: unknown) => void)[] = [];
setTimeout(() => {
  fourMeasured = true;
  assessmentList = egretAssessments();
  for (const h of engineListeners) for (const event of [1, ...WITH_EGRETS]) h({ event });
}, 4000);

/** The egrets' card, with the stepper counted from the mock's decisions. */
function egretCard(): EventCard {
  const decided = egretList.filter((p) => p.verdict !== "undecided").length;
  const marked = egretList.filter((p) => p.verdict === "reject" && p.location === "event").length;
  const moved = egretList.filter((p) => p.location === "rejects").length;
  const rejects = marked ? `${marked} marked so far` : moved ? `${moved} in _Rejects` : "Waiting";
  const n = egretList.length;
  return {
    ...egrets,
    photos: n,
    keepers: egretList.filter((p) => p.verdict === "keep").length,
    videos: mockClips.length,
    flow: flow(2, decided / n, [`${n} copied, verified`, "", `${decided} of ${n} decided`, rejects, "", ""]),
  };
}

// ----- "Rescan folders" ----------------------------------------------------------------------------
// `?scenario=rescan`: the first rescan of an event showing the egrets finds their `others` folder
// renamed to `_Rejects`: 12 undecided frames of the eighth burst and a keeper of the first move
// into it (the keeper was decided by hand, so it stays a keeper: a conflict), 3 new frames end the
// last burst and one frame is gone; later rescans find nothing. `?scenario=rescan-offline`: the
// folder can't be reached. Otherwise a rescan finds nothing. Each takes a moment, as listing a NAS.

const RESCAN_OFFLINE = "The event's folder can't be reached (is the NAS on?). Nothing was changed.";
const NO_CHANGE = { moved: 0, toRejects: 0, outOfRejects: 0, fromEvents: 0, renamed: 0, merged: 0, copies: 0, added: 0, missing: 0, returned: 0, conflicts: 0, videosAdded: 0, videosMoved: 0, videosMissing: 0, videosReturned: 0 };
let rescanned = false;

/** Any other event's rescan: nothing changed (or the folder out of reach). */
function rescanEgretsNone() {
  if (scenario === "rescan-offline") throw RESCAN_OFFLINE;
  return NO_CHANGE;
}

function rescanEgrets() {
  const none = rescanEgretsNone();
  if (scenario !== "rescan" || rescanned) return none;
  rescanned = true;
  const intoRejects = egretList.filter((p) => p.burst === 107 && p.verdict === "undecided").slice(0, 12);
  intoRejects.forEach((p) => replace({ ...p, location: "rejects", verdict: "reject", stars: 0, reasons: [] }));
  const kept = egretList.find((p) => p.burst === 100 && p.verdict === "keep")!;
  replace({ ...kept, location: "rejects" });
  const gone = egretList.findIndex((p) => p.burst === 105);
  egretList.splice(gone, 1);
  const last = egretList[egretList.length - 1];
  for (let k = 1; k <= 3; k++) {
    const n = 4100 + k;
    egretList.push({ ...last, id: 5000 + k, name: `DSC0${n}.ARW`, original: `DSC0${n}.ARW`, capturedMs: last.capturedMs! + k * 120, verdict: "undecided", stars: 0, reasons: [], species: null });
  }
  return { ...none, moved: intoRejects.length + 1, toRejects: intoRejects.length + 1, added: 3, missing: 1, conflicts: 1 };
}

// `?firstrun` starts from the app's defaults (config.rs): no library, Pickadee's own data folder, no
// DxO or Lightroom program.
const fresh = params.has("firstrun");
const freshData = String.raw`C:\Users\you\AppData\Local\Pickadee Data`;
let settingsValue: Settings = {
  library: fresh ? "" : String.raw`\\192.0.2.127\media\events`,
  data: fresh ? freshData : String.raw`D:\Pickadee\data`,
  iso_cutoff: 1600,
  accent: "#dcae7c",
  models: fresh ? `${freshData}\\models` : String.raw`D:\Pickadee\models`,
  lightroom_library: "",
  dxo_output: "",
  write_sidecars: true,
  import_videos: true,
  clear_card_after_import: true,
  // `?names=zh,en` starts with another order (Settings, General).
  species_names: (params.get("names") ?? "en,fr,zh").split(","),
  local_copies_gb: 20,
  suggest: { keep_from: fresh ? 60 : 0, stars_from: null },
};

const suggestListeners: ((payload: unknown) => void)[] = [];
/** As the app's engine (suggest.rs, `Choice`): the user's lines over the stored suggestions. */
function withLines(a: PhotoAssessment): PhotoAssessment {
  const { keep_from, stars_from } = settingsValue.suggest;
  const x = a.assessment;
  if (!x || x.eyeVsBest === null || x.pile === "reject") return a;
  const percent = Math.round(x.eyeVsBest * 100);
  if (percent < keep_from) {
    const why = [`Eye at ${percent}% of the burst's sharpest`];
    return { ...a, assessment: { ...x, pile: "reject", suggestion: { verdict: "reject", reasons: ["soft-eye"], stars: 0, why } } };
  }
  const stars = stars_from ? 1 + stars_from.filter((s) => percent >= s).length : x.suggestion.stars;
  return { ...a, assessment: { ...x, suggestion: { ...x.suggestion, stars } } };
}

/** The photo's assessment as the screen shows it, which Space and Enter take. */
const assessedOf = (id: number): Assessment | null | undefined => assessmentList.filter((a) => a.photo === id).map(withLines)[0]?.assessment;

/** As the app (config::check_folders): the library and data folders are full paths. */
function fullPaths(s: Settings) {
  if (!isFullPath(s.library)) throw LIBRARY_PATH;
  if (!isFullPath(s.data)) throw DATA_PATH;
}

/** Under `?big`, the checkpoint is a keeper three quarters down, so the grid opens scrolled deep. */
const bigKeepers = egretList.filter((p) => p.verdict === "keep");
const resume = {
  event: 1,
  step: "cull",
  photo: BIG ? (bigKeepers[Math.floor(bigKeepers.length * 0.75)]?.id ?? 1) : 1,
  filter: "undecided",
  zoom: "eye" as const,
  comparePin: null,
};

/** The open tabs, as `save_open_tabs` last stored them. */
let openTabs: { events: number[]; active: number | null } =
  scenario === "tabs"
    ? { events: [1, 2, 3], active: 1 }
    : scenario === "tabs8"
      ? { events: [2, 3, 4, 5, 6, 7, 8, 1], active: 1 }
      : scenario === "tabs-home"
        ? { events: [1, 2, 22], active: null }
        : { events: [], active: null };
/** Found events that show the egrets' photos in Cull and Rejects: Raja Ampat (read only) and the Camargue (writing on). */
const WITH_EGRETS = [108, 113];
const egretsOf = (id: unknown) => id === 1 || WITH_EGRETS.includes(id as number) || (id as number) > 200;

// ----- The event's clips (the Videos view) -------------------------------------------------------------
// Twelve clips of the egrets event over two days (26 and 28 November): three without a proxy (5, 8 and
// 12), clip 9 a found one among the rejects, clip 10 a Pickadee one already in `_Rejects`, and clip 12's files
// aren't there (`videoUrl`), so the view shows "Pickadee can't play this video".

const clipOf = (
  id: number,
  captured: string,
  seconds: number,
  verdict: VideoSummary["verdict"],
  stars: number,
  o: Partial<VideoSummary> = {},
): VideoSummary => {
  const name = `C${String(400 + id).padStart(4, "0")}`;
  return {
    id,
    name,
    original: `${name}.MP4`,
    captured,
    capturedMs: Date.parse(`${captured}Z`),
    durationMs: seconds * 1000 + 120,
    size: seconds * 14_000_000,
    camera: id >= 11 ? "HERO13 Black" : "ILCE-7RM6",
    lens: id >= 11 ? null : "FE 400-800mm F6.3-8 G OSS",
    hasProxy: ![5, 8, 12].includes(id),
    origin: "imported",
    location: "event",
    verdict,
    stars,
    ...o,
  };
};
const mockClips: VideoSummary[] = [
  clipOf(1, "2026-11-26T09:04:24", 9, "keep", 3),
  clipOf(2, "2026-11-26T09:12:07", 14, "undecided", 0),
  clipOf(3, "2026-11-26T09:31:50", 6, "reject", 0),
  clipOf(4, "2026-11-26T16:48:02", 22, "keep", 5),
  clipOf(5, "2026-11-28T08:48:42", 63, "undecided", 0),
  clipOf(6, "2026-11-28T08:55:19", 11, "keep", 0),
  clipOf(7, "2026-11-28T09:20:33", 8, "reject", 2),
  clipOf(8, "2026-11-28T10:02:11", 31, "undecided", 0),
  clipOf(9, "2026-11-28T10:41:56", 17, "reject", 0, { origin: "found" }),
  clipOf(10, "2026-11-28T11:15:40", 12, "reject", 1, { location: "rejects" }),
  clipOf(11, "2026-11-28T13:27:08", 45, "undecided", 0),
  clipOf(12, "2026-11-28T15:09:30", 7, "undecided", 0),
];
/** Per event, the clip decisions to take back and to redo: each entry is a clip as it was. */
const videoHistory = new Map<number, { undo: VideoSummary[]; redo: VideoSummary[] }>();
const videoStacks = (event: number) => {
  let h = videoHistory.get(event);
  if (!h) videoHistory.set(event, (h = { undo: [], redo: [] }));
  return h;
};
const clipNow = (id: number) => mockClips.find((c) => c.id === id)!;
const setClip = (c: VideoSummary) => {
  mockClips[mockClips.findIndex((x) => x.id === c.id)] = c;
  return { ...c };
};

function cardOf(id: number): EventCard | undefined {
  const r = relinkEvents.find((e) => e.id === id);
  if (RELINK && r) return { ...r };
  const f = found.find((e) => e.id === id);
  if (f) return { ...f };
  return id === 1 ? egretCard() : [...others, maiPo].find((e) => e.id === id);
}
// ----- "Add a folder" (spec §5.1) --------------------------------------------------------------------
// The library's top level is the events' folders and a hidden `_friends`; Morocco's folder holds two
// trips (making one an event takes its photos from Morocco's), `_friends` holds a friend's day.

const LIBRARY = String.raw`\\192.0.2.127\media\events`;
const SUBFOLDERS: Record<string, string[]> = {
  "2017_morocco": ["Merzouga dunes", "Atlas"],
  _friends: ["2026-09-25 Anna"],
};
const baseName = (p: string) => p.replace(/[\\]+$/, "").split("\\").pop() ?? p;
const refOf = (e: EventCard): EventRef => ({ id: e.id, name: e.name, firstDay: e.firstDay });

function libraryListing(path: string | null, events: EventCard[]): FolderListing {
  const at = (path ?? LIBRARY).replace(/[\\]+$/, "");
  const low = at.toLowerCase();
  if (low !== LIBRARY.toLowerCase() && !low.startsWith(LIBRARY.toLowerCase() + "\\")) throw "Only a folder inside the library can be an event.";
  const parts = at.slice(LIBRARY.length).split("\\").filter(Boolean);
  // Mai Po's folder is made by its first import.
  const eventAt = (p: string) => events.find((e) => e !== maiPo && e.folder.toLowerCase() === p.toLowerCase());
  const names =
    parts.length === 0
      ? [...events.filter((e) => e !== maiPo).map((e) => baseName(e.folder)), "_friends"]
      : (SUBFOLDERS[parts.join("\\").toLowerCase()] ?? []);
  const trail = [{ name: "events", path: LIBRARY }, ...parts.map((n, i) => ({ name: n, path: [LIBRARY, ...parts.slice(0, i + 1)].join("\\") }))];
  let here: FolderPick | null = null;
  if (parts.length > 0) {
    const m = /^(\d{4})(?:-(\d{2}))?(?:-(\d{2}))?(?:[_ -](.*))?$/.exec(parts[parts.length - 1]);
    const day = m ? `${m[1]}-${m[2] ?? "01"}-${m[3] ?? "01"}` : dayFromToday(0);
    const name = m ? (m[4] ?? "") : parts[parts.length - 1];
    const own = eventAt(at);
    const top = parts.length > 1 ? eventAt([LIBRARY, parts[0]].join("\\")) : undefined;
    here = {
      name,
      day,
      dated: !!m,
      event: own ? refOf(own) : null,
      splits: !own && top && top.origin === "found" ? refOf(top) : null,
      refusal: own
        ? `This folder is the event ${own.name ? `“${own.name}”` : own.firstDay} already.`
        : top && top.origin !== "found"
          ? `It is inside “${top.name}”, an event Pickadee made: its photos are that event's.`
          : null,
    };
  }
  return {
    root: LIBRARY,
    path: at,
    trail,
    folders: [...new Set(names)]
      .sort((a, b) => b.toLowerCase().localeCompare(a.toLowerCase()))
      .map((n) => {
        const p = `${at}\\${n}`;
        const e = eventAt(p);
        return { name: n, path: p, event: e ? refOf(e) : null };
      }),
    here,
  };
}

// "Locate folder": the library's folders (or this computer's drives), and what each would give the event.
const LOCATE: Record<string, string[]> = {
  "": ["2026", "2025", "2026-09_Birding"],
  "2026": ["Hills and views", "All of it", "Counting", "Somewhere else", "ElmPark2"],
  "2026\\hills and views": ["_Rejects", "camera", "Video"],
};
const elmPark2: EventRef = { id: 207, name: "ElmPark2", firstDay: "2026-09-12" };

function locateListing(path: string | null, pc: boolean): LocateListing {
  const at = path?.replace(/[\\]+$/, "") ?? null;
  if (pc) {
    const parts = at?.split("\\") ?? [];
    const names = at === null ? ["C:", "D:"] : parts.length === 1 ? ["Photos"] : [];
    return {
      trail: [{ name: "This computer", path: null }, ...parts.map((name, i) => ({ name, path: parts.slice(0, i + 1).join("\\") }))],
      path: at,
      folders: names.map((name) => ({ name, path: at === null ? name : `${at}\\${name}`, event: null })),
    };
  }
  const here = at ?? LIBRARY;
  const parts = here.slice(LIBRARY.length).split("\\").filter(Boolean);
  return {
    trail: [{ name: "events", path: LIBRARY }, ...parts.map((name, i) => ({ name, path: [LIBRARY, ...parts.slice(0, i + 1)].join("\\") }))],
    path: here,
    folders: (LOCATE[parts.join("\\").toLowerCase()] ?? []).map((name) => ({ name, path: `${here}\\${name}`, event: name === elmPark2.name ? elmPark2 : null })),
  };
}

function locateCounts(event: number, path: string): LocateCheck | Promise<never> {
  const total = cardOf(event)?.photos ?? 0;
  const name = baseName(path);
  if (name === "Counting") return new Promise(() => {});
  const photos = name === "All of it" ? total : name === "Hills and views" || name === elmPark2.name ? total - 8 : 0;
  const videos = name === "All of it" ? 2 : 0;
  return { photos, photosTotal: total, videos, videosTotal: videos, joins: name === elmPark2.name ? name : null, refusal: null };
}

/** The event is found again at `folder`. */
function foundAgain(e: EventCard | undefined, folder: string) {
  if (e) Object.assign(e, { folder, missing: false, away: false, offer: null });
}
const offered = (offer: unknown) => relinkEvents.find((e) => e.offer?.id === offer);

/** "library-check": who listens to its progress. */
const checkListeners: ((payload: unknown) => void)[] = [];

function libraryCheck(path: string, events: number): LibraryCheck | Promise<LibraryCheck> {
  if (scenario === "empty" || scenario === "empty-card") return { total: 0, same: 0, elsewhere: 0, missing: [] };
  const total = RELINK ? 143 : events;
  if (scenario === "relink-unreachable") return Promise.reject("This folder can't be reached.");
  if (scenario === "relink-checking") {
    setTimeout(() => checkListeners.forEach((h) => h({ done: 64, total })), 100);
    return new Promise(() => {});
  }
  if (scenario === "relink-none-found" || /music/i.test(path)) return { total, same: 0, elsewhere: 0, missing: Array.from({ length: total }, (_, i) => `Event ${i + 1}`) };
  if (!RELINK || scenario === "relink-same") return { total, same: total, elsewhere: 0, missing: [] };
  return { total, same: 110, elsewhere: 31, missing: ["EastBayViewFromHill", "ElmPark"] };
}

/** Events removed from Pickadee this session ("Remove from Pickadee"), with when; `?removed` starts with
 * Little grebe removed. */
const removed = new Map<number, string>(params.has("removed") ? [[5, new Date(Date.now() - 3_600_000).toISOString()]] : []);
const shownOnly = (events: EventCard[]) => events.filter((e) => !removed.has(e.id));

/** `?firstrun`: the first run has ended (its Culling step's Continue). */
let firstRunDone = false;
/** Checkpoints saved this session. */
const checkpoints: Record<number, unknown> = {};
let nextEvent = 30;

// The models' download (models.rs): `?models=` none, downloading, paused, offline, full, damaged, refused
// or ready; else none on `?firstrun` (Set up Pickadee starts it), and ready.
const modelsParts: [string, number][] = [
  ["animal", 224_656_899],
  ["species", 681_981_604],
  ["search", 573_793_584],
];
const modelsTotal = modelsParts.reduce((t, [, n]) => t + n, 0);
let modelsState = params.get("models") ?? (params.has("firstrun") ? "none" : "ready");
let modelsDone = modelsState === "ready" ? modelsTotal : ["none", "full"].includes(modelsState) ? 0 : modelsState === "damaged" ? 224_656_899 : 412_000_000;
let modelsFolder = settingsValue.models;
let modelsTimer: ReturnType<typeof setInterval> | undefined;
const modelsListeners: ((payload: unknown) => void)[] = [];
function modelsNow() {
  let left = modelsDone;
  const parts = modelsParts.map(([part, total]) => {
    const done = Math.min(total, left);
    left -= done;
    return { part, done, total };
  });
  return {
    state: modelsState,
    enabled: true,
    parts,
    done: modelsDone,
    total: modelsTotal,
    secondsLeft: modelsState === "downloading" ? (modelsTotal - modelsDone) / 6e6 : null,
    folder: modelsFolder,
    ...(modelsState === "full" ? { need: 1_680_432_087, free: 900_000_000 } : modelsState === "damaged" ? { part: "species" } : {}),
  };
}
function modelsGo(state: string) {
  clearInterval(modelsTimer);
  modelsState = state;
  if (state === "downloading")
    modelsTimer = setInterval(() => {
      modelsDone = Math.min(modelsTotal, modelsDone + modelsTotal / 100);
      if (modelsDone === modelsTotal) modelsGo("ready");
      else modelsListeners.forEach((h) => h(modelsNow()));
    }, 250);
  modelsListeners.forEach((h) => h(modelsNow()));
}

function mockUpdate() {
  const looked = { lookedMs: Date.now() - 12 * 60_000, enabled: params.get("update") !== "dev" };
  switch (params.get("update")) {
    case "ready":
      return { state: "ready", version: "0.23.0", notes: "The import drawer shows the copy speed and names the slow side.", ...looked };
    case "downloading":
      return { state: "downloading", version: "0.23.0", done: 9_100_000, total: 13_400_000, ...looked, lookedMs: null };
    case "failed":
      return { state: "failed", error: "the update server doesn't answer", ...looked };
    default:
      return { state: "current", ...looked };
  }
}

export async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const data: Record<string, () => unknown> = {
    home: (): HomeData =>
      scenario === "empty" || scenario === "empty-card"
        ? { events: [], resume: null, followed: [] }
        : RELINK
          ? { events: shownOnly(relinkEvents.map((e) => ({ ...e }))), resume: null, followed: [...followed] }
          : scenario === "fresh"
          ? // Nothing imported or culled yet: the NAS's events.
            { events: shownOnly(found.map((e) => cardOf(e.id)!)).sort((a, b) => b.firstDay.localeCompare(a.firstDay) || b.id - a.id), resume: null, followed: [] }
          : {
              events: shownOnly([maiPo, cardOf(1)!, ...others.map((e) => cardOf(e.id)!), ...found.map((e) => cardOf(e.id)!)]).sort(
                (a, b) => b.firstDay.localeCompare(a.firstDay) || b.id - a.id,
              ),
              resume: removed.has(resume.event) ? null : resume,
              followed: [],
            },
    nas_status: () => nasNow(),
    locate_folders: () => locateListing((args?.path as string | null) ?? null, Boolean(args?.pc)),
    locate_check: () => locateCounts(args?.event as number, args?.path as string),
    relink_to: () => foundAgain([...relinkEvents, ...found].find((e) => e.id === args?.event), args?.path as string),
    accept_offer: () => {
      const e = offered(args?.offer);
      if (e?.offer) foundAgain(e, `${LIBRARY}\\${e.offer.folder}`);
    },
    refuse_offer: () => {
      const e = offered(args?.offer);
      if (e) e.offer = null;
    },
    // Back in its old folder, which isn't there.
    undo_relink: () => {
      const f = followed.find((x) => x.id === args?.id);
      followed = followed.filter((x) => x !== f);
      const e = relinkEvents.find((e) => e.id === f?.event);
      if (e) e.missing = true;
    },
    close_followed: () => {
      followed = followed.filter((f) => f.id > (args?.upTo as number));
    },
    check_library: () => libraryCheck(args?.path as string, (data.home() as HomeData).events.length),
    relink_library: () => (RELINK ? 31 : 0),
    // "Remove from Pickadee": out of every list; its open tab closes.
    remove_event: () => {
      const id = args?.event as number;
      removed.set(id, new Date().toISOString());
      openTabs = { events: openTabs.events.filter((e) => e !== id), active: openTabs.active === id ? null : openTabs.active };
    },
    bring_back_event: () => {
      removed.delete(args?.event as number);
    },
    removed_events: () =>
      [...removed.entries()]
        .sort((a, b) => b[1].localeCompare(a[1]))
        .map(([id, at]) => {
          const c = cardOf(id)!;
          return { id, name: c.name, firstDay: c.firstDay, lastDay: c.lastDay, folder: c.folder, photos: c.photos, origin: c.origin, hiddenAt: at };
        }),
    library_folders: () => libraryListing((args?.path as string | null) ?? null, (data.home() as HomeData).events),
    // The folder becomes a found event: read only, not read yet.
    add_folder_event: () => {
      const path = args?.path as string;
      const l = libraryListing(path, (data.home() as HomeData).events);
      if (!l.here || l.here.refusal) throw l.here?.refusal ?? "Pick a folder inside the library: the library itself isn't an event.";
      const id = nextEvent++;
      found.push({
        ...found[0],
        id,
        name: l.here.name,
        folder: path,
        firstDay: l.here.day,
        lastDay: l.here.day,
        days: 1,
        photos: 0,
        keepers: 0,
        videos: 0,
        cover: null,
        analyse: false,
        writes: false,
        missing: false,
        readAt: null,
        region: { codes: [], source: "none", why: null },
      });
      return id;
    },
    // The sidebar's count and Settings' "Last read", from the same events Home shows.
    event_count: () => (data.home() as HomeData).events.length,
    nas_last_read: () => lastRead((data.home() as HomeData).events),
    // Look again: the NAS's status comes back a moment later, as after the app lists the library.
    look_again: () => {
      setTimeout(() => nasListeners.forEach((h) => h(nasNow())), 1500);
    },
    // Opening a found event analyses it from now on.
    open_event: () => {
      const f = found.find((e) => e.id === args?.event);
      if (f && !f.analyse) Object.assign(f, { analyse: true, flow: foundFlow(f.photos, f.readAt !== null, true) });
    },
    set_event_writes: () => {
      const f = found.find((e) => e.id === args?.event);
      if (!f) throw new Error(`event ${args?.event} not found`);
      f.writes = Boolean(args?.on);
      return { ...f };
    },
    rename_event: () =>
      new Promise((done, fail) =>
        setTimeout(() => {
          const e = [egrets, ...others, maiPo, ...found, ...relinkEvents].find((x) => x.id === args?.event) ?? egrets;
          if (scenario === "rename-busy") return fail("A file in the event's folder is open: close it and try again.");
          e.name = String(args?.name).trim().split(/\s+/).join(" ");
          if (e.origin === "imported") e.folder = e.folder.replace(/[^\\]*$/, [e.firstDay, e.name].filter(Boolean).join("_"));
          done(cardOf(e.id));
        }, 300),
      ),
    rescan_event: () =>
      new Promise((done, fail) =>
        setTimeout(() => {
          try {
            done(egretsOf(args?.event) ? rescanEgrets() : rescanEgretsNone());
          } catch (e) {
            fail(e);
          }
        }, 1200),
      ),
    event_card_of: () => cardOf(args?.event as number) ?? egretCard(),
    checkpoint: () => checkpoints[args?.event as number] ?? (args?.event === 1 ? resume : null),
    unreadable_photos: () => egretList.flatMap((p) => (unreadable(p.id) && args?.event === 1 ? [[p.id, unreadable(p.id)]] : [])),
    // An empty canvas stands for the photo's.
    share_jpeg: () => document.createElement("canvas").toDataURL("image/jpeg").split(",")[1],
    save_share_jpeg: () => "DSC03933.jpg",
    save_checkpoint: () => {
      const cp = args?.cp as { event: number };
      checkpoints[cp.event] = cp;
    },
    open_tabs: () => {
      const cards = openTabs.events.map(cardOf).filter((c): c is EventCard => c !== undefined);
      return { events: cards, active: cards.some((c) => c.id === openTabs.active) ? openTabs.active : null };
    },
    save_open_tabs: () => {
      openTabs = { events: [...(args?.events as number[])], active: (args?.active as number | null) ?? null };
    },
    cards: () => (!cardIn ? [] : scenario === "card-other" ? [cardOther.path] : scenario.startsWith("cards") ? [card.path, cardTwo.path] : [card.path]),
    usb_cameras: () => usbCameras,
    start_import: () => startImport(args?.card as string),
    cancel_import: () => cancelImport(args?.card as string),
    scan_card: () => {
      if (scenario === "card-empty") broughtIn.add(card.path);
      // As the app reports it: the command's error text.
      if (scenario === "card-error") return Promise.reject(String.raw`reading E:\DCIM\100MSDCF: The device is not ready. (os error 21)`);
      if (scenario === "card-reading") return new Promise(() => {});
      return scanOf(args?.card as string);
    },
    settings: () => settingsValue,
    save_settings: () => {
      fullPaths(args?.settings as Settings);
      const before = JSON.stringify(settingsValue.suggest);
      settingsValue = args?.settings as Settings;
      if (JSON.stringify(settingsValue.suggest) !== before) for (const tell of suggestListeners) tell(null);
    },
    first_run: () => params.has("firstrun") && !firstRunDone,
    // The mock's library has the NAS's folders; any other folder can't be reached. A moment's
    // wait, as listing a NAS takes.
    probe_library: () =>
      new Promise((done) =>
        setTimeout(() => {
          const reachable = args?.path === settingsValue.library && scenario !== "nas-offline";
          done({ reachable, folders: reachable ? found.length : 0 });
        }, 400),
      ),
    // Saved; the NAS reading reports a moment later, as the app's does once it has listed the library.
    finish_first_run: () => {
      if (!params.has("firstrun") || firstRunDone) throw new Error("Pickadee is set up already: Settings changes it.");
      fullPaths(args?.settings as Settings);
      settingsValue = args?.settings as Settings;
      firstRunDone = true;
      setTimeout(() => nasListeners.forEach((h) => h(nasNow())), 800);
    },
    events: () =>
      [maiPo, egrets, ...others].map(({ id, name, folder, firstDay, lastDay, photos }) => ({ id, name, folder, firstDay, lastDay, photos })),
    photos: () => (egretsOf(args?.event) ? egretList.map((p) => ({ ...p })) : []),
    bursts: () => (egretsOf(args?.event) ? egretBursts() : []),
    event_scenes: () => (egretsOf(args?.event) ? mockScenes() : []),
    move_to_scene: () => mockMoveToScene(args?.photos as number[], (args?.target as number | null) ?? null),
    decide: () => {
      const before = egretList.find((p) => p.id === args?.photo)!;
      history.undo.push([before]);
      history.redo = [];
      return replace(applyChange(before, args?.change as Change));
    },
    // K and X on a selection, Keep all and Reject all: one history entry for every photo that
    // changed, as the app's one action.
    decide_photos: () => {
      const list = args?.changes as { photo: number; change: Change }[];
      const out = list.map(({ photo, change }) => {
        const before = egretList.find((p) => p.id === photo);
        if (!before) throw new Error(`photo ${photo} has no decision`);
        return [before, applyChange(before, change)] as const;
      });
      return recordGroup(out);
    },
    // Restore group on Rejects, as the app: all or nothing, refused when a photo is in _Rejects
    // already or no longer a reject; else one history entry.
    restore_group: () => {
      const verdict = String(args?.verdict);
      if (verdict === "reject") throw new Error("A photo is restored as a keeper or undecided.");
      const out = (args?.photos as number[]).map((id) => {
        const before = egretList.find((p) => p.id === id);
        if (!before) throw new Error(`photo ${id} has no decision`);
        if (before.location === "rejects") throw new Error(`photo ${id} is in a rejects folder: restore it on its own`);
        if (before.verdict !== "reject") throw new Error(`photo ${id} is no longer a reject; look again`);
        return [before, applyChange(before, { kind: "verdict", verdict: verdict as "keep" | "undecided" })] as const;
      });
      return recordGroup(out);
    },
    // Undo and redo take the event; the mock has one history and ignores it. Each takes back or
    // redoes one action, which may have changed several photos (Enter on a burst, K or X on a
    // selection, a restored group).
    undo: () => {
      const before = history.undo.pop();
      if (!before) return [];
      const now = before.map((b) => egretList.find((p) => p.id === b.id)!);
      history.redo.push(now);
      now.forEach((p, i) => p.eye !== before[i].eye && remeasureSoon(p.id));
      return before.map(replace);
    },
    // Enter on a burst, as the app: refused when `photos` isn't the whole burst, while a
    // frame of it is still being measured, or when an undecided frame's shown pile isn't the
    // engine's now; else each undecided photo goes to the pile it shows in (Keep: the suggestion's
    // stars; Reject: its reasons).
    accept_burst: () => {
      const changedBurst = "This burst changed; look again before pressing Enter.";
      const ids = args?.photos as number[];
      const piles = args?.piles as ("keep" | "reject")[];
      const burst = egretList.find((p) => p.id === ids[0])?.burst;
      const whole = egretList.filter((p) => p.burst === burst).map((p) => p.id);
      if (piles.length !== ids.length || whole.length !== ids.length || whole.some((id) => !ids.includes(id))) throw new Error(changedBurst);
      const waiting = assessmentList.some((a) => a.status === "waiting" && whole.includes(a.photo));
      if (waiting) throw new Error("Some frames of this burst are still being measured. Try again in a moment.");
      const stale = ids.some((id, i) => {
        const pile = assessedOf(id)?.pile;
        return egretList.find((p) => p.id === id)!.verdict === "undecided" && pile !== undefined && pile !== piles[i];
      });
      if (stale) throw new Error(changedBurst);
      const changed: PhotoSummary[] = [];
      const out = ids.map((id, i) => {
        const before = egretList.find((p) => p.id === id)!;
        const s = assessedOf(id)?.suggestion;
        if (before.verdict !== "undecided" || !s) return before;
        changed.push(before);
        const change: Change = piles[i] === "reject" ? { kind: "reasons", reasons: s.reasons } : keepWith(s.stars);
        return replace(applyChange(before, change));
      });
      if (changed.length) {
        history.undo.push(changed);
        history.redo = [];
      }
      return out;
    },
    cull_done: () => undefined,
    // The eye mark, undoable as the app's; the engine measures the photo again at it (or at its own
    // eye once it is taken off).
    mark_eye: () => {
      const before = egretList.find((p) => p.id === args?.photo)!;
      history.undo.push([before]);
      history.redo = [];
      replace({ ...before, eye: [args?.x as number, args?.y as number] });
      remeasureSoon(before.id);
    },
    clear_eye: () => {
      const before = egretList.find((p) => p.id === args?.photo)!;
      history.undo.push([before]);
      history.redo = [];
      replace({ ...before, eye: null });
      remeasureSoon(before.id);
    },
    assessments: () => (egretsOf(args?.event) ? assessmentList.map(withLines) : []),
    // As the app: the failed photo waits for the engine, which measures it about 3 s later.
    analyse_again: () => {
      const photo = args?.photo as number;
      analysedAgain.add(photo);
      remeasureSoon(photo);
    },
    accept: () => {
      const before = egretList.find((p) => p.id === args?.photo)!;
      const s = assessedOf(before.id)?.suggestion;
      if (!s) throw new Error("no suggestion for this photo");
      history.undo.push([before]);
      history.redo = [];
      // As the app: an Unsure suggestion in the Keep pile keeps the photo.
      const pile = assessedOf(before.id)?.pile;
      const change: Change = (s.verdict === "unsure" ? pile === "reject" : s.verdict === "reject") ? { kind: "reasons", reasons: s.reasons } : keepWith(s.stars);
      return replace(applyChange(before, change));
    },
    set_species: () => {
      const before = egretList.find((p) => p.id === args?.photo)!;
      history.undo.push([before]);
      history.redo = [];
      return replace({ ...before, species: (args?.species as string | null) ?? null });
    },
    countries: () => countryList,
    life_list_summary: () => dex.summary(),
    // As the app: the lists are sent as the `handoff` event too.
    handoff_lists: (): HandoffLists => {
      const l = mockHandoff();
      handoffListeners.forEach((h) => h(l));
      return l;
    },
    // Export to, as the app: the programs with what is remembered, the denoised versions counted
    // from the hand-off lists, the warning before a denoiser gets them, the photos kept.
    export_programs: (): ExportPrograms => ({ programs: exportList(), denoised: denoisedOf(args?.photos as number[]).length }),
    export_to: (): ExportResult => {
      const ids = args?.photos as number[];
      const p = exportList().find((x) => x.id === args?.program);
      if (!p) throw new Error("That program isn't on this computer any more.");
      const chose = (args?.version ?? null) as ExportVersion | null;
      const version = chose ?? (p.original ? "original" : "denoised");
      const denoised = version === "denoised" ? denoisedOf(ids).length : 0;
      if (p.denoiser && !p.decided && chose === null && denoised > 0) return { asked: true, sent: 0, denoised, left: 0, photos: [] };
      const out = ids.map((id) => {
        const before = egretList.find((x) => x.id === id);
        if (!before) throw new Error(`photo ${id} has no decision`);
        if (before.location !== "event") throw new Error(`${before.name} is in _Rejects: put it back first.`);
        return [before, applyChange(before, { kind: "verdict", verdict: "keep" })] as const;
      });
      const r = exportMemory.get(p.id) ?? { uses: 0, version: null };
      exportMemory.set(p.id, { uses: r.uses + 1, version: chose ?? r.version });
      ids.forEach((id) => mockExported.add(id));
      return { asked: false, sent: ids.length, denoised, left: 0, photos: recordGroup(out) };
    },
    export_choose: (): ExportProgram => {
      exportChosen = true;
      return exportList().find((x) => x.chosen)!;
    },
    show_in_folder: () => undefined,
    export_crops: () => {
      const ids = args?.photos as number[];
      const out = ids.map((id) => {
        const before = egretList.find((x) => x.id === id)!;
        return [before, applyChange(before, { kind: "verdict", verdict: "keep" })] as const;
      });
      return { written: ids.length, noAnimal: 0, failed: [], photos: recordGroup(out) };
    },
    export_folder: () => "D:\\Pictures\\To post",
    export_ebird: () => ({ species: 2, leftOut: 0, file: "D:\\Pictures\\To post\\ebird-2026-05-23.csv" }),
    threatened_species: () => ({ "chinese egret": "VU", "egretta eulophotes": "VU" }),
    photo_places: () => Object.fromEntries((args?.photos as number[]).map((id, i) => [id, [22.4901 + i / 1000, 114.0291]])),
    life_list_page: () => dex.page(args?.query as DexQuery),
    search_animals: () => dex.page(animalQuery(String(args?.text ?? ""), Number(args?.limit ?? 4))),
    search_ready: () => undefined,
    // The egrets' photos by name, camera and lens, the last first.
    search_files: () => {
      const words = String(args?.text ?? "").toLowerCase().split(/\s+/).filter(Boolean);
      if (!words.some((w) => w.length > 2 || /\d/.test(w)) || ![null, 1].includes(args?.event as number | null)) return [];
      return egretList
        .filter((p) => words.every((w) => [p.original, p.camera, p.lens].some((t) => t?.toLowerCase().includes(w))))
        .reverse()
        .slice(0, Number(args?.limit))
        .map((p) => ({ event: 1, eventName: egrets.name, photo: p.id, orientation: 1, name: p.original, camera: p.camera, lens: p.lens }));
    },
    life_list_entry: () => dex.entry(String(args?.key ?? ""), String(args?.scope ?? "world")),
    // The species guide (plan species-guide): About from Wikipedia. A link opens in a new browser tab.
    life_list_packs: () => dex.packs(String(args?.scope)),
    life_list_pack: () => dex.pack(String(args?.scope), String(args?.id)),
    species_about: () => dex.about(String(args?.scientific ?? ""), Boolean(args?.refresh)),
    show_photo_in_folder: () => {},
    // The Videos view: the clips of event 1, their decisions (as the catalog applies them), a stack of
    // undo and redo per event, the move of the rejects and the clip's format line.
    event_videos: () => mockClips.map((c) => ({ ...c })),
    decide_video: () => {
      const was = clipNow(args?.video as number);
      const now = { ...was, ...applyVideo(was, args?.change as VideoChange) };
      const h = videoStacks(1);
      h.undo.push({ ...was });
      h.redo = [];
      return setClip(now);
    },
    undo_video: () => {
      const h = videoStacks(args?.event as number);
      const before = h.undo.pop();
      if (!before) return [];
      h.redo.push({ ...clipNow(before.id) });
      return [setClip(before)];
    },
    redo_video: () => {
      const h = videoStacks(args?.event as number);
      const after = h.redo.pop();
      if (!after) return [];
      h.undo.push({ ...clipNow(after.id) });
      return [setClip(after)];
    },
    // Pickadee's own rejects go to `_Rejects`; a found clip stays where it is, marked only.
    confirm_video_rejects: () => {
      const marked = mockClips.filter((c) => c.verdict === "reject" && c.location === "event");
      const own = marked.filter((c) => c.origin === "imported");
      own.forEach((c) => setClip({ ...c, location: "rejects" }));
      return { moved: own.length, markedOnly: marked.length - own.length, failed: [] };
    },
    restore_video: () => {
      const was = clipNow(args?.video as number);
      return setClip({ ...was, location: "event", verdict: args?.verdict as VideoSummary["verdict"] });
    },
    video_format: () => "3840×2160 · 50p",
    show_video_in_folder: () => {},
    open_video_in_player: () => {},
    open_wikipedia: () => {
      window.open(String(args?.url), "_blank", "noopener");
    },
    set_event_region: () => {
      const id = args?.event as number;
      const codes = args?.codes as string[] | null;
      const target = id === 1 ? egrets : ([...others, maiPo].find((e) => e.id === id) ?? egrets);
      target.region = codes === null ? guessed(target.id) : { codes: [...codes].sort(), source: "you", why: null };
      return { card: target.id === 1 ? egretCard() : target, changed: 3 };
    },
    redo: () => {
      const after = history.redo.pop();
      if (!after) return [];
      const now = after.map((a) => egretList.find((p) => p.id === a.id)!);
      history.undo.push(now);
      now.forEach((p, i) => p.eye !== after[i].eye && remeasureSoon(p.id));
      return after.map(replace);
    },
    // Undoable as the app's: the undo takes back the verdict, and a photo moved back stays in the
    // event folder.
    restore: () => {
      const p = egretList.find((x) => x.id === args?.photo)!;
      const after = { ...p, location: "event", verdict: String(args?.verdict), stars: 0, reasons: [] };
      if (after.verdict !== p.verdict) {
        history.undo.push([{ ...p, location: "event" }]);
        history.redo = [];
      }
      return replace(after);
    },
    confirm_rejects: () => {
      const marked = egretList.filter((p) => p.verdict === "reject" && p.location === "event");
      marked.forEach((p) => replace({ ...p, location: "rejects" }));
      return { moved: marked.length, failed: [] };
    },
    // No Training in mock mode: leaving an event asks nothing, and no photo waits to be opened.
    left_event: () => undefined,
    take_open_photo: () => null,
    // ?storage=offline: the NAS doesn't answer (the title bar's chip, and what refuses meanwhile);
    // ?disk=… is how full its disk is (see DISKS).
    storage_status: () => storageNow(disks[0]),
    // ?copies=empty: nothing kept yet; ?copies=low: the disk under its floor; else 6.2 GB in use.
    local_copies: () => ({
      bytes: params.get("copies") === "empty" ? 0 : params.get("copies") === "low" ? 3.4e9 : 6.2e9,
      lowDisk: params.get("copies") === "low",
    }),
    library_disk: () => storageNow(disks.length > 1 ? (disks.shift(), disks[0]) : disks[0]),
    library_sizes: () => sizesNow(),
    // In-app updates, as on the canvas: `?update=ready` (the title bar's pill and About's
    // Restart to update), `downloading`, `failed`, `dev` (no Updates row); else up to date.
    update_status: () => mockUpdate(),
    models_status: () => modelsNow(),
    download_models: () => modelsGo("downloading"),
    pause_models: () => modelsGo("paused"),
    choose_models_folder: () => {
      modelsFolder = String.raw`D:\Pickadee models`;
      if (args?.download) modelsGo("downloading");
      else {
        modelsDone = modelsTotal;
        modelsGo("ready");
      }
      return modelsNow();
    },
    // Settings › Privacy: connections.rs's list, and a report.
    connections: () => [
      { what: "Updates", sites: ["github.com", "release-assets.githubusercontent.com"], sent: "Nothing about you or your photos" },
      { what: "Models", sites: ["github.com", "release-assets.githubusercontent.com"], sent: "Nothing about you or your photos" },
      { what: "Species guide", sites: ["en.wikipedia.org", "www.wikidata.org"], sent: "The name of a species" },
    ],
    problem_report: () =>
      [
        "Pickadee report, 2026-12-14 17:41",
        "The last 30 days",
        "",
        "Pickadee 0.38.1",
        "Windows 11, build 26100",
        "Intel(R) Core(TM) i7-8750H CPU @ 2.20GHz, 12 threads, 32 GB of memory",
        "",
        "DELAYS                                  times    median       95%   longest  on",
        "cull screen, catalog                       39    412 ms    27.1 s    29.7 s  11-29",
        "cull screen, snapshot                      15    103 ms    230 ms    274 ms  12-14",
        "event grid, catalog                        38    375 ms    27.1 s    29.7 s  11-29",
        "event grid, snapshot                       15    100 ms    224 ms    271 ms  12-14",
        "eye crop, library                        2514     1.2 s     4.2 s    12.6 s  12-07",
        "eye crop, pack                            982      0 ms      2 ms      4 ms  12-07",
        "home screen, snapshot                      26    168 ms    570 ms     1.3 s  12-05",
        "preview, library                          379    145 ms     1.3 s     9.3 s  12-07",
        "preview, memory                           684     89 ms    243 ms    455 ms  11-26",
        "raw, library                              590     1.6 s     4.6 s    23.2 s  12-07",
        "raw, memory                               598    252 ms    691 ms     1.5 s  12-12",
        "",
        "HELD UP OVER 0.2 S                      times    median       95%   longest  on",
        "commands, decide_photos                    17    451 ms    840 ms    933 ms  12-07",
        "commands, mark_eye                          1    321 ms    321 ms    321 ms  12-14",
        "commands, save_checkpoint                   8    375 ms    916 ms    916 ms  12-07",
        "commands, save_open_tabs                   13     1.1 s     3.7 s     4.0 s  12-14",
        "window, unknown                            51    370 ms    11.1 s    29.3 s  12-06",
        "",
        "PROBLEMS",
        "none recorded",
      ].join("\n") + "\n",
    save_problem_report: () => undefined,
    check_for_update: () => mockUpdate(),
    restart_to_update: () => undefined,
    // Scene search: the egrets' bursts in a fixed order that depends on the query, each at its
    // middle frame; a lion, a tiger or a car finds nothing. `?scene=none` finds nothing (no vectors yet); `?scene=nomodel` fails as an app
    // without the model does; `?scene=waiting` says bursts are still to be looked at.
    scene_search: () => {
      const mode = params.get("scene");
      if (mode === "nomodel")
        throw "loading the scene search model: reading siglip2-b16-384.json: The system cannot find the file specified. (os error 2)";
      if (mode === "none") return { hits: [], searched: 0, waiting: 0, ms: 3 };
      const query = String(args?.query ?? "");
      // Something that isn't among the egrets finds nothing.
      if (/lion|tiger|car\b/i.test(query)) return { hits: [], searched: egretBursts().length * 2, waiting: mode === "waiting" ? 41 : 0, ms: 90 };
      const seed = [...query].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);
      const bursts = egretBursts().filter((b) => args?.event == null || egretsOf(args.event));
      const ranked = bursts
        .map((b, i) => ({ b, key: ((seed + i * 2654435761) >>> 0) % 1000 }))
        .sort((x, y) => x.key - y.key)
        .map(({ b }, i) => ({
          event: egrets.id,
          eventName: egrets.name,
          photo: b.photos[Math.floor(b.photos.length / 2)],
          orientation: 1,
          frames: b.photos.length,
          score: 0.2 - i * 0.004,
        }));
      return { hits: ranked, searched: bursts.length * 2, waiting: mode === "waiting" ? 41 : 0, ms: 140 };
    },
    engine_status: engineStatusNow,
  };
  const f = data[cmd];
  return (f ? f() : undefined) as T;
}

export function on(event: string, handler: (payload: unknown) => void): () => void {
  if (event === "library-check") {
    checkListeners.push(handler);
    return () => {
      const i = checkListeners.indexOf(handler);
      if (i >= 0) checkListeners.splice(i, 1);
    };
  }
  if (event === "nas-scan" || event === "models-status" || event === "engine" || event === "handoff" || event === "suggestions") {
    const list =
      event === "models-status" ? modelsListeners : event === "engine" ? engineListeners : event === "handoff" ? handoffListeners : event === "suggestions" ? suggestListeners : nasListeners;
    list.push(handler);
    return () => {
      const i = list.indexOf(handler);
      if (i >= 0) list.splice(i, 1);
    };
  }
  // The analysis counts on behind the import and past its end, then its count goes.
  if (event === "engine-status" && scenario === "import-finishes") {
    const tick = setInterval(() => {
      const status = engineStatusNow();
      handler(status);
      if (status.total === 0) clearInterval(tick);
    }, 500);
    return () => clearInterval(tick);
  }
  if (CARD_EVENTS.includes(event)) {
    (cardListeners[event] ??= []).push(handler);
    setTimeout(setCards);
    return () => (cardListeners[event] = cardListeners[event].filter((h) => h !== handler));
  }
  return () => {};
}

/** A pale egret drawn on a 600×400 grid; its eye is at `EYE`. */
const BIRD =
  `<g stroke-linecap="round">` +
  `<path d="M292 262 L286 346 M314 262 L322 346" stroke="#bdad9b" stroke-width="3"/>` +
  `<path d="M232 236 L196 262 L240 250 Z" fill="#dcd8cd"/>` +
  `<ellipse cx="300" cy="232" rx="80" ry="42" transform="rotate(-12 300 232)" fill="#e9e6dd"/>` +
  `<path d="M352 214 C 376 194, 352 172, 368 152" stroke="#e9e6dd" stroke-width="16" fill="none"/>` +
  `<ellipse cx="377" cy="146" rx="18" ry="13" fill="#f1e8dc"/>` +
  `<path d="M391 141 L448 150 L391 152 Z" fill="#c39b6f"/>` +
  `<circle cx="372" cy="144" r="3.2" fill="#201b17"/><circle cx="371" cy="143" r="1" fill="#fff"/>` +
  `</g>`;

/** The placeholder image's size: Cull's viewer stands it in for a raw (Alt+arrows nudge in its pixels). */
const PICTURE: [number, number] = [3000, 2000];

/**
 * A placeholder image: a dark gradient tinted per id with an egret, so layouts read like photos.
 * It is 3000×2000 (`PICTURE`) so that the Cull screen's viewer can stand it in for a raw.
 */
/**
 * `?unreadable` in mock mode: the egrets' first photo is a .jpg that isn't a JPEG, as phones and
 * chat apps save them (the app's thumbnail route answers 415 with UNREADABLE's text). `?unsupported`:
 * it is the raw of a camera Pickadee can't decode. `?nodecoder`: a HEIF photo, on a computer with nothing
 * to decode it.
 */
export const unreadable = (id: number): string | null => {
  if (id !== egretList[0]?.id) return null;
  if (params.has("nodecoder"))
    return "unreadable: DSC03933.HIF is a HEIC photo: to open it, Windows needs the HEIF Image Extensions and HEVC Video Extensions from the Microsoft Store";
  if (params.has("unsupported")) return "unreadable: ILCE-7RM6 isn't supported yet: Pickadee can't decode DSC03933.ARW";
  return params.has("unreadable") ? "unreadable: img-1656087858.jpg is a WebP image saved as .jpg; Pickadee reads JPEGs, HEICs and camera raws only" : null;
};

/** This folder's path, from the dev server only (vite.config.ts). */
declare const __REPO__: string | undefined;

/** The dev clips of the playback check (data\dev\design\video-check), through Vite's /@fs; the clip
 * with id 12 points at a file that isn't there, so the view shows "Pickadee can't play this video". */
export function videoUrl(id: number, proxy: boolean): string {
  const dir = `/@fs/${typeof __REPO__ === "undefined" ? "" : __REPO__}/data/dev/design/video-check`;
  return id === 12 ? `${dir}/gone.mp4` : `${dir}/${proxy ? "proxy" : "orig"}.mp4`;
}

/** `?photos=<n>`: real photos from data\dev\ui-photos (0.jpg to n-1.jpg, made by
 * tools\ui-sweep\real_photos.py and git-ignored) instead of the drawn bird, so screens can be judged
 * with real pictures before any build. */
const realPhotos = Number(params.get("photos") ?? 0);
const realPhoto = (id: number) =>
  `/@fs/${typeof __REPO__ === "undefined" ? "" : __REPO__}/data/dev/ui-photos/${id % realPhotos}.jpg`;

export function imageUrl(id: number): string {
  if (unreadable(id)) return "data:image/jpeg;base64,AAAAGGZ0eXBoZWlj";
  if (realPhotos > 0) return realPhoto(id);
  const hue = (id * 47) % 360;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${PICTURE[0]}" height="${PICTURE[1]}" viewBox="0 0 600 400"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${hue},28%,32%)"/><stop offset="1" stop-color="hsl(${(hue + 40) % 360},22%,12%)"/></linearGradient></defs><rect width="600" height="400" fill="url(#g)"/>${BIRD}</svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

/**
 * The eye inset in mock mode: 320 px of `imageUrl`'s 3000 × 2000 picture at 1:1 (64 of its 600 ×
 * 400 units) with `at` at the centre (the middle when null), the ground colour past the edge. An
 * eye the mock engine measured softer than the burst's best is blurred to match, so soft eyes look
 * soft on the tiles.
 */
export function eyeUrl(id: number, at: [number, number] | null): string {
  const [x, y] = at ?? [0.5, 0.5];
  const hue = (id * 47) % 360;
  const best = assessmentList.find((a) => a.photo === id)?.assessment?.eyeVsBest ?? 1;
  const blur = (Math.max(0, 1 - best) * 1.6).toFixed(2);
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="320" viewBox="${x * 600 - 32} ${y * 400 - 32} 64 64"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${hue},28%,32%)"/><stop offset="1" stop-color="hsl(${(hue + 40) % 360},22%,12%)"/></linearGradient><filter id="b" filterUnits="userSpaceOnUse" x="${x * 600 - 40}" y="${y * 400 - 40}" width="80" height="80"><feGaussianBlur stdDeviation="${blur}"/></filter></defs><rect x="-1000" y="-1000" width="2600" height="2400" fill="#070605"/><g filter="url(#b)"><rect width="600" height="400" fill="url(#g)"/>${BIRD}</g></svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

/** The life list's portrait in mock mode: a square of `imageUrl`'s picture around its egret. */
export function portraitUrl(id: number): string {
  if (realPhotos > 0) return realPhoto(id);
  const hue = (id * 47) % 360;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="480" height="480" viewBox="172 93 300 300"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${hue},28%,32%)"/><stop offset="1" stop-color="hsl(${(hue + 40) % 360},22%,12%)"/></linearGradient></defs><rect width="600" height="400" fill="url(#g)"/>${BIRD}</svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}
