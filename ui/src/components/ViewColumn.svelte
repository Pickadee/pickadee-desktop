<script lang="ts">
  // The top of the column at Cull's left (the boards CullFilters, CullFiltersGrid and
  // CullFiltersClosed): the views (Grid, Photo, Videos) with the column's own hide button, then what
  // they show, All, Kept and Rejected with their counts, the finer choices under the one picked, and
  // the least rating. Plain words in the panel's colours: they choose what is shown and decide
  // nothing, so they don't wear the verdicts' green and red. Hidden, the column leaves an edge with
  // the button that brings it back and the views (`edge`).
  import { cullBar, type CullView } from "../lib/cullbar.svelte";
  import { SHOW_NAMES } from "../lib/cull";
  import { count } from "../lib/format";
  import Icon from "./Icon.svelte";

  interface Props {
    /** The column is hidden: only its edge shows. */
    edge?: boolean;
    onhide: () => void;
  }
  let { edge = false, onhide }: Props = $props();

  // Read with `?.` in the markup: an event switch takes the host away a beat before the column goes.
  const host = $derived(cullBar.host);
  // Grid first (the user, 16 Dec 2026): the whole event, then one photo, then the videos.
  const VIEWS: [CullView, string, string][] = [
    ["grid", "Grid", "Grid (G)"],
    ["photo", "Photo", "Photo (G)"],
    ["videos", "Videos", "Videos (V)"],
  ];
  const views = $derived(VIEWS.filter(([v]) => v !== "videos" || (host?.card != null && host.card.videos > 0)));
</script>

{#if host}
  {#if edge}
    <aside class="edge" aria-label="Views">
      <button class="hide" type="button" title="Show the column" aria-label="Show the column" onclick={onhide}><Icon name="right" /></button>
      <span class="rule" aria-hidden="true"></span>
      {#each views as [v, name, title] (v)}
        <button class="ev" class:on={host?.view === v} type="button" {title} aria-label={name} aria-pressed={host?.view === v} onclick={() => host.setView(v)}
          ><Icon name={v} /></button
        >
      {/each}
    </aside>
  {:else}
    <div class="top">
      <div class="views" role="group" aria-label="View">
        {#each views as [v, name, title] (v)}
          <button class="vw" class:on={host?.view === v} type="button" {title} aria-label={name} aria-pressed={host?.view === v} onclick={() => host.setView(v)}
            ><Icon name={v} /></button
          >
        {/each}
      </div>
      <button class="hide" type="button" title="Hide this column" aria-label="Hide this column" onclick={onhide}><Icon name="left" /></button>
    </div>
    <div class="filters">
      <div class="rows" role="group" aria-label="Show">
        {#each SHOW_NAMES as [s, name] (s)}
          {@const on = host?.show === s}
          <button class="row" class:on={on && host?.sub === null} type="button" aria-pressed={on && host?.sub === null} onclick={() => host.pick(s)}
            ><span>{name}</span><span class="n">{count(host?.counts[s] ?? 0)}</span></button
          >
          {#if on}
            {#each host?.subs ?? [] as [k, label, n] (k)}
              <button class="row sub" class:on={host?.sub === k} type="button" aria-pressed={host?.sub === k} onclick={() => host.pickSub(k)}
                ><span>{label}</span><span class="n">{count(n)}</span></button
              >
            {/each}
          {/if}
        {/each}
      </div>
      <div class="stars" role="group" aria-label="Rating">
        {#each [1, 2, 3, 4, 5] as n (n)}
          {@const label = n === 5 ? "5 stars" : `${n} ${n === 1 ? "star" : "stars"} and up`}
          <button class="star" class:lit={n <= (host?.stars ?? 0)} type="button" title={label} aria-label={label} aria-pressed={host?.stars === n} onclick={() => host.pickStars(n)}
            ><Icon name="star" size={13} /></button
          >
        {/each}
      </div>
    </div>
  {/if}
{/if}

<style>
  button {
    cursor: pointer;
  }
  .top {
    flex: none;
    box-sizing: border-box;
    display: flex;
    align-items: stretch;
    height: 38px;
    padding: 0 4px 0 3px;
    border-bottom: 1px solid var(--line);
  }
  .views {
    flex: 1 1 0;
    min-width: 0;
    display: flex;
  }
  .vw {
    flex: 1 1 0;
    min-width: 0;
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-top: 2px solid transparent;
    border-bottom: 2px solid transparent;
    background: none;
    color: var(--muted);
  }
  .vw:hover {
    color: var(--text);
  }
  .vw.on {
    color: var(--text);
    border-bottom-color: var(--accent);
  }
  .hide {
    flex: none;
    align-self: center;
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--muted);
  }
  .hide:hover {
    background: var(--hover);
    color: var(--text);
  }
  .filters {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 6px 5px;
    border-bottom: 1px solid var(--line);
  }
  .rows {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
    min-height: 26px;
    padding: 0 7px;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--muted);
    font-size: 12px;
    font-weight: 500;
    text-align: left;
    white-space: nowrap;
  }
  .row.sub {
    min-height: 24px;
    padding-left: 13px;
    font-size: 11.5px;
  }
  .row span:first-child {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .row:hover {
    background: var(--hover);
    color: var(--text);
  }
  .row.on {
    background: var(--line-2);
    color: var(--text);
  }
  .n {
    flex: none;
    font: 400 10.5px/1 var(--mono);
    color: var(--faint);
  }
  .row.on .n {
    color: var(--muted);
  }
  .stars {
    display: flex;
  }
  .star {
    flex: 1 1 0;
    display: grid;
    place-items: center;
    height: 24px;
    padding: 0;
    border: 0;
    border-radius: 5px;
    background: none;
    color: var(--faint);
  }
  .star:hover {
    color: var(--text);
  }
  .star.lit {
    color: var(--accent);
  }
  .star.lit :global(svg) {
    fill: currentColor;
  }
  .edge {
    flex: none;
    box-sizing: border-box;
    width: 34px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 3px;
    padding: 7px 4px;
    background: var(--panel);
    border-right: 1px solid var(--line);
  }
  .rule {
    width: 18px;
    height: 1px;
    margin: 4px 0;
    background: var(--line-2);
  }
  .ev {
    display: grid;
    place-items: center;
    width: 26px;
    height: 28px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--muted);
  }
  .ev:hover {
    color: var(--text);
  }
  .ev.on {
    background: var(--line-2);
    color: var(--text);
  }
</style>
