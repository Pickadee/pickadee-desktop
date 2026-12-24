<script lang="ts">
  // The life list's places (plan life-list): the world first, then the countries visited (latest
  // visit first), and the sightings on events with no country. In a narrow window it is a row of chips above the title.
  import type { LifeSummary } from "../lib/api";
  import { share } from "../lib/dex";
  import { count, dateOf, plural } from "../lib/format";

  let {
    summary,
    scope,
    chips = false,
    onpick,
  }: { summary: LifeSummary; scope: string; chips?: boolean; onpick: (scope: string) => void } = $props();

  // The world's ring: a 2π·19 circumference, never empty when something is seen.
  const R = 19;
  const C = 2 * Math.PI * R;
  const arc = $derived((parseFloat(share(summary.world.seen, summary.world.known)) / 100) * C);
</script>

{#if chips}
  <div class="drc" role="tablist" aria-label="Places">
    <button class="drc-chip" class:on={scope === "world"} type="button" role="tab" aria-selected={scope === "world"} onclick={() => onpick("world")}>
      World <span class="mono">{count(summary.world.seen)}/{count(summary.world.known)}</span>
    </button>
    {#each summary.places as p (p.code)}
      <button
        class="drc-chip"
        class:on={scope === p.code}
        type="button"
        role="tab"
        aria-selected={scope === p.code}
        onclick={() => onpick(p.code)}
      >
        {p.name} <span class="mono">{count(p.tally.seen)}/{count(p.tally.known)}</span>
      </button>
    {/each}
    {#if summary.unplaced}
      <button
        class="drc-chip"
        class:on={scope === "none"}
        type="button"
        role="tab"
        aria-selected={scope === "none"}
        title="Set the country on these events' region chip to place them"
        onclick={() => onpick("none")}
      >
        No country <span class="mono">{count(summary.unplaced.tally.seen)}</span>
      </button>
    {/if}
  </div>
{:else}
  <nav class="dr" aria-label="Places">
    <button class="dr-world" class:on={scope === "world"} type="button" aria-current={scope === "world" ? "true" : undefined} onclick={() => onpick("world")}>
      <svg class="dr-ring" width="48" height="48" viewBox="0 0 48 48" aria-hidden="true">
        <circle cx="24" cy="24" r={R} fill="none" stroke="var(--line-2)" stroke-width="4"></circle>
        {#if summary.world.seen > 0}<circle
          cx="24"
          cy="24"
          r={R}
          fill="none"
          stroke="var(--accent)"
          stroke-width="4"
          stroke-linecap="round"
          stroke-dasharray="{arc} {C}"
          transform="rotate(-90 24 24)"
        ></circle>{/if}
      </svg>
      <span class="dr-wtext">
        <span class="dr-wname">World</span>
        <span class="dr-wcount"><span class="mono">{count(summary.world.seen)}</span> of <span class="mono">{count(summary.world.known)}</span></span>
        <span class="dr-wsub">{plural(summary.photos, "photo")}</span>
      </span>
    </button>

    {#if summary.places.length}
      <h3 class="dr-label">Visited</h3>
      {#each summary.places as p (p.code)}
        <button class="dr-row" class:on={scope === p.code} type="button" aria-current={scope === p.code ? "true" : undefined} onclick={() => onpick(p.code)}>
          <span class="dr-top">
            <span class="dr-name">{p.name}</span>
            <span class="dr-count mono">{count(p.tally.seen)}<span class="dr-of">/{count(p.tally.known)}</span></span>
          </span>
          <span class="dr-bar"><span class="dr-fill" style:width={share(p.tally.seen, p.tally.known)}></span></span>
          <span class="dr-sub">{p.lastDay ? `Last visit ${dateOf(p.lastDay)}` : ""}{p.events > 1 ? ` · ${plural(p.events, "event")}` : ""}</span>
        </button>
      {/each}
    {/if}

    {#if summary.unplaced}
      <button
        class="dr-row"
        class:on={scope === "none"}
        type="button"
        aria-current={scope === "none" ? "true" : undefined}
        title="Set the country on these events' region chip to place them"
        onclick={() => onpick("none")}
      >
        <span class="dr-top">
          <span class="dr-name">No country</span>
          <span class="dr-count mono">{count(summary.unplaced.tally.seen)}</span>
        </span>
        <span class="dr-sub">{plural(summary.unplaced.events, "event")}</span>
      </button>
    {/if}
  </nav>
{/if}

<style>
  .dr {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 16px 12px 24px;
  }
  .dr-world,
  .dr-row {
    position: relative;
    display: flex;
    width: 100%;
    border: 1px solid transparent;
    border-radius: 10px;
    background: transparent;
    text-align: left;
    cursor: pointer;
    color: var(--text);
  }
  .dr-world {
    align-items: center;
    gap: 14px;
    padding: 12px;
    margin-bottom: 8px;
    background: var(--card);
    border-color: var(--line-2);
  }
  .dr-row {
    flex-direction: column;
    gap: 5px;
    padding: 9px 12px 10px;
  }
  .dr-world:hover,
  .dr-row:hover {
    background: #1c1815;
  }
  .dr-world.on,
  .dr-row.on {
    background: #201c19;
    border-color: color-mix(in srgb, var(--accent) 35%, var(--line-2));
  }
  /* The selected row's accent edge. */
  .dr-world.on::before,
  .dr-row.on::before {
    content: "";
    position: absolute;
    left: -1px;
    top: 9px;
    bottom: 9px;
    width: 3px;
    border-radius: 0 3px 3px 0;
    background: var(--accent);
  }
  .dr-ring {
    flex: none;
  }
  .dr-wtext {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .dr-wname {
    font-family: var(--display);
    font-weight: 600;
    font-size: 17px;
    line-height: 1.2;
  }
  .dr-wcount {
    font-size: 13px;
    color: var(--muted);
  }
  .dr-wcount .mono {
    color: var(--text);
  }
  .dr-wsub {
    font-size: 12px;
    color: var(--faint);
  }
  .dr-label {
    margin: 14px 12px 4px;
    font-size: 11px;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--faint);
    font-weight: 600;
  }
  .dr-top {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .dr-name {
    font-weight: 600;
    font-size: 14px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dr-count {
    margin-left: auto;
    flex: none;
    font-size: 12px;
    color: var(--text);
  }
  .dr-of {
    color: var(--faint);
  }
  .dr-bar {
    display: block;
    height: 3px;
    border-radius: 999px;
    background: var(--line-2);
    overflow: hidden;
  }
  .dr-fill {
    display: block;
    height: 100%;
    border-radius: 999px;
    background: var(--accent);
  }
  .dr-sub {
    font-size: 12px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .drc {
    display: flex;
    gap: 6px;
    overflow-x: auto;
    padding: 2px 0 4px;
    scrollbar-width: none;
  }
  .drc::-webkit-scrollbar {
    display: none;
  }
  .drc-chip {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 7px;
    min-height: 32px;
    padding: 0 12px;
    border-radius: 999px;
    border: 1px solid #362f29;
    background: transparent;
    font-size: 12.5px;
    color: var(--muted);
    cursor: pointer;
    white-space: nowrap;
  }
  .drc-chip .mono {
    font-size: 11px;
    color: var(--faint);
  }
  .drc-chip:hover {
    color: var(--text);
  }
  .drc-chip.on {
    background: var(--line);
    color: var(--text);
    border-color: color-mix(in srgb, var(--accent) 55%, #484039);
  }
  .drc-chip.on .mono {
    color: var(--accent);
  }
</style>
