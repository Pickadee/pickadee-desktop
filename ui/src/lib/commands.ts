// Cull's command list: everything the screen does, by name. A key, a button and the key
// lists (keys.ts) all go through it, so whatever runs a command by its id does what the user can do.
// After LightCraft's command registry. The other screens' list is appcommands.ts; the rules: AGENTS.md,
// Commands. What a command acts on is a `CullHost`: Cull.svelte is one, the tests have another.

import type { Change } from "./api";
import type { Show, TileMode } from "./cull";
import type { CullView } from "./cullbar.svelte";
import { type Answer, type Command as Base, CommandList, type Param, type Params, press } from "./registry.ts";
import { SPEEDS } from "./videos.ts";

export { type Params, press, wrongParams } from "./registry.ts";
export type Command = Base<CullHost, CullView>;
/** A change the screens make; the denoise switch is no longer one. */
export type Decision = Exclude<Change, { kind: "dxo" }>;

/** The grid (EventGrid.svelte), while it shows. */
export interface GridHost {
  /** Undecided photos show: K and X work on the ones selected. */
  deciding(): boolean;
  canBack(): boolean;
  back(): void;
  decide(to: "keep" | "reject"): void;
  /** What Export to acts on: the selected photos, else the keepers shown. */
  toExport(): number[];
  /** Rejects still in the event's folder. */
  rejectsLeft(): number;
  moveRejects(): Said;
  /** Rejects among the selected photos. */
  rejectsSelected(): number;
  putBack(to: "keep" | "undecided"): Said;
  /** The scenes' keys, in order, while the grid groups by them; else none. */
  sceneKeys(): string[];
  /** Null: out on their own. */
  moveToScene(key: string | null): Said;
  /** Without `on`, the other way. */
  foldScene(key: string, on?: boolean): void;
  wholeScene(key: string, on?: boolean): void;
  /** `burst` counts from 0. */
  openStack(burst: number, on?: boolean): void;
}

/** The videos (CullVideos.svelte), while they show. */
export interface VideoHost {
  clip(): number | null;
  /** The clip can play here. */
  playable(): boolean;
  canBack(): boolean;
  back(): void;
  keep(): void;
  reject(): void;
  rate(stars: number): void;
  clear(): void;
  undo(which: "undo" | "redo"): void;
  togglePlay(): void;
  stop(): void;
  toggleFull(): void;
  toggleLoop(): void;
  toggleMute(): void;
  setVolume(volume: number): void;
  setSpeed(speed: number): void;
  pickSource(source: "proxy" | "original"): void;
  stepSpeed(dir: -1 | 1): void;
  seekBy(seconds: number): void;
  frameStep(dir: -1 | 1): void;
  stepClip(dir: -1 | 1): void;
  /** False when the event has no such clip. */
  show(clip: number): boolean;
  showInFolder(): Said;
  openInPlayer(): Said;
  /** Rejected clips still in the event's folder. */
  rejectsLeft(): number;
  moveRejects(): Said;
}

/** Export to: its dialogs too (export.svelte.ts). */
export interface ExportHost {
  readonly busy: boolean;
  /** What a dialog asks: which version goes, or whether to write a file. */
  readonly asking: "version" | "file" | null;
  readonly programs: readonly { id: string; name: string }[];
  to(program: string, photos: number[], version: "denoised" | "original" | null): Said;
  choose(photos: number[], version: "denoised" | "original" | null): Said;
  crops(photos: number[]): void;
  ebird(): void;
  answer(version: "denoised" | "original" | null): Said;
  write(unsure: boolean): Said;
}
/** Null once done, else why not. */
type Said = Promise<string | null>;

export interface CullHost {
  readonly view: CullView;
  /** The photo on screen, or the grid's current one. */
  readonly photo: number | null;
  readonly marking: boolean;
  readonly bursts: number;
  /** The photos selected, in the grid or in the piles. */
  readonly selected: readonly number[];
  /** The event's clips. */
  readonly videos: number;
  /** The finer choices the column shows under All or Kept. */
  readonly finer: readonly string[];
  readonly hasMark: boolean;
  readonly grid: GridHost | undefined;
  readonly clips: VideoHost | undefined;
  readonly exports: ExportHost;
  /** The last change on its way to the catalog: null once saved, else why not. A new promise for each. */
  readonly saving: Said;
  has(photo: number): boolean;
  /** Not moved to _Rejects: an export can send it. */
  inEvent(photo: number): boolean;
  /** How many frames a burst has, counted from 0. */
  frames(burst: number): number;
  setView(v: CullView): void;
  canBack(): boolean;
  back(): void;
  toggleKeys(): void;
  toggleFull(): void;
  history(which: "undo" | "redo"): void;
  show(photo: number): void;
  showInFolder(photos: number[]): Said;
  /** Why not, at either end. */
  step(dir: 1 | -1): string | null;
  jumpBurst(dir: 1 | -1): string | null;
  pickBurst(i: number): void;
  /** Why not, for frames of another burst. */
  select(photos: number[]): string | null;
  /** `all`: the selection when there is one; else the photo on screen alone. */
  move(to: "keep" | "reject", all: boolean): void;
  /** Stars, then the next photo. */
  rate(stars: number): void;
  /** One change to the photo on screen, which stays. Why not, for a reason that doesn't exist. */
  decide(change: Decision): string | null;
  /** Why the suggestion can't be taken now. */
  whyNotAccept(): string | null;
  accept(): void;
  acceptBurst(): Said;
  keepOnly(): void;
  rejectAll(): void;
  species(name: string | null): void;
  analyseAgain(): void;
  share(save: boolean): Promise<void>;
  showOnly(show: Show): void;
  showStars(stars: number): void;
  showFiner(key: string): void;
  cycleFilter(dir: 1 | -1): void;
  /** Without `hide`, the other way. */
  hideUnreadable(hide?: boolean): void;
  toggleZoom(): void;
  zoomEye(on: boolean): void;
  zoomBy(dir: 1 | -1): void;
  toggleMarking(): void;
  markEye(x: number, y: number): void;
  nudgeEye(dx: number, dy: number): void;
  resetEye(): void;
  toggleBoxes(): void;
  toggleLens(): void;
  toggleClipping(): void;
  toggleNoise(): void;
  togglePin(): void;
  /** Null: the next one. */
  setTiles(mode: TileMode | null): void;
  setPanel(panel: "column" | "details" | "frames", hidden: boolean): void;
  groupBy(by: "scenes" | "bursts" | "singles"): void;
  tileSize(size: "s" | "m" | "l"): void;
}

const NO_PHOTO = "No photo is on screen.";
const photo = (h: CullHost) => (h.photo === null ? NO_PHOTO : null);
const clip = (h: CullHost) => (h.clips?.clip() == null ? "No clip is on screen." : null);
const playable = (h: CullHost) => clip(h) ?? (h.clips?.playable() ? null : "This clip can't play here.");
const STARS = { stars: { type: "integer", about: "How many stars", min: 1, max: 5 } } as const;
/** K and X: a clip, the grid's selection, or the photo view's selection or photo. */
const movable = (h: CullHost) =>
  h.view === "videos"
    ? clip(h)
    : h.view === "photo"
      ? photo(h)
      : !h.grid?.deciding()
        ? "In the grid, only Undecided photos are kept or rejected."
        : h.selected.length === 0
          ? "No photo is selected."
          : null;
function move(h: CullHost, to: "keep" | "reject", what?: string) {
  if (h.view === "grid") return void h.grid?.decide(to);
  if (h.view === "photo") h.move(to, what !== "photo");
  else if (to === "keep") h.clips?.keep();
  else h.clips?.reject();
}
const WHAT: Record<string, Param> = {
  what: { type: "text", about: "In the photo view: photo leaves the selection alone; without it, the selection goes first", of: ["selection", "photo"], optional: true },
};

const PHOTOS: Record<string, Param> = {
  photos: { type: "integers", about: "Their ids; without it, the selection, else the photo on screen or the keepers the grid shows", optional: true },
};
const VERSION: Record<string, Param> = {
  version: { type: "text", about: "Which goes when there are two; without it, the one last chosen for the program", of: ["denoised", "original"], optional: true },
};
const ON = (about: string): Record<string, Param> => ({ on: { type: "boolean", about: `${about}; without it, the other way`, optional: true } });
const SCENE: Record<string, Param> = { scene: { type: "text", about: "The scene's key; none for the photos in no scene" } };
const BURST: Record<string, Param> = { burst: { type: "integer", about: "Its place in the event, from 1", min: 1 } };
/** What an export sends when nobody says: the grid's selection or keepers shown, else the photo on screen. */
const toSend = (h: CullHost) => (h.view === "grid" ? (h.grid?.toExport() ?? []) : h.photo !== null && h.inEvent(h.photo) ? [h.photo] : []);
/** Runs an export on the photos asked for, once they can all go. */
function send(h: CullHost, photos: number[] | undefined, job: (photos: number[]) => Said | undefined) {
  const ids = photos ?? toSend(h);
  if (!ids.every((id) => h.has(id))) return "The event has no such photo.";
  if (!ids.every((id) => h.inEvent(id))) return "A photo moved to _Rejects can't be exported.";
  return ids.length ? job(ids) : "There is no photo to export.";
}
const exporting = (h: CullHost) => (h.exports.busy ? "An export is running." : h.exports.asking ? "An export waits for an answer." : null);
const asked = (what: "version" | "file") => (h: CullHost) => (h.exports.asking === what ? null : "No export waits for that answer.");
const sceneOf = (h: CullHost, key: string, job: (g: GridHost) => Said | undefined) =>
  h.grid?.sceneKeys().includes(key) ? job(h.grid) : `The scenes are ${h.grid?.sceneKeys().join(", ")}.`;
const inScenes = (h: CullHost) => (h.grid?.sceneKeys().length ? null : "The grid doesn't group its photos by scenes.");
const rejectsLeft = (h: CullHost) => ((h.view === "videos" ? h.clips : h.grid)?.rejectsLeft() ? null : "No reject is left to move.");

export const CULL: readonly Command[] = [
  // ----- The views
  { id: "view.grid", label: "Grid", views: ["photo", "grid", "videos"], keys: { photo: { g: {} }, videos: { g: {} } }, once: true, run: (h) => void h.setView("grid") },
  { id: "view.photo", label: "Photo", views: ["photo", "grid", "videos"], keys: { grid: { g: {} } }, once: true, run: (h) => void h.setView("photo") },
  {
    id: "view.videos",
    label: "Videos",
    views: ["photo", "grid", "videos"],
    keys: { grid: { v: {} } },
    once: true,
    off: (h) => (h.videos > 0 ? null : "The event has no videos."),
    run: (h) => void h.setView("videos"),
  },
  {
    // Esc: one step out of whatever is open.
    id: "view.back",
    label: "Back",
    views: ["photo", "grid", "videos"],
    also: { photo: { Escape: {} }, grid: { Escape: {} }, videos: { Escape: {} } },
    off: (h) => ((h.view === "grid" ? h.grid?.canBack() : h.view === "videos" ? h.clips?.canBack() : h.canBack()) ? null : "There is nothing to leave."),
    run: (h) => void (h.view === "grid" ? h.grid?.back() : h.view === "videos" ? h.clips?.back() : h.back()),
  },
  { id: "view.keys", label: "Keys", views: ["photo"], also: { photo: { "?": {} } }, once: true, run: (h) => void h.toggleKeys() },
  {
    id: "view.fullScreen",
    label: "Full screen",
    views: ["photo", "videos"],
    keys: { photo: { F11: {} }, videos: { f: {} } },
    once: true,
    run: (h) => void (h.view === "videos" ? h.clips?.toggleFull() : h.toggleFull()),
  },
  {
    id: "panel.show",
    label: "Show a panel",
    views: ["photo", "grid", "videos"],
    params: { panel: { type: "text", about: "Which; the grid has no details, and frames are the photo view's", of: ["column", "details", "frames"] } },
    run: (h, p) => void h.setPanel(p.panel, false),
  },
  {
    id: "panel.hide",
    label: "Hide a panel",
    views: ["photo", "grid", "videos"],
    params: { panel: { type: "text", about: "Which; the grid has no details, and frames are the photo view's", of: ["column", "details", "frames"] } },
    run: (h, p) => void h.setPanel(p.panel, true),
  },
  {
    id: "grid.group",
    label: "Group by",
    views: ["grid"],
    params: { by: { type: "text", about: "How the grid groups its photos", of: ["scenes", "bursts", "singles"] } },
    run: (h, p) => void h.groupBy(p.by),
  },
  {
    id: "grid.tiles",
    label: "Tile size",
    views: ["grid"],
    params: { size: { type: "text", about: "Small, medium or large", of: ["s", "m", "l"] } },
    run: (h, p) => void h.tileSize(p.size),
  },
  {
    id: "burst.open",
    label: "Open a stack",
    views: ["grid"],
    params: { ...BURST, ...ON("Open, or closed") },
    run(h, p) {
      if (p.burst > h.bursts) return `The event has ${h.bursts} bursts.`;
      if (h.frames(p.burst - 1) < 2) return "That burst has one photo.";
      h.grid?.openStack(p.burst - 1, p.on);
    },
  },
  { id: "scene.fold", label: "Fold a scene", views: ["grid"], params: { ...SCENE, ...ON("Folded, or open") }, off: inScenes, run: (h, p) => sceneOf(h, p.scene, (g) => void g.foldScene(p.scene, p.on)) },
  { id: "scene.showAll", label: "Show all", views: ["grid"], params: { ...SCENE, ...ON("Every tile, or its first ones") }, off: inScenes, run: (h, p) => sceneOf(h, p.scene, (g) => void g.wholeScene(p.scene, p.on)) },

  // ----- What shows
  {
    id: "filter.show",
    label: "Show",
    views: ["photo", "grid", "videos"],
    params: { show: { type: "text", about: "Which photos or clips", of: ["all", "kept", "rejected"] } },
    run: (h, p) => void h.showOnly(p.show),
  },
  {
    id: "filter.stars",
    label: "Show a rating",
    views: ["photo", "grid", "videos"],
    params: { stars: { type: "integer", about: "The least rating shown, among the kept; 0 for any", min: 0, max: 5 } },
    run: (h, p) => void h.showStars(p.stars),
  },
  {
    id: "filter.finer",
    label: "Show a part",
    views: ["grid", "videos"],
    params: { key: { type: "text", about: "One of the choices under All or Kept" } },
    off: (h) => (h.finer.length ? null : "There is no finer choice here."),
    run(h, p) {
      if (!h.finer.includes(p.key)) return `The choices are ${h.finer.join(", ")}.`;
      h.showFiner(p.key);
    },
  },
  { id: "filter.next", label: "Next filter", views: ["photo"], keys: { photo: { f: {} } }, off: photo, run: (h) => void h.cycleFilter(1) },
  { id: "filter.previous", label: "Previous filter", views: ["photo"], keys: { photo: { "shift+f": {} } }, off: photo, run: (h) => void h.cycleFilter(-1) },
  { id: "filter.unreadable", label: "Hide unreadable files", views: ["photo"], params: { hide: { type: "boolean", about: "Without it, the other way", optional: true } }, run: (h, p) => void h.hideUnreadable(p.hide) },

  // ----- Moving
  { id: "photo.previous", label: "Previous photo", views: ["photo"], keys: { photo: { ArrowLeft: {} } }, off: photo, run: (h) => h.step(-1) },
  { id: "photo.next", label: "Next photo", views: ["photo"], keys: { photo: { ArrowRight: {} } }, off: photo, run: (h) => h.step(1) },
  { id: "burst.previous", label: "Previous burst", views: ["photo"], keys: { photo: { ArrowUp: {} } }, off: photo, run: (h) => h.jumpBurst(-1) },
  { id: "burst.next", label: "Next burst", views: ["photo"], keys: { photo: { ArrowDown: {} } }, off: photo, run: (h) => h.jumpBurst(1) },
  {
    id: "photo.show",
    label: "Show a photo",
    views: ["photo", "grid", "videos"],
    params: { photo: { type: "integer", about: "The photo's id" } },
    run(h, p) {
      if (!h.has(p.photo)) return "The event has no such photo.";
      h.show(p.photo);
    },
  },
  {
    id: "photo.open",
    label: "Open the selected photo",
    views: ["grid"],
    keys: { grid: { Enter: {} } },
    off: (h) => (h.selected.length ? null : "No photo is selected."),
    run: (h) => void h.show(h.selected[0]),
  },
  {
    id: "burst.show",
    label: "Show a burst",
    views: ["photo"],
    params: BURST,
    run(h, p) {
      if (p.burst > h.bursts) return `The event has ${h.bursts} bursts.`;
      h.pickBurst(p.burst - 1);
    },
  },
  {
    id: "photo.select",
    label: "Select photos",
    views: ["photo", "grid"],
    params: { photos: { type: "integers", about: "Their ids; in the photo view, frames of the burst on screen; none clears the selection" } },
    run: (h, p) => (p.photos.every((id: number) => h.has(id)) ? h.select(p.photos) : "The event has no such photo."),
  },

  // ----- Deciding
  {
    id: "photo.keep",
    label: "Keep",
    views: ["photo", "grid", "videos"],
    params: WHAT,
    keys: { photo: { k: {} }, grid: { k: {} }, videos: { k: {} } },
    once: true,
    off: movable,
    run: (h, p) => move(h, "keep", p.what),
  },
  {
    id: "photo.reject",
    label: "Reject",
    views: ["photo", "grid", "videos"],
    params: WHAT,
    keys: { photo: { x: {} }, grid: { x: {} }, videos: { x: {} } },
    once: true,
    off: movable,
    run: (h, p) => move(h, "reject", p.what),
  },
  {
    id: "photo.rate",
    label: "Keep with stars",
    views: ["photo", "videos"],
    params: STARS,
    keys: {
      photo: { 1: { stars: 1 }, 2: { stars: 2 }, 3: { stars: 3 }, 4: { stars: 4 }, 5: { stars: 5 } },
      videos: { 1: { stars: 1 }, 2: { stars: 2 }, 3: { stars: 3 }, 4: { stars: 4 }, 5: { stars: 5 } },
    },
    once: true,
    off: (h) => (h.view === "videos" ? clip(h) : photo(h)),
    run: (h, p) => void (h.view === "videos" ? h.clips?.rate(p.stars) : h.rate(p.stars)),
  },
  {
    id: "photo.unrate",
    label: "No stars",
    views: ["photo", "videos"],
    keys: { photo: { 0: {} }, videos: { 0: {} } },
    once: true,
    off: (h) => (h.view === "videos" ? clip(h) : photo(h)),
    run: (h) => void (h.view === "videos" ? h.clips?.rate(0) : h.rate(0)),
  },
  { id: "photo.accept", label: "Accept", views: ["photo"], keys: { photo: { " ": {} } }, once: true, says: true, off: (h) => h.whyNotAccept(), run: (h) => void h.accept() },
  {
    id: "photo.setVerdict",
    label: "Set the verdict",
    views: ["photo"],
    params: { verdict: { type: "text", about: "The photo stays on screen", of: ["keep", "reject", "undecided"] } },
    off: photo,
    run: (h, p) => h.decide({ kind: "verdict", verdict: p.verdict }),
  },
  {
    id: "photo.setStars",
    label: "Set the stars",
    views: ["photo"],
    params: { stars: { type: "integer", about: "How many; the photo stays on screen", min: 0, max: 5 } },
    off: photo,
    run: (h, p) => h.decide({ kind: "stars", stars: p.stars }),
  },
  {
    id: "photo.setReasons",
    label: "Set the reject reasons",
    views: ["photo"],
    params: { reasons: { type: "texts", about: "All of them, such as soft-eye; they replace the ones it had" } },
    off: photo,
    run: (h, p) => h.decide({ kind: "reasons", reasons: p.reasons }),
  },
  {
    id: "photo.clear",
    label: "Clear the decision",
    views: ["photo", "videos"],
    off: (h) => (h.view === "videos" ? clip(h) : photo(h)),
    run(h) {
      if (h.view !== "videos") return h.decide({ kind: "clear" });
      h.clips?.clear();
    },
  },
  {
    id: "photo.setSpecies",
    label: "Name the species",
    views: ["photo"],
    params: { name: { type: "text", about: "The English name; empty takes it off" } },
    off: photo,
    run: (h, p) => void h.species(p.name.trim() || null),
  },
  { id: "photo.analyseAgain", label: "Analyse again", views: ["photo"], off: photo, run: (h) => void h.analyseAgain() },
  { id: "burst.keepOnly", label: "Keep only this", views: ["photo"], keys: { photo: { "shift+k": {} } }, once: true, off: photo, run: (h) => void h.keepOnly() },
  { id: "burst.reject", label: "Reject burst", views: ["photo"], keys: { photo: { "shift+x": {} } }, once: true, off: photo, run: (h) => void h.rejectAll() },
  { id: "burst.accept", label: "Accept burst", views: ["photo"], keys: { photo: { Enter: {} } }, once: true, off: photo, run: (h) => h.acceptBurst() },
  {
    id: "edit.undo",
    label: "Undo",
    views: ["photo", "grid", "videos"],
    keys: { photo: { "ctrl+z": {} }, grid: { "ctrl+z": {} }, videos: { "ctrl+z": {} } },
    run: (h) => void (h.view === "videos" ? h.clips?.undo("undo") : h.history("undo")),
  },
  {
    id: "edit.redo",
    label: "Redo",
    views: ["photo", "grid", "videos"],
    keys: { photo: { "ctrl+y": {} }, grid: { "ctrl+y": {} }, videos: { "ctrl+y": {} } },
    also: {
      photo: { "ctrl+shift+z": {}, "ctrl+shift+y": {} },
      grid: { "ctrl+shift+z": {}, "ctrl+shift+y": {} },
      videos: { "ctrl+shift+z": {}, "ctrl+shift+y": {} },
    },
    run: (h) => void (h.view === "videos" ? h.clips?.undo("redo") : h.history("redo")),
  },

  // ----- The rejects, and the scenes the user corrects
  {
    id: "rejects.move",
    label: "Move to _Rejects",
    views: ["grid", "videos"],
    off: rejectsLeft,
    run: (h) => (h.view === "videos" ? h.clips : h.grid)?.moveRejects(),
  },
  {
    id: "rejects.putBack",
    label: "Put back",
    views: ["grid"],
    params: { to: { type: "text", about: "Kept, or undecided again; it takes the selected rejects", of: ["keep", "undecided"] } },
    off: (h) => (h.grid?.rejectsSelected() ? null : "No reject is selected."),
    run: (h, p) => h.grid?.putBack(p.to),
  },
  {
    id: "scene.move",
    label: "Move to a scene",
    views: ["grid"],
    params: { scene: { type: "text", about: "The scene the selected photos' bursts go to; without it, one of their own", optional: true } },
    off: (h) => inScenes(h) ?? (h.selected.length ? null : "No photo is selected."),
    run: (h, p) => (p.scene === undefined ? h.grid?.moveToScene(null) : sceneOf(h, p.scene, (g) => g.moveToScene(p.scene))),
  },

  // ----- Export to
  {
    id: "export.to",
    label: "Export to",
    views: ["photo", "grid"],
    params: {
      program: { type: "text", about: "The program's id" },
      ...VERSION,
      ...PHOTOS,
    },
    off: exporting,
    run: (h, p) =>
      h.exports.programs.some((x) => x.id === p.program)
        ? send(h, p.photos, (ids) => h.exports.to(p.program, ids, p.version ?? null))
        : `The programs are ${h.exports.programs.map((x) => `${x.id} (${x.name})`).join(", ")}.`,
  },
  { id: "export.choose", label: "Choose a program…", views: ["photo", "grid"], params: { ...VERSION, ...PHOTOS }, off: exporting, run: (h, p) => send(h, p.photos, (ids) => h.exports.choose(ids, p.version ?? null)) },
  { id: "export.crops", label: "Cropped JPEGs…", views: ["photo", "grid"], params: PHOTOS, off: exporting, run: (h, p) => send(h, p.photos, (ids) => void h.exports.crops(ids)) },
  { id: "export.ebird", label: "eBird checklist…", views: ["photo", "grid"], off: exporting, run: (h) => void h.exports.ebird() },
  {
    id: "export.answer",
    label: "Send this version",
    views: ["photo", "grid"],
    params: { version: { type: "text", about: "Which goes", of: ["denoised", "original"] } },
    off: asked("version"),
    run: (h, p) => h.exports.answer(p.version),
  },
  {
    id: "export.write",
    label: "Choose folder…",
    views: ["photo", "grid"],
    params: { unsure: { type: "boolean", about: "Cropped JPEGs of the photos with an unsure species instead of the chosen ones", optional: true } },
    off: asked("file"),
    run: (h, p) => h.exports.write(p.unsure ?? false),
  },
  {
    id: "export.cancel",
    label: "Cancel the export",
    views: ["photo", "grid"],
    off: (h) => (h.exports.asking ? null : "No export waits for an answer."),
    run: (h) => h.exports.answer(null),
  },
  {
    id: "photo.showInFolder",
    label: "Show in folder",
    views: ["photo", "grid", "videos"],
    params: { photos: { type: "integers", about: "Their ids; without it, the selection, else the photo or clip on screen", optional: true } },
    off: (h) => (h.view === "videos" ? clip(h) : null),
    run(h, p) {
      if (h.view === "videos") return p.photos ? "In the videos, it shows the clip on screen." : h.clips?.showInFolder();
      const ids = p.photos ?? (h.selected.length ? h.selected : h.view === "photo" && h.photo !== null ? [h.photo] : []);
      return !ids.length ? NO_PHOTO : ids.every((id: number) => h.has(id)) ? h.showInFolder([...ids]) : "The event has no such photo.";
    },
  },

  // ----- Looking
  { id: "zoom.toggle", label: "Fit or 100%", views: ["photo"], keys: { photo: { z: {} } }, off: photo, run: (h) => void h.toggleZoom() },
  { id: "zoom.fit", label: "Fit", views: ["photo"], also: { photo: { "ctrl+0": {} } }, off: photo, run: (h) => void h.zoomEye(false) },
  { id: "zoom.eye", label: "100% at the eye", views: ["photo"], off: photo, run: (h) => void h.zoomEye(true) },
  { id: "zoom.in", label: "Zoom in", views: ["photo"], keys: { photo: { "+": {} } }, also: { photo: { "=": {}, "ctrl++": {}, "ctrl+=": {} } }, off: photo, run: (h) => void h.zoomBy(1) },
  { id: "zoom.out", label: "Zoom out", views: ["photo"], keys: { photo: { "-": {} } }, also: { photo: { _: {}, "ctrl+-": {}, "ctrl+_": {} } }, off: photo, run: (h) => void h.zoomBy(-1) },
  { id: "look.boxes", label: "Eye and animal", views: ["photo"], keys: { photo: { b: {} } }, once: true, run: (h) => void h.toggleBoxes() },
  { id: "look.lens", label: "Eye lens", views: ["photo"], keys: { photo: { l: {} } }, off: photo, run: (h) => void h.toggleLens() },
  {
    id: "look.frames",
    label: "Frames show",
    views: ["photo"],
    params: { mode: { type: "text", about: "What the frames' thumbnails show; without it, the next one", of: ["frame", "eye", "subject"], optional: true } },
    keys: { photo: { v: {} } },
    off: photo,
    run: (h, p) => void h.setTiles(p.mode ?? null),
  },
  { id: "look.compare", label: "Pin and compare", views: ["photo"], keys: { photo: { c: {} } }, off: photo, run: (h) => void h.togglePin() },
  { id: "look.clipping", label: "Clipping", views: ["photo"], keys: { photo: { o: {} } }, off: photo, run: (h) => void h.toggleClipping() },
  { id: "look.noise", label: "Noise reduction", views: ["photo"], keys: { photo: { n: {} } }, off: photo, run: (h) => void h.toggleNoise() },

  // ----- The eye, and the photo as a JPEG
  { id: "eye.mark", label: "Mark the eye", views: ["photo"], keys: { photo: { e: {} } }, off: photo, run: (h) => void h.toggleMarking() },
  {
    id: "eye.set",
    label: "Set the eye",
    views: ["photo"],
    params: {
      x: { type: "number", about: "Across the photo as stored, before it is turned upright: 0 to 1", min: 0, max: 1 },
      y: { type: "number", about: "Down the photo as stored: 0 to 1", min: 0, max: 1 },
    },
    off: photo,
    run: (h, p) => void h.markEye(p.x, p.y),
  },
  {
    id: "eye.nudge",
    label: "Nudge the eye",
    views: ["photo"],
    params: {
      dx: { type: "integer", about: "Steps to the right, on screen", min: -100, max: 100 },
      dy: { type: "integer", about: "Steps down, on screen", min: -100, max: 100 },
    },
    keys: { photo: { "alt+ArrowLeft": { dx: -1, dy: 0 }, "alt+ArrowRight": { dx: 1, dy: 0 } } },
    also: { photo: { "alt+ArrowUp": { dx: 0, dy: -1 }, "alt+ArrowDown": { dx: 0, dy: 1 } } },
    off: (h) => photo(h) ?? (h.marking ? "The eye is being marked." : null),
    run: (h, p) => void h.nudgeEye(p.dx, p.dy),
  },
  {
    id: "eye.reset",
    label: "Back to the engine's eye",
    views: ["photo"],
    off: (h) => photo(h) ?? (h.hasMark ? null : "The eye has no mark of yours."),
    run: (h) => void h.resetEye(),
  },
  { id: "photo.copyJpeg", label: "Copy as JPEG", views: ["photo"], keys: { photo: { "ctrl+c": {} } }, once: true, off: photo, run: (h) => h.share(false) },
  { id: "photo.saveJpeg", label: "Save as JPEG", views: ["photo"], keys: { photo: { "ctrl+s": {} } }, once: true, off: photo, run: (h) => h.share(true) },

  // ----- The videos' player
  { id: "video.play", label: "Play or pause", views: ["videos"], keys: { videos: { " ": {} } }, off: playable, run: (h) => void h.clips?.togglePlay() },
  { id: "video.stop", label: "Stop", views: ["videos"], keys: { videos: { s: {} } }, off: playable, run: (h) => void h.clips?.stop() },
  {
    id: "video.seek",
    label: "Move in the clip",
    views: ["videos"],
    params: { seconds: { type: "number", about: "Forward, or back below 0" } },
    keys: { videos: { ArrowLeft: { seconds: -1 }, ArrowRight: { seconds: 1 }, "shift+ArrowLeft": { seconds: -5 }, "shift+ArrowRight": { seconds: 5 } } },
    off: playable,
    run: (h, p) => void h.clips?.seekBy(p.seconds),
  },
  {
    id: "video.frame",
    label: "One frame",
    views: ["videos"],
    params: { dir: { type: "integer", about: "1 on, -1 back", of: [-1, 1] } },
    keys: { videos: { ",": { dir: -1 }, ".": { dir: 1 } } },
    off: playable,
    run: (h, p) => void h.clips?.frameStep(p.dir),
  },
  { id: "video.slower", label: "Slower", views: ["videos"], keys: { videos: { "[": {} } }, run: (h) => void h.clips?.stepSpeed(-1) },
  { id: "video.faster", label: "Faster", views: ["videos"], keys: { videos: { "]": {} } }, run: (h) => void h.clips?.stepSpeed(1) },
  {
    id: "video.speed",
    label: "Speed",
    views: ["videos"],
    params: { speed: { type: "number", about: "1 is the clip's own speed", of: SPEEDS } },
    run: (h, p) => void h.clips?.setSpeed(p.speed),
  },
  {
    id: "video.source",
    label: "Proxy or original",
    views: ["videos"],
    params: { source: { type: "text", about: "Which file plays", of: ["proxy", "original"] } },
    run: (h, p) => void h.clips?.pickSource(p.source),
  },
  {
    id: "video.volume",
    label: "Volume",
    views: ["videos"],
    params: { volume: { type: "number", about: "0 is silent, 1 is full", min: 0, max: 1 } },
    run: (h, p) => void h.clips?.setVolume(p.volume),
  },
  { id: "video.loop", label: "Loop", views: ["videos"], keys: { videos: { l: {} } }, run: (h) => void h.clips?.toggleLoop() },
  { id: "video.mute", label: "Sound on or off", views: ["videos"], keys: { videos: { m: {} } }, run: (h) => void h.clips?.toggleMute() },
  { id: "clip.previous", label: "Previous clip", views: ["videos"], keys: { videos: { ArrowUp: {} } }, run: (h) => void h.clips?.stepClip(-1) },
  { id: "clip.next", label: "Next clip", views: ["videos"], keys: { videos: { ArrowDown: {} } }, run: (h) => void h.clips?.stepClip(1) },
  {
    id: "clip.show",
    label: "Show a clip",
    views: ["videos"],
    params: { clip: { type: "integer", about: "The clip's id" } },
    run: (h, p) => (h.clips?.show(p.clip) ? null : "The event has no such clip."),
  },
  { id: "clip.openInPlayer", label: "Open in the default player", views: ["videos"], off: clip, run: (h) => h.clips?.openInPlayer() },
];

const LIST = new CommandList(CULL);
export const command = (id: string): Command | undefined => LIST.get(id);
export const whyNot = (h: CullHost, c: Command): string | null => LIST.whyNot(h, c);
/** Runs a command by its id. Null once it ran, else why it didn't. */
export const runCommand = (h: CullHost, id: string, p?: Params): Answer => LIST.run(h, id, p);
/** The same, but what it changed is saved before it answers: null only if that worked too. */
export async function runSaved(h: CullHost, id: string, p?: Params): Promise<string | null> {
  const before = h.saving;
  const said = runCommand(h, id, p);
  const saving = h.saving;
  return (await said) ?? (saving === before ? null : await saving);
}
/** What a key press runs in a view, or null. */
export const commandOf = (view: CullView, e: Parameters<typeof press>[0]) => LIST.of(view, e);
