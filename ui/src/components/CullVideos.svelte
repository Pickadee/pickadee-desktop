<script lang="ts">
  // The Videos view of an event (video review design, §3–5), ported from the approved board
  // (CullVideos.dc.html): the filters and a minimum rating on top, the selected clip playing on the
  // left with its facts and its decision under it, the event's clips by shoot day on the right, and
  // the footer's counts with Move N to _Rejects. Selecting a clip starts it playing; a verdict (K, X,
  // the buttons, stars on a clip not yet kept) selects the next undecided clip the filters show, while
  // stars on a kept clip and Clear stay on it. Rejecting keeps a clip's stars. The proxy plays when
  // the clip has one and the choice is Proxy (remembered on this computer); a file that fails falls back to
  // the other, and when both fail the clip reads "Pickadee can't play this video". While the library
  // doesn't answer, playback waits and nothing says it can't play. A clip with no thumbnail gets a
  // frame taken the first time it plays. Cull passes its keys here (`key`) while the view shows, and
  // Ctrl+Z / Ctrl+Shift+Z to `undo`: they take back the event's clip decisions, never its photos'.
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import * as api from "../lib/api";
  import type { VideoSummary } from "../lib/api";
  import type { Params } from "../lib/commands";
  import { longDay, shortDay, size } from "../lib/format";
  import { storage } from "../lib/storage.svelte";
  import { applyVideo, clipDays, mmss, nextUndecided, shownClips, SPEEDS, videoCounts, type VideoChange, type VideoFilter } from "../lib/videos";

  interface Props {
    event: number;
    onchanged?: () => void;
    /** What it shows: the title bar picks All, Kept or Rejected and the rating; Undecided is here, under All. */
    filter: VideoFilter;
    minStars: number;
    /** The clips' counts, for the title bar's marks. */
    oncounts?: (c: { all: number; kept: number; rejected: number; undecided: number }) => void;
    /** Runs one of Cull's commands (commands.ts): what the buttons do. */
    oncommand: (id: string, params?: Params) => void;
  }
  let { event, onchanged, filter = $bindable(), minStars = $bindable(), oncounts, oncommand }: Props = $props();

  type Source = "proxy" | "original";
  const SOURCE_KEY = "pickadee.videoSource";
  function readSource(): Source {
    try {
      return localStorage.getItem(SOURCE_KEY) === "original" ? "original" : "proxy";
    } catch {
      return "proxy";
    }
  }
  function saveSource(s: Source) {
    try {
      localStorage.setItem(SOURCE_KEY, s);
    } catch {
      // Not kept: the choice holds until the app closes.
    }
  }

  let clips = $state<VideoSummary[]>([]);
  let loaded = $state(false);
  let selected = $state<number | null>(null);
  /** The proxy or the original; remembered on this computer (spec §3). */
  let source = $state<Source>(readSource());
  /** What the player plays now: the choice, or the other file after a fallback. */
  let using = $state<Source>("proxy");
  let player = $state<HTMLVideoElement | undefined>();
  let playing = $state(false),
    muted = $state(readSound().muted),
    at = $state(0),
    duration = $state(0);
  /** Neither file decodes (the library answering): "Pickadee can't play this video", with the format. */
  let cantPlay = $state(false);
  /** The library didn't answer when the clip loaded: it loads again once it does. */
  let waiting = $state(false);
  let format = $state<string | null>(null);
  /** The picture's own size, for the facts line when the sidecar gives no format. */
  let picture = $state<string | null>(null);
  let note = $state<{ lines: string[]; error: boolean } | null>(null);
  let busy = $state(false);
  let menuOpen = $state(false);
  /** Clips whose thumbnail the cache doesn't have (the tile showed a placeholder). */
  let noThumb = $state(new Set<number>());
  /** A tile's image asked for again after its frame was kept, by clip. */
  let thumbAgain = $state<Record<number, number>>({});

  // ----- The controls (board CullVideoControls) ----------------------------------------

  const speedLabel = (s: number) => `${s}×`;
  /** The playing speed: kept for the next clip while the view is open. */
  let speed = $state(1);
  let loop = $state(false);
  let speedOpen = $state(false);
  let speedEl = $state<HTMLElement | undefined>();
  /** The volume and sound off, kept on this computer (as Proxy or Original is). */
  const SOUND_KEY = "pickadee.videoSound";
  function readSound(): { volume: number; muted: boolean } {
    try {
      const s = JSON.parse(localStorage.getItem(SOUND_KEY) ?? "null");
      if (s && typeof s.volume === "number") return { volume: Math.min(1, Math.max(0, s.volume)), muted: !!s.muted };
    } catch {
      // Nothing kept, or unreadable: full sound.
    }
    return { volume: 1, muted: false };
  }
  let volume = $state(readSound().volume);
  let soundTimer: ReturnType<typeof setTimeout> | undefined;
  function saveSound() {
    clearTimeout(soundTimer);
    soundTimer = setTimeout(() => {
      try {
        localStorage.setItem(SOUND_KEY, JSON.stringify({ volume, muted }));
      } catch {
        // Not kept: it holds until the app closes.
      }
    }, 300);
  }
  /** The clip on the whole screen (F); the bar and the verdict show while the mouse moves. */
  let full = $state(false);
  let idle = $state(false);
  let idleTimer: ReturnType<typeof setTimeout> | undefined;
  let volEl = $state<HTMLElement | undefined>();

  const shown = $derived(shownClips(clips, filter, minStars));
  const counts = $derived(videoCounts(clips));
  $effect(() => oncounts?.({ all: counts.all, kept: counts.keep, rejected: counts.reject, undecided: counts.undecided }));
  const days = $derived(clipDays(shown));
  const current = $derived(clips.find((c) => c.id === selected) ?? null);
  /** The rejects Move N to _Rejects can move: Pickadee's own, still in the event. Found ones stay where
   * they are (marked only), so they never count here; the title bar's Rejected has them. */
  const rejectsHere = $derived(clips.filter((c) => c.verdict === "reject" && c.location === "event" && c.origin === "imported"));
  const inRejects = $derived(current?.location === "rejects");
  /** The clip's length: the element's once it knows it, else the catalog's. */
  const lengthMs = $derived(duration > 0 ? duration * 1000 : (current?.durationMs ?? null));


  let listEl = $state<HTMLElement | undefined>();
  let scrubEl = $state<HTMLElement | undefined>();
  let moreEl = $state<HTMLElement | undefined>();
  let gone = false;

  // ----- Loading and selecting ------------------------------------------------------------------

  onMount(() => {
    api
      .eventVideos(event)
      .then((list) => {
        clips = list;
        loaded = true;
        selected = (list.find((c) => c.verdict === "undecided") ?? list[0])?.id ?? null;
      })
      .catch((e) => say([String(e)], true));
  });

  // Leaving the view stops the clip, and lets go of its file.
  onDestroy(() => {
    gone = true;
    cancelAnimationFrame(raf);
    clearTimeout(noteTimer);
    clearTimeout(idleTimer);
    // Leaving the view (G, another event) in full screen gives the window back.
    document.documentElement.classList.remove("pickadee-video-full");
    if (full && api.inApp) import("@tauri-apps/api/window").then(({ getCurrentWindow }) => getCurrentWindow().setFullscreen(false)).catch(() => {});
    if (player) {
      player.pause();
      player.removeAttribute("src");
      player.load();
    }
  });

  /** The files tried for the clip on screen, so a fallback goes to each once. */
  let tried = new Set<Source>();
  /** Where to start once the new file knows its length (a switch between proxy and original). */
  let resumeAt = 0;
  /** Counts the files put in the player, so a late look after an error knows it is still its file's. */
  let loads = 0;

  // Selecting a clip starts it playing.
  $effect(() => {
    const id = selected;
    untrack(() => {
      if (id !== null) open(id);
    });
  });

  function open(id: number) {
    const c = clips.find((x) => x.id === id);
    if (!c) return;
    tried = new Set();
    format = null;
    picture = null;
    menuOpen = false;
    load(c, c.hasProxy && source === "proxy" ? "proxy" : "original", 0, true);
    api
      .videoFormat(id)
      .then((f) => {
        if (selected === id) format = f;
      })
      .catch(() => {});
    tick().then(() => listEl?.querySelector(`[data-clip="${id}"]`)?.scrollIntoView({ block: "nearest" }));
  }

  /** Puts one of the clip's files in the player, at `from` seconds, playing or not. */
  function load(c: VideoSummary, use: Source, from: number, play: boolean) {
    if (!player) return;
    loads++;
    using = use;
    tried.add(use);
    cantPlay = false;
    waiting = false;
    duration = 0;
    at = from;
    resumeAt = from;
    // Always with CORS (every pickadee route allows any page), so a frame can be taken of any clip whose
    // tile has no thumbnail, even one found out after it loaded.
    player.crossOrigin = "anonymous";
    player.src = api.videoUrl(c.id, use === "proxy");
    if (play) player.play().catch(() => {});
  }

  /**
   * The file failed: the other one once, then "can't play"; nothing while the library is away. The
   * title bar may learn that the library went away a moment after the file failed, so the clip waits
   * 1.5 s and looks again before deciding.
   */
  function failed() {
    const c = current;
    if (!c || gone || !player?.getAttribute("src")) return;
    waiting = true;
    const load0 = loads;
    const from = player.currentTime || resumeAt;
    setTimeout(() => {
      // Another clip or file since (or the library came back and loaded it again): not this one's.
      if (gone || loads !== load0 || current?.id !== c.id || storage.offline) return;
      waiting = false;
      const other: Source | null = using === "proxy" ? "original" : c.hasProxy ? "proxy" : null;
      if (other && !tried.has(other)) load(c, other, from, true);
      else {
        cantPlay = true;
        playing = false;
      }
    }, 1500);
  }

  // The library answers again: the clip that waited, or failed meanwhile, loads again.
  $effect(() => {
    if (storage.offline) return;
    untrack(() => {
      const c = current;
      if (!c || !(waiting || cantPlay)) return;
      tried = new Set();
      load(c, c.hasProxy && source === "proxy" ? "proxy" : "original", at, true);
    });
  });

  /** Proxy or Original picked: kept for next time, and the clip goes on from the same moment. */
  function pickSource(s: Source) {
    source = s;
    saveSource(s);
    const c = current;
    if (!c || !player || s === using) return;
    tried = new Set();
    load(c, s, player.currentTime, !player.paused);
  }

  // ----- The player -----------------------------------------------------------------------------

  let raf = 0;
  function follow() {
    if (!player) return;
    at = player.currentTime;
    raf = player.paused ? 0 : requestAnimationFrame(follow);
  }

  function metadata() {
    if (!player) return;
    duration = Number.isFinite(player.duration) ? player.duration : 0;
    if (player.videoWidth) picture = `${player.videoWidth}×${player.videoHeight}`;
    if (resumeAt > 0 && resumeAt < duration) player.currentTime = resumeAt;
    resumeAt = 0;
    // A clip the catalog has no length for gets the element's, on its tile too.
    const c = current;
    if (c && c.durationMs == null && duration > 0) clips = clips.map((x) => (x.id === c.id ? { ...x, durationMs: Math.round(duration * 1000) } : x));
  }

  function togglePlay() {
    if (!player || cantPlay) return;
    if (player.paused) player.play().catch(() => {});
    else player.pause();
  }

  function seekBy(seconds: number) {
    if (!player || !duration) return;
    player.currentTime = Math.min(duration, Math.max(0, player.currentTime + seconds));
    at = player.currentTime;
  }

  /** One frame back or forward, paused; the rate from the format ("50p"), else 50. */
  function frameStep(dir: -1 | 1) {
    if (!player) return;
    player.pause();
    const fps = Number(/(\d+(?:\.\d+)?)p\b/.exec(format ?? "")?.[1]) || 50;
    seekBy(dir / fps);
  }

  function toggleMute() {
    muted = !muted;
    saveSound();
  }

  // The player follows the controls: a new file starts at the speed (its default rate), with the
  // sound and loop as set.
  $effect(() => {
    if (!player) return;
    player.defaultPlaybackRate = speed;
    player.playbackRate = speed;
  });
  $effect(() => {
    if (!player) return;
    player.volume = volume;
    player.muted = muted;
  });
  $effect(() => {
    if (player) player.loop = loop;
  });

  /** Stop: paused, back at the start. */
  function stop() {
    if (!player || cantPlay) return;
    player.pause();
    player.currentTime = 0;
    at = 0;
  }

  /** A speed from the list, or one step slower or faster ([ and ]). */
  function setSpeed(s: number) {
    speed = s;
    speedOpen = false;
  }
  function stepSpeed(dir: -1 | 1) {
    const i = SPEEDS.indexOf(speed);
    speed = SPEEDS[Math.min(SPEEDS.length - 1, Math.max(0, (i < 0 ? SPEEDS.indexOf(1) : i) + dir))];
  }

  let volDragging = false;
  function volumeTo(e: PointerEvent) {
    if (!volEl) return;
    const r = volEl.getBoundingClientRect();
    volume = Math.round(Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)) * 100) / 100;
    muted = volume === 0;
    saveSound();
  }
  function volumeKey(e: KeyboardEvent) {
    const d = e.key === "ArrowLeft" || e.key === "ArrowDown" ? -0.05 : e.key === "ArrowRight" || e.key === "ArrowUp" ? 0.05 : 0;
    if (!d) return;
    e.preventDefault();
    e.stopPropagation();
    volume = Math.round(Math.min(1, Math.max(0, volume + d)) * 100) / 100;
    muted = volume === 0;
    saveSound();
  }

  /** The window goes full screen with the player over it; the bar hides while the clip plays. */
  async function setFull(on: boolean) {
    if (full === on) return;
    full = on;
    // The shell's row is its own stacking layer, under the title bar: lifted while in full screen.
    document.documentElement.classList.toggle("pickadee-video-full", on);
    speedOpen = false;
    wake();
    if (api.inApp) {
      try {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        await getCurrentWindow().setFullscreen(on);
      } catch (e) {
        say([String(e)], true);
      }
    }
  }

  /** The mouse moved (or a key): the bar shows, and hides again 2.5 s later while the clip plays. */
  function wake() {
    idle = false;
    clearTimeout(idleTimer);
    if (full) idleTimer = setTimeout(() => (idle = full && playing && !speedOpen), 2500);
  }
  $effect(() => {
    // Paused, the bar stays; playing again, it hides after a while.
    if (playing) untrack(wake);
    else {
      clearTimeout(idleTimer);
      idle = false;
    }
  });

  /** A click on a bar's button lets go of the focus, so Space keeps playing and pausing. */
  function letGo(e: PointerEvent) {
    (e.target as HTMLElement | null)?.closest("button")?.blur();
  }

  let scrubbing = false;
  function scrubTo(e: PointerEvent) {
    if (!scrubEl || !player || !duration) return;
    const r = scrubEl.getBoundingClientRect();
    const f = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
    player.currentTime = f * duration;
    at = player.currentTime;
  }

  // ----- A frame for a clip with no thumbnail -----------------------------------------------------

  /** The tile's image wasn't there: a placeholder, and a frame of the clip if it is the one loaded. */
  function noImage(id: number) {
    if (noThumb.has(id)) return;
    noThumb = new Set(noThumb).add(id);
    if (id === selected && player && player.readyState >= 2) takeFrame(id);
  }

  /** Draws the frame on screen at 320 px wide and keeps it as the clip's thumbnail. */
  function takeFrame(id: number) {
    if (!player || !noThumb.has(id) || !player.videoWidth) return;
    const canvas = document.createElement("canvas");
    canvas.width = 320;
    canvas.height = Math.round((320 * player.videoHeight) / player.videoWidth);
    const ms = (Number.isFinite(player.duration) ? player.duration : 0) * 1000;
    try {
      canvas.getContext("2d")?.drawImage(player, 0, 0, canvas.width, canvas.height);
      canvas.toBlob(
        (blob) => {
          if (!blob) return;
          // Sent without a type, so the protocol gets a plain POST (an image type would ask it first).
          api
            .postVideoFrame(id, blob.slice(0, blob.size, ""), ms)
            .then(() => {
              const left = new Set(noThumb);
              left.delete(id);
              noThumb = left;
              thumbAgain = { ...thumbAgain, [id]: (thumbAgain[id] ?? 0) + 1 };
            })
            .catch(() => {});
        },
        "image/jpeg",
        0.85,
      );
    } catch {
      // A frame the page may not read: the tile keeps its placeholder.
    }
  }

  /** The tile's image: asked for again (a new query) once a frame was kept. */
  function thumbOf(id: number): string {
    const url = api.videoThumbUrl(id);
    const n = thumbAgain[id];
    return n && url.startsWith("http") ? `${url}?v=${n}` : url;
  }

  // ----- Deciding ---------------------------------------------------------------------------------

  /** Decisions go to the catalog one after another, in the order they were made. */
  let queue: Promise<string | null> = Promise.resolve(null);
  export const saving = () => queue;
  function enqueue<T>(job: () => Promise<T>): Promise<T> {
    const run = queue.then(job);
    queue = run.then(() => null, String);
    return run;
  }

  function put(after: VideoSummary) {
    clips = clips.map((c) => (c.id === after.id ? after : c));
  }

  /** The next undecided clip the filters show after `from` (kept in the order though it may now be filtered out). */
  function nextAfter(from: number): number {
    const list = clips.filter((c) => c.id === from || shownClips([c], filter, minStars).length > 0);
    return nextUndecided(list, from);
  }

  /** Changes on their way to the catalog, by clip: its answer is put only once the last one is in. */
  const pending = new Map<number, number>();
  const sent = (id: number) => pending.set(id, (pending.get(id) ?? 0) + 1);
  /** True when no later change of the clip is still on its way. */
  const settled = (id: number) => {
    const n = (pending.get(id) ?? 1) - 1;
    if (n > 0) pending.set(id, n);
    else pending.delete(id);
    return n <= 0;
  };

  /**
   * A decision shows at once, as the catalog will make it (`applyVideo`), and the selection moves on
   * then, so a quick second K decides the next clip; the catalog's answer follows. Refused, the clip
   * goes back to what it was and the footer says why.
   */
  function decide(change: VideoChange) {
    const was = current;
    if (!was) return;
    const guess: VideoSummary = { ...was, ...applyVideo(was, change) };
    put(guess);
    // Stars on a clip already kept (and Keep on it), stars that leave its verdict as it was, and
    // Clear, stay on it; any other verdict moves on.
    const stay =
      change.kind === "clear" || (was.verdict === "keep" && guess.verdict === "keep") || (change.kind === "stars" && guess.verdict === was.verdict);
    if (!stay && selected === was.id) selected = nextAfter(was.id);
    sent(was.id);
    enqueue(() => api.decideVideo(was.id, change))
      .then((after) => {
        if (settled(was.id)) put(after);
        onchanged?.();
      })
      .catch((e) => {
        if (settled(was.id)) put(was);
        say([String(e)], true);
      });
  }

  /**
   * A clip in _Rejects comes back into the event's Video folder, kept or undecided; shown at once.
   * Refused (some of its files stayed behind, the clip itself back and kept), the clips are read again
   * and the selection stays where it is.
   */
  function restore(verdict: "keep" | "undecided", stars = 0) {
    const was = current;
    if (!was) return;
    put({ ...was, location: "event", verdict, stars: verdict === "keep" ? stars || was.stars : 0 });
    if (verdict === "keep" && selected === was.id) selected = nextAfter(was.id);
    sent(was.id);
    enqueue(async () => {
      const back = await api.restoreVideo(was.id, verdict);
      return stars > 0 ? api.decideVideo(was.id, { kind: "stars", stars }) : back;
    })
      .then((after) => {
        if (settled(was.id)) put(after);
        onchanged?.();
      })
      .catch((e) => {
        settled(was.id);
        say([String(e)], true);
        api
          .eventVideos(event)
          .then((list) => {
            clips = list;
            onchanged?.();
          })
          .catch(() => {});
      });
  }

  /** Keep, or Restore for a clip in _Rejects (K and the button). */
  function keep() {
    if (inRejects) restore("keep");
    else decide({ kind: "verdict", verdict: "keep" });
  }

  /** Stars, which keep the clip: one in _Rejects comes back for them. */
  function giveStars(n: number) {
    if (inRejects && n > 0) restore("keep", n);
    else decide({ kind: "stars", stars: n });
  }

  /** Clear: undecided with no stars; a clip in _Rejects is put back, undecided. */
  function clear() {
    if (inRejects) restore("undecided");
    else decide({ kind: "clear" });
  }

  /** Undo and redo of the event's clip decisions only. */
  export function undo(which: "undo" | "redo") {
    enqueue(() => (which === "undo" ? api.undoVideo(event) : api.redoVideo(event)))
      .then((changed) => {
        if (changed.length === 0) return;
        const by = new Map(changed.map((c) => [c.id, c]));
        clips = clips.map((c) => by.get(c.id) ?? c);
        onchanged?.();
        selected = changed[0].id;
      })
      .catch((e) => say([String(e)], true));
  }

  // ----- Moving rejects ----------------------------------------------------------------------------

  let noteTimer: ReturnType<typeof setTimeout> | undefined;
  function say(lines: string[], error: boolean) {
    note = { lines, error };
    clearTimeout(noteTimer);
    noteTimer = setTimeout(() => (note = null), error ? 9000 : 6000);
  }

  /** Move N to _Rejects: Pickadee's own rejected clips move with their proxy and sidecar; found ones are marked only. */
  export const rejectsLeft = () => rejectsHere.length;
  /** Null once done, else why not. */
  export async function moveRejects(): Promise<string | null> {
    if (busy) return "The videos are still at the last change.";
    busy = true;
    try {
      const r = await enqueue(() => api.confirmVideoRejects(event));
      const list = await api.eventVideos(event);
      clips = list;
      if (selected === null || !list.some((c) => c.id === selected)) selected = (list.find((c) => c.verdict === "undecided") ?? list[0])?.id ?? null;
      onchanged?.();
      const done = [r.moved > 0 ? `${r.moved} moved` : null, r.markedOnly > 0 ? `${r.markedOnly} marked only` : null].filter((x) => x !== null);
      if (r.failed.length) say([...(done.length ? [done.join(" · ")] : []), ...r.failed], true);
      else if (done.length) say([done.join(" · ")], false);
      return r.failed.length ? r.failed.join("; ") : null;
    } catch (e) {
      say([String(e)], true);
      return String(e);
    } finally {
      busy = false;
    }
  }

  // ----- The clip's menu ---------------------------------------------------------------------------

  /** The clip in Explorer or in the default player; null, else why not (it shows too). */
  function outsideApp(open: (video: number) => Promise<void>): Promise<string | null> {
    menuOpen = false;
    if (!current) return Promise.resolve("No clip is on screen.");
    return open(current.id).then(
      () => null,
      (e) => (say([String(e)], true), String(e)),
    );
  }
  export const showInFolder = () => outsideApp(api.showVideoInFolder);
  export function openInPlayer() {
    player?.pause();
    return outsideApp(api.openVideoInPlayer);
  }

  /** A click outside the menu closes it. */
  function outside(e: PointerEvent) {
    if (menuOpen && moreEl && !moreEl.contains(e.target as Node)) menuOpen = false;
    if (speedOpen && speedEl && !speedEl.contains(e.target as Node)) speedOpen = false;
  }

  // ----- Keys (spec §3) ----------------------------------------------------------------------------

  /** Keys that decide the clip on screen: one per press, never held. */
  // What Cull's commands do here (commands.ts, VideoHost): Esc closes the menus, then leaves full screen.
  export const clip = () => current?.id ?? null;
  export const playable = () => !!player && !cantPlay;
  export const canBack = () => menuOpen || speedOpen || full;
  export function back() {
    if (!menuOpen && !speedOpen) setFull(false);
    menuOpen = false;
    speedOpen = false;
  }
  export const reject = () => decide({ kind: "verdict", verdict: "reject" });
  export const rate = giveStars;
  export const toggleFull = () => void setFull(!full);
  export const toggleLoop = () => void (loop = !loop);
  export function show(id: number): boolean {
    if (!clips.some((c) => c.id === id)) return false;
    selected = id;
    return true;
  }
  export function setVolume(v: number) {
    volume = v;
    muted = v === 0;
    saveSound();
  }
  export { clear, frameStep, keep, pickSource, seekBy, setSpeed, stepClip, stepSpeed, stop, toggleMute, togglePlay, wake };

  /** The previous or next clip the filters show. */
  function stepClip(dir: -1 | 1) {
    if (shown.length === 0) return;
    const i = shown.findIndex((c) => c.id === selected);
    const j = i < 0 ? 0 : Math.min(shown.length - 1, Math.max(0, i + dir));
    selected = shown[j].id;
  }

  // ----- Wording -------------------------------------------------------------------------------

  /** The camera's name for the clip ("C0412"), as the board shows it: its original file's stem. */
  const stem = (c: VideoSummary) => c.original.replace(/\.[^.]+$/, "");
  /** "Sat 28 Nov 2026, 08:48:42", from the camera's own clock. */
  const when = (c: VideoSummary) => (c.captured ? `${longDay(c.captured.slice(0, 10))}, ${c.captured.slice(11, 19)}` : "");
  const facts = (c: VideoSummary) => [using === "proxy" ? "Proxy" : "Original", format ?? picture, size(c.size), c.camera, c.lens].filter(Boolean).join(" · ");
  const keptMark = (c: VideoSummary) => (c.stars ? "★".repeat(c.stars) : "Kept");
  const tileLabel = (c: VideoSummary) => [stem(c), c.captured?.slice(11, 19), mmss(c.durationMs)].filter(Boolean).join(", ");
  const position = $derived(lengthMs ? Math.min(100, (at * 1000 * 100) / lengthMs) : 0);
</script>

<svelte:window onpointerdown={outside} />

<div class="vbody">
  <!-- What it shows (All, Undecided, Kept, Rejected, the rating) is picked in Cull's column. -->
  <div class="vmain">
    <!-- The player: the selected clip, playing. -->
    <!-- Full screen (F): the same player over the whole window, the bar and the verdict over the clip. -->
    <section class="vplayer" class:full class:idle={full && idle} aria-label="Player" onpointermove={() => full && wake()}>
      <div class="vstage">
        <!-- svelte-ignore a11y_media_has_caption -->
        <video
          bind:this={player}
          class:hide={cantPlay}
          preload="auto"
          poster={current && !noThumb.has(current.id) ? thumbOf(current.id) : undefined}
          onclick={() => oncommand("video.play")}
          ondblclick={() => oncommand("view.fullScreen")}
          onerror={failed}
          onloadedmetadata={metadata}
          ondurationchange={metadata}
          onloadeddata={() => selected !== null && takeFrame(selected)}
          onplay={() => {
            playing = true;
            cancelAnimationFrame(raf);
            raf = requestAnimationFrame(follow);
          }}
          onpause={() => {
            playing = false;
            if (player) at = player.currentTime;
          }}
          onended={() => (playing = false)}
          ontimeupdate={() => {
            if (player && player.paused) at = player.currentTime;
          }}
        ></video>
        {#if cantPlay && current}
          {#if !noThumb.has(current.id)}<img class="vposter" alt="" src={thumbOf(current.id)} />{/if}
          <div class="vcant">
            <b>Pickadee can't play this video</b>
            {#if format}<span>{format}</span>{/if}
            <button class="btn btn-ghost vcant-b" type="button" onclick={() => oncommand("clip.openInPlayer")}>Open in the default player</button>
          </div>
        {/if}
        <!-- While the speed isn't 1×, and while looping: on the clip, top right (under the full screen's top). -->
        {#if !cantPlay && current && (speed !== 1 || loop) && !full}
          <div class="vbadges">
            {#if speed !== 1}<span class="vbadge">{speedLabel(speed)}</span>{/if}
            {#if loop}<span class="vbadge vbadge-i" aria-label="Looping"
                ><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
                  ><path d="M17 3.5l3 3-3 3"></path><path d="M20 6.5H8.5A4.5 4.5 0 0 0 4 11v1"></path><path d="M7 20.5l-3-3 3-3"></path><path d="M4 17.5h11.5A4.5 4.5 0 0 0 20 13v-1"></path></svg
                ></span
              >{/if}
          </div>
        {/if}
      </div>

      {#if full && current}
        <!-- Full screen, top: the clip and its verdict. -->
        <div class="vtop">
          <div class="vtop-t">
            <span class="vname"><b>{stem(current)}</b>{#if current.captured}<span class="vwhen">{` · ${when(current)}`}</span>{/if}</span>
            <span class="vfmt">{facts(current)}</span>
          </div>
          <div class="vdec">
            {#if speed !== 1}<span class="vbadge">{speedLabel(speed)}</span>{/if}
            <div class="vstars" role="group" aria-label="Stars">
              {#each [1, 2, 3, 4, 5] as n (n)}
                {@const on = current.stars >= n}
                <button type="button" class:on aria-label="{n} {n === 1 ? 'star' : 'stars'} ({n})" aria-pressed={on} onpointerup={letGo} onclick={() => (current.stars === n ? oncommand("photo.unrate") : oncommand("photo.rate", { stars: n }))}
                  ><svg width="17" height="17" viewBox="0 0 24 24" fill={on ? "currentColor" : "none"} stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" aria-hidden="true"
                    ><path d="M12 3.8l2.5 5.2 5.7.8-4.1 4 1 5.6L12 16.7l-5.1 2.7 1-5.6-4.1-4 5.7-.8z"></path></svg
                  ></button
                >
              {/each}
            </div>
            {#if inRejects}
              <button class="vd" type="button" onpointerup={letGo} onclick={() => oncommand("photo.keep")}>Restore <kbd class="vk">K</kbd></button>
            {:else}
              <button class="vd keep" class:on={current.verdict === "keep"} type="button" aria-pressed={current.verdict === "keep"} onpointerup={letGo} onclick={() => oncommand("photo.keep")}>Keep <kbd class="vk">K</kbd></button>
            {/if}
            <button class="vd rej" class:on={current.verdict === "reject"} type="button" aria-pressed={current.verdict === "reject"} onpointerup={letGo} onclick={() => oncommand("photo.reject")}
              >Reject <kbd class="vk">X</kbd></button
            >
          </div>
        </div>
      {/if}

      <!-- The bar: the position across, the buttons under it (in full screen, over the clip's foot). -->
      <div class="vbar" role="group" aria-label="Playback" onpointerup={letGo}>
        <div
          class="vscrub"
          class:off={cantPlay || !current}
          bind:this={scrubEl}
          role="slider"
          aria-label="Position"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(position)}
          tabindex="0"
          onpointerdown={(e) => {
            scrubbing = true;
            scrubEl?.setPointerCapture(e.pointerId);
            scrubTo(e);
          }}
          onpointermove={(e) => scrubbing && scrubTo(e)}
          onpointerup={() => (scrubbing = false)}
          onpointercancel={() => (scrubbing = false)}
        >
          <span class="vscrub-bar"><span class="vscrub-fill" style:width="{position}%"></span></span>
          <span class="vscrub-knob" style:left="calc({position}% - 6px)"></span>
        </div>
        <div class="vctl" class:off={cantPlay || !current}>
          <button class="vplay" type="button" aria-label={playing ? "Pause (Space)" : "Play (Space)"} title={playing ? "Pause (Space)" : "Play (Space)"} disabled={cantPlay || !current} onclick={() => oncommand("video.play")}>
            {#if playing}
              <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><rect x="6" y="5" width="4" height="14" rx="1"></rect><rect x="14" y="5" width="4" height="14" rx="1"></rect></svg>
            {:else}
              <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M7 4.5v15l13-7.5z"></path></svg>
            {/if}
          </button>
          <button class="vi" type="button" aria-label="Stop (S)" title="Stop (S)" disabled={cantPlay || !current} onclick={() => oncommand("video.stop")}
            ><svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><rect x="5.5" y="5.5" width="13" height="13" rx="2"></rect></svg></button
          >
          <span class="vsep"></span>
          <button class="vi" type="button" aria-label="Back 5 seconds (Shift+←)" title="Back 5 seconds (Shift+←)" disabled={cantPlay || !current} onclick={() => oncommand("video.seek", { seconds: -5 })}
            ><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
              ><path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3"></path><path d="M4.5 4v3.5H8"></path><text x="12" y="15.2" text-anchor="middle" font-size="7.5" font-weight="700" fill="currentColor" stroke="none">5</text></svg
            ></button
          >
          <button class="vi" type="button" aria-label="One frame back (,)" title="One frame back (,)" disabled={cantPlay || !current} onclick={() => oncommand("video.frame", { dir: -1 })}
            ><svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><rect x="5" y="5" width="2.4" height="14" rx="1"></rect><path d="M19 5.5v13L9.5 12z"></path></svg></button
          >
          <button class="vi" type="button" aria-label="One frame on (.)" title="One frame on (.)" disabled={cantPlay || !current} onclick={() => oncommand("video.frame", { dir: 1 })}
            ><svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M5 5.5v13l9.5-6.5z"></path><rect x="16.6" y="5" width="2.4" height="14" rx="1"></rect></svg></button
          >
          <button class="vi" type="button" aria-label="On 5 seconds (Shift+→)" title="On 5 seconds (Shift+→)" disabled={cantPlay || !current} onclick={() => oncommand("video.seek", { seconds: 5 })}
            ><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
              ><path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3"></path><path d="M19.5 4v3.5H16"></path><text x="12" y="15.2" text-anchor="middle" font-size="7.5" font-weight="700" fill="currentColor" stroke="none">5</text></svg
            ></button
          >
          <span class="vtime">{mmss(at * 1000)} / {mmss(lengthMs)}</span>
          <span class="vgap"></span>
          <div class="vspeed" bind:this={speedEl}>
            <button
              class="vspeed-b"
              class:slow={speed !== 1}
              type="button"
              aria-label="Speed ([ and ])"
              title="Speed ([ and ])"
              aria-haspopup="menu"
              aria-expanded={speedOpen}
              onclick={() => {
                speedOpen = !speedOpen;
                wake();
              }}>{speedLabel(speed)}</button
            >
            {#if speedOpen}
              <div class="vspeed-m" role="menu" aria-label="Speed">
                {#each SPEEDS as s (s)}
                  <button class="vspeed-i" class:on={s === speed} class:slow={s === speed && s !== 1} type="button" role="menuitemradio" aria-checked={s === speed} onclick={() => oncommand("video.speed", { speed: s })}
                    >{speedLabel(s)}</button
                  >
                {/each}
              </div>
            {/if}
          </div>
          <button class="vi" class:lit={loop} type="button" aria-label="Loop (L)" title="Loop (L)" aria-pressed={loop} onclick={() => oncommand("video.loop")}
            ><svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
              ><path d="M17 3.5l3 3-3 3"></path><path d="M20 6.5H8.5A4.5 4.5 0 0 0 4 11v1"></path><path d="M7 20.5l-3-3 3-3"></path><path d="M4 17.5h11.5A4.5 4.5 0 0 0 20 13v-1"></path></svg
            ></button
          >
          <div class="vsound">
            <button class="vi vmute" type="button" aria-label={muted ? "Sound on (M)" : "Sound off (M)"} title={muted ? "Sound on (M)" : "Sound off (M)"} aria-pressed={muted} onclick={() => oncommand("video.mute")}>
              <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
                ><path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4z"></path>{#if muted}<path d="M16 9.5l5 5M21 9.5l-5 5"></path>{:else}<path d="M15.5 9a4.5 4.5 0 0 1 0 6"></path><path
                    d="M18 6.5a8 8 0 0 1 0 11"
                  ></path>{/if}</svg
              >
            </button>
            <div
              class="vvol"
              bind:this={volEl}
              role="slider"
              aria-label="Volume"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={muted ? 0 : Math.round(volume * 100)}
              tabindex="0"
              onkeydown={volumeKey}
              onpointerdown={(e) => {
                volDragging = true;
                volEl?.setPointerCapture(e.pointerId);
                volumeTo(e);
              }}
              onpointermove={(e) => volDragging && volumeTo(e)}
              onpointerup={(e) => {
                volDragging = false;
                (e.currentTarget as HTMLElement).blur();
              }}
              onpointercancel={() => (volDragging = false)}
            >
              <span class="vvol-bar"><span class="vvol-fill" style:width="{muted ? 0 : volume * 100}%"></span></span>
              <span class="vvol-knob" style:left="calc({muted ? 0 : volume * 100}% - 5px)"></span>
            </div>
          </div>
          {#if current?.hasProxy && !cantPlay && !full}
            <div class="vsrc" role="group" aria-label="Plays">
              <button type="button" class:on={using === "proxy"} aria-pressed={using === "proxy"} onclick={() => oncommand("video.source", { source: "proxy" })}>Proxy</button>
              <button type="button" class:on={using === "original"} aria-pressed={using === "original"} onclick={() => oncommand("video.source", { source: "original" })}>Original</button>
            </div>
          {/if}
          <button class="vi" type="button" aria-label={full ? "Leave full screen (F, Esc)" : "Full screen (F)"} title={full ? "Leave full screen (F, Esc)" : "Full screen (F)"} onclick={() => oncommand("view.fullScreen")}>
            {#if full}
              <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
                ><path d="M9 4v5H4"></path><path d="M15 4v5h5"></path><path d="M9 20v-5H4"></path><path d="M15 20v-5h5"></path></svg
              >
            {:else}
              <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
                ><path d="M4 9V4h5"></path><path d="M20 9V4h-5"></path><path d="M4 15v5h5"></path><path d="M20 15v5h-5"></path></svg
              >
            {/if}
          </button>
        </div>
      </div>

      <div class="vfacts">
        <div class="vfacts-t">
          {#if current}
            <span class="vname"><b>{stem(current)}</b>{#if current.captured}<span class="vwhen">{` · ${when(current)}`}</span>{/if}</span>
            <span class="vfmt">{facts(current)}</span>
          {/if}
        </div>
        {#if current}
          <div class="vdec">
            <div class="vstars" role="group" aria-label="Stars">
              {#each [1, 2, 3, 4, 5] as n (n)}
                {@const on = current.stars >= n}
                <button type="button" class:on aria-label="{n} {n === 1 ? 'star' : 'stars'} ({n})" aria-pressed={on} onclick={() => (current.stars === n ? oncommand("photo.unrate") : oncommand("photo.rate", { stars: n }))}
                  ><svg width="17" height="17" viewBox="0 0 24 24" fill={on ? "currentColor" : "none"} stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" aria-hidden="true"
                    ><path d="M12 3.8l2.5 5.2 5.7.8-4.1 4 1 5.6L12 16.7l-5.1 2.7 1-5.6-4.1-4 5.7-.8z"></path></svg
                  ></button
                >
              {/each}
            </div>
            {#if inRejects}
              <button class="vd" type="button" title="Back into the event's Video folder, kept" onclick={() => oncommand("photo.keep")}>Restore <kbd class="vk">K</kbd></button>
            {:else}
              <button class="vd keep" class:on={current.verdict === "keep"} type="button" aria-pressed={current.verdict === "keep"} onclick={() => oncommand("photo.keep")}>Keep <kbd class="vk">K</kbd></button>
            {/if}
            <button class="vd rej" class:on={current.verdict === "reject"} type="button" aria-pressed={current.verdict === "reject"} onclick={() => oncommand("photo.reject")}
              >Reject <kbd class="vk">X</kbd></button
            >
            <button class="vclear" type="button" onclick={() => oncommand("photo.clear")}>Clear</button>
            <div class="vmore" bind:this={moreEl}>
              <button
                class="vmore-b"
                type="button"
                aria-label="More for this clip"
                title="Show in folder, Open in the default player"
                aria-haspopup="menu"
                aria-expanded={menuOpen}
                onclick={() => (menuOpen = !menuOpen)}
                ><svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"
                  ><circle cx="5.5" cy="12" r="1.7"></circle><circle cx="12" cy="12" r="1.7"></circle><circle cx="18.5" cy="12" r="1.7"></circle></svg
                ></button
              >
              {#if menuOpen}
                <div class="vmenu" role="menu" aria-label="This clip">
                  <button class="vmenu-i" type="button" role="menuitem" onclick={() => oncommand("photo.showInFolder")}>Show in folder</button>
                  <button class="vmenu-i" type="button" role="menuitem" onclick={() => oncommand("clip.openInPlayer")}>Open in the default player</button>
                </div>
              {/if}
            </div>
          </div>
        {/if}
      </div>
    </section>

    <!-- The clips, by shoot day, in shooting order. -->
    <section class="vlist" aria-label="Clips">
      <div class="vscroll" bind:this={listEl}>
        {#if loaded && shown.length === 0}
          <p class="vempty">{clips.length === 0 ? "No videos." : "No videos here."}</p>
        {/if}
        {#each days as d (d.day)}
          <div class="vday">
            <span class="vday-l">{d.day ? shortDay(d.day) : "No date"}</span>
            <span class="vday-n">{d.clips.length}</span>
          </div>
          <div class="vgrid">
            {#each d.clips as c (c.id)}
              {@const on = c.id === selected}
              <button class="vt" class:on type="button" data-clip={c.id} aria-pressed={on} aria-label={tileLabel(c)} onclick={() => oncommand("clip.show", { clip: c.id })}>
                <span class="vt-img">
                  {#if !noThumb.has(c.id)}
                    <img alt="" src={thumbOf(c.id)} class:rej={c.verdict === "reject"} onerror={() => noImage(c.id)} />
                  {:else}
                    <span class="vt-none"></span>
                  {/if}
                  {#if c.verdict === "keep"}
                    <span class="vt-kept"><span class="vt-dot"></span>{keptMark(c)}</span>
                  {:else if c.verdict === "reject"}
                    <span class="vt-rej"
                      ><svg width="10" height="10" viewBox="0 0 24 24" fill="none" aria-hidden="true"
                        ><path d="M6 6l12 12M18 6 6 18" stroke="currentColor" stroke-width="2.8" stroke-linecap="round"></path></svg
                      ></span
                    >
                  {/if}
                  <span class="vt-dur">{mmss(c.durationMs)}</span>
                </span>
                <span class="vt-time">{c.captured?.slice(11, 16) ?? ""}</span>
              </button>
            {/each}
          </div>
        {/each}
      </div>
    </section>
  </div>

  <!-- Move N to _Rejects: the rejected clips Pickadee imported, each with its proxy and sidecar, into
       _Rejects\Video of their device folder. Clips found in hand-made folders are marked only: not
       counted on the button (an event of found clips reads "Move 0", dimmed), named in the move's note. -->
  <footer class="gfoot">
    <div class="gf-t" role="status">
      {#if note}
        {#each note.lines as line, i (i)}<span class="gf-hint" class:error={note.error}>{line}</span>{/each}
      {/if}
    </div>
    <button class="btn vmove" type="button" disabled={busy || rejectsHere.length === 0} onclick={() => oncommand("rejects.move")}>Move {rejectsHere.length} to _Rejects</button>
  </footer>
</div>

<style>
  .vbody {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 12px 16px 0;
  }
  .vmain {
    flex: 1 1 0;
    min-height: 0;
    display: flex;
    gap: 16px;
  }
  .vplayer {
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .vstage {
    position: relative;
    flex: 1 1 0;
    min-height: 0;
    border-radius: 10px;
    background: #070605;
    overflow: hidden;
    display: grid;
    place-items: center;
  }
  .vstage video {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
    background: #070605;
  }
  .vstage video.hide {
    display: none;
  }
  .vposter {
    display: block;
    max-width: 100%;
    max-height: 100%;
    aspect-ratio: 16 / 9;
    object-fit: contain;
    opacity: 0.35;
  }
  .vcant {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    text-align: center;
    background: rgba(7, 6, 5, 0.55);
  }
  .vcant b {
    font: 600 17px/1.2 var(--display);
  }
  .vcant span {
    font-size: 13px;
    color: var(--muted);
  }
  .vcant-b {
    min-height: 40px;
    padding: 0 16px;
    background: rgba(14, 12, 11, 0.7);
    font-size: 13px;
  }

  /* The bar: the position across the player, the buttons under it (board CullVideoControls). */
  .vbar {
    flex: 0 0 auto;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .vctl {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .vi {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    padding: 0;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .vi:hover:not(:disabled) {
    color: var(--text);
  }
  .vi:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .vi.lit {
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  .vi text {
    font-family: Inter, sans-serif;
  }
  .vsep {
    flex: 0 0 auto;
    width: 1px;
    height: 20px;
    margin: 0 4px;
    background: var(--line-2);
  }
  .vgap {
    flex: 1 1 auto;
  }
  .vspeed {
    position: relative;
    flex: 0 0 auto;
  }
  .vspeed-b {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 44px;
    height: 30px;
    padding: 0 9px;
    border-radius: 8px;
    border: 1px solid var(--line-2);
    background: var(--card);
    color: var(--text);
    font: 600 12px/1 var(--mono);
    cursor: pointer;
  }
  .vspeed-b.slow {
    color: var(--accent);
    border-color: color-mix(in srgb, var(--accent) 45%, transparent);
  }
  .vspeed-m {
    position: absolute;
    right: 0;
    bottom: calc(100% + 8px);
    z-index: 5;
    min-width: 96px;
    padding: 4px;
    border-radius: 10px;
    background: var(--raise);
    border: 1px solid var(--line-3);
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.5);
  }
  .vspeed-i {
    display: flex;
    align-items: center;
    width: 100%;
    min-height: 30px;
    padding: 0 10px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--muted);
    font: 12.5px var(--mono);
    text-align: left;
    cursor: pointer;
  }
  .vspeed-i:hover {
    background: var(--hover);
    color: var(--text);
  }
  .vspeed-i.on {
    background: var(--line-2);
    color: var(--text);
  }
  .vspeed-i.slow {
    color: var(--accent);
  }
  .vsound {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .vvol {
    position: relative;
    width: 60px;
    height: 20px;
    display: flex;
    align-items: center;
    cursor: pointer;
    touch-action: none;
  }
  .vvol-bar {
    display: block;
    width: 100%;
    height: 4px;
    border-radius: 999px;
    background: var(--line-2);
    overflow: hidden;
  }
  .vvol-fill {
    display: block;
    height: 100%;
    background: var(--muted);
  }
  .vvol-knob {
    position: absolute;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--text);
  }
  .vbadges {
    position: absolute;
    top: 10px;
    right: 10px;
    display: flex;
    gap: 6px;
    pointer-events: none;
  }
  .vbadge {
    display: inline-flex;
    align-items: center;
    height: 24px;
    padding: 0 9px;
    border-radius: 999px;
    background: rgba(14, 12, 11, 0.78);
    font: 600 12px/1 var(--mono);
    color: var(--accent);
  }
  .vbadge-i {
    justify-content: center;
    width: 24px;
    padding: 0;
  }

  /* Full screen (F): the player over the whole window; the top and the bar over the clip, gone while
     it plays and the mouse rests. */
  :global(html.pickadee-video-full .row) {
    isolation: auto;
  }
  .vplayer.full {
    position: fixed;
    inset: 0;
    z-index: 100000;
    gap: 0;
    background: #000;
  }
  .vplayer.full .vstage {
    border-radius: 0;
    background: #000;
  }
  .vplayer.full .vstage video {
    background: #000;
  }
  .vplayer.full .vfacts {
    display: none;
  }
  .vtop {
    position: absolute;
    left: 0;
    right: 0;
    top: 0;
    display: flex;
    align-items: flex-start;
    gap: 16px;
    padding: 18px 24px 40px;
    background: linear-gradient(rgba(0, 0, 0, 0.72), rgba(0, 0, 0, 0));
    transition: opacity 0.25s;
  }
  .vtop-t {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    line-height: 1.3;
  }
  .vtop .vfmt {
    color: var(--muted);
  }
  .vtop .vd:not(.on) {
    background: rgba(14, 12, 11, 0.5);
  }
  .vtop .vstars button:not(.on) {
    color: rgba(243, 238, 230, 0.6);
  }
  .vplayer.full .vbar {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    gap: 6px;
    padding: 48px 24px 16px;
    background: linear-gradient(rgba(0, 0, 0, 0), rgba(0, 0, 0, 0.78));
    transition: opacity 0.25s;
  }
  .vplayer.full .vi,
  .vplayer.full .vtime {
    color: var(--text);
  }
  .vplayer.full .vi.lit {
    color: var(--accent);
  }
  .vplayer.full .vscrub-bar,
  .vplayer.full .vvol-bar {
    background: rgba(243, 238, 230, 0.22);
  }
  .vplayer.full .vvol {
    width: 80px;
  }
  .vplayer.full .vvol-fill {
    background: var(--text);
  }
  .vplayer.full .vspeed-b:not(.slow) {
    border-color: rgba(243, 238, 230, 0.25);
  }
  .vplayer.full .vspeed-b {
    background: rgba(14, 12, 11, 0.5);
  }
  .vplayer.idle {
    cursor: none;
  }
  .vplayer.idle .vtop,
  .vplayer.idle .vbar {
    opacity: 0;
    pointer-events: none;
  }
  .vplay {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    padding: 0;
    border: 0;
    border-radius: 999px;
    background: var(--text);
    color: var(--ground);
    cursor: pointer;
  }
  .vctl.off .vplay,
  .vscrub.off {
    opacity: 0.4;
  }
  .vplay:disabled {
    cursor: default;
  }
  .vtime {
    flex: 0 0 auto;
    margin: 0 6px;
    font: 500 12px/1 var(--mono);
    color: var(--muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .vscrub {
    position: relative;
    flex: 0 0 auto;
    height: 16px;
    display: flex;
    align-items: center;
    cursor: pointer;
    touch-action: none;
  }
  .vscrub-bar {
    display: block;
    width: 100%;
    height: 4px;
    border-radius: 999px;
    background: var(--line-2);
    overflow: hidden;
  }
  .vscrub-fill {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .vscrub-knob {
    position: absolute;
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--text);
  }
  .vmute {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    padding: 0;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .vmute:hover {
    color: var(--text);
  }
  .vsrc {
    flex: 0 0 auto;
    display: inline-flex;
    padding: 3px;
    border-radius: 9px;
    background: var(--card);
    border: 1px solid var(--line-2);
  }
  .vsrc button {
    min-height: 26px;
    padding: 0 10px;
    border-radius: 6px;
    border: 0;
    background: transparent;
    color: var(--faint);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
  }
  .vsrc button.on {
    background: var(--line-2);
    color: var(--text);
  }

  .vfacts {
    flex: 0 0 auto;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 16px;
    padding: 10px 0 12px;
    border-top: 1px solid var(--line);
  }
  .vfacts-t {
    flex: 1 1 260px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    line-height: 1.3;
  }
  .vname {
    font-size: 13px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .vname b {
    font: 600 14px/1.2 var(--display);
  }
  .vwhen {
    color: var(--muted);
  }
  .vfmt {
    font-size: 12px;
    color: var(--faint);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .vdec {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .vstars {
    display: inline-flex;
    gap: 0;
  }
  .vstars button {
    display: grid;
    place-items: center;
    width: 28px;
    height: 36px;
    padding: 0;
    border: 0;
    background: transparent;
    color: #6c6259;
    cursor: pointer;
  }
  .vstars button.on {
    color: var(--accent);
  }
  .vd {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 36px;
    padding: 0 14px;
    border-radius: 9px;
    border: 1px solid var(--line-3);
    background: transparent;
    color: var(--text);
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
  }
  /* The key on the button, as plain text (not Cull's key caps). */
  .vk {
    all: unset;
    font: 500 11px/1 var(--mono);
    color: var(--faint);
  }
  .vd.keep.on {
    background: color-mix(in srgb, var(--keep) 14%, transparent);
    border-color: color-mix(in srgb, var(--keep) 55%, transparent);
    color: var(--keep);
  }
  .vd.rej.on {
    background: color-mix(in srgb, var(--reject) 14%, transparent);
    border-color: color-mix(in srgb, var(--reject) 55%, transparent);
    color: var(--reject);
  }
  .vd.on .vk {
    color: inherit;
  }
  .vclear {
    min-height: 36px;
    padding: 0 10px;
    border-radius: 9px;
    border: 0;
    background: transparent;
    color: var(--muted);
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
  }
  .vclear:hover,
  .vmore-b:hover {
    color: var(--text);
  }
  .vmore {
    position: relative;
  }
  .vmore-b {
    display: grid;
    place-items: center;
    width: 32px;
    height: 36px;
    padding: 0;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  /* The clip's menu: above its button, as the grid footer's Move to (EventGrid.svelte). */
  .vmenu {
    position: absolute;
    right: 0;
    bottom: calc(100% + 8px);
    z-index: 20;
    width: max-content;
    box-sizing: border-box;
    padding: 6px;
    border-radius: 12px;
    background: var(--card);
    border: 1px solid var(--line-3);
    box-shadow: 0 16px 40px rgba(0, 0, 0, 0.5);
  }
  .vmenu-i {
    display: flex;
    align-items: center;
    width: 100%;
    min-height: 34px;
    padding: 0 10px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text);
    font-size: 13px;
    text-align: left;
    white-space: nowrap;
    cursor: pointer;
  }
  .vmenu-i:hover {
    background: var(--hover);
  }

  .vlist {
    flex: 0 0 440px;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .vscroll {
    flex: 1 1 0;
    min-height: 0;
    overflow-y: auto;
    padding: 2px 4px 12px;
    margin: 0 -4px;
    scrollbar-width: thin;
    scrollbar-color: #362f29 transparent;
  }
  .vempty {
    margin: 4px 0;
    font-size: 13px;
    color: var(--faint);
  }
  .vday {
    display: flex;
    align-items: baseline;
    gap: 8px;
    margin: 4px 0 8px;
  }
  .vday-l {
    font: 600 13px/1.2 var(--display);
  }
  .vday-n {
    font: 500 11px/1 var(--mono);
    color: var(--faint);
  }
  .vgrid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 8px;
    margin-bottom: 14px;
  }
  .vt {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    padding: 0;
    border: 0;
    background: none;
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .vt-img {
    position: relative;
    display: block;
    width: 100%;
    border-radius: 7px;
    overflow: hidden;
    background: #070605;
  }
  .vt.on .vt-img {
    box-shadow: 0 0 0 2px var(--accent);
  }
  .vt-img img,
  .vt-none {
    display: block;
    width: 100%;
    aspect-ratio: 16 / 9;
    object-fit: cover;
  }
  .vt-img img.rej {
    opacity: 0.45;
  }
  .vt-kept {
    position: absolute;
    top: 5px;
    left: 5px;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 18px;
    box-sizing: border-box;
    padding: 0 6px;
    border-radius: 999px;
    background: rgba(14, 12, 11, 0.78);
    font-size: 11px;
    font-weight: 600;
    color: var(--text);
  }
  .vt-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--keep);
  }
  .vt-rej {
    position: absolute;
    top: 5px;
    left: 5px;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: 999px;
    background: rgba(14, 12, 11, 0.78);
    color: #f49480;
  }
  .vt-dur {
    position: absolute;
    right: 5px;
    bottom: 5px;
    padding: 1px 5px;
    border-radius: 5px;
    background: rgba(14, 12, 11, 0.78);
    font: 500 11px/1.4 var(--mono);
    color: var(--text);
  }
  .vt-time {
    font: 500 11.5px/1.2 var(--mono);
    color: var(--faint);
  }
  .vt.on .vt-time {
    color: var(--text);
  }

  /* The footer: the grid's (EventGrid.svelte), its line as the board's. */
  .gfoot {
    flex: 0 0 auto;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 12px;
    margin: 0 -16px;
    padding: 12px 16px;
    background: var(--panel);
    border-top: 1px solid var(--line);
  }
  .gf-t {
    flex: 1 1 320px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 13px;
    color: var(--text);
  }
  .gf-hint {
    font-size: 12px;
    color: var(--faint);
  }
  .gf-hint.error {
    color: var(--reject);
  }
  .vmove {
    border-color: color-mix(in srgb, var(--reject) 45%, transparent);
    background: transparent;
    color: var(--reject);
  }
  .vmove:disabled {
    opacity: 0.4;
    cursor: default;
  }

  /* In a narrow window the list gives the player room: two columns, and the player's controls fit
     their row; beside the open sidebar too they go on a second one rather than under the list. */
  @container event (max-width: 1160px) {
    .vctl {
      flex-wrap: wrap;
    }
    .vsep {
      display: none;
    }
    .vlist {
      flex-basis: 300px;
    }
    .vgrid {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>
