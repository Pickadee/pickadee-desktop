<script lang="ts">
  // The Videos view's clips, under the column's views and filters, where the photo view has its
  // bursts (BurstRail) and drawn as they are: one thumbnail each with its time, a green or red line
  // for kept or rejected, dimmed once decided, the current one ringed in the middle of the list. By
  // shoot day, in shooting order (the board CullVideosLeft). CullVideos holds the clips (`rail`).
  import { tick } from "svelte";
  import type { VideoSummary } from "../lib/api";
  import { centre } from "../lib/centre";
  import { shortDay } from "../lib/format";
  import { clipDays, mmss } from "../lib/videos";

  interface Props {
    /** The clips the filters show. */
    clips: VideoSummary[];
    /** How many the event has. */
    total: number;
    loaded: boolean;
    current: number | null;
    /** Clips whose thumbnail the cache doesn't have. */
    noThumb: Set<number>;
    thumbOf: (id: number) => string;
    onnothumb: (id: number) => void;
    onpick: (id: number) => void;
  }
  let { clips, total, loaded, current, noThumb, thumbOf, onnothumb, onpick }: Props = $props();

  const days = $derived(clipDays(clips));
  let list: HTMLElement | undefined = $state();
  let listW = $state(0);
  let listH = $state(0);

  /** Plain values: a thumbnail found missing gives new `clips` props, and must not move the list. */
  const at = $derived(clips.findIndex((c) => c.id === current));
  const count = $derived(clips.length);
  // The current clip stays in the middle of the list, the column's size changed or not.
  $effect(() => {
    void [at, count, listW, listH];
    tick().then(() => {
      if (!list) return;
      const row = list.querySelector<HTMLElement>("[aria-current]");
      if (row) centre(row);
      // The filter hides it: no room is kept for it.
      else list.style.padding = "";
    });
  });

  const label = (c: VideoSummary) =>
    [
      c.original.replace(/\.[^.]+$/, ""),
      c.captured?.slice(11, 19),
      mmss(c.durationMs),
      c.verdict === "keep" ? "kept" : c.verdict === "reject" ? "rejected" : null,
      c.stars ? `${c.stars} ${c.stars === 1 ? "star" : "stars"}` : null,
    ]
      .filter(Boolean)
      .join(", ");
</script>

<div class="list" bind:this={list} bind:clientWidth={listW} bind:clientHeight={listH} role="group" aria-label="Clips">
  {#each days as d (d.day)}
    <div class="day"><span>{d.day ? shortDay(d.day) : "No date"}</span><span class="n">{d.clips.length}</span></div>
    {#each d.clips as c (c.id)}
      <button
        class="clip"
        class:cur={c.id === current}
        class:dim={c.verdict !== "undecided" && c.id !== current}
        type="button"
        data-clip={c.id}
        title={label(c)}
        aria-label={label(c)}
        aria-current={c.id === current ? "true" : undefined}
        onclick={() => onpick(c.id)}
      >
        <span class="shot">
          {#if !noThumb.has(c.id)}<img src={thumbOf(c.id)} alt="" loading="lazy" onerror={() => onnothumb(c.id)} />{/if}
          {#if c.stars}<span class="stars" aria-hidden="true">{"★".repeat(c.stars)}</span>{/if}
          {#if c.verdict !== "undecided"}<i class={c.verdict}></i>{/if}
        </span>
        <span class="line"><span class="time">{c.captured?.slice(11, 19) ?? "--:--:--"}</span><span class="n" title="Length">{mmss(c.durationMs)}</span></span>
      </button>
    {/each}
  {:else}
    {#if loaded}<p class="none">{total ? "No videos here" : "No videos"}</p>{/if}
  {/each}
</div>

<style>
  /* As BurstRail's: a change to one goes to the other. */
  .list {
    flex: 1 1 0;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 5px 5px 8px;
    scrollbar-width: none;
    container-type: inline-size;
  }
  .day {
    flex: none;
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 4px;
    padding: 6px 5px 3px;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text);
    white-space: nowrap;
  }
  .day .n {
    font: 400 10.5px/1 var(--mono);
  }
  .clip {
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
  .clip:hover {
    background: var(--card);
  }
  .clip.cur {
    border-color: var(--accent);
    /* 3 px with the border, drawn inside: the row keeps its size. */
    box-shadow: inset 0 0 0 2px var(--accent);
    background: var(--hover);
  }
  .shot {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 16 / 9;
    border-radius: 5px;
    overflow: hidden;
    background: var(--hover);
  }
  .shot img {
    position: absolute;
    inset: 0;
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .clip.dim img {
    opacity: 0.5;
  }
  .stars {
    position: absolute;
    left: 4px;
    top: 4px;
    padding: 0 4px;
    border-radius: 4px;
    background: color-mix(in srgb, var(--ground) 80%, transparent);
    font-size: 9px;
    line-height: 14px;
    color: var(--accent);
  }
  .shot i {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 3px;
  }
  .shot i.keep {
    background: var(--keep);
  }
  .shot i.reject {
    background: var(--reject);
  }
  .line {
    display: flex;
    justify-content: space-between;
    font: 10.5px/14px var(--mono);
    color: var(--muted);
  }
  .clip.cur .time {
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
  @container (max-width: 95px) {
    .line {
      font-size: 10px;
      letter-spacing: -0.02em;
    }
  }
</style>
