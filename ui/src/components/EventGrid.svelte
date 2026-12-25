<script lang="ts">
  // Cull's grid view (the canvas's "Cull: the grid"): the whole event in one view, bursts
  // as stacks (lib/grid.ts). Suggested shows the engine's pick of each burst left to decide, to keep
  // or reject fast (K and X, or the footer); Kept every kept photo, the first keeper of a burst
  // carrying the stack's badge, which opens the burst's other frames after it on one plate, with
  // where the keepers stand under it; All the whole event, kept and rejected; Rejected every reject.
  // A click selects a tile (Ctrl+click adds, Shift+click a range), a double-click or Enter opens it
  // in the photo view. A right-click opens the photo menu (PhotoMenu.svelte) on the tile, or on the
  // selection when the tile is part of it. The footer's Export to opens the list of programs for
  // the selected tiles, else for the keepers shown; the two programs exported to most are quick
  // actions beside it (Pickadee names no program itself). Exporting keeps the photos, whatever
  // their verdict. Under Rejected the footer moves the rejects to _Rejects, or puts the selected
  // ones back.
  import * as api from "../lib/api";
  import { exporter } from "../lib/export.svelte";
  import { footerLabel, quickTitle, shownKeepers } from "../lib/export";
  import { REASONS, thumbUrl, type PhotoAssessment, type PhotoSummary } from "../lib/api";
  import {
    GRID_GROUPS,
    gridTiles,
    rejectBytes,
    sceneSections,
    progressOf,
    singleTiles,
    tagsOf,
    type GridFilter,
    type GridTile,
    type Handoff,
    type SceneSection,
  } from "../lib/grid";
  import type { Params } from "../lib/commands";
  import { rangeIds } from "../lib/cull";
  import { cantRead, size } from "../lib/format";
  import { GRID_SIZES, type GridSize } from "../lib/layout";
  import { layout, saveLayout } from "../lib/layout.svelte";
  import { thumbFailed, unreadable } from "../lib/unreadable.svelte";
  import TileRows from "./TileRows.svelte";
  import { threatOf } from "../lib/threatened";
  import { threatened } from "../lib/threatened.svelte";
  import ThreatMark from "./ThreatMark.svelte";

  interface Props {
    event: number;
    groups: PhotoSummary[][];
    assess: Map<number, PhotoAssessment>;
    handoff: Handoff;
    /** The photo the photo view shows: its tile is scrolled into view when the grid opens. */
    current: number | null;
    /** What it shows: the title bar picks All, Kept or Rejected, the chips here what is under them. */
    filter: GridFilter;
    /** The least rating shown among the kept, 0 for any. */
    minStars: number;
    open: Set<number>;
    selected: number[];
    onopen: (id: number) => void;
    /** Runs one of Cull's commands (commands.ts): what the buttons do. */
    oncommand: (id: string, params?: Params) => void;
    /** Photos the grid changed (put back from Rejected). */
    onchanged: (list: PhotoSummary[]) => void;
    /** The rejects moved to _Rejects: the event's photos are read again. */
    onmoved: () => void;
    /** Undecided's Keep and Reject (K, X): the photos take that verdict, as one undoable action each. */
    ondecide: (ids: number[], verdict: "keep" | "reject") => Promise<void>;
    /** The event's scenes (null until read, empty until the engine has embedded photos), and each photo's. */
    scenes: api.Scene[] | null;
    sceneOf: ReadonlyMap<number, string>;
    /** Move to: the bursts of `photos` go to `target`'s scene, or out on their own (null); says where. */
    onmovescene: (photos: number[], target: api.Scene | null) => Promise<string>;
  }
  let {
    event,
    groups,
    assess,
    handoff,
    current,
    filter = $bindable(),
    minStars,
    open = $bindable(),
    selected = $bindable(),
    onopen,
    oncommand,
    onchanged,
    onmoved,
    ondecide,
    scenes,
    sceneOf,
    onmovescene,
  }: Props = $props();

  const REASON_KEYS = REASONS.map(([k]) => k);
  const reasonName = (r: string | undefined) => (r ? (REASONS.find(([k]) => k === r)?.[1] ?? r) : "No reason given");
  const byId = $derived(new Map(groups.flat().map((p) => [p.id, p])));
  const pickOf = (b: number) => groups[b]?.find((p) => assess.get(p.id)?.assessment?.pick)?.id ?? null;
  const tiles = $derived(
    layout.gridGroup === "singles" ? singleTiles(groups, filter, handoff, pickOf, REASON_KEYS, minStars) : gridTiles(groups, filter, open, handoff, pickOf, REASON_KEYS, minStars),
  );
  /** What would come back without the rejects; it follows each decision. */
  const rejected = $derived(rejectBytes(groups));

  // ----- Group by Scenes: the tiles by scene, each two rows deep until Show all ---------------------
  const CAP = 12;
  const grouped = $derived(layout.gridGroup === "scenes" && !!scenes?.length);
  const sections = $derived(grouped ? sceneSections(tiles, scenes!, sceneOf) : []);
  let folded = $state(new Set<string>());
  let whole = $state(new Set<string>());
  /** With `key`, or without it; the other way when nobody says. */
  const put = <T,>(set: Set<T>, key: T, on = !set.has(key)) => {
    const next = new Set(set);
    if (on) next.add(key);
    else next.delete(key);
    return next;
  };
  const keyOf = (s: SceneSection<GridTile>) => s.scene?.key ?? "none";
  const visibleOf = (s: SceneSection<GridTile>) => {
    const key = keyOf(s);
    return folded.has(key) ? [] : whole.has(key) ? s.tiles : s.tiles.slice(0, CAP);
  };
  /** "35 bursts · 11:45–14:11 · 1 moved here". */
  const sceneMeta = (s: api.Scene) =>
    [`${s.bursts.length} ${s.bursts.length === 1 ? "burst" : "bursts"}`, s.from === s.to ? s.from : `${s.from}–${s.to}`, s.movedIn ? `${s.movedIn} moved here` : ""]
      .filter(Boolean)
      .join(" · ");
  /** The tiles on screen, in order, for Shift+click. */
  const shown = $derived(grouped ? sections.flatMap(visibleOf).map((t) => t.id) : tiles.map((t) => t.id));

  // ----- Move to: the selected bursts to another scene, or out on their own ------------------------
  let menu = $state(false);
  /** Every scene but the one all the selected are in already. */
  const targets = $derived.by(() => {
    const here = selected.length && selected.every((id) => sceneOf.get(id) === sceneOf.get(selected[0])) ? sceneOf.get(selected[0]) : undefined;
    return (scenes ?? []).filter((s) => s.key !== here);
  });
  /** The last tile clicked, for Shift+click. */
  let anchor: number | null = null;
  let busy = $state(false);
  let status = $state<{ text: string; error: boolean } | null>(null);
  /** The footer's line: the grid's own, else the one the last export left. */
  const said = $derived(status ?? exporter.note);
  let gridEl = $state<HTMLElement | undefined>();
  /** The scroller's scrollTop and height: the tiles are built around them (TileRows). */
  let scroll = $state(0);
  let viewH = $state(0);
  /** The tile with keyboard focus: its row stays built, with the selected one's, wherever the grid scrolls. */
  let focused = $state<number | null>(null);
  const keep = $derived([...(focused !== null ? [focused] : []), ...(selected.length ? [selected[0]] : [])]);
  const tileOf = (el: EventTarget | null) => {
    const id = el instanceof Element ? el.closest<HTMLElement>(".gtile")?.dataset.id : undefined;
    return id === undefined ? null : Number(id);
  };
  // Focus leaving for somewhere else lets the row go; leaving for nowhere (the window lost focus)
  // doesn't, so the tile is still there when it comes back.
  const focusOut = (e: FocusEvent) => {
    if (e.relatedTarget !== null && tileOf(e.relatedTarget) === null) focused = null;
  };

  /** The chips', and the title bar's All, Kept and Rejected. */
  export function pickFilter(f: GridFilter) {
    menu = false;
    filter = f;
    selected = [];
    anchor = null;
    status = null;
  }

  function click(id: number, e: MouseEvent) {
    if (e.shiftKey && anchor !== null) selected = [...new Set([...selected, ...rangeIds(shown, anchor, id)])];
    else if (e.ctrlKey || e.metaKey) selected = selected.includes(id) ? selected.filter((x) => x !== id) : [...selected, id];
    else selected = selected.length === 1 && selected[0] === id ? [] : [id];
    anchor = id;
  }

  // What Cull's commands do here (commands.ts, GridHost): Esc closes the menu, then clears the
  // selection; under Undecided, K keeps and X rejects the selection.
  export const deciding = () => filter === "sug";
  export const canBack = () => menu || selected.length > 0;
  export function back() {
    if (menu) menu = false;
    else selected = [];
  }
  export const decide = (to: "keep" | "reject") => void decideSel(to);
  export const openStack = (burst: number, on?: boolean) => void (open = put(open, burst, on));
  export const sceneKeys = () => sections.map(keyOf);
  export const foldScene = (key: string, on?: boolean) => void (folded = put(folded, key, on));
  export const wholeScene = (key: string, on?: boolean) => void (whole = put(whole, key, on));
  export function moveToScene(key: string | null) {
    const target = key === null ? null : scenes?.find((s) => s.key === key);
    return target === undefined ? Promise.resolve("Those photos are in no scene: leave the scene out to give them one.") : moveTo(target);
  }
  export const rejectsSelected = () => selRejects.length;
  export const rejectsLeft = () => inFolder;
  /** What the footer's export acts on: the selected photos, else the keepers shown. */
  export const toExport = () => sending;

  // ----- The footer ------------------------------------------------------------------------------
  const picked = $derived(selected.flatMap((id) => byId.get(id) ?? []));
  const selRejects = $derived(picked.filter((p) => p.verdict === "reject").map((p) => p.id));
  /** The selected photos an export can send: all but those moved to _Rejects already. */
  const sendable = $derived(picked.filter((p) => p.location === "event").map((p) => p.id));
  const any = $derived(selected.length > 0);
  const sending = $derived(any ? sendable : shownKeepers(groups.flat(), filter, (id) => progressOf(id, handoff), minStars));
  /** How many of them have a denoised version (the quick actions' tooltips say what goes). */
  const exportDenoised = $derived(sending.filter((id) => handoff.dng.has(id)).length);
  let exportBtn = $state<HTMLButtonElement | undefined>();
  const listOpen = $derived(exporter.open?.kind === "list");

  /** The footer's Export to: the list of programs over the button; a second click closes it. */
  function toggleList() {
    if (listOpen) exporter.close();
    else if (exportBtn) exporter.show("list", { at: "box", box: exportBtn.getBoundingClientRect(), below: false }, sending);
  }

  /** A right-click: the menu on this tile (selected now), or on the selection it is part of. */
  function context(e: MouseEvent, id: number) {
    e.preventDefault();
    if (!selected.includes(id)) {
      selected = [id];
      anchor = id;
    }
    const ids = selected.filter((x) => byId.get(x)?.location === "event");
    exporter.show("menu", { at: "point", x: e.clientX, y: e.clientY }, ids, [...selected]);
  }

  /** Null once done, else why not (it shows in the footer too). */
  async function run(job: () => Promise<string | void>): Promise<string | null> {
    if (busy) return "The grid is still at the last change.";
    busy = true;
    status = null;
    try {
      const text = await job();
      if (text) status = { text, error: false };
      return null;
    } catch (e) {
      status = { text: String(e), error: true };
      return status.text;
    } finally {
      busy = false;
    }
  }

  const moveTo = (target: api.Scene | null) =>
    run(async () => {
      const ids = selected;
      menu = false;
      selected = [];
      anchor = null;
      return onmovescene(ids, target);
    });

  /** Undecided's Keep and Reject: the selection takes the verdict and leaves the filter. */
  const decideSel = (verdict: "keep" | "reject") =>
    run(async () => {
      const ids = selected;
      selected = [];
      anchor = null;
      await ondecide(ids, verdict);
    });

  /** Rejects still in the event folder: what Move takes to _Rejects. */
  const inFolder = $derived(groups.flat().filter((p) => p.verdict === "reject" && p.location === "event").length);

  // Back as kept, or put back to decide again: one undoable action while they're all in the event
  // folder; one by one (each out of _Rejects) once some were moved. A refused one may be back all
  // the same (its sidecar or JPG stayed behind): the photos are read again and the refusal shown.
  export const putBack = (verdict: "keep" | "undecided") =>
    run(async () => {
      const moved = selRejects.some((id) => byId.get(id)?.location !== "event");
      if (!moved) {
        onchanged(await api.restoreGroup(selRejects, verdict));
        selected = [];
        return;
      }
      const results = await Promise.allSettled(selRejects.map((id) => api.restore(id, verdict)));
      selected = [];
      const refused = results.flatMap((r) => (r.status === "rejected" ? [String(r.reason)] : []));
      if (refused.length) {
        onmoved();
        throw refused.join("; ");
      }
      onchanged(results.flatMap((r) => (r.status === "fulfilled" ? [r.value] : [])));
    });

  export const moveRejects = () =>
    run(async () => {
      const r = await api.confirmRejects(event);
      onmoved();
      return r.failed.length ? `${r.moved} moved; ${r.failed.length} not moved: ${r.failed.join("; ")}` : `${r.moved} moved to _Rejects.`;
    });

  const SIZES: [GridSize, string, number][] = [
    ["s", "Small tiles", 9],
    ["m", "Medium tiles", 12],
    ["l", "Large tiles", 15],
  ];
</script>

{#snippet tile(t: GridTile)}
      {@const p = byId.get(t.id)}
      {#if p}
        {@const on = selected.includes(p.id)}
        {@const tags = tagsOf(p.id, p.verdict, handoff)}
        {@const rejected = p.verdict === "reject"}
        {@const threat = threatOf(threatened.names, ...(t.badge && !t.open ? (groups[t.burst] ?? [p]) : [p]))}
        <div class="gtile" class:plate={t.open} data-id={p.id}>
          <button
            class="gt"
            class:on
            class:dim={rejected && t.role === "member"}
            type="button"
            role="option"
            aria-selected={on}
            title={p.name}
            onclick={(e) => click(p.id, e)}
            ondblclick={() => onopen(p.id)}
            oncontextmenu={(e) => context(e, p.id)}
          >
            {#if p.id in unreadable}
              <span class="gt-bad" title={unreadable[p.id]}>{cantRead(unreadable[p.id])}</span>
            {:else}
              <img src={thumbUrl(p.id)} alt="" loading="lazy" onerror={() => thumbFailed(p.id)} />
            {/if}
            {#if on}
              <span class="gt-tick" aria-hidden="true"
                ><svg width="12" height="12" viewBox="0 0 24 24" fill="none"
                  ><path d="M5 12.5l4.5 4.5L19 7.5" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"></path></svg
                ></span
              >
            {/if}
            <span class="gt-foot">
              {#if threat}<ThreatMark status={threat} />{/if}
              {#if filter === "all" && t.role === "cover" && t.kept > 0}
                <span class="gt-keep"><i></i>{t.kept > 1 ? `${t.kept} kept` : "Keeper"}</span>
              {:else if filter === "all" && t.role === "member" && p.verdict === "keep"}
                <span class="gt-keep"><i></i>Keeper</span>
              {:else if rejected && (t.role === "reject" || t.role === "member" || (t.role === "cover" && filter === "all" && groups[t.burst]?.every((x) => x.verdict === "reject")))}
                <span class="gt-rej"
                  ><svg width="10" height="10" viewBox="0 0 24 24" fill="none" aria-hidden="true"
                    ><path d="M6 6l12 12M18 6 6 18" stroke="currentColor" stroke-width="2.6" stroke-linecap="round"></path></svg
                  >{reasonName(p.reasons[0])}</span
                >
              {/if}
              {#if tags.length}
                <span class="gt-tags">
                  {#each tags as g (g.text)}
                    <span class="tag" class:lr={g.text === "Edited"} title={g.title}
                      ><svg width="9" height="9" viewBox="0 0 24 24" fill="none" aria-hidden="true"
                        ><path d="M5 12.5l4.5 4.5L19 7.5" stroke="currentColor" stroke-width="3.4" stroke-linecap="round" stroke-linejoin="round"></path></svg
                      >{g.text}</span
                    >
                  {/each}
                </span>
              {/if}
            </span>
          </button>
          {#if t.badge}
            <button
              class="gt-stack"
              class:open={t.open}
              type="button"
              aria-expanded={t.open}
              title={t.open ? "Close the stack" : `${t.badge} frames in this burst${t.kept > 1 ? `, ${t.kept} kept` : ""}: open the stack`}
              onclick={() => oncommand("burst.open", { burst: t.burst + 1 })}
              ><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" aria-hidden="true"
                ><rect x="3" y="8" width="13" height="13" rx="2"></rect><path d="M7 4.5h11a2 2 0 0 1 2 2V17"></path></svg
              >{t.open ? `× ${t.badge}` : t.badge}</button
            >
          {/if}
        </div>
      {/if}
{/snippet}

<!-- The footer's export: Export N to opens the list of programs; with `quick`, the two exported to
     most are one click each beside it, the one used most as the main button. -->
{#snippet exportTo(quick: boolean)}
  {@const fast = quick ? exporter.quick : []}
  {@const off = busy || exporter.busy || sending.length === 0}
  <button
    class="btn gexp"
    class:btn-ghost={fast.length > 0 || !quick}
    class:btn-primary={fast.length === 0 && quick}
    type="button"
    data-export-toggle
    aria-haspopup="menu"
    aria-expanded={listOpen}
    disabled={off}
    bind:this={exportBtn}
    onclick={toggleList}
    ><svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
      ><path d="M13 4h7v7"></path><path d="M20 4l-9 9"></path><path d="M18 14.5V18a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h3.5"></path></svg
    >{footerLabel(sending.length)}<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
      ><path d="M6 15l6-6 6 6"></path></svg
    ></button
  >
  {#each [...fast].reverse() as p, i (p.id)}
    <button
      class="btn"
      class:btn-ghost={i < fast.length - 1}
      class:btn-primary={i === fast.length - 1}
      type="button"
      title={quickTitle(p, sending.length, exportDenoised)}
      disabled={off}
      onclick={() => oncommand("export.to", { program: p.id })}><span class="gq">{p.name}</span></button
    >
  {/each}
{/snippet}

<div class="grid-view">
  <div
    class="gscroll"
    bind:this={gridEl}
    bind:clientHeight={viewH}
    onscroll={() => (scroll = gridEl?.scrollTop ?? 0)}
    onfocusin={(e) => (focused = tileOf(e.target))}
    onfocusout={focusOut}
  >
    {#if tiles.length === 0}
      <p class="gempty">
        {filter === "sug"
          ? "Every burst is decided."
          : filter === "kept"
            ? "No keepers yet."
            : filter === "rejects"
              ? "No rejects in this event folder."
              : filter === "all"
                ? "No photos."
                : "No keepers here."}
      </p>
    {:else if grouped}
      {#each sections as s (s.scene?.key ?? "none")}
        {@const key = s.scene?.key ?? "none"}
        {@const shut = folded.has(key)}
        <section class="gscene" aria-label={s.scene?.label ?? "Not in a scene yet"}>
          <div class="gscene-h">
            <button class="gscene-fold" type="button" aria-expanded={!shut} aria-label="{shut ? 'Open' : 'Fold'} {s.scene?.label ?? 'these photos'}" onclick={() => oncommand("scene.fold", { scene: key })}
              ><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
                ><path d="M9 6l6 6-6 6"></path></svg
              ></button
            >
            <h3>{s.scene?.label ?? "Not in a scene yet"}</h3>
            {#if s.scene}<span class="gscene-m">{sceneMeta(s.scene)}</span>{/if}
            {#if !shut && s.tiles.length > CAP}
              <button class="gscene-more" type="button" onclick={() => oncommand("scene.showAll", { scene: key })}>{whole.has(key) ? "Show less" : `Show all ${s.tiles.length}`}</button>
            {/if}
          </div>
          {#if !shut}
            <TileRows
              tiles={visibleOf(s)}
              scroller={gridEl}
              {scroll}
              view={viewH}
              min={GRID_SIZES[layout.gridSize]}
              label={s.scene?.label ?? "Photos"}
              aim={current}
              {keep}
              {tile}
            />
          {/if}
        </section>
      {/each}
    {:else}
      {#if layout.gridGroup === "scenes" && scenes && scenes.length === 0}
        <p class="gnote">Scenes show once the engine has looked at this event's photos.</p>
      {/if}
      <TileRows {tiles} scroller={gridEl} {scroll} view={viewH} min={GRID_SIZES[layout.gridSize]} label="Photos" aim={current} {keep} {tile} />
    {/if}
  </div>

  <footer class="gfoot">
    <!-- What the grid shows is picked in the column (ViewColumn); how it is laid out, here. -->
    <div class="gtools">
      {#if filter === "rejects" && rejected > 0}<span class="gsaved" title="What moving them out would give back">{size(rejected)}</span>{/if}
      <div class="ggroup" role="group" aria-label="Group by">
        <span class="ggroup-l">Group by</span>
        <div class="gsize">
          {#each GRID_GROUPS as [g, label] (g)}
            <button
              class="ggroup-b"
              class:on={layout.gridGroup === g}
              type="button"
              aria-pressed={layout.gridGroup === g}
              onclick={() => oncommand("grid.group", { by: g })}>{label}</button
            >
          {/each}
        </div>
      </div>
      <div class="gsize" role="group" aria-label="Tile size">
        {#each SIZES as [s, title, n] (s)}
          <button
            type="button"
            class:on={layout.gridSize === s}
            aria-pressed={layout.gridSize === s}
            {title}
            aria-label={title}
            onclick={() => oncommand("grid.tiles", { size: s })}
            ><svg width={n} height={n} viewBox="0 0 10 10" aria-hidden="true"
              ><rect x="0.5" y="0.5" width="9" height="9" rx="2" fill="none" stroke="currentColor" stroke-width="1.4"></rect></svg
            ></button
          >
        {/each}
      </div>
    </div>
    <div class="gf-t" role="status">
      {#if any}<span>{selected.length} selected</span>{/if}
      {#if said}<span class="gf-hint" class:error={said.error}>{said.text}</span>{/if}
    </div>
    {#if any}<button class="btn btn-quiet" type="button" onclick={() => oncommand("photo.select", { photos: [] })}>Clear</button>{/if}
    {#if any && grouped}
      <div class="gmove">
        <button class="btn btn-ghost" type="button" aria-haspopup="menu" aria-expanded={menu} disabled={busy} onclick={() => (menu = !menu)}
          >Move to…<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
            ><path d="M6 15l6-6 6 6"></path></svg
          ></button
        >
        {#if menu}
          <div class="gmenu" role="menu" aria-label="Move to scene">
            <button class="gmenu-i" type="button" role="menuitem" onclick={() => oncommand("scene.move")}
              ><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"></path></svg
              >New scene</button
            >
            <div class="gmenu-sep"></div>
            {#each targets as s (s.key)}
              <button class="gmenu-i" type="button" role="menuitem" onclick={() => oncommand("scene.move", { scene: s.key })}
                ><span class="gmenu-l">{s.label}</span><span class="gmenu-n">{s.from} · {s.bursts.length}</span></button
              >
            {/each}
          </div>
        {/if}
      </div>
    {/if}
    {#if filter === "rejects"}
      {#if any}
        <button class="btn btn-ghost" type="button" disabled={busy || selRejects.length === 0} onclick={() => oncommand("rejects.putBack", { to: "keep" })}>Keep</button>
        <button class="btn btn-ghost" type="button" disabled={busy || selRejects.length === 0} onclick={() => oncommand("rejects.putBack", { to: "undecided" })}>Put back</button>
      {:else}
        <button class="btn btn-primary" type="button" disabled={busy || inFolder === 0} onclick={() => oncommand("rejects.move")}>Move {inFolder} to _Rejects</button>
      {/if}
    {:else if filter === "sug"}
      {#if any}{@render exportTo(false)}{/if}
      <button class="btn btn-ghost" type="button" disabled={busy || !any} onclick={() => oncommand("photo.reject")}>{any ? `Reject ${selected.length}` : "Reject"}</button>
      <button class="btn btn-primary" type="button" disabled={busy || !any} onclick={() => oncommand("photo.keep")}>{any ? `Keep ${selected.length}` : "Keep"}</button>
    {:else}
      {@render exportTo(true)}
    {/if}
  </footer>
</div>

<style>
  .grid-view {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 12px 16px 0;
  }
  .gtools {
    flex: 0 0 auto;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .gsaved {
    font: 12px var(--mono);
    color: var(--reject);
  }
  .ggroup {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .ggroup-l {
    font-size: 12px;
    color: var(--faint);
  }
  /* A narrow window: the group's word goes before Export's buttons wrap (its name stays on the group). */
  @container event (max-width: 1100px) {
    .ggroup-l {
      display: none;
    }
  }
  .gsize .ggroup-b {
    width: auto;
    padding: 0 10px;
    font-size: 12.5px;
    font-weight: 500;
    white-space: nowrap;
  }
  .gnote {
    margin: 0 0 10px;
    font-size: 12.5px;
    color: var(--faint);
  }
  .gscene + .gscene {
    margin-top: 22px;
  }
  .gscene-h {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 0 8px;
  }
  .gscene-h h3 {
    margin: 0;
    font: 600 15px/1.2 var(--display);
    color: var(--text);
  }
  .gscene-m {
    font: 11.5px var(--mono);
    color: var(--faint);
  }
  .gscene-fold {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .gscene-fold svg {
    transition: transform 0.15s ease;
  }
  .gscene-fold[aria-expanded="true"] svg {
    transform: rotate(90deg);
  }
  .gscene-more {
    margin-left: auto;
    min-height: 26px;
    padding: 0 10px;
    border: 1px solid var(--line-3);
    border-radius: 7px;
    background: transparent;
    color: var(--muted);
    font-size: 12px;
    white-space: nowrap;
    cursor: pointer;
  }
  .gmove {
    position: relative;
  }
  .gmove .btn {
    gap: 8px;
  }
  .gmenu {
    position: absolute;
    right: 0;
    bottom: calc(100% + 8px);
    z-index: 20;
    width: 300px;
    max-height: 420px;
    overflow-y: auto;
    box-sizing: border-box;
    padding: 6px;
    border-radius: 12px;
    background: var(--card);
    border: 1px solid var(--line-3);
    box-shadow: 0 16px 40px rgba(0, 0, 0, 0.5);
  }
  .gmenu-i {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
    min-height: 34px;
    padding: 0 10px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text);
    font-size: 13px;
    text-align: left;
    cursor: pointer;
  }
  .gmenu-i:first-child {
    justify-content: flex-start;
  }
  .gmenu-i:hover {
    background: var(--hover);
  }
  .gmenu-l {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .gmenu-n {
    font: 11px var(--mono);
    color: var(--faint);
    white-space: nowrap;
  }
  .gmenu-sep {
    height: 1px;
    margin: 4px 6px;
    background: var(--line-2);
  }
  .gsize {
    display: inline-flex;
    gap: 2px;
    padding: 3px;
    border-radius: 9px;
    background: var(--card);
    border: 1px solid var(--line-2);
  }
  .gsize button {
    display: grid;
    place-items: center;
    width: 30px;
    height: 26px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--faint);
    cursor: pointer;
  }
  .gsize button.on {
    background: var(--line-2);
    color: var(--text);
  }
  .gscroll {
    flex: 1 1 0;
    min-height: 0;
    overflow-y: auto;
    padding: 4px 4px 14px;
    margin: 0 -4px;
    scrollbar-width: thin;
    scrollbar-color: #362f29 transparent;
  }
  .gempty {
    margin: 40px 0;
    text-align: center;
    color: var(--faint);
  }
  .gtile {
    position: relative;
    border-radius: 7px;
  }
  /* An open stack: its tiles on one plate, a band that joins them across the gaps. */
  .gtile.plate {
    box-shadow: 0 0 0 4px #362f29;
  }
  .gt {
    position: relative;
    display: block;
    width: 100%;
    padding: 0;
    border: 0;
    border-radius: 7px;
    background: #070605;
    overflow: hidden;
    cursor: pointer;
  }
  .gt.on {
    box-shadow: 0 0 0 2px var(--accent);
  }
  .gt img,
  .gt-bad {
    display: block;
    width: 100%;
    aspect-ratio: 3 / 2;
    object-fit: cover;
  }
  .gt.dim img {
    opacity: 0.42;
    filter: grayscale(0.7);
  }
  .gt-bad {
    display: grid;
    place-items: center;
    font-size: 11px;
    color: var(--faint);
    background: var(--card);
  }
  .gt-tick {
    position: absolute;
    top: 6px;
    right: 6px;
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: 6px;
    background: var(--accent);
    color: var(--ground);
  }
  .gt-foot {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 18px;
    padding: 16px 6px 5px;
    background: linear-gradient(to top, rgba(7, 6, 5, 0.86), rgba(7, 6, 5, 0));
    pointer-events: none;
  }
  .gt-keep {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11px;
    font-weight: 500;
    color: var(--text);
  }
  .gt-keep i {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--keep);
    box-shadow: color-mix(in srgb, var(--keep) 24%, transparent) 0 0 0 2px;
  }
  .gt-rej {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11px;
    color: #f49480;
  }
  .gt-tags {
    margin-left: auto;
    display: inline-flex;
    gap: 4px;
  }
  .tag {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    height: 18px;
    box-sizing: border-box;
    padding: 0 6px;
    border-radius: 999px;
    border: 1px solid var(--text);
    background: var(--text);
    color: var(--ground);
    font-size: 10.5px;
    font-weight: 600;
  }
  .tag.lr {
    border-color: var(--info);
    background: var(--info);
    color: #0e0c0b;
  }
  .gt-stack {
    position: absolute;
    top: 6px;
    left: 6px;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 22px;
    box-sizing: border-box;
    padding: 0 8px;
    border-radius: 7px;
    border: 1px solid rgba(243, 238, 230, 0.3);
    background: rgba(14, 12, 11, 0.72);
    color: var(--text);
    font: 600 11px/1 var(--mono);
    cursor: pointer;
  }
  .gt-stack.open {
    border-color: var(--accent);
    background: var(--accent);
    color: var(--ground);
  }
  .gfoot {
    flex: 0 0 auto;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    /* Buttons that don't fit one row (a narrow window, long program names) wrap to the right. */
    justify-content: flex-end;
    gap: 10px 12px;
    margin: 0 -16px;
    padding: 12px 16px;
    background: var(--panel);
    border-top: 1px solid var(--line);
  }
  .gf-t {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 13px;
  }
  .gf-hint {
    font-size: 12px;
    color: var(--faint);
  }
  .gf-hint.error {
    color: var(--reject);
  }
  .btn-quiet {
    background: transparent;
    color: var(--muted);
  }
  .gexp {
    gap: 8px;
  }
  /* A quick action is a program's name: a long one is cut, its tooltip has it whole. */
  .gq {
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* Beside the sidebar's icons and the column, the smallest window's row still fits on one line. */
  @media (max-width: 1100px) {
    .gfoot .btn {
      padding: 0 13px;
    }
  }
  .gfoot .btn:disabled {
    opacity: 0.45;
    cursor: default;
  }
</style>
