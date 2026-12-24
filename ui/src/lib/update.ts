// In-app updates in words, for the title bar's pill and Settings › About's Updates row,
// as drawn on the canvas (TitleBar, update=ready; SettingsAbout, state). Kept pure to be tested.
import type { UpdateReport } from "./api";
import { lasted } from "./storage.ts";

export interface UpdateView {
  /** The row shows at all: not in a developer run. */
  shown: boolean;
  /** The title bar's "Restart to update" pill (and its tooltip). */
  pill: string | null;
  /** The row's grey line under "Updates". */
  looked: string;
  /** The row's middle: what Pickadee knows. */
  headline: string;
  /** Under the headline: the release notes, or why the look failed. */
  detail: string | null;
  /** 0 to 1 while downloading, else null. */
  progress: number | null;
  /** The row's button. */
  action: "restart" | "check" | null;
}

/** "9.1 of 13.4 MB", or "9.1 MB" when the size isn't known. */
export function megabytes(done: number, total: number): string {
  const mb = (n: number) => (n / 1_000_000).toFixed(1);
  return total > 0 ? `${mb(done)} of ${mb(total)} MB` : `${mb(done)} MB`;
}

export function updateView(r: UpdateReport | null, now: number): UpdateView {
  const looked = r?.lookedMs != null ? `Looked ${lasted(now - r.lookedMs)} ago` : "Not looked yet";
  const base = { shown: !!r?.enabled, pill: null, looked, detail: null, progress: null };
  if (!r) return { ...base, headline: "", action: null };
  switch (r.state) {
    case "ready":
      return {
        ...base,
        pill: `Pickadee ${r.version} is ready. Restart to update`,
        headline: `Pickadee ${r.version} is ready`,
        detail: r.notes.trim() || null,
        action: "restart",
      };
    case "downloading":
      return {
        ...base,
        headline: `Downloading Pickadee ${r.version} · ${megabytes(r.done, r.total)}`,
        progress: r.total > 0 ? Math.min(1, r.done / r.total) : null,
        action: null,
      };
    case "checking":
      return { ...base, headline: "Looking for an update…", action: null };
    case "failed":
      return { ...base, headline: "Couldn't look for an update", detail: r.error, action: "check" };
    default:
      return { ...base, headline: "Up to date", action: "check" };
  }
}
