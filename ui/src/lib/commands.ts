// Cull's command list: everything the screen does, by name. A key, a button and the key
// lists (keys.ts) all go through it, so whatever runs a command by its id does what the user can do.
// After LightCraft's command registry. The rules, and what is not in it yet: AGENTS.md, Commands.
// What a command acts on is a `CullHost`: Cull.svelte is one, the tests have another.

import type { Change } from "./api";
import type { Show, TileMode } from "./cull";
import type { CullView } from "./cullbar.svelte";
import { SPEEDS } from "./videos.ts";

/** One setting of a command. */
export interface Param {
  type: "integer" | "number" | "text" | "integers" | "texts";
  about: string;
  /** The only values it takes. */
  of?: readonly (string | number)[];
  min?: number;
  max?: number;
  /** May be left out. */
  optional?: true;
}
/** A change the screens make; the denoise switch is no longer one. */
export type Decision = Exclude<Change, { kind: "dxo" }>;
export type Params = Record<string, unknown>;

/** Key presses, as `press` writes them, with what each gives the command. */
type Keys = Record<string, Params>;

export interface Command {
  id: string;
  /** Its name on the screens. */
  label: string;
  /** The views it works in. */
  views: readonly CullView[];
  params?: Record<string, Param>;
  /** Its keys, by view: the ones the key lists show. */
  keys?: Partial<Record<CullView, Keys>>;
  /** Other keys that do the same, which no list shows. */
  also?: Partial<Record<CullView, Keys>>;
  /** A held key runs it once: its repeats would act on what shows next. */
  once?: true;
  /** Why it can't run now; null when it can. */
  off?: (h: CullHost) => string | null;
  /** Its own run says on screen why it can't, so a key or a button runs it even then. */
  says?: true;
  /** Returns why it did nothing, if it did. `p` is checked against `params` first. */
  run: (h: CullHost, p: any) => string | null | void;
}

/** The grid (EventGrid.svelte), while it shows. */
export interface GridHost {
  /** Undecided photos show: K and X work on the ones selected. */
  deciding(): boolean;
  canBack(): boolean;
  back(): void;
  decide(to: "keep" | "reject"): void;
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
}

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
  has(photo: number): boolean;
  setView(v: CullView): void;
  canBack(): boolean;
  back(): void;
  toggleKeys(): void;
  toggleFull(): void;
  history(which: "undo" | "redo"): void;
  show(photo: number): void;
  step(dir: 1 | -1): void;
  jumpBurst(dir: 1 | -1): void;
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
  acceptBurst(): void;
  keepOnly(): void;
  rejectAll(): void;
  species(name: string | null): void;
  analyseAgain(): void;
  share(save: boolean): void;
  showOnly(show: Show): void;
  showStars(stars: number): void;
  showFiner(key: string): void;
  cycleFilter(dir: 1 | -1): void;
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
  if (h.view === "videos") return to === "keep" ? h.clips?.keep() : h.clips?.reject();
  if (h.view === "grid") return h.grid?.decide(to);
  h.move(to, what !== "photo");
}
const WHAT: Record<string, Param> = {
  what: { type: "text", about: "In the photo view: photo leaves the selection alone; without it, the selection goes first", of: ["selection", "photo"], optional: true },
};

export const CULL: readonly Command[] = [
  // ----- The views
  { id: "view.grid", label: "Grid", views: ["photo", "grid", "videos"], keys: { photo: { g: {} }, videos: { g: {} } }, once: true, run: (h) => h.setView("grid") },
  { id: "view.photo", label: "Photo", views: ["photo", "grid", "videos"], keys: { grid: { g: {} } }, once: true, run: (h) => h.setView("photo") },
  {
    id: "view.videos",
    label: "Videos",
    views: ["photo", "grid", "videos"],
    keys: { grid: { v: {} } },
    once: true,
    off: (h) => (h.videos > 0 ? null : "The event has no videos."),
    run: (h) => h.setView("videos"),
  },
  {
    // Esc: one step out of whatever is open.
    id: "view.back",
    label: "Back",
    views: ["photo", "grid", "videos"],
    also: { photo: { Escape: {} }, grid: { Escape: {} }, videos: { Escape: {} } },
    off: (h) => ((h.view === "grid" ? h.grid?.canBack() : h.view === "videos" ? h.clips?.canBack() : h.canBack()) ? null : "There is nothing to leave."),
    run: (h) => (h.view === "grid" ? h.grid?.back() : h.view === "videos" ? h.clips?.back() : h.back()),
  },
  { id: "view.keys", label: "Keys", views: ["photo"], also: { photo: { "?": {} } }, once: true, run: (h) => h.toggleKeys() },
  {
    id: "view.fullScreen",
    label: "Full screen",
    views: ["photo", "videos"],
    keys: { photo: { F11: {} }, videos: { f: {} } },
    once: true,
    run: (h) => (h.view === "videos" ? h.clips?.toggleFull() : h.toggleFull()),
  },
  {
    id: "panel.show",
    label: "Show a panel",
    views: ["photo", "grid", "videos"],
    params: { panel: { type: "text", about: "Which; details and frames are the photo view's", of: ["column", "details", "frames"] } },
    run: (h, p) => h.setPanel(p.panel, false),
  },
  {
    id: "panel.hide",
    label: "Hide a panel",
    views: ["photo", "grid", "videos"],
    params: { panel: { type: "text", about: "Which; details and frames are the photo view's", of: ["column", "details", "frames"] } },
    run: (h, p) => h.setPanel(p.panel, true),
  },
  {
    id: "grid.group",
    label: "Group by",
    views: ["grid"],
    params: { by: { type: "text", about: "How the grid groups its photos", of: ["scenes", "bursts", "singles"] } },
    run: (h, p) => h.groupBy(p.by),
  },
  {
    id: "grid.tiles",
    label: "Tile size",
    views: ["grid"],
    params: { size: { type: "text", about: "Small, medium or large", of: ["s", "m", "l"] } },
    run: (h, p) => h.tileSize(p.size),
  },

  // ----- What shows
  {
    id: "filter.show",
    label: "Show",
    views: ["photo", "grid", "videos"],
    params: { show: { type: "text", about: "Which photos or clips", of: ["all", "kept", "rejected"] } },
    run: (h, p) => h.showOnly(p.show),
  },
  {
    id: "filter.stars",
    label: "Show a rating",
    views: ["photo", "grid", "videos"],
    params: { stars: { type: "integer", about: "The least rating shown, among the kept; 0 for any", min: 0, max: 5 } },
    run: (h, p) => h.showStars(p.stars),
  },
  {
    id: "filter.finer",
    label: "Show a part",
    views: ["grid", "videos"],
    params: { key: { type: "text", about: "One of the choices under All or Kept" } },
    off: (h) => (h.finer.length ? null : "There is no finer choice here."),
    run: (h, p) => (h.finer.includes(p.key) ? h.showFiner(p.key) : `The choices are ${h.finer.join(", ")}.`),
  },
  { id: "filter.next", label: "Next filter", views: ["photo"], keys: { photo: { f: {} } }, off: photo, run: (h) => h.cycleFilter(1) },
  { id: "filter.previous", label: "Previous filter", views: ["photo"], keys: { photo: { "shift+f": {} } }, off: photo, run: (h) => h.cycleFilter(-1) },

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
    run: (h, p) => (h.has(p.photo) ? h.show(p.photo) : "The event has no such photo."),
  },
  {
    id: "photo.open",
    label: "Open the selected photo",
    views: ["grid"],
    keys: { grid: { Enter: {} } },
    off: (h) => (h.selected.length ? null : "No photo is selected."),
    run: (h) => h.show(h.selected[0]),
  },
  {
    id: "burst.show",
    label: "Show a burst",
    views: ["photo"],
    params: { burst: { type: "integer", about: "Its place in the event, from 1", min: 1 } },
    run: (h, p) => (p.burst <= h.bursts ? h.pickBurst(p.burst - 1) : `The event has ${h.bursts} bursts.`),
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
    run: (h, p) => (h.view === "videos" ? h.clips?.rate(p.stars) : h.rate(p.stars)),
  },
  {
    id: "photo.unrate",
    label: "No stars",
    views: ["photo", "videos"],
    keys: { photo: { 0: {} }, videos: { 0: {} } },
    once: true,
    off: (h) => (h.view === "videos" ? clip(h) : photo(h)),
    run: (h) => (h.view === "videos" ? h.clips?.rate(0) : h.rate(0)),
  },
  { id: "photo.accept", label: "Accept", views: ["photo"], keys: { photo: { " ": {} } }, once: true, says: true, off: (h) => h.whyNotAccept(), run: (h) => h.accept() },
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
    run: (h) => (h.view === "videos" ? h.clips?.clear() : h.decide({ kind: "clear" })),
  },
  {
    id: "photo.setSpecies",
    label: "Name the species",
    views: ["photo"],
    params: { name: { type: "text", about: "The English name; empty takes it off" } },
    off: photo,
    run: (h, p) => h.species(p.name.trim() || null),
  },
  { id: "photo.analyseAgain", label: "Analyse again", views: ["photo"], off: photo, run: (h) => h.analyseAgain() },
  { id: "burst.keepOnly", label: "Keep only this", views: ["photo"], keys: { photo: { "shift+k": {} } }, once: true, off: photo, run: (h) => h.keepOnly() },
  { id: "burst.reject", label: "Reject burst", views: ["photo"], keys: { photo: { "shift+x": {} } }, once: true, off: photo, run: (h) => h.rejectAll() },
  { id: "burst.accept", label: "Accept burst", views: ["photo"], keys: { photo: { Enter: {} } }, once: true, off: photo, run: (h) => h.acceptBurst() },
  {
    id: "edit.undo",
    label: "Undo",
    views: ["photo", "grid", "videos"],
    keys: { photo: { "ctrl+z": {} }, grid: { "ctrl+z": {} }, videos: { "ctrl+z": {} } },
    run: (h) => (h.view === "videos" ? h.clips?.undo("undo") : h.history("undo")),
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
    run: (h) => (h.view === "videos" ? h.clips?.undo("redo") : h.history("redo")),
  },

  // ----- Looking
  { id: "zoom.toggle", label: "Fit or 100%", views: ["photo"], keys: { photo: { z: {} } }, off: photo, run: (h) => h.toggleZoom() },
  { id: "zoom.fit", label: "Fit", views: ["photo"], also: { photo: { "ctrl+0": {} } }, off: photo, run: (h) => h.zoomEye(false) },
  { id: "zoom.eye", label: "100% at the eye", views: ["photo"], off: photo, run: (h) => h.zoomEye(true) },
  { id: "zoom.in", label: "Zoom in", views: ["photo"], keys: { photo: { "+": {} } }, also: { photo: { "=": {}, "ctrl++": {}, "ctrl+=": {} } }, off: photo, run: (h) => h.zoomBy(1) },
  { id: "zoom.out", label: "Zoom out", views: ["photo"], keys: { photo: { "-": {} } }, also: { photo: { _: {}, "ctrl+-": {}, "ctrl+_": {} } }, off: photo, run: (h) => h.zoomBy(-1) },
  { id: "look.boxes", label: "Eye and animal", views: ["photo"], keys: { photo: { b: {} } }, once: true, run: (h) => h.toggleBoxes() },
  { id: "look.lens", label: "Eye lens", views: ["photo"], keys: { photo: { l: {} } }, off: photo, run: (h) => h.toggleLens() },
  {
    id: "look.frames",
    label: "Frames show",
    views: ["photo"],
    params: { mode: { type: "text", about: "What the frames' thumbnails show; without it, the next one", of: ["frame", "eye", "subject"], optional: true } },
    keys: { photo: { v: {} } },
    off: photo,
    run: (h, p) => h.setTiles(p.mode ?? null),
  },
  { id: "look.compare", label: "Pin and compare", views: ["photo"], keys: { photo: { c: {} } }, off: photo, run: (h) => h.togglePin() },
  { id: "look.clipping", label: "Clipping", views: ["photo"], keys: { photo: { o: {} } }, off: photo, run: (h) => h.toggleClipping() },
  { id: "look.noise", label: "Noise reduction", views: ["photo"], keys: { photo: { n: {} } }, off: photo, run: (h) => h.toggleNoise() },

  // ----- The eye, and the photo as a JPEG
  { id: "eye.mark", label: "Mark the eye", views: ["photo"], keys: { photo: { e: {} } }, off: photo, run: (h) => h.toggleMarking() },
  {
    id: "eye.set",
    label: "Set the eye",
    views: ["photo"],
    params: {
      x: { type: "number", about: "Across the photo as stored, before it is turned upright: 0 to 1", min: 0, max: 1 },
      y: { type: "number", about: "Down the photo as stored: 0 to 1", min: 0, max: 1 },
    },
    off: photo,
    run: (h, p) => h.markEye(p.x, p.y),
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
    run: (h, p) => h.nudgeEye(p.dx, p.dy),
  },
  {
    id: "eye.reset",
    label: "Back to the engine's eye",
    views: ["photo"],
    off: (h) => photo(h) ?? (h.hasMark ? null : "The eye has no mark of yours."),
    run: (h) => h.resetEye(),
  },
  { id: "photo.copyJpeg", label: "Copy as JPEG", views: ["photo"], keys: { photo: { "ctrl+c": {} } }, once: true, off: photo, run: (h) => h.share(false) },
  { id: "photo.saveJpeg", label: "Save as JPEG", views: ["photo"], keys: { photo: { "ctrl+s": {} } }, once: true, off: photo, run: (h) => h.share(true) },

  // ----- The videos' player
  { id: "video.play", label: "Play or pause", views: ["videos"], keys: { videos: { " ": {} } }, off: playable, run: (h) => h.clips?.togglePlay() },
  { id: "video.stop", label: "Stop", views: ["videos"], keys: { videos: { s: {} } }, off: playable, run: (h) => h.clips?.stop() },
  {
    id: "video.seek",
    label: "Move in the clip",
    views: ["videos"],
    params: { seconds: { type: "number", about: "Forward, or back below 0" } },
    keys: { videos: { ArrowLeft: { seconds: -1 }, ArrowRight: { seconds: 1 }, "shift+ArrowLeft": { seconds: -5 }, "shift+ArrowRight": { seconds: 5 } } },
    off: playable,
    run: (h, p) => h.clips?.seekBy(p.seconds),
  },
  {
    id: "video.frame",
    label: "One frame",
    views: ["videos"],
    params: { dir: { type: "integer", about: "1 on, -1 back", of: [-1, 1] } },
    keys: { videos: { ",": { dir: -1 }, ".": { dir: 1 } } },
    off: playable,
    run: (h, p) => h.clips?.frameStep(p.dir),
  },
  { id: "video.slower", label: "Slower", views: ["videos"], keys: { videos: { "[": {} } }, run: (h) => h.clips?.stepSpeed(-1) },
  { id: "video.faster", label: "Faster", views: ["videos"], keys: { videos: { "]": {} } }, run: (h) => h.clips?.stepSpeed(1) },
  {
    id: "video.speed",
    label: "Speed",
    views: ["videos"],
    params: { speed: { type: "number", about: "1 is the clip's own speed", of: SPEEDS } },
    run: (h, p) => h.clips?.setSpeed(p.speed),
  },
  {
    id: "video.source",
    label: "Proxy or original",
    views: ["videos"],
    params: { source: { type: "text", about: "Which file plays", of: ["proxy", "original"] } },
    run: (h, p) => h.clips?.pickSource(p.source),
  },
  {
    id: "video.volume",
    label: "Volume",
    views: ["videos"],
    params: { volume: { type: "number", about: "0 is silent, 1 is full", min: 0, max: 1 } },
    run: (h, p) => h.clips?.setVolume(p.volume),
  },
  { id: "video.loop", label: "Loop", views: ["videos"], keys: { videos: { l: {} } }, run: (h) => h.clips?.toggleLoop() },
  { id: "video.mute", label: "Sound on or off", views: ["videos"], keys: { videos: { m: {} } }, run: (h) => h.clips?.toggleMute() },
  { id: "clip.previous", label: "Previous clip", views: ["videos"], keys: { videos: { ArrowUp: {} } }, run: (h) => h.clips?.stepClip(-1) },
  { id: "clip.next", label: "Next clip", views: ["videos"], keys: { videos: { ArrowDown: {} } }, run: (h) => h.clips?.stepClip(1) },
  {
    id: "clip.show",
    label: "Show a clip",
    views: ["videos"],
    params: { clip: { type: "integer", about: "The clip's id" } },
    run: (h, p) => (h.clips?.show(p.clip) ? null : "The event has no such clip."),
  },
];

const BY_ID = new Map(CULL.map((c) => [c.id, c]));
export const command = (id: string): Command | undefined => BY_ID.get(id);

/** Why a command can't run now; null when it can. */
export function whyNot(h: CullHost, c: Command): string | null {
  if (!c.views.includes(h.view)) return `${c.label} works in ${c.views.join(" and ")}, not in ${h.view}.`;
  return c.off?.(h) ?? null;
}

/** What is wrong with a command's settings; null when nothing is. */
export function wrongParams(c: Command, p: Params): string | null {
  const known = c.params ?? {};
  for (const k of Object.keys(p)) if (!Object.hasOwn(known, k)) return `${c.id} has no ${k}.`;
  for (const [k, spec] of Object.entries(known)) {
    const v = p[k];
    if (v === undefined) {
      if (spec.optional) continue;
      return `${c.id} needs ${k}.`;
    }
    const list = spec.type === "integers" || spec.type === "texts";
    if (list !== Array.isArray(v)) return `${k} is ${list ? "a list" : "one value"}.`;
    const text = spec.type === "text" || spec.type === "texts";
    for (const one of list ? (v as unknown[]) : [v]) {
      if (text ? typeof one !== "string" : !Number.isFinite(one)) return `${k} is ${text ? "text" : "a number"}.`;
      if (spec.type.startsWith("integer") && !Number.isInteger(one)) return `${k} is a whole number.`;
      if (spec.of && !spec.of.includes(one as string | number)) return `${k} is one of ${spec.of.join(", ")}.`;
      if ((spec.min !== undefined && (one as number) < spec.min) || (spec.max !== undefined && (one as number) > spec.max)) return `${k} is out of range.`;
    }
  }
  return null;
}

/** Runs a command by its id. Null once it ran, else why it didn't. */
export function runCommand(h: CullHost, id: string, p: Params = {}): string | null {
  const c = BY_ID.get(id);
  if (!c) return `There is no command ${id}.`;
  const wrong = wrongParams(c, p);
  if (wrong) return wrong;
  const why = whyNot(h, c);
  if (why && !(c.says && c.views.includes(h.view))) return why;
  return c.run(h, p) ?? why;
}

/** A key press as the list writes it: "k", "shift+k", "ctrl+z", "alt+ArrowLeft". */
export function press(e: Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">): string {
  const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  return (e.ctrlKey || e.metaKey ? "ctrl+" : e.altKey ? "alt+" : "") + (e.shiftKey ? "shift+" : "") + k;
}

const KEYS: Record<CullView, Map<string, { command: Command; params: Params }>> = { photo: new Map(), grid: new Map(), videos: new Map() };
for (const c of CULL) {
  for (const by of [c.keys, c.also]) {
    for (const [view, keys] of Object.entries(by ?? {}) as [CullView, Keys][]) for (const [k, params] of Object.entries(keys)) KEYS[view].set(k, { command: c, params });
  }
}

/**
 * What a key press runs in a view, or null. Shift counts only where the list says so: some keyboards
 * need it for a digit or a sign. With Ctrl and a letter it is another shortcut (Ctrl+Shift+C).
 */
export function commandOf(view: CullView, e: Parameters<typeof press>[0]): { command: Command; params: Params } | null {
  const p = press(e);
  const found = KEYS[view].get(p);
  if (found || !e.shiftKey || /^ctrl\+shift\+[a-z]$/.test(p)) return found ?? null;
  return KEYS[view].get(p.replace("shift+", "")) ?? null;
}
