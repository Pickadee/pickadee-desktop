// The models' download in words (src-tauri/src/models.rs): the first run's line above its buttons,
// Settings' Models row and the title bar's chip. Kept pure to be tested.
import type { ModelsReport } from "./api";

const PARTS: Record<string, string> = {
  animal: "Find the animal and its eye",
  species: "Name the species",
  search: "Search photos by what they show",
};

/** "412 MB", "1.48 GB"; `like` is the size whose unit it takes. */
export function sizeOf(bytes: number, like = bytes): string {
  return like >= 999.5e6 ? `${(bytes / 1e9).toFixed(2)} GB` : `${Math.round(bytes / 1e6)} MB`;
}

export function timeLeft(seconds: number | null): string | null {
  if (seconds === null) return null;
  if (seconds <= 60) return "Less than a minute left";
  const minutes = Math.ceil(seconds / 60);
  return minutes < 90 ? `About ${minutes} min left` : `About ${Math.round(minutes / 60)} h left`;
}

export interface ModelsView {
  title: string;
  detail: string;
  /** "run" moves, "wait" is the user's pause, "warn" needs a look. */
  tone: "run" | "wait" | "warn" | "ok";
  /** 0 to 1 once some of it is here, else null. */
  share: number | null;
  action: "download" | "pause" | "resume" | "retry" | "folder" | null;
}

export const ACTIONS: Record<NonNullable<ModelsView["action"]>, string> = {
  download: "Download",
  pause: "Pause",
  resume: "Resume",
  retry: "Try again",
  folder: "Choose another folder…",
};

/** The command each one runs. */
export const ACTION_COMMANDS: Record<NonNullable<ModelsView["action"]>, [id: string, params?: { download: boolean }]> = {
  download: ["models.download"],
  pause: ["models.pause"],
  resume: ["models.download"],
  retry: ["models.download"],
  folder: ["models.chooseFolder", { download: true }],
};

/** Null until the report is read. */
export function modelsView(r: ModelsReport | null): ModelsView | null {
  if (!r) return null;
  const sofar = `${sizeOf(r.done)} of ${sizeOf(r.total)}`;
  const share = r.done > 0 && r.total > 0 ? r.done / r.total : null;
  switch (r.state) {
    case "ready":
      return { title: "Models downloaded", detail: sizeOf(r.total), tone: "ok", share: null, action: null };
    case "downloading":
      return {
        title: "Models",
        detail: [sofar, timeLeft(r.secondsLeft)].filter(Boolean).join(" · "),
        tone: "run",
        share: share ?? 0,
        action: "pause",
      };
    case "paused":
      return { title: "Models paused", detail: sofar, tone: "wait", share, action: "resume" };
    case "offline":
      return { title: "No internet connection", detail: "Goes on by itself when it is back", tone: "warn", share, action: null };
    case "full": {
      const drive = /^[A-Za-z]:/.exec(r.folder)?.[0].toUpperCase();
      return {
        title: drive ? `Not enough room on ${drive}` : "Not enough room for the models",
        detail: `Needs ${sizeOf(r.need)}, ${sizeOf(r.free, r.need)} is free`,
        tone: "warn",
        share: null,
        action: "folder",
      };
    }
    case "damaged": {
      const part = r.parts.find((p) => p.part === r.part);
      const again = part ? ` · ${sizeOf(part.total - part.done)} to download again` : "";
      return { title: "A file arrived damaged", detail: `${PARTS[r.part] ?? r.part}${again}`, tone: "warn", share: null, action: "retry" };
    }
    case "refused":
      return { title: "The models can’t be downloaded now", detail: "Try again later", tone: "warn", share, action: "retry" };
    case "unwritable":
      return { title: "Can’t write in the models folder", detail: r.error, tone: "warn", share: null, action: "folder" };
    default:
      return { title: "Models", detail: "Not downloaded", tone: "wait", share: null, action: r.enabled ? "download" : null };
  }
}

/** The title bar's chip while the models aren't all here; null when they are, and in a developer run
 * that downloads none. `share` draws a ring in place of the dot. */
export function modelsChip(r: ModelsReport | null): { text: string; title: string; warn: boolean; share: number | null } | null {
  const v = modelsView(r);
  if (!r?.enabled || !v || r.state === "ready") return null;
  if (r.state === "none") return { text: "No models", title: "Models: not downloaded", warn: true, share: null };
  const title = `${v.title}: ${v.detail}`;
  if (r.state === "downloading") return { text: `Models ${Math.floor((v.share ?? 0) * 100)}%`, title, warn: false, share: v.share };
  return { text: r.state === "paused" ? "Models paused" : "Models stopped", title, warn: v.tone === "warn", share: null };
}

/** What the setup's photo shows: each part of the models, once it is in. */
export function shows(r: ModelsReport | null): { animal: boolean; species: boolean; search: boolean } {
  const has = (part: string) => !!r?.parts.some((p) => p.part === part && p.total > 0 && p.done >= p.total);
  return { animal: has("animal"), species: has("species"), search: has("search") };
}

/** The suggestions wait for a download: said beside the reading of the events. */
export const waiting = (r: ModelsReport | null) => !!r?.enabled && r.state !== "ready" && r.state !== "none";
