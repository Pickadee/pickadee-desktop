// The keys as the screens name them: every key of Cull's photo view in the list ? opens (KeySheet),
// and Settings' Keyboard. Cull's come from its command list (commands.ts); a row here only says which
// commands go together, and in what words. Tested in ui/tests/keys.test.ts.

import { command } from "./commands.ts";

const CAPS: Record<string, string> = { ctrl: "Ctrl", alt: "Alt", shift: "Shift", ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓", " ": "Space", "-": "−" };

/** The photo view's keys of some commands, as on their keycaps: "Alt ← →", "1–5", "Shift K". */
export function caps(...ids: string[]): string {
  const out: string[] = [];
  let held = "";
  for (const press of ids.flatMap((id) => Object.keys(command(id)?.keys?.photo ?? {}))) {
    const [, mods, key] = /^((?:\w+\+)*)(.+)$/s.exec(press)!;
    // Keys under the same Ctrl, Alt or Shift name it once.
    if (mods !== held) out.push(...mods.split("+").filter(Boolean).map((m) => CAPS[m]));
    held = mods;
    out.push(CAPS[key] ?? (key.length === 1 ? key.toUpperCase() : key));
  }
  return out.length > 2 && out.every((c) => /^\d$/.test(c)) ? `${out[0]}–${out.at(-1)}` : out.join(" ");
}

/** A row of the ? list: a command under its own name, or several under one. */
const row = (id: string): [cap: string, label: string] => [caps(id), command(id)!.label];
const rows = (label: string, ...ids: string[]): [cap: string, label: string] => [caps(...ids), label];

/** Every key of the photo view, in the list ? opens. */
export const SHEET: { name: string; keys: [cap: string, label: string][] }[] = [
  { name: "Decide", keys: ["photo.keep", "photo.reject", "photo.rate", "photo.unrate", "photo.accept", "edit.undo", "edit.redo"].map(row) },
  {
    name: "Burst",
    keys: [
      ...["burst.keepOnly", "burst.reject", "burst.accept"].map(row),
      rows("Photo", "photo.previous", "photo.next"),
      rows("Burst", "burst.previous", "burst.next"),
      ...["filter.next", "view.grid"].map(row),
    ],
  },
  {
    name: "Look",
    keys: [row("zoom.toggle"), rows("Zoom", "zoom.in", "zoom.out"), ...["view.fullScreen", "look.boxes", "look.lens", "look.frames", "look.compare"].map(row)],
  },
  { name: "Photo", keys: ["eye.mark", "eye.nudge", "look.clipping", "look.noise", "photo.copyJpeg", "photo.saveJpeg"].map(row) },
];

/** A row of Settings: each group of commands' keys, apart. */
const line = (label: string, ...groups: string[][]): [string, string] => [groups.map((ids) => caps(...ids)).join(" · "), label];

/** Settings' Keyboard: the keys that work everywhere, then Cull's. */
export const SETTINGS_KEYS: [string, string][] = [
  ["Ctrl K", "Search events, animals and photos"],
  ["Ctrl Shift F", "Search too"],
  ["/", "Search (outside fields; in Cull and Rejects it's a cull key, on the Life list it searches the list)"],
  ["Ctrl Tab", "Next open event"],
  ["Ctrl Shift Tab", "Previous open event"],
  ["Ctrl W", "Close the event on screen"],
  ["Ctrl 1", "All events"],
  ["Ctrl 2–8", "Open events, in order"],
  ["Ctrl 9", "The last open event"],
  ["Ctrl B", "Fold or open the sidebar"],
  ["Ctrl ,", "Settings"],
  ["?", "In Cull, on the photo: all its keys"],
  line("In Cull: keep · reject · accept the suggestion", ["photo.keep"], ["photo.reject"], ["photo.accept"]),
  line("Keep only this photo of its burst", ["burst.keepOnly"]),
  line("Reject the whole burst", ["burst.reject"]),
  line("Accept the burst as sorted", ["burst.accept"]),
  line("Rate the photo · no stars", ["photo.rate"], ["photo.unrate"]),
  line("The next or previous photo · burst", ["photo.previous", "photo.next"], ["burst.previous", "burst.next"]),
  line("The next · previous filter", ["filter.next"], ["filter.previous"]),
  line("Fit, or 100% at the eye", ["zoom.toggle"]),
  line("Zoom in or out", ["zoom.in", "zoom.out"]),
  line("Mark the eye", ["eye.mark"]),
  line("Nudge the eye, with ↑ ↓ too", ["eye.nudge"]),
  line("On the photo: the eye and the animal, without the mouse over it", ["look.boxes"]),
  line("The eye lens on the photo", ["look.lens"]),
  line("Pin the photo, to compare others with it", ["look.compare"]),
  line("Clipped highlights and shadows", ["look.clipping"]),
  line("Noise reduction on the photo", ["look.noise"]),
  line("The frames' thumbnails: photo and eye, eye, subject", ["look.frames"]),
  line("The grid, or the photo", ["view.grid"]),
  line("On the photo: copy it as a small JPEG, without its location", ["photo.copyJpeg"]),
  line("On the photo: save that JPEG to a folder", ["photo.saveJpeg"]),
  line("Full screen", ["view.fullScreen"]),
  line("Undo · redo", ["edit.undo"], ["edit.redo"]),
];
