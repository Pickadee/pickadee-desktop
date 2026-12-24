// The Videos view's rules (video review design, §3–4), apart from Svelte so the UI tests load them.

export type VideoVerdict = "undecided" | "keep" | "reject";
export type VideoFilter = "all" | VideoVerdict;
export type VideoChange = { kind: "verdict"; verdict: VideoVerdict } | { kind: "stars"; stars: number } | { kind: "clear" };

/** The speeds, slowest first: the speed list, and [ and ] step through them. */
export const SPEEDS = [0.25, 0.5, 0.75, 1, 1.5, 2];

/** What the helpers need of a clip. */
export interface ClipLike {
  id: number;
  verdict: string;
  stars: number;
  captured: string | null;
}

export function videoCounts(clips: ClipLike[]): Record<VideoFilter, number> {
  const n = (v: string) => clips.filter((c) => c.verdict === v).length;
  return { all: clips.length, undecided: n("undecided"), keep: n("keep"), reject: n("reject") };
}

/** The clips a filter and a minimum rating show, in shooting order (the list is already in it). */
export function shownClips<C extends ClipLike>(clips: C[], filter: VideoFilter, minStars: number): C[] {
  return clips.filter((c) => (filter === "all" || c.verdict === filter) && c.stars >= minStars);
}

/** The next undecided clip of `shown` after `from`, then from the start; `from` when there is none. */
export function nextUndecided(shown: ClipLike[], from: number): number {
  const i = shown.findIndex((c) => c.id === from);
  const rest = [...shown.slice(i + 1), ...shown.slice(0, Math.max(i, 0))];
  return rest.find((c) => c.verdict === "undecided")?.id ?? from;
}

/** The decision after a change, as the catalog makes it (video_decisions.rs `apply_video`). */
export function applyVideo(d: { verdict: string; stars: number }, ch: VideoChange): { verdict: VideoVerdict; stars: number } {
  if (ch.kind === "clear" || (ch.kind === "verdict" && ch.verdict === "undecided")) return { verdict: "undecided", stars: 0 };
  if (ch.kind === "verdict") return { verdict: ch.verdict, stars: d.stars };
  const stars = Math.min(5, Math.max(0, ch.stars));
  return { verdict: stars > 0 ? "keep" : (d.verdict as VideoVerdict), stars };
}

/** "0:09", "1:03"; "–" when unknown. */
export function mmss(ms: number | null | undefined): string {
  if (ms == null) return "–";
  const s = Math.floor(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** The clips by shoot day, in order; clips with no start make a day of their own (null) at the end. */
export function clipDays<C extends ClipLike>(clips: C[]): { day: string | null; clips: C[] }[] {
  const out: { day: string | null; clips: C[] }[] = [];
  for (const c of clips) {
    const day = c.captured ? c.captured.slice(0, 10) : null;
    const last = out.find((d) => d.day === day);
    if (last) last.clips.push(c);
    else out.push({ day, clips: [c] });
  }
  return out.sort((a, b) => (a.day === null ? 1 : b.day === null ? -1 : a.day.localeCompare(b.day)));
}
