<script lang="ts">
  // The Cull screen's bursts and singles, under the column's views and filters
  // (the boards CullFilters and CullFiltersSmall): every burst and single of the event that has a
  // photo the filter shows (the one being culled always stays), one thumbnail each with its time,
  // its frames when it has several, and how it stands as a line under it: green kept, red rejected,
  // counted as the frames under the photo show them (pileCounts), striped while the engine
  // measures. A burst is a stack: its next frames sit behind the first, darker, so it reads as
  // several photos with nothing drawn over the picture; a single is flat. One that is done (every
  // frame decided, or all but those the engine couldn't measure: burstDone) is dimmed.
  import { tick } from "svelte";
  import { thumbUrl, type PhotoAssessment, type PhotoSummary } from "../lib/api";
  import { FILTERS, matches, pileCounts, type Filter } from "../lib/cull";
  import { thumbFailed, unreadable } from "../lib/unreadable.svelte";
  import { cantRead } from "../lib/format";

  interface Props {
    /** The event's bursts in capture order, each with its photos. */
    bursts: (PhotoSummary & { gone?: boolean })[][];
    /** The engine's assessments, by photo: the piles undecided frames show in. */
    assess: Map<number, PhotoAssessment>;
    /** The index of the burst being culled. */
    current: number;
    filter: Filter;
    /** How many of the event's files can't be read, and whether they are hidden. */
    lost: number;
    hiding: boolean;
    onhide: () => void;
    onpick: (index: number) => void;
  }
  let { bursts: all, assess, current, filter, lost, hiding, onpick, onhide }: Props = $props();
  /** Each burst without its hidden files; one with nothing else keeps them, as the current one may. */
  const bursts = $derived(all.map((b) => (b.some((p) => !p.gone) ? b.filter((p) => !p.gone) : b)));

  let rows: HTMLButtonElement[] = $state([]);

  const piles = $derived(bursts.map((b) => pileCounts(b, assess)));
  /** The bursts the filter shows, by their index in `bursts`. */
  const shown = $derived(bursts.flatMap((b, i) => (i === current || b.some((p) => matches(p, filter)) ? [i] : [])));
  const label = $derived(FILTERS.find(([k]) => k === filter)?.[2] ?? "");

  /** "09:43:05": the camera's local time of the burst's first frame. */
  function time(p: PhotoSummary): string {
    if (p.captured) return p.captured.slice(11, 19);
    return p.capturedMs === null ? "--:--:--" : new Date(p.capturedMs).toLocaleTimeString("en-GB");
  }

  /** "1 keep · 7 reject"; a single says which pile it is in. */
  function pileText(b: PhotoSummary[], c: { keep: number; reject: number; measuring: number }): string {
    if (b.length === 1 && b[0].id in unreadable) return cantRead(unreadable[b[0].id]);
    if (b.length === 1) return c.measuring ? "measuring" : c.keep ? "keep" : "reject";
    return `${c.keep} keep · ${c.reject} reject${c.measuring ? ` · ${c.measuring} measuring` : ""}`;
  }

  /** Where the current burst is in the list: it moves when the filter hides or shows others above it. */
  const at = $derived(shown.indexOf(current));
  let listW = $state(0);
  let listH = $state(0);
  // The current burst stays in the middle of the list, the column's size changed or not.
  $effect(() => {
    const row = rows[current];
    void [at, shown.length, listW, listH];
    if (row) tick().then(() => centre(row));
  });

  /** Room is left past the first and the last burst only when the current one needs it to be in the middle. */
  function centre(row: HTMLElement) {
    const list = row.parentElement;
    if (!list) return;
    const first = list.firstElementChild as HTMLElement;
    const last = list.lastElementChild as HTMLElement;
    // Both measured before either is set: the padding over the list moves every row.
    const middle = row.offsetTop + row.offsetHeight / 2;
    const above = middle - first.offsetTop;
    const below = last.offsetTop + last.offsetHeight - middle;
    list.style.paddingTop = `${Math.max(5, list.clientHeight / 2 - above)}px`;
    list.style.paddingBottom = `${Math.max(8, list.clientHeight / 2 - below)}px`;
    row.scrollIntoView({ block: "center" });
  }
</script>

{#if lost}
  <button
    class="lost"
    class:on={hiding}
    type="button"
    title="{hiding ? 'Show' : 'Hide'} the files Pickadee can't read"
    aria-pressed={hiding}
    onclick={onhide}><span aria-hidden="true">⚠</span> {lost} {hiding ? "hidden" : "unreadable"}</button
  >
{/if}
<div class="list" bind:clientWidth={listW} bind:clientHeight={listH} role="group" aria-label="Bursts and singles">
    {#each shown as i (bursts[i][0].id)}
      {@const b = bursts[i]}
      {@const c = piles[i]}
      {@const bad = b.length === 1 && b[0].id in unreadable}
      {@const says = `${b.length === 1 ? "Single" : `Burst of ${b.length}`}: ${pileText(b, c)}`}
      <button
        bind:this={rows[i]}
        class="burst"
        class:cur={i === current}
        class:dim={c.done && i !== current}
        type="button"
        title={says}
        aria-label="{time(b[0])}, {says}{c.done ? ', done' : ''}"
        aria-current={i === current ? "true" : undefined}
        onclick={() => onpick(i)}
      >
        <span class="stack">
          {#each b.slice(1, 3).reverse() as p, d (p.id)}
            <!-- Behind: the second frame nearer the front, the third furthest back. -->
            <span class="card behind d{b.length > 2 ? 2 - d : 1}" aria-hidden="true"
              >{#if !(p.id in unreadable)}<img src={thumbUrl(p.id)} alt="" loading="lazy" onerror={() => thumbFailed(p.id)} />{/if}</span
            >
          {/each}
          <span class="card shot">
          {#if b[0].id in unreadable}
            <span class="bad" title={unreadable[b[0].id]}>⚠</span>
          {:else}
            <img src={thumbUrl(b[0].id)} alt="" loading="lazy" onerror={() => thumbFailed(b[0].id)} />
          {/if}
          {#if !bad}
            <span class="split"
              ><i class="k" style:width="{(c.keep / b.length) * 100}%"></i><i class="r" style:width="{(c.reject / b.length) * 100}%"></i><i
                class="m"
                style:width="{(c.measuring / b.length) * 100}%"
              ></i></span
            >
          {/if}
          </span>
        </span>
        <span class="line"><span class="time">{time(b[0])}</span>{#if b.length > 1}<span class="n">{b.length}</span>{/if}</span>
      </button>
    {:else}
      <p class="none">{bursts.length ? `No ${label.toLowerCase()} photos` : "No photos"}</p>
    {/each}
</div>

<style>
  /* A filter, not an action: quiet as the filter rows above, lit while it hides. */
  .lost {
    flex: none;
    margin: 4px 5px 0;
    padding: 5px 4px;
    border: 1px solid var(--line-2);
    border-radius: 8px;
    background: none;
    color: var(--faint);
    font-size: 11px;
    white-space: nowrap;
    overflow: hidden;
    cursor: pointer;
  }
  .lost:hover,
  .lost.on {
    background: var(--card);
    color: var(--text);
  }
  .list {
    flex: 1 1 0;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 5px 5px 8px;
    /* The scrollbar would take a fifth of the thumbnails' width: the arrows and the wheel scroll. */
    scrollbar-width: none;
    container-type: inline-size;
  }
  .burst {
    --gap: var(--panel);
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 4px;
    border: 1px solid transparent;
    border-radius: 8px;
    background: none;
    text-align: left;
    cursor: pointer;
  }
  .burst:hover {
    --gap: var(--card);
    background: var(--card);
  }
  .burst.cur {
    --gap: #1c1815;
    border-color: var(--accent);
    /* 3 px with the border, drawn inside: the row keeps its size. */
    box-shadow: inset 0 0 0 2px var(--accent);
    background: #1c1815;
  }
  .burst.dim .card img {
    opacity: 0.5;
  }
  /* The front photo leaves 8 px above and right of it for the frames behind, a single too, so every
     thumbnail is the same size at the same place (D6 in make_boards6.py). */
  .stack {
    position: relative;
    display: block;
    padding: 8px 8px 0 0;
  }
  .card {
    display: block;
    border-radius: 5px;
    overflow: hidden;
    background: #1c1815;
    box-shadow: 0 0 0 1.5px var(--gap);
  }
  .shot {
    position: relative;
    aspect-ratio: 3 / 2;
  }
  .behind {
    position: absolute;
  }
  .behind.d1 {
    inset: 4px;
  }
  .behind.d2 {
    inset: 0 0 8px 8px;
  }
  .behind img {
    filter: brightness(0.62) saturate(0.8);
  }
  .card img {
    position: absolute;
    inset: 0;
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .bad {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    font-size: 13px;
    color: var(--faint);
    background: repeating-linear-gradient(135deg, #1c1815 0 6px, #171412 6px 12px);
  }
  .split {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    display: flex;
    height: 3px;
  }
  .split i {
    display: block;
    height: 100%;
  }
  .split .k {
    background: var(--keep);
  }
  .split .r {
    background: var(--reject);
  }
  .split .m {
    background: repeating-linear-gradient(90deg, var(--muted) 0 3px, var(--line-3) 3px 6px);
  }
  .line {
    display: flex;
    margin-right: 8px;
    justify-content: space-between;
    font: 10.5px/14px var(--mono);
    color: var(--muted);
  }
  .burst.cur .time {
    color: var(--text);
  }
  .n {
    color: var(--faint);
  }
  .none {
    margin: 8px 6px;
    font-size: 12px;
    color: var(--faint);
  }
  /* 66 px thumbnails: the time and a two-digit count still fit one line. */
  @container (max-width: 95px) {
    .line {
      font-size: 10px;
      letter-spacing: -0.02em;
    }
  }
</style>
