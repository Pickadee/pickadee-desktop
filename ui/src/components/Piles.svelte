<script lang="ts">
  // The frames of the open burst (or single) under the photo, in one row across the window
  // (the boards CullIcons and CullIconsSmall): the tick's, then the cross's by reason ("Not picked"
  // first, those rejected out of the engine's Keep pile last), then those still being measured. The
  // marks are the title bar's. Each group is in file name order, so a burst's frames sit as they
  // were shot. An undecided frame sits in the engine's pile, a decided one in its own (with a hand
  // mark when that is the other pile). The cross selects every reject; with several reasons, a tick
  // over each (shown on hover, or while some are selected) selects its own.
  // Every frame carries its eye at 1:1 (`/eye/<id>`, 320 px drawn at 320 / devicePixelRatio CSS px,
  // so one JPEG pixel is one screen pixel), in the corner away from the animal. The crops load only
  // for frames near the row's view: the app decodes a whole camera JPEG for each crop it hasn't
  // cached. V, or the icons at the right, cycle photo + eye, the eye alone and the animal (the life
  // list's portrait). Hovering a frame shows it with its eye at 150 px, 1:1. The row scrolls
  // sideways, with the wheel too; Ctrl+wheel or its top edge resize the frames.
  import { onDestroy, tick } from "svelte";
  import { useDppx } from "../lib/dppx.svelte";
  import { oneToOne as crop } from "../lib/inset";
  import { eyeUrl, portraitUrl, REASONS, thumbUrl, type PhotoAssessment, type PhotoSummary } from "../lib/api";
  import { thumbFailed, unreadable } from "../lib/unreadable.svelte";
  import { cantRead } from "../lib/format";
  import { clamp, LIMITS } from "../lib/layout";
  import { layout, saveLayout } from "../lib/layout.svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import { BY_YOU, eyeAt, failureText, groupOf, groupPile, insetLeft, isMeasuring, pileTile, shownPile, type PileTile, type TileMode } from "../lib/cull";

  interface Props {
    /** A frame's width, px: what the user set, less in a window too short for it. */
    size: number;
    /** The strip's height for it, px. */
    height: number;
    /** The burst, in capture order. */
    photos: PhotoSummary[];
    assess: Map<number, PhotoAssessment>;
    current: number | null;
    selected: Set<number>;
    /** Frames the rail's filter doesn't show: dimmed. */
    hidden: Set<number>;
    mode: TileMode;
    /** More than one frame: the tiles say how each eye compares with the burst's sharpest. */
    inBurst: boolean;
    /** A tile clicked: Cull reads Shift and Ctrl from the event. */
    onpick: (id: number, e: MouseEvent) => void;
    /** A reason's tick, or Select all: Cull selects the ids, or clears them when all are selected. */
    ongroup: (ids: number[]) => void;
    onmode: (m: TileMode) => void;
    /** A tile right-clicked: Cull opens the photo menu on it. */
    onmenu?: (id: number, e: MouseEvent) => void;
    /** The frames' own hide button. */
    onhide: () => void;
    /** The list of every key is open, and the keyboard icon that opens or closes it. */
    keys: boolean;
    onkeys: () => void;
  }
  let { size, height, photos, assess, current, selected, hidden, mode, inBurst, onpick, ongroup, onmode, onmenu, onhide, keys, onkeys }: Props = $props();

  type Tile = PileTile & { photo: PhotoSummary; a: PhotoAssessment | null };

  const MODES: [TileMode, string, IconName][] = [
    ["frame", "Photo + eye", "inset"],
    ["eye", "Eye 1:1", "eye"],
    ["subject", "Subject", "subject"],
  ];
  const LABELS = new Map<string, string>(REASONS.map(([k, l]) => [k, l]));
  const ORDER = REASONS.map(([k]) => k as string);
  const groupLabel = (r: string) =>
    r === BY_YOU ? "Rejected by you" : r === "none" ? "No reason" : (LABELS.get(r) ?? r);

  const tiles = $derived(
    photos.map((p): Tile => {
      const a = assess.get(p.id) ?? null;
      return { ...pileTile(p, a), photo: p, a };
    }),
  );
  // Sharpest eye first in each pile, as Cull's arrows go.
  const piles = $derived(groupPile(tiles, ORDER, (t) => t.photo.original, (t) => t.a?.assessment?.eyeVsBest ?? null));
  /** Keep without the frames still being measured: those wait in their own lane (isMeasuring). */
  const keepTiles = $derived(piles.keep.filter((t) => !isMeasuring(t.verdict, t.a)));
  const waiting = $derived(piles.keep.filter((t) => isMeasuring(t.verdict, t.a)));
  const rejects = $derived(piles.groups.flatMap((g) => g.tiles.map((t) => t.id)));
  const allRejectsSelected = $derived(rejects.length > 0 && rejects.every((id) => selected.has(id)));

  // ----- The frames' size, and the wheel ----------------------------------------------------------

  /** The wheel scrolls the row; with Ctrl it resizes the frames. */
  function wheel(e: WheelEvent) {
    if (e.ctrlKey) {
      e.preventDefault();
      layout.tile = clamp(Math.round(size - Math.sign(e.deltaY) * 12), LIMITS.tile);
      saveLayout();
    } else if (row && !e.shiftKey && Math.abs(e.deltaY) > Math.abs(e.deltaX) && row.scrollWidth > row.clientWidth) {
      e.preventDefault();
      row.scrollLeft += e.deltaY;
      peek = null;
    }
  }
  const tall = $derived(Math.round((size * 2) / 3));
  /** The eye inset's side: 46 px, less on frames too small for it; still 1:1. */
  const side = $derived(Math.round(Math.min(58, Math.max(34, tall * 0.56))));

  // A new burst starts at the row's start; the current frame is then scrolled to.
  let row: HTMLElement | undefined = $state();
  const first = $derived(photos[0]?.id ?? null);
  $effect(() => {
    void first;
    if (row) row.scrollLeft = 0;
    // The last burst's hovered frame is gone, and its peek with it.
    peek = null;
  });

  // ----- 1:1 ---------------------------------------------------------------------------------------

  // The crop's 320 px are 320 device pixels. Positions are rounded to whole device pixels, so the
  // crop is never resampled by half a pixel. A window moved to a screen of another scale redraws.
  const dppx = useDppx();
  /** The 320 px crop at 1:1, centred in a `side` px box (its border included). */
  const oneToOne = (url: string, side: number) => crop(url, side, dppx.value);

  // ----- Crops load near view ---------------------------------------------------------------------

  /** Frames that have come near the row's view: their crops may load (and stay). */
  let near = $state(new Set<number>());
  let observer: IntersectionObserver | null = null;
  /** Watches a frame; its crops load once it is near the view. */
  function nearView(node: HTMLElement) {
    observer ??= new IntersectionObserver(
      (entries) => {
        const seen = entries.filter((x) => x.isIntersecting).map((x) => Number((x.target as HTMLElement).dataset.id));
        if (seen.some((id) => !near.has(id))) near = new Set([...near, ...seen]);
      },
      { root: node.closest(".frames"), rootMargin: "0px 260px" },
    );
    observer.observe(node);
    return { destroy: () => observer?.unobserve(node) };
  }
  onDestroy(() => observer?.disconnect());

  // ----- What a tile says -------------------------------------------------------------------------

  /**
   * The point its eye crop centres on. Measured again with no mark (Engine's eye, an undone first
   * mark), the facts kept are from before, at the old mark: no crop until the new ones come.
   */
  const eyeOf = (t: Tile) => (t.a?.remeasuring && t.photo.eye === null ? null : eyeAt(t.photo, t.a?.facts ?? null));
  /** Why a tile has no eye crop: not measured yet (or again), couldn't be, or no eye seen nor marked. */
  const noEye = (t: Tile) => (!t.a || t.a.status === "waiting" || t.a.remeasuring ? "measuring…" : t.a.status === "failed" ? "not analysed" : "no eye");
  /** Its reasons already say there is no eye (no subject, or the eye hidden): no "no eye" box on the
   * photo; a tile that is only the eye square says the reason instead. */
  const eyeless = (t: Tile) => noEye(t) === "no eye" && (t.reasons.includes("no-subject") || t.reasons.includes("eye-hidden"));
  const noEyeSquare = (t: Tile) => (!eyeless(t) ? noEye(t) : t.reasons.includes("no-subject") ? "no subject" : "eye hidden");
  /** Undecided, and the engine couldn't read it: Enter leaves it undecided. */
  const unmeasured = (t: Tile) => t.verdict === "undecided" && t.a?.status === "failed";
  /** Its eye mark changed: the engine measures it again, and the tile shows its last result meanwhile. */
  const remeasuring = (t: Tile) => t.a?.remeasuring === true;
  const left = (t: Tile) => insetLeft(t.a?.facts?.subjectBox ?? null, t.photo.orientation);
  const share = (t: Tile) => t.a?.assessment?.eyeVsBest ?? null;

  /** The stars a Keep tile shows: the decision's, else the engine's suggestion (dimmer). */
  function stars(t: Tile): { n: number; suggested: boolean } {
    if (t.verdict === "keep") return { n: t.photo.stars, suggested: false };
    if (t.verdict === "reject") return { n: 0, suggested: false };
    return { n: t.a?.assessment?.suggestion.stars ?? 0, suggested: true };
  }

  /** Why a frame is rejected, in a word or two on it. */
  const why = (t: Tile) => {
    const r = groupOf(t) === BY_YOU ? t.reasons[0] : groupOf(t);
    return r === undefined || r === BY_YOU ? "By you" : r === "none" ? "" : (LABELS.get(r) ?? r);
  };

  /** An undecided frame the engine is unsure about (a doubted pick or single, in Keep): what it doubts. */
  function doubt(t: Tile): string | null {
    const s = t.a?.assessment?.suggestion;
    if (t.verdict !== "undecided" || s?.verdict !== "unsure") return null;
    return `The engine is unsure${s.reasons.length ? `: ${s.reasons.map(groupLabel).join(", ").toLowerCase()}` : ""}`;
  }

  /** A Reject tile's group, with the reasons of a frame rejected out of the engine's Keep pile: "Rejected by you · Soft eye". */
  function groupText(t: Tile): string {
    const g = groupOf(t);
    return g === BY_YOU && t.reasons.length ? `${groupLabel(g)} · ${t.reasons.map(groupLabel).join(", ")}` : groupLabel(g);
  }

  function label(t: Tile): string {
    const pile = shownPile(t) === "keep" ? "Keep" : `Reject, ${groupText(t)}`;
    const how = t.verdict === "undecided" ? "suggested" : t.byHand ? "moved by you" : "decided";
    const unsure = doubt(t);
    const notes = [
      unsure ? unsure.charAt(0).toLowerCase() + unsure.slice(1) : "",
      unmeasured(t) ? "not analysed by the engine, decide it with K or X" : "",
      remeasuring(t) ? "being measured again at its new eye" : "",
      hidden.has(t.id) ? "outside the filter" : "",
    ];
    return [`${t.photo.original}`, pile, how, ...notes].filter(Boolean).join(", ");
  }

  // ----- The current tile stays in view -------------------------------------------------------------

  let els: Record<number, HTMLButtonElement> = $state({});
  $effect(() => {
    const el = current === null ? undefined : els[current];
    if (el) tick().then(() => el.scrollIntoView({ block: "nearest", inline: "nearest" }));
  });

  /** A reason's tick shows a dash while only part of its group is selected. */
  function indeterminate(node: HTMLInputElement, on: boolean) {
    node.indeterminate = on;
    return {
      update(v: boolean) {
        node.indeterminate = v;
      },
    };
  }

  // ----- Hover: the frame and its eye at 150 px, 1:1 (loaded on hover) ---------------------------

  const PEEK_W = 480;
  let wrap: HTMLElement | undefined = $state();
  /** The hovered tile, where it was (its pile and group) and where its peek goes. */
  let peek = $state<{ id: number; place: string; left: number; top: number | null; bottom: number | null } | null>(null);
  /** The pile and group a tile shows in: its element is another one when this changes. */
  const placeOf = (t: PileTile) => (shownPile(t) === "keep" ? "keep" : `reject:${groupOf(t)}`);
  /** The hovered tile as it is now (a key may have changed it since). */
  const peekTile = $derived(peek ? (tiles.find((t) => t.id === peek!.id) ?? null) : null);
  // K, X or a reason moved the hovered tile to another pile or group, or it left the burst (Enter,
  // an undo): its element went without a mouseleave, so the peek goes too, and never comes back
  // stale when the tile does.
  $effect(() => {
    if (peek && (!peekTile || placeOf(peekTile) !== peek.place)) peek = null;
  });

  function showPeek(t: Tile, el: HTMLElement) {
    if (!wrap) return;
    const r = el.getBoundingClientRect();
    const w = wrap.getBoundingClientRect();
    const x = Math.max(8, Math.min(window.innerWidth - PEEK_W - 8, r.left + r.width / 2 - PEEK_W / 2));
    // Above the tile when there is room (the piles sit at the bottom), else under it.
    const above = r.top > 300;
    peek = { id: t.id, place: placeOf(t), left: x - w.left, top: above ? null : r.bottom - w.top + 8, bottom: above ? w.bottom - r.top + 8 : null };
  }

  const time = (p: PhotoSummary) => p.captured?.slice(11, 19) ?? "";
  function peekLine(t: Tile): string {
    const parts = [time(t.photo)];
    if (t.verdict === "keep") parts.push(t.photo.stars ? `Kept ${"★".repeat(t.photo.stars)}` : "Kept");
    else if (t.verdict === "reject") parts.push(groupOf(t) === BY_YOU ? groupText(t) : `Rejected · ${groupLabel(groupOf(t))}`);
    else parts.push(shownPile(t) === "keep" ? "Keep pile" : `Reject pile · ${groupLabel(groupOf(t))}`);
    const unsure = doubt(t);
    if (unsure) parts.push(unsure.replace("The engine is u", "u"));
    if (unmeasured(t)) parts.push(`${failureText(t.a?.error).replace(/\.$/, "")}: K or X decides it, Enter leaves it undecided`);
    if (remeasuring(t)) parts.push("re-measuring at its new eye");
    const s = share(t);
    if (s !== null && inBurst) parts.push(`eye at ${Math.round(s * 100)}% of the burst's sharpest`);
    return parts.filter(Boolean).join(" · ");
  }
</script>

{#snippet tile(t: Tile, pile: "keep" | "reject" | "wait")}
  {@const sq = mode !== "frame"}
  {@const show = near.has(t.id)}
  {@const eye = eyeOf(t)}
  {@const l = left(t)}
  {@const s = share(t)}
  {@const st = stars(t)}
  {@const unsure = doubt(t)}
  {@const lost = unmeasured(t)}
  {@const bad = t.id in unreadable}
  <button
    bind:this={els[t.id]}
    use:nearView
    data-id={t.id}
    class="mtile {pile}"
    class:sq
    class:cur={t.id === current}
    class:selected={selected.has(t.id)}
    class:out={hidden.has(t.id)}
    type="button"
    aria-label={label(t)}
    aria-current={t.id === current ? "true" : undefined}
    aria-pressed={selected.has(t.id)}
    onclick={(e) => onpick(t.id, e)}
    oncontextmenu={(e) => {
      peek = null;
      onmenu?.(t.id, e);
    }}
    onmouseenter={(e) => showPeek(t, e.currentTarget)}
    onmouseleave={() => (peek = null)}
  >
    {#if bad}
      <!-- Nothing more to say on it: the stage says what the file is. -->
      <span class="face bad" title={unreadable[t.id]}>{cantRead(unreadable[t.id])}</span>
    {:else if sq && mode === "eye"}
      {#if eye}
        <span class="face" style={show ? oneToOne(eyeUrl(t.id, eye), tall - 4) : ""}></span>
      {:else}
        <span class="face noeye">{noEyeSquare(t)}</span>
      {/if}
    {:else if sq}
      <span class="face subj" style:background-image={show ? `url("${portraitUrl(t.id)}")` : null}></span>
    {:else}
      <img class="face" src={thumbUrl(t.id)} alt="" loading="lazy" onerror={() => thumbFailed(t.id)} />
      {#if lost}
        <span class="lost" title={failureText(t.a?.error)}>not analysed</span>
      {:else if eye}
        <span
          class="inset"
          class:left={l}
          style="width:{side}px;height:{side}px;{show ? oneToOne(eyeUrl(t.id, eye), side) : ''}"
        ></span>
      {:else if !eyeless(t)}
        <span class="inset none" class:left={l} style="width:{side}px;height:{side}px">{remeasuring(t) ? "" : noEye(t)}</span>
      {/if}
    {/if}
    {#if !lost && !bad && mode !== "subject" && s !== null && inBurst}
      <span class="tag share" class:r={!sq && l}><Icon name="eye" size={11} />{Math.round(s * 100)}%</span>
    {/if}
    {#if pile === "keep" && st.n > 0}<span class="tag tl tstars" class:s={st.suggested}>{"★".repeat(st.n)}</span>
    {:else if pile === "reject" && why(t)}<span class="tag tl why">{why(t)}</span>{/if}
    <span class="tr">
      {#if remeasuring(t)}<span class="tag" title="The eye moved: Pickadee measures it again">measuring…</span>
      {:else if unsure}<span class="tag doubt" title={unsure}>?</span>{/if}
      {#if t.byHand}
        <span class="tag hand" title="Moved out of the engine's pile by you"
          ><svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
            ><path d="M18 11V6a2 2 0 0 0-4 0"></path><path d="M14 10V4a2 2 0 0 0-4 0v2"></path><path d="M10 10.5V6a2 2 0 0 0-4 0v8"></path><path
              d="M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-6-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82L7 15"
            ></path></svg
          ></span
        >
      {/if}
    </span>
    <i class="mark"></i>
  </button>
{/snippet}

<section
  class="fstrip"
  aria-label="Frames"
  bind:this={wrap}
  style:height="{height}px"
  style:--tile-w="{size}px"
  style:--tile-h="{tall}px"
  onmouseleave={() => (peek = null)}
  onwheel={wheel}
>
  <div class="tmode">
    <div class="modes" role="group" aria-label="Frames show (V)">
      {#each MODES as [m, name, icon] (m)}
        <button class:on={mode === m} type="button" title="{name} (V)" aria-label={name} aria-pressed={mode === m} onclick={() => onmode(m)}><Icon name={icon} size={14} /></button>
      {/each}
    </div>
    <button class:on={keys} type="button" title="Keys (?)" aria-label="Keys" aria-expanded={keys} onclick={onkeys}><Icon name="keyboard" size={16} /></button>
  </div>
  <button class="panel-hide strip-hide" type="button" title="Hide the frames" aria-label="Hide the frames" onclick={onhide}><Icon name="down" /></button>
  <div class="frames" class:picking={selected.size > 0} bind:this={row} onscroll={() => (peek = null)}>
    {#if waiting.length < photos.length}
      <div class="pile" role="group" aria-label="Kept">
        <span class="ph keep" title="Kept"><Icon name="kept" size={14} /><span class="n">{keepTiles.length}</span></span>
        <div class="tiles">
          {#each keepTiles as t (t.id)}{@render tile(t, "keep")}{:else}
            <span class="none"><kbd>Enter</kbd> rejects all {photos.length - waiting.length}</span>
          {/each}
        </div>
      </div>
      <i class="rule"></i>
      <div class="pile rej" role="group" aria-label="Rejected">
        {#each piles.groups as g, i (g.reason)}
          {@const ids = g.tiles.map((t) => t.id)}
          {@const picked = ids.filter((id) => selected.has(id)).length}
          <div class="mgroup" role="group" aria-label={groupLabel(g.reason)}>
            <div class="ph">
              {#if i === 0}{@render cross()}{/if}
              {#if piles.groups.length > 1}
                <input
                  type="checkbox"
                  title="Select: {groupLabel(g.reason)} ({ids.length})"
                  aria-label="Select: {groupLabel(g.reason)}, {ids.length}"
                  checked={picked === ids.length}
                  use:indeterminate={picked > 0 && picked < ids.length}
                  onchange={() => ongroup(ids)}
                />
              {/if}
            </div>
            <div class="tiles">{#each g.tiles as t (t.id)}{@render tile(t, "reject")}{/each}</div>
          </div>
        {:else}
          <div class="ph">{@render cross()}</div>
        {/each}
      </div>
    {/if}
    {#if waiting.length}
      <!-- Frames the engine hasn't measured yet: in neither pile until it has (isMeasuring). -->
      {#if waiting.length < photos.length}<i class="rule"></i>{/if}
      <div class="pile" role="group" aria-label="Being measured">
        <span class="ph">Measuring <span class="n">{waiting.length}</span></span>
        <div class="tiles">{#each waiting as t (t.id)}{@render tile(t, "wait")}{/each}</div>
      </div>
    {/if}
  </div>
  {#if peek && peekTile}
    {@const t = peekTile}
    {@const eye = eyeOf(t)}
    <div
      class="peek"
      style:left="{peek.left}px"
      style:top={peek.top === null ? null : `${peek.top}px`}
      style:bottom={peek.bottom === null ? null : `${peek.bottom}px`}
      style:width="{PEEK_W}px"
      aria-hidden="true"
    >
      <div class="pk2">
        <span class="pk-shot"><img src={thumbUrl(t.id)} alt="" /></span>
        {#if eye}
          <span class="peye" style={oneToOne(eyeUrl(t.id, eye), 150)}><span>Eye 1:1</span></span>
        {:else}
          <span class="peye none">{eyeless(t) ? noEyeSquare(t) : noEye(t) === "no eye" ? "no eye seen" : noEye(t)}</span>
        {/if}
      </div>
      <p><b class="mono">{t.photo.original}</b> · {peekLine(t)}</p>
    </div>
  {/if}
</section>

{#snippet cross()}
  <button
    class="cross"
    type="button"
    disabled={rejects.length === 0}
    title={rejects.length === 0 ? "Rejected" : allRejectsSelected ? "Rejected: clear the selection" : "Rejected: select them all"}
    aria-label="Rejected, {rejects.length}: {allRejectsSelected ? 'clear the selection' : 'select them all'}"
    onclick={() => ongroup(rejects)}><Icon name="rejected" size={14} /><span class="n">{rejects.length}</span></button
  >
{/snippet}

<style>
  .fstrip {
    position: relative;
    flex: none;
    box-sizing: border-box;
    padding: 6px 0 0 12px;
    background: var(--panel);
    border-top: 1px solid var(--line);
  }
  .frames {
    height: 100%;
    display: flex;
    align-items: flex-start;
    gap: 12px;
    padding-right: 12px;
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: thin;
    scrollbar-color: var(--line-3) transparent;
  }
  .pile {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .pile.rej {
    flex-direction: row;
    gap: 5px;
  }
  .mgroup {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .rule {
    flex: none;
    width: 1px;
    height: calc(var(--tile-h) + 16px);
    margin-top: 6px;
    background: var(--line-2);
  }
  .ph {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 18px;
    font-size: 11.5px;
    color: var(--muted);
    white-space: nowrap;
  }
  .ph.keep {
    gap: 5px;
    color: var(--keep);
  }
  .cross {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 18px;
    padding: 0;
    border: 0;
    border-radius: 4px;
    background: none;
    color: var(--reject);
    cursor: pointer;
  }
  .cross:disabled {
    cursor: default;
  }
  .n {
    font: 11.5px/1 var(--mono);
    color: var(--muted);
  }
  .cross:hover:not(:disabled) .n {
    color: var(--text);
  }
  .ph input {
    width: 13px;
    height: 13px;
    margin: 0;
    accent-color: var(--accent);
    cursor: pointer;
    opacity: 0;
  }
  .fstrip:hover .ph input,
  .picking .ph input,
  .ph input:focus-visible {
    opacity: 1;
  }
  .tiles {
    display: flex;
    gap: 5px;
  }
  .none {
    align-self: center;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: var(--tile-h);
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
  }
  /* The frames' hide button at the right end, the tile modes left of it (the board CullFilters). */
  .strip-hide {
    position: absolute;
    right: 8px;
    top: 5px;
    z-index: 2;
    box-shadow: 0 0 0 4px var(--panel);
    background: var(--panel);
  }
  .tmode {
    position: absolute;
    right: 40px;
    top: 4px;
    z-index: 2;
    display: flex;
    /* The marks over the frames scroll away under it. */
    box-shadow:
      0 0 0 4px var(--panel),
      12px 0 0 4px var(--panel);
    padding: 2px;
    border: 1px solid var(--line-2);
    border-radius: 7px;
    background: var(--card);
  }
  .modes {
    display: flex;
    margin-right: 4px;
    padding-right: 4px;
    border-right: 1px solid var(--line-2);
  }
  .tmode button {
    display: grid;
    place-items: center;
    width: 28px;
    height: 16px;
    padding: 0;
    border: 0;
    border-radius: 5px;
    background: none;
    color: var(--muted);
    cursor: pointer;
  }
  .tmode button:hover {
    color: var(--text);
  }
  .tmode button.on {
    background: var(--line-2);
    color: var(--text);
  }

  .mtile {
    position: relative;
    flex: none;
    box-sizing: border-box;
    display: block;
    width: var(--tile-w);
    height: var(--tile-h);
    padding: 0;
    border: 2px solid transparent;
    border-radius: 7px;
    background: var(--card);
    overflow: hidden;
    cursor: pointer;
    user-select: none;
    /* Scrolled to, the next one shows beside it. */
    scroll-margin: 0 60px;
  }
  .mtile.sq {
    width: var(--tile-h);
  }
  .mtile.cur {
    border-color: var(--accent);
  }
  /* Outside the filter: still there, and still clickable, but out of the way. */
  .mtile.out:not(.cur) {
    opacity: 0.35;
  }
  .mtile.selected::after {
    content: "";
    position: absolute;
    inset: 0;
    background: color-mix(in srgb, var(--accent) 22%, transparent);
    box-shadow: inset 0 0 0 2px var(--accent);
    pointer-events: none;
  }
  .face {
    position: absolute;
    inset: 0;
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
    background-repeat: no-repeat;
    background-origin: border-box;
  }
  .face.noeye,
  .face.bad {
    display: grid;
    place-items: center;
    font-size: 10px;
    text-align: center;
    color: var(--faint);
    background: rgba(0, 0, 0, 0.55);
  }
  .face.bad {
    font-weight: 600;
    background: repeating-linear-gradient(135deg, #1c1815 0 8px, #171412 8px 16px);
  }
  .face.subj {
    background-size: cover;
    background-position: center;
  }
  /* A rejected photo is dimmed until hovered; the eye and subject squares never are (they are what is judged). */
  .mtile.reject:not(.sq) .face {
    filter: saturate(0.45) brightness(0.78);
  }
  .mtile.wait .face {
    filter: saturate(0.6) brightness(0.8);
  }
  .mtile:hover .face,
  .mtile:focus-visible .face {
    filter: none;
  }
  .mark {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 3px;
    background: var(--line-3);
  }
  .mtile.keep .mark {
    background: var(--keep);
  }
  .mtile.reject .mark {
    background: var(--reject);
  }
  .tag {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 0 4px;
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.75);
    font-size: 10px;
    line-height: 15px;
    color: var(--text);
    white-space: nowrap;
  }
  .tl {
    position: absolute;
    left: 3px;
    top: 3px;
    display: block;
    max-width: calc(100% - 26px);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .tstars {
    color: var(--accent);
    letter-spacing: -0.04em;
  }
  .tstars.s {
    color: var(--muted);
  }
  .why {
    color: #f0a08f;
  }
  .share {
    position: absolute;
    left: 3px;
    bottom: 6px;
  }
  .share.r {
    left: auto;
    right: 3px;
  }
  .tr {
    position: absolute;
    right: 3px;
    top: 3px;
    display: flex;
    gap: 3px;
  }
  .doubt {
    font-weight: 700;
    color: var(--accent);
  }
  .hand {
    padding: 2px;
  }
  .lost {
    position: absolute;
    left: 3px;
    bottom: 6px;
    padding: 0 5px;
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.78);
    font-size: 10px;
    line-height: 15px;
    color: var(--muted);
  }
  /* The eye at 1:1, in the corner away from the animal. */
  .inset {
    position: absolute;
    right: 3px;
    bottom: 6px;
    box-sizing: border-box;
    border: 1.5px solid rgba(255, 255, 255, 0.85);
    border-radius: 6px;
    background-color: #000;
    background-repeat: no-repeat;
    background-origin: border-box;
  }
  .inset.left {
    right: auto;
    left: 3px;
  }
  .inset.none {
    display: grid;
    place-items: center;
    height: auto;
    padding: 2px;
    border-color: var(--line-3);
    background: rgba(0, 0, 0, 0.72);
    font-size: 9px;
    line-height: 1.1;
    text-align: center;
    color: var(--faint);
  }
  /* Hovering a frame: it and its eye at 150 px, 1:1. */
  .peek {
    position: absolute;
    z-index: 20;
    box-sizing: border-box;
    padding: 8px;
    border: 1px solid var(--line-3);
    border-radius: 12px;
    background: var(--panel);
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.6);
    pointer-events: none;
  }
  .pk2 {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 150px;
    gap: 8px;
    align-items: center;
  }
  .pk-shot {
    display: block;
    aspect-ratio: 3 / 2;
    border-radius: 7px;
    overflow: hidden;
    background: #070605;
  }
  .pk-shot img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .peye {
    position: relative;
    display: block;
    box-sizing: border-box;
    width: 150px;
    height: 150px;
    border: 1.5px solid rgba(255, 255, 255, 0.85);
    border-radius: 10px;
    background-color: #000;
    background-repeat: no-repeat;
    background-origin: border-box;
  }
  .peye span {
    position: absolute;
    left: 6px;
    top: 6px;
    padding: 1px 6px;
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.72);
    font-size: 10px;
    font-weight: 700;
    color: #fff;
  }
  .peye.none {
    display: grid;
    place-items: center;
    height: 150px;
    border-color: var(--line-3);
    font-size: 12px;
    color: var(--faint);
  }
  .peek p {
    margin: 6px 2px 0;
    font-size: 12px;
    line-height: 1.4;
    color: var(--muted);
  }
  .peek p b {
    font-weight: 500;
    color: var(--text);
  }
</style>
