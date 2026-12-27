<script lang="ts" module>
  import type { Checkpoint as KeptCheckpoint, EventCard as KeptCard, PhotoAssessment as KeptAssessment, PhotoSummary as KeptPhoto, Scene as KeptScene } from "../lib/api";
  import { Recent } from "../lib/snapshots";

  /** What Cull showed of an event, kept for the next time it opens (snapshots.ts). */
  interface Kept {
    card: KeptCard;
    photos: KeptPhoto[];
    burstIds: number[][];
    burstPhotos: Map<number, number[]>;
    assess: Map<number, KeptAssessment>;
    scenes: KeptScene[] | null;
    checkpoint: KeptCheckpoint | null;
  }
  /** The last three events Cull showed, kept while the app runs. */
  const kept = new Recent<number, Kept>();
</script>

<script lang="ts">
  // The Cull screen (spec §10.3), ported from the mockup (Cull.dc.html) around plan 1d's RawView
  // and Histogram: bursts on the left, the photo with the burst's two piles under it in the centre
  // (Piles; plan cull-two-piles), the inspector on the right. It opens at the event's checkpoint
  // (spec §4.3) and saves it as you go. The engine's suggestions (plan 2e) show in the inspector,
  // in the piles and as the eye box; Space accepts one, Enter the whole burst's piles. K and X move
  // the selection (Shift+click a range, Ctrl+click one, a reason's tick its group) or the frame.
  // A decision on the frame on screen (K, X, Space, a star) shows the next photo the rail's filter
  // shows, so a pass is keyboard only; picking a filter (or F) starts its pass at its first photo.
  // Ctrl+wheel and + and − zoom the photo, Z and Ctrl+0 go back.
  // The eye box can be dragged onto the real eye, the lens beside it panned at 1:1, E then a click
  // marks the eye, Alt+arrows nudge it: each saves the eye mark, which the engine measures again.
  // The species keyword (plan 2f) is written by the engine when it is sure, and picked in the
  // inspector otherwise. A photo opened from the life list (`router.focus`) is shown first
  // instead of the checkpoint's.
  // Developer switch: `?keys=…` presses keys once the screen has loaded (see devkeys.ts).
  import { onDestroy, onMount, tick, untrack, type Snippet } from "svelte";
  import * as api from "../lib/api";
  import { REASONS, type Change, type Checkpoint, type EventCard, type ImportDone, type ImportProgress, type PhotoAssessment, type PhotoSummary, type Suggestion } from "../lib/api";
  import {
    afterDecision,
    controlTakesKey,
    cycleFilter,
    filterCounts,
    filterStart,
    FILTERS,
    filterOfShow,
    groupPile,
    isFilter,
    matches,
    mergeAssessments,
    nextBurst,
    nextIndex,
    nextTileMode,
    photoBursts,
    bySharpness,
    isMeasuring,
    pileCounts,
    pileTile,
    sameEye,
    shownPile,
    showOfFilter,
    starFilter,
    starsOf,
    takesTyping,
    type Filter,
    type Focused,
    type TileMode,
  } from "../lib/cull";
  import { fill } from "../lib/app.svelte";
  import { commandOf, runCommand, type CullHost, type Decision, type Params } from "../lib/commands";
  import { cullBar, type CullBarHost, type SubFilter } from "../lib/cullbar.svelte";
  import { PileKeys } from "../lib/cullkeys.svelte";
  import { runDevKeys } from "../lib/devkeys";
  import { EyeMarks } from "../lib/eyemark.svelte";
  import { shotAt, shutter } from "../lib/format";
  import * as perf from "../lib/perf";
  import { thumbFailed, unreadable } from "../lib/unreadable.svelte";
  import { copyJpeg } from "../lib/share";
  import { Changes, freshPhotos } from "../lib/snapshots";
  import { router } from "../lib/router.svelte";
  import { shell } from "../lib/shell.svelte";
  import { storage } from "../lib/storage.svelte";
  import { tabs } from "../lib/tabs.svelte";
  import { displayedSize } from "../lib/viewer/geometry";
  import { photoBoxes } from "../lib/viewer/boxes.svelte";
  import { noiseReduction } from "../lib/viewer/noise.svelte";
  import type { SensorFrame } from "../lib/viewer/pipeline";
  import BurstRail from "../components/BurstRail.svelte";
  import ClipRail from "../components/ClipRail.svelte";
  import ViewColumn from "../components/ViewColumn.svelte";
  import Icon from "../components/Icon.svelte";
  import Inspector from "../components/Inspector.svelte";
  import KeySheet from "../components/KeySheet.svelte";
  import Piles from "../components/Piles.svelte";
  import EventGrid from "../components/EventGrid.svelte";
  import CullVideos from "../components/CullVideos.svelte";
  import ExportAsk from "../components/ExportAsk.svelte";
  import { sightings } from "../lib/threatened";
  import { threatened } from "../lib/threatened.svelte";
  import PhotoMenu from "../components/PhotoMenu.svelte";
  import { exporter } from "../lib/export.svelte";
  import { ALL_FILTERS, defaultGridFilter, gridCounts, handoffOf, KEPT_FILTERS, openingView, sceneMap, showOf, type GridFilter } from "../lib/grid";
  import RawView from "../components/RawView.svelte";
  import { readAhead } from "../lib/readahead";
  import Splitter from "../components/Splitter.svelte";
  import { clamp, LIMITS, railWidth, stripHeight, tileFor, tileOfStrip } from "../lib/layout";
  import type { VideoFilter } from "../lib/videos";
  import { layout, resetSize, saveLayout } from "../lib/layout.svelte";

  // ----- Panel sizes: every edge drags (layout.svelte.ts) ---------------------------------------
  /** The size a drag started from. */
  let dragFrom = 0;
  /** The height the photo and the frames under it share; the photo keeps 240 px of it at least. */
  let workH = $state(0);
  const tile = $derived(tileFor(layout.tile, workH || Infinity));
  const framesH = $derived(stripHeight(tile));
  const railW = $derived(railWidth(layout.rail, shell.width));

  let { event }: { event: number } = $props();

  /** The stage's colour (#070605), around the photo too. */
  const STAGE: [number, number, number] = [5 / 255, 6 / 255, 7 / 255];

  let card = $state<EventCard | null>(null);
  let photos = $state<PhotoSummary[]>([]);
  let burstIds = $state<number[][]>([]);
  /** Each burst's photos, by burst id (the scenes name bursts by id). */
  let burstPhotos = $state(new Map<number, number[]>());
  let currentId = $state<number | null>(null);
  let filter = $state<Filter>("all");
  let zoomed = $state(false);
  let overlay = $state(false);
  let marking = $state(false);
  /** Every key's list is over the photo (?). */
  let keySheet = $state(false);
  let pinId = $state<number | null>(null);
  let frame = $state<Omit<SensorFrame, "data"> | null>(null);
  let loaded = $state(false);
  let note = $state<{ text: string; error: boolean; piles?: boolean } | null>(null);
  let failure = $state<string | null>(null);
  /** The engine's suggestions and facts, by photo. */
  let assess = $state(new Map<number, PhotoAssessment>());
  let tileMode = $state<TileMode>("frame");
  /** The 1:1 lens on the big photo (plan cull-two-piles, Task 9); L toggles it. */
  let lens = $state(true);
  /** The stage's height, px: under SHORT_STAGE the arrows move up, clear of the corner's buttons. */
  let stageH = $state(0);
  const SHORT_STAGE = 392;
  /** The photo view, for the zoom keys. */
  let viewer = $state<RawView | undefined>();
  /** The photo view's zoom, as it reports it (null until it shows a photo). */
  let scale = $state<{ percent: number; fit: boolean; free: boolean } | null>(null);
  const atFit = $derived(scale ? scale.fit : !zoomed);

  const byId = $derived(new Map(photos.map((p) => [p.id, p])));
  const suggestion = (id: number): Suggestion | null => assess.get(id)?.assessment?.suggestion ?? null;
  /**
   * The bursts in capture order, each with its photos and their suggested verdicts (for the Unsure
   * filter); a photo without a burst is its own.
   */
  const groups = $derived.by(() => {
    const seen = new Set<number>();
    const withSuggestion = (p: PhotoSummary) => ({ ...p, suggested: suggestion(p.id)?.verdict ?? null, gone: hideUnreadable && p.id in unreadable });
    // A burst's frames sharpest eye first: the arrows, the frames and the burst's first
    // photo follow it; frames not measured yet keep their capture order after the others.
    const eye = (p: PhotoSummary) => assess.get(p.id)?.assessment?.eyeVsBest ?? null;
    const out = burstIds.map((ids) => bySharpness(ids.flatMap((id) => (seen.add(id), byId.get(id) ?? [])), eye).map(withSuggestion));
    for (const p of photos) if (!seen.has(p.id)) out.push([withSuggestion(p)]);
    return out.filter((g) => g.length > 0);
  });
  /** Every photo in the order the arrows go through them. */
  const order = $derived(groups.flat());

  // ----- Files Pickadee can't read: a filter hides them in the rail and the piles ----------
  const HIDE = "pickadee.hideUnreadable";
  let hideUnreadable = $state(localStorage.getItem(HIDE) === "1");
  const lost = $derived(order.filter((p) => p.id in unreadable).length);

  function readUnreadable() {
    api.unreadablePhotos(event).then((list) => {
      for (const [id, why] of list) unreadable[id] = why;
    });
  }

  function setHideUnreadable(hide = !hideUnreadable) {
    if (hide === hideUnreadable) return;
    hideUnreadable = hide;
    localStorage.setItem(HIDE, hideUnreadable ? "1" : "0");
    // The photo on screen went: the next one, or the one before.
    if (!order[index]?.gone) return;
    const next = nextIndex(order, index, 1, filter);
    go(order[next !== index ? next : nextIndex(order, index, -1, filter)].id);
  }

  // ----- The grid view: the whole event, bursts as stacks ------------------------------
  /**
   * Cull opens on the grid (a photo asked for from elsewhere opens the photo view); the switch in
   * the title bar and G go between the two. A tile opened from the grid shows in the photo view, and
   * Esc goes back to the grid. An event with videos has a third view, its clips: the
   * switch and V from the grid open it, G goes back to the grid.
   */
  let view = $state<"grid" | "photo" | "videos">("grid");
  let fromGrid = $state(false);
  let gridFilter = $state<GridFilter>("kept");
  /** The least rating the grid and the videos show among the kept, 0 for any (the photo view's is in `filter`). */
  let gridStars = $state(0);
  let clipFilter = $state<VideoFilter>("all");
  let clipStars = $state(0);
  let clipCounts = $state({ all: 0, kept: 0, rejected: 0, undecided: 0 });
  let gridOpen = $state(new Set<number>());
  let gridSel = $state<number[]>([]);
  let eventGrid = $state<EventGrid | undefined>();
  let cullVideos = $state<CullVideos | undefined>();
  /** Counts the rescans, so the Videos view lists the clips again after one. */
  let clipsRead = $state(0);
  /** When this Cull started, for the grid's measure. A tab switch makes a new Cull (App's #key). */
  const startedAt = performance.now();
  /** Set when this Cull is unmounted, so a load that finishes after a fast tab switch records no grid. */
  let gone = false;
  onDestroy(() => (gone = true));
  /** The hand-off lists, for the keepers' DxO and Lightroom tags. */
  let lists = $state<api.HandoffLists | null>(null);
  const handoff = $derived(handoffOf(lists, event));

  function readLists() {
    api
      .handoffLists()
      .then((l) => (lists = l))
      .catch(() => {});
  }

  // ----- Export to: the menu, the lists and the warning act through `exporter` ----------
  /** The photo in front, when an export can send it (not one moved to _Rejects). */
  const exportable = $derived.by(() => (current && current.location === "event" ? [current.id] : []));
  onMount(() => {
    // An export kept its photos: they show as kept, the counts and the hand-off tags follow, and
    // the grid's selection keeps only what one launch didn't take.
    void threatened.load();
    exporter.host = {
      get event() {
        return event;
      },
      unsure: () =>
        order.filter((p) => p.location === "event" && p.verdict !== "reject" && !p.species && assess.get(p.id)?.facts?.subject).map((p) => p.id),
      sent(r, ids) {
        r.photos.forEach(replace);
        refreshCard();
        readLists();
        const went = new Set(r.photos.map((p) => p.id));
        gridSel = gridSel.filter((id) => ids.includes(id) && !went.has(id));
      },
    };
  });
  onDestroy(() => {
    exporter.close();
    exporter.host = null;
    exporter.note = null;
  });
  // The programs go by file type: the event's first photo names it. Read once the photos are in.
  $effect(() => {
    const first = photos[0]?.id;
    if (first !== undefined) untrack(() => exporter.load([first]));
  });
  // In the photo view the line an export leaves shows as the inspector's note (the grid's footer has its own).
  $effect(() => {
    const n = exporter.note;
    if (n && view === "photo") untrack(() => showNote(n.text, n.error));
  });
  /** The grid's column, the videos' and the photo's are each remembered. */
  const colKey = $derived(view === "grid" ? "gridRailHidden" : view === "videos" ? "clipRailHidden" : "railHidden");
  const clipRail = $derived(view === "videos" ? cullVideos?.rail() : undefined);
  /** A panel hidden or shown by its own button, and remembered. */
  function setPanel(k: "railHidden" | "gridRailHidden" | "clipRailHidden" | "stripHidden" | "inspHidden", hidden: boolean) {
    layout[k] = hidden;
    saveLayout();
  }
  /** The details' Export to, in the photo view: the list under the button; a second click closes it. */
  function toggleExport(button: HTMLButtonElement) {
    if (exporter.open?.kind === "list") exporter.close();
    else exporter.show("list", { at: "box", box: button.getBoundingClientRect(), below: true }, exportable);
  }
  /** A right-click on the photo in front: the photo menu. */
  function photoMenu(e: MouseEvent) {
    if (!current || marking) return;
    e.preventDefault();
    exporter.show("menu", { at: "point", x: e.clientX, y: e.clientY }, exportable, [current.id]);
  }

  /** A right-click on a frame in the piles: the menu on it, or on the piles' selection when it is part of it. */
  function pileMenu(id: number, e: MouseEvent) {
    e.preventDefault();
    const ids = pileKeys.selected.has(id) ? [...pileKeys.selected] : [id];
    exporter.show("menu", { at: "point", x: e.clientX, y: e.clientY }, ids.filter((x) => byId.get(x)?.location === "event"), ids);
  }

  // ----- Scenes (Group by Scenes): the bursts that look alike, with the user's moves ----------
  /** Null until read; empty when the engine hasn't embedded any photo yet. */
  let scenes = $state<api.Scene[] | null>(null);
  const sceneOf = $derived(sceneMap(scenes ?? [], burstPhotos));
  function readScenes() {
    api
      .eventScenes(event)
      .then((s) => (scenes = s))
      .catch(() => (scenes = []));
  }
  // Read once the grid groups by scenes, or the photo view shows (its read-ahead takes the photo's
  // scene: plan 2026-12-15-raw-read-ahead); not before, it is some work on a big event.
  $effect(() => {
    const wanted = view === "photo" || (view === "grid" && layout.gridGroup === "scenes");
    if (wanted && scenes === null && loaded) untrack(readScenes);
  });
  /** Move to: the bursts of `photos` go to the scene of `target`, or out on their own; says where. */
  async function moveScene(photos: number[], target: api.Scene | null): Promise<string> {
    scenes = await api.moveToScene(photos, target?.anchor ?? null);
    const n = new Set(photos.map((p) => burstIds.findIndex((b) => b.includes(p)))).size;
    const bursts = `${n} ${n === 1 ? "burst" : "bursts"}`;
    return target ? `${bursts} moved to ${target.label}` : `${bursts} taken out, as a new scene`;
  }

  /** Leaving the Videos view stops its clip: the view unmounts. */
  function setView(v: "grid" | "photo" | "videos") {
    if (v === view) return;
    eyes.flush();
    marking = false;
    keySheet = false;
    // The photo view is the photo with its burst; Esc goes back to the grid.
    fromGrid = v === "photo";
    view = v;
    // Decisions made in the photo view move keepers on: the tags are read again.
    if (v === "grid") readLists();
  }

  // ----- Full screen: the photo over the whole window (F11, a double click, the stage's corner) -----

  let full = $state(false);
  /** The window goes full screen with the photo over it; every key still works, Esc leaves. */
  async function setFull(on: boolean) {
    if (full === on) return;
    full = on;
    // The shell's row is its own stacking layer, under the title bar: lifted while in full screen.
    document.documentElement.classList.toggle("pickadee-photo-full", on);
    if (!api.inApp) return;
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().setFullscreen(on);
    } catch (e) {
      showNote(String(e), true);
    }
  }
  // Leaving the photo (G, the videos), or Settings or a dialog over it, gives the window back.
  $effect(() => {
    if (full && (view !== "photo" || router.settingsOpen || shell.veiled)) untrack(() => setFull(false));
  });
  onDestroy(() => {
    if (full) setFull(false);
  });

  /** A tile opened from the grid: the photo view at it, Esc back. */
  function openFromGrid(id: number) {
    view = "photo";
    fromGrid = true;
    go(id);
  }

  /** How many photos each of the photo view's filters shows. */
  const counts = $derived(filterCounts(order));
  const inGrid = $derived(gridCounts(groups, handoff));
  const current = $derived(currentId === null ? null : (byId.get(currentId) ?? null));
  const index = $derived(order.findIndex((p) => p.id === currentId));
  const burstIndex = $derived(groups.findIndex((g) => g.some((p) => p.id === currentId)));
  const burst = $derived(groups[burstIndex] ?? []);
  /** The burst's kept and rejected, for the frames' bar while they are hidden. */
  const stripCounts = $derived(pileCounts(burst, assess));
  /** The burst's frames the filter doesn't show: dimmed in the piles. */
  const hidden = $derived(new Set(burst.filter((p) => !matches(p, filter)).map((p) => p.id)));
  const byIdGone = (id: number) => hideUnreadable && id in unreadable;
  /** The burst's frames as the piles show them, and their ids in the order shown (Keep, then Reject by reason). */
  const burstTiles = $derived(burst.map((p) => pileTile(p, assess.get(p.id))));
  const shownIds = $derived.by(() => {
    const g = groupPile(burstTiles.filter((t) => !byIdGone(t.id)), REASONS.map(([k]) => k), (t) => byId.get(t.id)?.original ?? "", (t) => assess.get(t.id)?.assessment?.eyeVsBest ?? null);
    // As Piles shows them: Keep, Reject by reason, then the Measuring lane.
    const waiting = (id: number) => isMeasuring(burstTiles.find((t) => t.id === id)!.verdict, assess.get(id));
    const keep = g.keep.map((t) => t.id);
    return [...keep.filter((id) => !waiting(id)), ...g.groups.flatMap((x) => x.tiles).map((t) => t.id), ...keep.filter(waiting)];
  });
  // In full screen the piles and the inspector are out of sight: the burst's frames sit on the
  // photo's foot, each with its pile, beside the verdict of the one on screen (the canvas's
  // photo-only proposal, CullPhotoOnly.dc.html, `.hud-burst`).

  /** The burst's frames sharpest eye first (the arrows' order), each with its pile and its eye against the burst's sharpest. */
  const stripFrames = $derived(
    burst.map((p, i) => {
      const t = burstTiles[i];
      const a = assess.get(p.id);
      const pile = isMeasuring(t.verdict, a) ? "wait" : shownPile(t);
      const share = burst.length > 1 ? (a?.assessment?.eyeVsBest ?? null) : null;
      return {
        id: p.id,
        pile,
        share: share === null ? null : `eye ${Math.round(share * 100)}%`,
        label: `${p.original}, ${pile === "wait" ? "being measured" : pile === "keep" ? "Keep" : "Reject"}${p.verdict === "undecided" && pile !== "wait" ? ", suggested" : ""}`,
      };
    }).filter((f) => !byIdGone(f.id)),
  );
  /** The verdict of the frame on screen, as the inspector says it: its pile, its stars, how it got there, the species. */
  const stripVerdict = $derived.by(() => {
    if (!current) return null;
    const t = burstTiles.find((x) => x.id === current.id);
    if (!t) return null;
    const a = currentAssessment;
    const s = a?.assessment?.suggestion ?? null;
    const wait = isMeasuring(t.verdict, a);
    const pile = shownPile(t);
    const how = wait ? "" : current.verdict === "undecided" ? (s?.verdict === "unsure" ? "suggested, unsure" : "suggested") : t.byHand ? "moved by you" : "decided";
    const stars = wait || pile !== "keep" ? 0 : current.verdict === "keep" ? current.stars : (s?.stars ?? 0);
    return {
      text: wait ? "Measuring" : pile === "keep" ? "Keep" : "Reject",
      kind: wait ? "wait" : pile,
      stars,
      sub: [how, current.species ?? a?.assessment?.species?.[0]?.name ?? ""].filter(Boolean).join(" · "),
    };
  });
  /** The strip's distance from the photo's foot, px (its CSS `bottom`), and its size: the lens keeps clear of it. */
  const STRIP_BOTTOM = 12;
  /** The navigator and the lens sit left of the corner's buttons (13 + 34 px, and 12 between), px from the view's right edge. */
  const NAV_RIGHT = 59;
  let stripW = $state(0);
  let stripH = $state(0);
  const stripClear = $derived.by(() =>
    full && !comparing && !marking && stripW > 0 ? { width: stripW, height: stripH, bottom: STRIP_BOTTOM } : null,
  );
  let stripEls: Record<number, HTMLButtonElement> = $state({});
  $effect(() => {
    const el = full && currentId !== null ? stripEls[currentId] : undefined;
    if (el) tick().then(() => el.scrollIntoView({ block: "nearest", inline: "nearest" }));
  });
  /** "3 of 10": where the frame on screen is in its burst; nothing for a single. */
  const framePos = $derived(burst.length > 1 ? `${burst.findIndex((p) => p.id === currentId) + 1} of ${burst.length}` : "");
  const pinned = $derived(pinId === null ? null : (byId.get(pinId) ?? null));
  const comparing = $derived(pinned !== null && current !== null && pinned.id !== current.id);
  const rawSize = $derived.by(() => {
    if (!frame || !current || frame.id !== current.id) return null;
    const [w, h] = displayedSize(current.orientation, frame.width, frame.height);
    return `${w} × ${h}`;
  });
  /** The current photo's engine assessment and facts. */
  const currentAssessment = $derived(current ? (assess.get(current.id) ?? null) : null);
  /**
   * The engine's eye. While the photo is measured again without a mark (Engine's eye, or an undo),
   * the result kept is the one before, measured at the old mark: no box until the new one comes.
   */
  const detected = $derived(currentAssessment?.remeasuring && !current?.eye ? null : (currentAssessment?.facts?.eye ?? null));
  const eyeBox = $derived.by(() => {
    const size = currentAssessment?.facts?.eyeWindowPx;
    return size ? { size, soft: currentAssessment?.assessment?.eyeSoft ?? false } : null;
  });
  const subjectBox = $derived(currentAssessment?.facts?.subjectBox ?? null);
  const zoomTarget = $derived(current?.eye || detected ? "the eye" : current?.af ? "the AF point" : "the middle");
  const fnum = (f: number) => `f/${Number(f.toFixed(1))}`;

  // ----- Loading -------------------------------------------------------------------------------

  /** Which photos the screen changed, for `freshen` (snapshots.ts). */
  const changes = new Changes();

  /**
   * Draws the event: from what was kept of an earlier visit, at once, then the catalog read again
   * in the background (`freshen`); else from the catalog.
   */
  async function load() {
    readUnreadable();
    const k = kept.get(event);
    if (k) {
      apply(k);
      perf.screenDrawn("cull", event, photos.length, "snapshot");
      if (view === "grid") perf.gridDrawn(photos.length, startedAt, () => !gone, "snapshot");
      await freshen();
      return;
    }
    const [c, list, bursts, , cp, assessed] = await Promise.all([
      api.eventCard(event),
      api.photos(event),
      api.bursts(event),
      api.settings(),
      api.checkpoint(event),
      api.assessments(event),
    ]);
    const ids = bursts.map((b) => b.photos);
    apply({
      card: c,
      photos: list,
      burstIds: ids,
      burstPhotos: new Map(bursts.map((b) => [b.id, b.photos])),
      assess: mergeAssessments(new Map(), assessed, photoBursts(ids)),
      scenes: null,
      checkpoint: cp,
    });
    perf.screenDrawn("cull", event, photos.length);
    if (view === "grid") perf.gridDrawn(photos.length, startedAt, () => !gone);
  }

  /** Puts the event's data on screen at its checkpoint, as the screen opens. */
  function apply(d: Kept) {
    card = d.card;
    tabs.refresh(event, d.card);
    photos = d.photos;
    burstIds = d.burstIds;
    burstPhotos = d.burstPhotos;
    assess = d.assess;
    scenes = d.scenes;
    const cp = d.checkpoint;
    if (cp) {
      filter = isFilter(cp.filter) ? cp.filter : "all";
      zoomed = cp.zoom === "eye";
      pinId = cp.comparePin !== null && byId.has(cp.comparePin) ? cp.comparePin : null;
    }
    // A photo opened from elsewhere (the life list, Search) comes first, once; then the checkpoint's.
    const focus = router.focus;
    router.focus = null;
    view = openingView(focus !== null && byId.has(focus) ? focus : null);
    gridFilter = defaultGridFilter(groups);
    const start =
      focus !== null && byId.has(focus)
        ? focus
        : cp?.photo != null && byId.has(cp.photo)
          ? cp.photo
          : (order.find((p) => p.verdict === "undecided") ?? order[0])?.id;
    currentId = start ?? null;
    loaded = true;
  }

  /**
   * After drawing from what was kept: the catalog read again in the background and what changed
   * applied. A photo the screen changed meanwhile stays as the screen has it, and so does its
   * engine result (an eye mark clears it); the card's counts wait for the decision's own
   * `refreshCard` (snapshots.ts). The screen stays where it is: the checkpoint isn't read again.
   */
  function freshen() {
    const since = changes.now();
    return Promise.all([api.eventCard(event), api.photos(event), api.bursts(event), api.assessments(event)])
      .then(([c, list, bursts, assessed]) => {
        if (gone) return;
        const changed = (id: number) => changes.since(since, id);
        if (changes.now() === since) {
          card = c;
          tabs.refresh(event, c);
        }
        const merged = freshPhotos(photos, list, changed);
        if (merged) photos = merged;
        const ids = bursts.map((b) => b.photos);
        if (JSON.stringify(ids) !== JSON.stringify(burstIds)) {
          burstIds = ids;
          burstPhotos = new Map(bursts.map((b) => [b.id, b.photos]));
        }
        const next = mergeAssessments(assess, assessed, photoBursts(burstIds));
        for (const [id, a] of assess) if (changed(id) && next.has(id)) next.set(id, a);
        assess = next;
        if (scenes !== null) readScenes();
        if (currentId === null || !byId.has(currentId)) currentId = (order.find((p) => p.verdict === "undecided") ?? order[0])?.id ?? null;
        if (pinId !== null && !byId.has(pinId)) pinId = null;
      })
      .catch((e) => (failure = String(e)));
  }

  /** The event's folder read again in the background; `event-read` says when something changed. */
  function readFolder() {
    if (gone) return;
    api
      .openEvent(event)
      .then(() => tabs.refresh(event))
      .catch(() => {});
  }

  onMount(() => {
    const loading = load();
    loading
      .then(() => runDevKeys())
      .catch((e) => (failure = String(e)));
    readLists();
    const offLists = api.on<api.HandoffLists>("handoff", (l) => (lists = l));
    const off = api.on<{ event: number }>("engine", (p) => {
      if (p.event === event) refreshCardSoon();
    });
    // The folder was read in the background and its photos or clips changed: as after Rescan.
    const offRead = api.on<{ event: number }>("event-read", (p) => {
      if (p.event !== event) return;
      api
        .eventCard(event)
        .then((c) => {
          if (gone) return;
          tabs.refresh(event, c);
          bar.rescanned(c);
        })
        .catch((e) => (failure = String(e)));
    });
    // A found event is analysed from now on, and any event's folder is read again. Asked once this screen
    // hears of it, however the event was opened: a quick read would end before.
    Promise.allSettled([loading, offRead]).then(() => readFolder());
    // Training wrote a new model or new check lines, and Desktop took them: the suggestions may move.
    const offSuggestions = api.on("suggestions", () => refreshAssessments());
    // A card copying into this event ("Keep culling"): its photos, each already in its burst, are
    // read again as they arrive (at most every 3 s), and once more when the import ends.
    const offProgress = api.on<ImportProgress>("import-progress", (p) => {
      if (p.event === event) rereadSoon();
    });
    const offDone = api.on<ImportDone>("import-done", (d) => {
      if (d.events.includes(event)) reread();
    });
    return () => {
      off.then((f) => f());
      offRead.then((f) => f());
      offLists.then((f) => f());
      offSuggestions.then((f) => f());
      offProgress.then((f) => f());
      offDone.then((f) => f());
      if (refreshTimer !== null) clearTimeout(refreshTimer);
      if (rereadTimer !== null) clearTimeout(rereadTimer);
    };
  });

  // A photo of this event opened from elsewhere while Cull already shows it (Training's Open in
  // Pickadee): shown as `apply` shows one on opening. A photo of another event is left for its
  // own Cull.
  $effect(() => {
    const focus = router.focus;
    if (focus === null || !loaded) return;
    untrack(() => {
      if (!byId.has(focus)) return;
      router.focus = null;
      view = openingView(focus);
      go(focus);
    });
  });

  // The library's panel opened the event on its rejects, whether Cull was on it already or not.
  $effect(() => {
    if (router.rejectsOf !== event || !loaded) return;
    untrack(() => {
      router.rejectsOf = null;
      view = "grid";
      gridFilter = "rejects";
    });
  });

  // The library came back (the title bar follows it): a photo that couldn't be shown is shown now, and
  // the read-ahead starts again.
  $effect(() => {
    if (storage.status?.state !== "online") return;
    untrack(() => {
      viewer?.retry();
      lastPrefetch = "";
    });
  });

  // ----- Moving --------------------------------------------------------------------------------

  function go(id: number) {
    if (id === currentId) return;
    // A nudged eye is saved before the photo changes.
    eyes.flush();
    // A selection belongs to its burst: going to another burst clears it.
    if (!burst.some((p) => p.id === id)) pileKeys.clear();
    currentId = id;
    marking = false;
    // The keyboard's ring goes along: left behind, it would frame a second burst or frame.
    const ringed = [".burst", ".mtile"].find((c) => document.activeElement?.matches(`:root:not(.clicked) ${c}:focus-visible`));
    if (ringed) tick().then(() => document.querySelector<HTMLElement>(`${ringed}.cur`)?.focus({ preventScroll: true }));
  }

  /** The piles' selection, K and X, and Enter (cullkeys.svelte.ts). */
  const pileKeys = new PileKeys({
    current: () => currentId,
    tiles: () => burstTiles,
    shownIds: () => shownIds,
    next: () => {
      const next = nextBurst(groups, burstIndex, 1, filter);
      return next ? groups[next[0]][next[1]].id : null;
    },
    engineReasons: (id) => suggestion(id)?.reasons ?? [],
    go,
    advance,
    decideAll,
    enqueue,
    changed: (list) => {
      list.forEach(replace);
      refreshCard();
    },
    refreshAssessments,
    note: (text, error) => showNote(text, error, true),
  });

  /** The next or previous photo shown; at the end, it says there is none. */
  function step(dir: 1 | -1): string | null {
    const next = nextIndex(order, index, dir, filter);
    if (index < 0 || next === index) return `This is the ${dir === 1 ? "last" : "first"} photo shown.`;
    go(order[next].id);
    return null;
  }

  function jumpBurst(dir: 1 | -1): string | null {
    const next = nextBurst(groups, burstIndex, dir, filter);
    if (!next) return `This is the ${dir === 1 ? "last" : "first"} burst shown.`;
    go(groups[next[0]][next[1]].id);
    return null;
  }

  function pickBurst(i: number) {
    const g = groups[i];
    if (g) go((g.find((p) => matches(p, filter)) ?? g[0]).id);
  }

  /** A filter's short name, as on its chip ("Rejected"). */
  const filterLabel = (f: Filter) => FILTERS.find(([k]) => k === f)?.[2] ?? f;

  /**
   * A filter picked on the rail, or with F and Shift+F: a pass through its photos starts at the
   * event's first one (All stays on the photo on screen); none shown, it says so.
   */
  function setFilter(f: Filter) {
    filter = f;
    const at = filterStart(order, index, f);
    if (at < 0) showNote(`No ${filterLabel(f).toLowerCase()} photos.`, false, true);
    else if (order[at]) go(order[at].id);
  }

  /**
   * After a decision on the photo on screen (K, X, Space, a star key, the inspector's Keep and
   * Reject): the next photo the filter shows (afterDecision); on the last one, it says so.
   */
  function advance() {
    if (index < 0) return;
    const next = afterDecision(order, index, filter);
    if (next !== null) return go(order[next].id);
    const name = filterLabel(filter).toLowerCase();
    const text = filter === "all" ? "Last photo." : `Last ${name} photo.`;
    showNote(text, false, true);
  }

  /** Fit, or 100% at the eye (Z, the toolbar, Ctrl+0); picked again after a Ctrl+wheel zoom, it goes back there. */
  function setZoom(to: boolean) {
    if (zoomed === to) viewer?.resetView();
    else zoomed = to;
  }

  // Read ahead (lib/readahead.ts): the next photo, the rest of its burst, ten steps ahead, the one
  // before, then its scene. The app keeps as many raws decoded as its memory holds, in that order.
  // The photo on screen goes to the engine first.
  /** The other photos of the photo's scene, in the arrows' order. */
  const scenePhotos = $derived.by(() => {
    const key = currentId === null ? undefined : sceneOf.get(currentId);
    return key === undefined ? [] : order.filter((p) => sceneOf.get(p.id) === key).map((p) => p.id);
  });
  /** The photo the arrow key goes to next: the viewer takes its raw ahead (lib/viewer/ahead.ts). */
  const nextId = $derived.by(() => {
    if (index < 0) return null;
    const n = nextIndex(order, index, 1, filter);
    return n === index ? null : order[n].id;
  });
  let lastPrefetch = "";
  $effect(() => {
    if (index < 0) return;
    const { raws, previews } = readAhead(order, index, filter, burst, scenePhotos, pinId);
    const id = order[index].id;
    const key = `${id}|${raws}|${previews}`;
    if (key === lastPrefetch) return;
    lastPrefetch = key;
    untrack(() => api.prefetch(raws, previews, id));
  });

  // ----- Deciding ------------------------------------------------------------------------------

  /** Decisions go to the catalog one after another, in the order they were made. */
  let queue: Promise<string | null> = Promise.resolve(null);

  /**
   * Runs `job` after the decisions already on their way, and returns its result. An eye nudged
   * with Alt+arrows is saved first, so whatever follows sees its photo measured again.
   */
  function enqueue<T>(job: () => Promise<T>): Promise<T> {
    eyes.flush();
    const run = queue.then(job);
    queue = run.then(() => null, String);
    return run;
  }

  /** A photo the screen changed (a decision's answer, an undo, a keyword, an eye mark): noted for `freshen`. */
  function replace(p: PhotoSummary) {
    changes.mark(p.id);
    const i = photos.findIndex((x) => x.id === p.id);
    if (i >= 0) photos[i] = p;
  }

  /** The stepper's counts, and the tab's card with them (its title and tooltip). */
  function refreshCard() {
    api.eventCard(event).then((c) => {
      card = c;
      tabs.refresh(event, c);
    });
  }

  /**
   * The photos, their bursts and the suggestions read again, after the decisions already on their
   * way: after "Rescan folders", and while a card copies into this event. The photo on screen
   * stays when it is still there (a moved photo keeps its id); otherwise the next undecided one
   * shows.
   */
  function reloadPhotos() {
    queue = queue
      .then(() => Promise.all([api.photos(event), api.bursts(event), api.assessments(event)]))
      .then(([list, bursts, assessed]) => {
        photos = list;
        burstIds = bursts.map((b) => b.photos);
        burstPhotos = new Map(bursts.map((b) => [b.id, b.photos]));
        assess = mergeAssessments(assess, assessed, photoBursts(burstIds));
        if (layout.gridGroup === "scenes") readScenes();
        if (currentId === null || !byId.has(currentId)) currentId = (order.find((p) => p.verdict === "undecided") ?? order[0])?.id ?? null;
        if (pinId !== null && !byId.has(pinId)) pinId = null;
      })
      .then(() => null, (e) => (failure = String(e)));
  }

  /** The card's counts and the photos, now (the import ended) or at most every 3 s (it copies). */
  let rereadTimer: ReturnType<typeof setTimeout> | null = null;
  function reread() {
    if (rereadTimer !== null) clearTimeout(rereadTimer);
    rereadTimer = null;
    refreshCard();
    reloadPhotos();
  }
  function rereadSoon() {
    if (rereadTimer === null) rereadTimer = setTimeout(reread, 3000);
  }

  /** Reads the photos' keywords again, after the decisions already on their way. */
  function reloadSpecies() {
    queue = queue
      .then(() => api.photos(event))
      .then((fresh) => {
        for (const n of fresh) {
          const p = byId.get(n.id);
          if (p && p.species !== n.species) replace({ ...p, species: n.species });
        }
      })
      .then(() => null, (e) => (failure = String(e)));
  }

  /**
   * Reloads the suggestions. A photo being measured again (its eye mark changed) keeps its last
   * result, flagged, until the new one comes, and so does the rest of its burst, which the engine
   * ranks without it meanwhile (`mergeAssessments`): no tile moves. When a burst's species is
   * confident but its photos here have no keyword, the engine may have just written it: their
   * keywords are read again.
   */
  function refreshAssessments() {
    readUnreadable();
    api.assessments(event).then((list) => {
      assess = mergeAssessments(assess, list, photoBursts(burstIds));
      if (list.some((a) => a.assessment?.speciesConfident && byId.get(a.photo)?.species === null)) reloadSpecies();
    });
  }

  // Engine results arrive one photo at a time: refresh the stepper and the suggestions at most
  // once a second.
  let refreshTimer: ReturnType<typeof setTimeout> | null = null;
  function refreshCardSoon() {
    if (refreshTimer !== null) return;
    refreshTimer = setTimeout(() => {
      refreshTimer = null;
      refreshCard();
      refreshAssessments();
    }, 1000);
  }

  /** Settles once the catalog answered (or refused: the failure shows). */
  function decide(change: Change, id = currentId): Promise<void> {
    if (id === null) return Promise.resolve();
    return enqueue(() => api.decide(id, change))
      .then((p) => {
        replace(p);
        refreshCard();
      })
      .catch((e) => {
        failure = String(e);
      });
  }

  /** Several frames' changes as one action (K and X, Keep all and Reject all): one Ctrl+Z takes them back. */
  function decideAll(changes: [number, Change][]) {
    enqueue(() => api.decidePhotos(changes))
      .then((list) => {
        list.forEach(replace);
        refreshCard();
      })
      .catch((e) => (failure = String(e)));
  }

  const NO_SUGGESTION = "Pickadee has no suggestion for this photo: K keeps it, X rejects it.";
  /** Why Space can't decide a photo now; null when it can, or when it is decided already. */
  function whyNotAccept(id = currentId): string | null {
    if (id === null) return "No photo is on screen.";
    if (byId.get(id)?.verdict !== "undecided") return null;
    if (!suggestion(id)) return NO_SUGGESTION;
    const ids = burst.some((p) => p.id === id) ? burst.map((p) => p.id) : [id];
    return ids.some((x) => eyes.busy(x) || assess.get(x)?.remeasuring) ? "The eye is being measured again; Space works again in a moment." : null;
  }

  /**
   * Space: the photo takes the engine's suggestion, if it is still undecided. The app decides what
   * an Unsure one becomes: the pile it sits in (its stars in Keep, its reasons in Reject). Not while
   * an eye of its burst is measured again: the engine has no suggestion for that frame meanwhile,
   * and ranks the others without it. True when the photo is decided (now, or already), so the next
   * one may show; false when it stays undecided (no suggestion yet, or its eye re-measured).
   */
  function accept(id = currentId): boolean {
    if (id === null) return false;
    eyes.flush();
    if (byId.get(id)?.verdict !== "undecided") return true;
    const why = whyNotAccept(id);
    if (why) {
      showNote(why, true, why === NO_SUGGESTION);
      return false;
    }
    enqueue(() => api.accept(id))
      .then((p) => {
        replace(p);
        refreshCard();
      })
      .catch((e) => (failure = String(e)));
    return true;
  }

  /**
   * The engine couldn't analyse the photo: it goes back to the engine, next. It shows as being
   * measured at once (its burst is held as it was), until its result is read.
   */
  function analyseAgain(id = currentId) {
    if (id === null) return;
    enqueue(() => api.analyseAgain(id))
      .then(() => {
        // Noted, so a `freshen` whose read began before doesn't put it back as failed.
        changes.mark(id);
        assess = new Map(assess).set(id, { photo: id, status: "waiting", assessment: null, facts: null });
        showNote("Analysing it again…", false);
      })
      .catch((e) => (failure = String(e)));
  }

  /** The species keyword: a picked name, or null to clear it. Undoable. */
  function species(name: string | null, id = currentId) {
    if (id === null) return;
    enqueue(() => api.setSpecies(id, name))
      .then((p) => {
        replace(p);
        refreshAssessments();
      })
      .catch((e) => (failure = String(e)));
  }

  /**
   * Undo and redo of this event's decisions only: other tabs keep theirs. A photo whose eye mark
   * they changed is measured again (the engine says so only once it is done): flagged at once.
   */
  function history(which: "undo" | "redo") {
    enqueue(() => (which === "undo" ? api.undo(event) : api.redo(event)))
      .then((changed) => {
        if (changed.length === 0) return;
        for (const c of changed) if (!sameEye(c.eye, byId.get(c.id)?.eye ?? null)) flagRemeasuring(c.id);
        changed.forEach(replace);
        refreshCard();
        go(changed[0].id);
      })
      .catch((e) => (failure = String(e)));
  }

  // ----- The eye: the user's mark (eyemark.svelte.ts) ------------------------------------------

  /** The image size of the photo on screen, in sensor pixels, once RawView shows its raw (for Alt+arrows). */
  let imageSize = $state<{ id: number; w: number; h: number } | null>(null);

  /**
   * The catalog cleared a photo's engine result (its eye mark was saved, or undone or redone): the
   * frame shows as re-measuring at once, before the suggestions are read again (it keeps its pile
   * meanwhile, and its burst is held; see refreshAssessments).
   */
  function flagRemeasuring(photo: number) {
    const a = assess.get(photo);
    if (!a?.assessment) return;
    const { held: _held, ...rest } = a;
    assess = new Map(assess).set(photo, { ...rest, remeasuring: true });
  }

  const eyes = new EyeMarks({
    current: () => current,
    photo: (id) => byId.get(id),
    detected: () => detected,
    sensor: () => (imageSize && current && imageSize.id === current.id ? [imageSize.w, imageSize.h] : null),
    replace,
    enqueue,
    saved: flagRemeasuring,
    failed: (message) => (failure = message),
  });
  onDestroy(() => eyes.flush());

  /** E, then a click on the photo. */
  function mark(x: number, y: number) {
    marking = false;
    eyes.moved(x, y, true);
  }

  async function share(save: boolean) {
    const photo = current;
    if (!photo) return;
    // Said until it is done: a 66 MP photo takes a few seconds.
    showNote(save ? "Saving…" : "Copying…", false);
    clearTimeout(noteTimer);
    try {
      if (!save) {
        await copyJpeg(api.shareJpeg(photo.id));
        showNote("Copied", false);
      } else {
        const name = await api.saveShareJpeg(photo.id);
        if (name) showNote(`Saved ${name}`, false);
        else note = null;
      }
    } catch (e) {
      showNote(e instanceof Error ? e.message : String(e), true);
    }
  }

  let noteTimer: ReturnType<typeof setTimeout> | undefined;
  /** A line for 3 s, in the inspector; Enter's refusals also over the piles, where the eyes are. */
  function showNote(text: string, error: boolean, overPiles = false) {
    note = { text, error, piles: overPiles };
    clearTimeout(noteTimer);
    noteTimer = setTimeout(() => (note = null), 3000);
  }

  // ----- The event's name in the title bar, the views and what they show in the column -----------
  // (cullbar.svelte.ts, ViewColumn)

  const threats = $derived(sightings(threatened.names, groups));
  const bar: CullBarHost = {
    get threatened() {
      return threats;
    },
    openPhoto(id) {
      fromGrid = true;
      run("photo.show", { photo: id });
    },
    get card() {
      return card;
    },
    get view() {
      return view;
    },
    get show() {
      if (view === "photo") return showOfFilter(filter);
      if (view === "grid") return showOf(gridFilter);
      return clipFilter === "keep" ? "kept" : clipFilter === "reject" ? "rejected" : "all";
    },
    get counts() {
      if (view === "videos") return clipCounts;
      if (view === "grid") return { all: inGrid.all, kept: inGrid.kept, rejected: inGrid.rejects };
      return { all: counts.all, kept: counts.keepers, rejected: counts.rejects };
    },
    get stars() {
      return view === "photo" ? starsOf(filter) : view === "grid" ? gridStars : clipStars;
    },
    // Under All, the bursts left to decide; under Kept, how far its keepers got: in the grid, and
    // Undecided under All in the videos.
    get subs() {
      if (view === "grid") {
        const list = showOf(gridFilter) === "kept" ? KEPT_FILTERS : showOf(gridFilter) === "all" ? ALL_FILTERS : [];
        return list.slice(1).map(([k, label]): SubFilter => [k, label, inGrid[k]]);
      }
      if (view === "videos" && (clipFilter === "all" || clipFilter === "undecided")) return [["undecided", "Undecided", clipCounts.undecided] satisfies SubFilter];
      return [];
    },
    get sub() {
      if (view === "grid") return gridFilter === "all" || gridFilter === "kept" || gridFilter === "rejects" ? null : gridFilter;
      if (view === "videos") return clipFilter === "undecided" ? "undecided" : null;
      return null;
    },
    setView: (v) => run(`view.${v}`),
    pick: (show) => run("filter.show", { show }),
    // The same star again is any rating.
    pickStars: (n) => run("filter.stars", { stars: bar.stars === n ? 0 : n }),
    pickSub: (key) => run("filter.finer", { key }),
    regionChanged(r) {
      // A region change can give or take away keywords: both are read again.
      card = r.card;
      refreshAssessments();
      reloadSpecies();
    },
    rescanned(c) {
      card = c;
      reloadPhotos();
      // The clips are listed again too: the Videos view reads them anew, or goes when none is left.
      if (view === "videos" && c.videos === 0) setView("grid");
      clipsRead++;
    },
  };
  cullBar.take(bar);
  onDestroy(() => cullBar.release(bar));

  // ----- Commands (commands.ts): what the keys and the buttons run --------------------

  /** The host of Cull's commands: the screen's state, and what each command does here. */
  const host: CullHost = {
    get view() {
      return view;
    },
    get photo() {
      return current?.id ?? null;
    },
    get marking() {
      return marking;
    },
    get bursts() {
      return groups.length;
    },
    get selected() {
      return view === "grid" ? gridSel : [...pileKeys.selected];
    },
    get videos() {
      return card?.videos ?? 0;
    },
    get finer() {
      return bar.subs.map(([k]) => k);
    },
    get hasMark() {
      return !!current?.eye;
    },
    get grid() {
      return eventGrid;
    },
    get clips() {
      return cullVideos;
    },
    exports: exporter.commands,
    has: (id) => byId.has(id),
    inEvent: (id) => byId.get(id)?.location === "event",
    frames: (i) => groups[i]?.length ?? 0,
    setView,
    canBack: () => keySheet || full || marking || fromGrid || pileKeys.selected.size > 0,
    // The key list first, then full screen, the marking, the selection, and back to the grid.
    back() {
      if (keySheet) keySheet = false;
      else if (full && !marking) setFull(false);
      else if (fromGrid && !marking && pileKeys.selected.size === 0) setView("grid");
      else if (marking) marking = false;
      else pileKeys.clear();
    },
    toggleKeys: () => (keySheet = !keySheet),
    toggleFull: () => setFull(!full),
    history,
    show: (id) => (view === "photo" ? go(id) : openFromGrid(id)),
    showInFolder: (ids) => exporter.showInFolder(ids),
    step,
    jumpBurst,
    pickBurst,
    select(ids) {
      if (view === "grid") gridSel = ids;
      else if (ids.every((id) => burst.some((p) => p.id === id))) pileKeys.selected = new Set(ids);
      else return "Those are not all frames of the burst on screen.";
      return null;
    },
    move: (to, all) => (all ? pileKeys.move(to) : pileKeys.moveCurrent(to)),
    // A star keeps the photo with that many stars (0: none), and the next one shows.
    rate(stars) {
      decide({ kind: "stars", stars });
      advance();
    },
    decide(change) {
      if (change.kind === "reasons" && !change.reasons.every((r) => REASONS.some(([k]) => k === r))) return `The reasons are ${REASONS.map(([k]) => k).join(", ")}.`;
      decide(change);
      return null;
    },
    whyNotAccept,
    accept() {
      if (accept()) advance();
    },
    get saving() {
      return (view === "videos" ? cullVideos?.saving() : null) ?? queue;
    },
    acceptBurst: () => pileKeys.enter(),
    keepOnly: () => pileKeys.keepOnly(),
    rejectAll: () => pileKeys.rejectAll(),
    species: (name) => species(name),
    analyseAgain: () => analyseAgain(),
    share,
    showOnly(show) {
      if (view === "photo") setFilter(filterOfShow(show));
      else if (view === "grid") {
        gridStars = 0;
        eventGrid?.pickFilter(show === "rejected" ? "rejects" : show);
      } else {
        clipStars = 0;
        clipFilter = show === "kept" ? "keep" : show === "rejected" ? "reject" : "all";
      }
    },
    // A rating is among the kept.
    showStars(n) {
      if (view === "photo") setFilter(starFilter("keepers", n));
      else if (view === "grid") {
        gridStars = n;
        if (showOf(gridFilter) !== "kept") eventGrid?.pickFilter("kept");
      } else {
        clipStars = n;
        clipFilter = "keep";
      }
    },
    showFiner(k) {
      if (view === "grid") eventGrid?.pickFilter(k as GridFilter);
      else if (view === "videos") clipFilter = k as VideoFilter;
    },
    cycleFilter: (dir) => setFilter(cycleFilter(filter, dir)),
    hideUnreadable: setHideUnreadable,
    toggleZoom: () => setZoom(!zoomed),
    zoomEye: setZoom,
    zoomBy: (dir) => viewer?.zoomBy(dir),
    toggleMarking: () => (marking = !marking),
    markEye: mark,
    nudgeEye: (dx, dy) => eyes.nudge(dx, dy),
    resetEye: () => eyes.reset(),
    toggleBoxes: () => photoBoxes.toggle(),
    toggleLens: () => (lens = !lens),
    toggleClipping: () => (overlay = !overlay),
    toggleNoise: () => noiseReduction.toggle(),
    togglePin: () => (pinId = pinId === null ? currentId : null),
    setTiles: (mode) => (tileMode = mode ?? nextTileMode(tileMode)),
    setPanel: (panel, hidden) => setPanel(panel === "column" ? colKey : panel === "details" ? "inspHidden" : "stripHidden", hidden),
    groupBy(by) {
      layout.gridGroup = by;
      saveLayout();
    },
    tileSize(size) {
      layout.gridSize = size;
      saveLayout();
    },
  };
  const run = (id: string, params?: Params) => runCommand(host, id, params);
  onMount(() => fill("cull", host));

  /** The inspector's own changes: the photo stays on screen. */
  function set({ kind, ...params }: Decision) {
    run({ verdict: "photo.setVerdict", stars: "photo.setStars", reasons: "photo.setReasons", clear: "photo.clear" }[kind], params);
  }

  // ----- Keys (spec §10.3) ---------------------------------------------------------------------

  function key(e: KeyboardEvent) {
    // Settings or a dialog shows over Cull: the keys are theirs (K or Space there decides
    // nothing here), and so is a key one of them already acted on (the Esc that closed Settings).
    if (e.defaultPrevented || router.settingsOpen || shell.veiled) return;
    // Typing is the field's; a reason's tick keeps Space (it toggles), and K, X and Enter work on it.
    const target = e.target as HTMLInputElement | null;
    if (takesTyping(target)) return;
    if (e.key === " " && target?.tagName === "INPUT" && target.type === "checkbox") return;
    // Enter and Space on a button, link or control reached with the keyboard are its own (Tab to
    // Cull done, then Enter). After a mouse click the focus stays on what was clicked, and Enter
    // there is still the burst's, never a second click; a tile's are always the screen's.
    if ((e.key === "Enter" || e.key === " ") && controlTakesKey(focused(e.target), e.key)) return;
    const hit = commandOf(view, e);
    // An eye nudged with Alt+arrows is saved by any other key, so a decision, Enter or a move never
    // overtakes it.
    if (view === "photo" && hit?.command.id !== "eye.nudge") eyes.flush();
    if (view === "videos") cullVideos?.wake();
    if (!hit) return;
    // Selected text still copies.
    if (hit.command.id.endsWith("Jpeg") && window.getSelection()?.toString()) return;
    const ran = e.repeat && hit.command.once ? null : run(hit.command.id, hit.params);
    // Arrows are taken even past the last photo or without an eye: the webview would scroll, or go back a page.
    if (ran === null || hit.command.says || e.key.startsWith("Arrow")) e.preventDefault();
  }

  /**
   * The element a Tab press (or Shift+Tab) last moved the focus to; null once the focus moves any
   * other way (a click, or the app putting it back, as Settings does on the gear after Esc). It is
   * noted as the focus moves: `:focus-visible` alone can't tell at keydown, since in WebView2 a
   * button clicked with the mouse matches it as soon as any key is pressed.
   */
  let tabbed: EventTarget | null = null;
  onMount(() => {
    let tabbing = false;
    const down = (e: KeyboardEvent) => {
      tabbing = e.key === "Tab";
    };
    const done = () => {
      tabbing = false;
    };
    const focusIn = (e: FocusEvent) => {
      tabbed = tabbing ? e.target : null;
    };
    window.addEventListener("keydown", down, true);
    window.addEventListener("keyup", done, true);
    window.addEventListener("pointerdown", done, true);
    window.addEventListener("focusin", focusIn, true);
    return () => {
      window.removeEventListener("keydown", down, true);
      window.removeEventListener("keyup", done, true);
      window.removeEventListener("pointerdown", done, true);
      window.removeEventListener("focusin", focusIn, true);
    };
  });

  /** What `controlTakesKey` reads of a key press's target. */
  function focused(t: EventTarget | null): Focused | null {
    if (!(t instanceof HTMLElement)) return null;
    const byKeyboard = t === tabbed && t.matches(":focus-visible");
    return { tagName: t.tagName, type: (t as HTMLInputElement).type, byKeyboard, inTile: t.closest(".mtile") !== null };
  }

  // ----- Checkpoint (spec §4.3) ----------------------------------------------------------------

  /** The checkpoint waiting for its timer; saved at once if the screen closes first (a tab switch). */
  let unsaved: Checkpoint | null = null;
  /** The checkpoint as the screen last stood, for the copy kept when it goes. */
  let lastCp: Checkpoint | null = null;
  $effect(() => {
    if (!loaded) return;
    const cp = { event, step: "cull", photo: currentId, filter, zoom: zoomed ? ("eye" as const) : ("fit" as const), comparePin: pinId };
    unsaved = cp;
    lastCp = cp;
    const t = setTimeout(() => {
      unsaved = null;
      api.saveCheckpoint(cp).catch(() => {});
    }, 300);
    return () => clearTimeout(t);
  });
  onDestroy(() => {
    if (unsaved) api.saveCheckpoint(unsaved).catch(() => {});
    unsaved = null;
  });
  // The screen goes (a tab switch, Events): what it shows is kept for the next time it opens.
  onDestroy(() => {
    if (!loaded || card === null) return;
    kept.put(event, {
      card: $state.snapshot(card) as EventCard,
      photos: $state.snapshot(photos) as PhotoSummary[],
      burstIds: $state.snapshot(burstIds) as number[][],
      burstPhotos,
      assess,
      scenes: scenes === null ? null : ($state.snapshot(scenes) as api.Scene[]),
      checkpoint: lastCp,
    });
  });
</script>

<!-- Back from Explorer, maybe: files deleted there leave the event. -->
<svelte:window onkeydown={key} onfocus={readFolder} />

<!-- The details at the right of the photo and of the videos: folded to their edge, or `open` and dragged. -->
{#snippet details(open: Snippet)}
  {#if layout.inspHidden}
    <aside class="edge-r" aria-label="Details">
      <button class="panel-hide" type="button" title="Show the details" aria-label="Show the details" onclick={() => run("panel.show", { panel: "details" })}><Icon name="left" /></button>
    </aside>
  {:else}
    <Splitter
      axis="x"
      label="Resize the details"
      onstart={() => (dragFrom = layout.insp)}
      ondrag={(d) => (layout.insp = clamp(dragFrom - d, LIMITS.insp))}
      ondone={saveLayout}
      onreset={() => resetSize("insp")}
    />
    {@render open()}
  {/if}
{/snippet}

<div class="cull">
  {#if failure}<p class="failure" role="alert">{failure}</p>{/if}

  <div class="cull-row">
    <!-- The column: the views and what they show over every view, the bursts under them in
         the photo view and the clips in the videos. Hidden, its edge keeps the button that brings it back and the views. -->
    {#if layout[colKey]}
      <ViewColumn edge onhide={() => run("panel.show", { panel: "column" })} />
    {:else}
      <aside class="col" style:--rail-w="{railW}px" aria-label="View">
        <ViewColumn onhide={() => run("panel.hide", { panel: "column" })} />
        {#if view === "photo"}<BurstRail bursts={groups} {assess} current={burstIndex} {filter} {lost} hiding={hideUnreadable} onpick={(i) => run("burst.show", { burst: i + 1 })} onhide={() => run("filter.unreadable")} />
        {:else if clipRail}<ClipRail {...clipRail} onpick={(clip) => run("clip.show", { clip })} />{/if}
      </aside>
      <Splitter
        axis="x"
        label="Resize the column"
        onstart={() => (dragFrom = railW)}
        ondrag={(d) => (layout.rail = clamp(dragFrom + d, LIMITS.rail))}
        ondone={saveLayout}
        onreset={() => resetSize("rail")}
      />
    {/if}
  <div class="cull-main">
  {#if view === "videos"}
    <div class="body" style:--insp-w="{layout.insp}px">
      {#key clipsRead}<CullVideos bind:this={cullVideos} oncommand={run} {event} onchanged={refreshCard} bind:filter={clipFilter} bind:minStars={clipStars} oncounts={(c) => (clipCounts = c)} {details} />{/key}
    </div>
  {:else if view === "grid"}
    <EventGrid
      bind:this={eventGrid}
      {event}
      {groups}
      {assess}
      {handoff}
      current={currentId}
      {scenes}
      {sceneOf}
      onmovescene={moveScene}
      bind:filter={gridFilter}
      minStars={gridStars}
      bind:open={gridOpen}
      bind:selected={gridSel}
      onopen={(photo) => run("photo.show", { photo })}
      oncommand={run}
      onchanged={(list) => {
        list.forEach(replace);
        refreshCard();
      }}
      onmoved={() => {
        refreshCard();
        reloadPhotos();
      }}
      ondecide={(ids, verdict) =>
        enqueue(() => api.decidePhotos(ids.map((id): [number, Change] => [id, { kind: "verdict", verdict }])))
          .then((list) => {
            list.forEach(replace);
            refreshCard();
            readLists();
          })
          .catch((e) => {
            failure = String(e);
          })}
    />
  {:else}
  <div class="body" style:--insp-w="{layout.insp}px">

    <div class="work" bind:clientHeight={workH}>
      <div class="upper">
        <main class="center">
        <div class="stage" class:full class:short={stageH > 0 && stageH < SHORT_STAGE} bind:clientHeight={stageH}>
          {#if full && current && !comparing}
            <!-- Full screen, top left: the photo and where it is. -->
            <span class="fulltag">
              <b class="mono">{current.original.replace(/\.[^.]+$/, "")}</b>
              {#if framePos}<span>{framePos}</span>{/if}
            </span>
          {/if}
          {#if full && current && !comparing && !marking && stripVerdict}
            <!-- Full screen, foot: the burst's frames as shot, each with its pile; then the verdict of the one on screen. -->
            <div class="hud-burst" role="group" aria-label="This burst" bind:offsetWidth={stripW} bind:offsetHeight={stripH}>
              <div class="hframes">
                {#each stripFrames as f (f.id)}
                  <button
                    bind:this={stripEls[f.id]}
                    class="hframe"
                    class:cur={f.id === current.id}
                    class:rej={f.pile === "reject"}
                    type="button"
                    aria-label={f.label}
                    aria-current={f.id === current.id ? "true" : undefined}
                    onclick={() => run("photo.show", { photo: f.id })}
                  >
                    {#if !(f.id in unreadable)}<img src={api.thumbUrl(f.id)} alt="" loading="lazy" onerror={() => thumbFailed(f.id)} />{/if}
                    <i class="hpile {f.pile}"></i>
                    {#if f.share}<span class="hshare mono">{f.share}</span>{/if}
                  </button>
                {/each}
              </div>
              <span class="hsep"></span>
              <div class="hverdict">
                <span class="hv-top"
                  ><b class="disp {stripVerdict.kind}">{stripVerdict.text}</b>{#if stripVerdict.stars}<span class="hv-stars">{"★".repeat(stripVerdict.stars)}</span>{/if}</span
                >
                {#if stripVerdict.sub}<span class="hv-sub">{stripVerdict.sub}</span>{/if}
              </div>
            </div>
          {/if}
          <button class="nav prev" type="button" aria-label="Previous frame" onclick={() => run("photo.previous")}>
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" aria-hidden="true"
              ><path d="M15 5l-7 7 7 7" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"></path></svg
            >
          </button>
          <div class="views" class:compare={comparing}>
            {#if comparing && pinned}
              <div class="view">
                <RawView photo={pinned} {zoomed} {overlay} chip={false} background={STAGE} navigator />
                <span class="vtag">Pinned · {pinned.original.replace(/\.[^.]+$/, "")}</span>
              </div>
            {/if}
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div class="view" oncontextmenu={photoMenu} ondblclick={() => !marking && run("view.fullScreen")}>
              <RawView
                bind:this={viewer}
                onscale={(s) => (scale = s)}
                photo={current}
                next={nextId}
                {zoomed}
                {overlay}
                {marking}
                onmark={mark}
                onframe={(f) => (frame = f)}
                chip={false}
                background={STAGE}
                {detected}
                {eyeBox}
                showEyeBox={photoBoxes.on}
                eyeDrag={true}
                lens={lens}
                {subjectBox}
                showSubjectBox={photoBoxes.on}
                animalName={current?.species ?? (currentAssessment?.assessment?.speciesConfident ? currentAssessment.assessment.species[0]?.name : null) ?? null}
                navigator
                navRight={NAV_RIGHT}
                clear={stripClear}
                oneyemove={(x, y, done) => eyes.moved(x, y, done)}
                onimagesize={(id, w, h) => (imageSize = { id, w, h })}
              >
                {#snippet unreadableActions()}
                  <button class="btn btn-primary" type="button" onclick={() => run("photo.next")}>Next photo →</button>
                  <button class="btn" type="button" onclick={() => current && run("photo.showInFolder", { photos: [current.id] })}>Show in folder</button>
                {/snippet}
              </RawView>
              {#if comparing && current}<span class="vtag">Current · {current.original.replace(/\.[^.]+$/, "")}</span>{/if}
              {#if marking}
                <span class="zoomtag marking" class:beside={!atFit}>Click the eye to mark it · Esc cancels</span>
              {:else if scale?.free && !atFit}
                <span class="zoomtag top">{scale.percent}%{rawSize && noiseReduction.on ? " · noise reduced" : ""}</span>
              {:else if zoomed}
                <span class="zoomtag" class:beside={!atFit}>100% at {zoomTarget}{rawSize && noiseReduction.on ? " · noise reduced" : ""}</span>
              {/if}
              {#if full && current && !comparing}
                <!-- Full screen, where the details are out of sight: the photo's settings on it, as a viewfinder line. -->
                {@const settings = [shutter(current.exposure), current.fNumber ? fnum(current.fNumber) : null, current.iso ? `ISO ${current.iso}` : null, current.focalMm ? `${Math.round(current.focalMm)} mm` : null].filter((v) => v !== null)}
                {@const about = [current.lens, current.captured ? shotAt(current.captured) : null].filter(Boolean).join(" · ")}
                {#if settings.length || about}
                  <span class="hud" aria-label="Shot at {settings.join(', ')}">
                    {#if settings.length}<span class="hud-s mono">{#each settings as v, i (i)}{#if i > 0}<i aria-hidden="true"></i>{/if}<span>{v}</span>{/each}</span>{/if}
                    {#if about}<span class="hud-a">{about}</span>{/if}
                  </span>
                {/if}
              {/if}
            </div>
          </div>
          <!-- The inspector's note (role="status") says it to screen readers; this shows it where the eyes are. -->
          {#if note && (note.piles || layout.inspHidden)}
            <p class="pile-note" class:error={note.error} role={layout.inspHidden ? "status" : undefined} aria-hidden={!layout.inspHidden}>{note.text}</p>
          {/if}
          <button class="nav next" type="button" aria-label="Next frame" onclick={() => run("photo.next")}>
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" aria-hidden="true"
              ><path d="M9 5l7 7-7 7" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"></path></svg
            >
          </button>
          <!-- The photo's own tools, in its corner: Mark the eye, the eye and the animal, full screen. -->
          <button
            class="full-b mark-b"
            type="button"
            aria-label="Mark the eye (E)"
            title={marking ? "Cancel (Esc)" : "Mark the eye (E)"}
            aria-pressed={marking}
            disabled={!current}
            onclick={() => run("eye.mark")}><Icon name="markeye" size={19} /></button
          >
          <button
            class="full-b boxes-b"
            type="button"
            aria-label="Show the eye and the animal (B)"
            title="Show the eye and the animal (B)"
            aria-pressed={photoBoxes.on}
            onclick={() => run("look.boxes")}><Icon name="animal" size={18} /></button
          >
          <button
            class="full-b"
            type="button"
            aria-label={full ? "Leave full screen (F11, Esc)" : "Full screen (F11)"}
            title={full ? "Leave full screen (F11, Esc)" : "Full screen (F11)"}
            onclick={() => run("view.fullScreen")}><Icon name={full ? "unfull" : "full"} size={17} /></button
          >
          {#if keySheet}<KeySheet onclose={() => run("view.back")} />{/if}
        </div>
        </main>

    {#snippet about()}
    {#if current}
      <Inspector
        photo={current}
        assessment={currentAssessment}
        burstSize={burst.length}
        selected={pileKeys.selected.size}
        zoom={atFit ? "fit" : zoomed && !scale?.free ? "eye" : null}
        onzoom={(eye) => run(eye ? "zoom.eye" : "zoom.fit")}
        raw={rawSize}
        {note}
        ondecide={set}
        onaccept={() => run("photo.accept")}
        onspecies={(name) => run("photo.setSpecies", { name: name ?? "" })}
        oneyereset={() => run("eye.reset")}
        onselection={(to) => run(`photo.${to}`)}
        onframe={(to) => run(`photo.${to}`, { what: "photo" })}
        onkeeponly={() => run("burst.keepOnly")}
        onrejectall={() => run("burst.reject")}
        onretry={() => run("photo.analyseAgain")}
        exportable={exportable.length > 0 && !exporter.busy}
        exportOpen={exporter.open?.kind === "list"}
        onexport={toggleExport}
        onhide={() => run("panel.hide", { panel: "details" })}
      />
    {:else}
      <aside class="noinsp"></aside>
    {/if}
    {/snippet}
    {@render details(about)}
      </div>

      {#if layout.stripHidden && burst.length}
        <section class="strip-closed" aria-label="Frames">
          <span class="sc keep" title="Kept"><Icon name="kept" size={14} /><span class="mono">{stripCounts.keep}</span></span>
          <span class="sc rej" title="Rejected"><Icon name="rejected" size={14} /><span class="mono">{stripCounts.reject}</span></span>
          <span class="sc-fill"></span>
          <button class="panel-hide" type="button" title="Show the frames" aria-label="Show the frames" onclick={() => run("panel.show", { panel: "frames" })}><Icon name="up" /></button>
        </section>
      {:else if burst.length}
        <Splitter
          axis="y"
          label="Resize the frames"
          onstart={() => (dragFrom = framesH)}
          ondrag={(d) => (layout.tile = clamp(tileFor(tileOfStrip(dragFrom - d), workH), LIMITS.tile))}
          ondone={saveLayout}
          onreset={() => resetSize("tile")}
        />
        <Piles
          size={tile}
          height={framesH}
          photos={burst.filter((p) => !p.gone)}
          {assess}
          current={currentId}
          selected={pileKeys.selected}
          {hidden}
          mode={tileMode}
          inBurst={burst.length > 1}
          onpick={(id, e) => pileKeys.pick(id, e)}
          ongroup={(ids) => pileKeys.group(ids)}
          onmode={(mode) => run("look.frames", { mode })}
          onmenu={pileMenu}
          onhide={() => run("panel.hide", { panel: "frames" })}
          keys={keySheet}
          onkeys={() => run("view.keys")}
        />
      {/if}
    </div>
  </div>
  {/if}
  </div>
  </div>
  <!-- Export to: the right-click menu and the lists, and the warning before a denoiser gets denoised photos. -->
  <PhotoMenu oncommand={run} />
  {#if exporter.ask || exporter.report}<ExportAsk oncommand={run} />{/if}
</div>

<style>
  /* The column of bursts, then the photo with its details over its frames: edge to edge, a line
     between them. Every edge drags, and the splitters lie over the lines. */
  .cull-row {
    flex: 1 1 0;
    min-height: 0;
    display: flex;
  }
  .cull-row > :global(.splitter.x) {
    margin: 0 -6px;
  }
  .cull-main {
    flex: 1 1 0;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .col {
    flex: none;
    box-sizing: border-box;
    width: var(--rail-w, 124px);
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: var(--panel);
    border-right: 1px solid var(--line);
  }
  .edge-r {
    flex: none;
    box-sizing: border-box;
    width: 34px;
    padding: 5px 4px;
    background: var(--panel);
    border-left: 1px solid var(--line);
  }
  .strip-closed {
    flex: 0 0 30px;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 0 8px 0 12px;
    background: var(--panel);
    border-top: 1px solid var(--line);
  }
  .sc {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11.5px;
    color: var(--muted);
  }
  .sc.keep :global(svg) {
    color: var(--keep);
  }
  .sc.rej :global(svg) {
    color: var(--reject);
  }
  .sc-fill {
    flex: 1 1 0;
  }
  .body {
    flex: 1 1 0;
    min-height: 0;
    display: flex;
  }
  .work {
    flex: 1 1 0;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .upper {
    flex: 1 1 0;
    min-height: 0;
    display: flex;
  }
  .center {
    flex: 1 1 0;
    min-width: 0;
    display: flex;
  }
  .noinsp {
    flex: none;
    width: var(--insp-w);
    background: var(--panel);
    border-left: 1px solid var(--line);
  }
  .body :global(.splitter.x) {
    margin: 0 -6px;
  }
  .body :global(.splitter.y) {
    margin: -6px 0;
  }
  .stage {
    position: relative;
    flex: 1 1 0;
    min-width: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    background: #070605;
  }
  /* The arrows are there once the pointer is on the photo: the keys move through it. */
  .nav {
    position: absolute;
    top: 50%;
    z-index: 3;
    transform: translateY(-50%);
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    padding: 0;
    border: 1px solid rgba(243, 238, 230, 0.16);
    border-radius: 50%;
    background: rgba(14, 12, 11, 0.6);
    color: #d3ccc2;
    cursor: pointer;
    opacity: 0;
    transition: opacity 0.15s ease;
  }
  .nav.prev {
    left: 10px;
  }
  .nav.next {
    right: 10px;
  }
  .stage:hover .nav {
    opacity: 0.55;
  }
  .stage .nav:hover,
  .nav:focus-visible {
    opacity: 1;
  }
  .zoomtag {
    position: absolute;
    left: 12px;
    bottom: 12px;
    box-sizing: border-box;
    max-width: calc(100% - 24px);
    padding: 5px 10px;
    border-radius: 999px;
    background: rgba(14, 12, 11, 0.85);
    color: var(--text);
    font-size: 12px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* A Ctrl+wheel zoom under 100% keeps the eye lens, which sits in a bottom corner: the label goes up. */
  .zoomtag.top {
    top: 12px;
    bottom: auto;
  }
  /* The photo's settings  /* The photo's settings on the photo's top right (the zoom tag keeps the bottom left). */
  .hud {
    position: absolute;
    top: 12px;
    right: 12px;
    z-index: 3;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 4px;
    pointer-events: none;
  }
  .hud-s {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    padding: 5px 12px;
    border-radius: 999px;
    background: rgba(14, 12, 11, 0.85);
    font-size: 12.5px;
    color: var(--text);
    white-space: nowrap;
  }
  .hud-s i {
    width: 1px;
    height: 12px;
    background: rgba(243, 238, 230, 0.25);
  }
  .hud-a {
    padding: 2px 10px;
    border-radius: 999px;
    background: rgba(14, 12, 11, 0.7);
    font-size: 11.5px;
    color: var(--muted);
    white-space: nowrap;
  }
  .failure {
    margin: 0;
    padding: 8px 20px;
    font-size: 13px;
    color: var(--reject);
    background: rgba(238, 90, 60, 0.08);
    border-bottom: 1px solid var(--line);
  }
  .views {
    align-self: stretch;
    flex: 1 1 0;
    min-width: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    /* The row is the stage's height, never the canvas's own size. */
    grid-template-rows: minmax(0, 1fr);
  }
  .views.compare {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }
  .view {
    position: relative;
    min-width: 0;
    min-height: 0;
    /* The canvas's own pixel size never feeds back into the layout (no ResizeObserver loops). */
    contain: size;
    overflow: hidden;
  }
  .vtag {
    position: absolute;
    left: 12px;
    top: 12px;
    font-size: 12px;
    padding: 5px 10px;
    border-radius: 999px;
    background: rgba(14, 12, 11, 0.85);
    color: var(--text);
  }
  .zoomtag.marking {
    background: var(--accent);
    color: var(--ground);
    font-weight: 600;
  }
  /* What Enter says (refused, or the last burst): a pill at the top of the photo, where the eyes are. */
  .pile-note {
    position: absolute;
    z-index: 3;
    left: 50%;
    top: 12px;
    transform: translateX(-50%);
    box-sizing: border-box;
    max-width: calc(100% - 120px);
    margin: 0;
    padding: 6px 14px;
    border-radius: 999px;
    border: 1px solid var(--line-3);
    background: color-mix(in srgb, var(--ground) 92%, transparent);
    color: var(--text);
    font-size: 12.5px;
    font-weight: 600;
    text-align: center;
  }
  .pile-note.error {
    border-color: color-mix(in srgb, var(--reject) 60%, transparent);
    color: var(--reject);
  }

  /* Full screen (F11, a double click on the photo): the stage over the whole window, the photo to
     its edges. */
  :global(html.pickadee-photo-full .row) {
    isolation: auto;
  }
  .full-b {
    position: absolute;
    right: 13px;
    bottom: 12px;
    z-index: 3;
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    padding: 0;
    border-radius: 9px;
    border: 1px solid rgba(243, 238, 230, 0.16);
    background: rgba(14, 12, 11, 0.72);
    color: var(--text);
    cursor: pointer;
  }
  .full-b:hover {
    background: #241f1b;
  }
  .full-b:disabled {
    opacity: 0.4;
    cursor: default;
  }
  /* The eye and the animal (B) and Mark the eye (E), stacked over it; pressed while on. */
  .boxes-b {
    bottom: 52px;
  }
  .mark-b {
    bottom: 92px;
  }
  .full-b[aria-pressed="true"] {
    border-color: color-mix(in srgb, var(--accent) 60%, transparent);
    background: #241f1b;
    color: var(--accent);
  }
  /* A short photo area: the arrows move up, clear of the corner's buttons (166 px, and 8 over them). */
  .stage.short .nav {
    top: calc((100% - 174px) / 2);
  }
  /* Beside the navigator (the photo's shape: 120 to 180 px, an eighth of the view), not under it. */
  .zoomtag.beside {
    max-width: calc(100% - 36px - clamp(120px, 12.5%, 180px));
  }
  /* Over the title bar (its search too), the sidebar and the screen; the photo menu and Export's
     question go over it (PhotoMenu, ExportAsk). */
  .stage.full {
    position: fixed;
    inset: 0;
    z-index: 100000;
    background: #000;
  }
  /* Over the whole screen, the arrows and the buttons stay back until the pointer comes. */
  .stage.full .nav,
  .stage.full .full-b {
    z-index: 4;
  }
  .stage.full .nav,
  .stage.full .full-b:not([aria-pressed="true"]) {
    opacity: 0.55;
    transition: opacity 0.15s ease;
  }
  .stage.full .nav:hover,
  .stage.full .nav:focus-visible,
  .stage.full .full-b:not([aria-pressed="true"]):hover,
  .stage.full .full-b:focus-visible {
    opacity: 1;
  }
  .fulltag {
    position: absolute;
    left: 12px;
    top: 12px;
    z-index: 4;
    display: inline-flex;
    align-items: center;
    gap: 10px;
    padding: 5px 12px;
    border-radius: 999px;
    background: rgba(14, 12, 11, 0.85);
    font-size: 12.5px;
    color: var(--muted);
    white-space: nowrap;
    pointer-events: none;
  }
  /* A free zoom's label goes to the top left too (the lens has the foot): under the photo's name. */
  .stage.full .zoomtag.top {
    top: 46px;
  }
  .fulltag b {
    font-weight: 500;
    color: var(--text);
  }
  /* The burst on the photo's foot (CullPhotoOnly.dc.html, `.hud-burst`): its frames as shot, each
     84 × 56 with its pile as a bar under it and its eye against the burst's sharpest; the one on
     screen ringed; then its verdict. A long burst scrolls inside the strip, which leaves 250 px
     each side for the zoom tag and the corner button; the lens goes above it (RawView's `clear`). */
  .hud-burst {
    position: absolute;
    left: 50%;
    bottom: 12px;
    transform: translateX(-50%);
    z-index: 4;
    box-sizing: border-box;
    max-width: calc(100% - 500px);
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 8px 10px 8px 8px;
    border-radius: 14px;
    background: rgba(14, 12, 11, 0.88);
    border: 1px solid rgba(243, 238, 230, 0.08);
  }
  .hframes {
    display: flex;
    gap: 6px;
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: none;
  }
  .hframe {
    position: relative;
    flex: none;
    box-sizing: border-box;
    display: block;
    width: 84px;
    height: 56px;
    padding: 0;
    border: 2px solid transparent;
    border-radius: 7px;
    background: var(--card);
    overflow: hidden;
    cursor: pointer;
  }
  .hframe.cur {
    border-color: var(--accent);
  }
  .hframe img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .hframe.rej:not(.cur) img {
    filter: saturate(0.45) brightness(0.78);
  }
  .hpile {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 4px;
    background: var(--line-3);
  }
  .hpile.keep {
    background: var(--keep);
  }
  .hpile.reject {
    background: var(--reject);
  }
  .hshare {
    position: absolute;
    right: 3px;
    top: 3px;
    font-size: 11px;
    font-weight: 600;
    line-height: 15px;
    padding: 0 4px;
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.75);
    color: var(--text);
  }
  .hsep {
    flex: none;
    width: 1px;
    align-self: stretch;
    background: rgba(243, 238, 230, 0.12);
  }
  .hverdict {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 112px;
  }
  .hv-top {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }
  .hv-top b {
    font-weight: 600;
    font-size: 18px;
    line-height: 1.15;
    color: var(--muted);
  }
  .hv-top b.keep {
    color: var(--keep);
  }
  .hv-top b.reject {
    color: var(--reject);
  }
  .hv-stars {
    font-size: 13px;
    color: var(--text);
    letter-spacing: -0.04em;
  }
  .hv-sub {
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
  }
</style>
