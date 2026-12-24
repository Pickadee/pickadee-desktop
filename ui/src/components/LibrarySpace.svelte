<script lang="ts">
  // The library chip's panel (LibrarySpace.dc.html on the canvas): how much is
  // free and how full the disk is, what fills it (photos, videos, rejects, the other files), what
  // was shot in the last 30 days, and the events whose rejects take the most: one opens on its
  // Rejected filter. The title bar opens it under the chip and looks at the folder again then.
  // Away, it says so and since when, with the figures as last seen; a disk that gives no size has
  // no bar and no "Other files". Esc or a click elsewhere closes it, and the focus goes back to
  // the chip.
  import { onMount } from "svelte";
  import type { StorageStatus } from "../lib/api";
  import { eventTitle, size } from "../lib/format";
  import { router } from "../lib/router.svelte";
  import { diskSize, fillOf, LEVEL_COLOR, mostRejects, spaceParts } from "../lib/space";
  import { space } from "../lib/space.svelte";
  import { tabs } from "../lib/tabs.svelte";

  let {
    status,
    away,
    chip,
    onclose,
  }: {
    status: StorageStatus | null;
    /** Why the folder is away and since when; null while it answers. */
    away: string | null;
    /** The chip: the panel hangs under its right edge, and a click on it isn't one elsewhere. */
    chip: HTMLElement | undefined;
    onclose: (toChip: boolean) => void;
  } = $props();

  const COLOR = { photos: "var(--accent)", videos: "var(--space-videos)", rejects: "var(--reject)", other: "var(--space-other)" };

  const disk = $derived(status?.disk ?? null);
  const fill = $derived(fillOf(disk));
  const parts = $derived(space.sizes ? spaceParts(space.sizes, disk) : []);
  const most = $derived(space.sizes ? mostRejects(space.sizes) : []);

  const WIDTH = 340;
  let panel: HTMLElement | undefined = $state();
  let left = $state(0);
  let width = $state(WIDTH);
  /** Under the chip's right edge, never past the window's. */
  function put() {
    width = Math.min(WIDTH, window.innerWidth - 16);
    const right = chip?.getBoundingClientRect().right ?? window.innerWidth;
    left = Math.max(8, Math.min(right, window.innerWidth - 8) - width);
  }
  // The chip changes width as the free space shows or goes.
  $effect(() => {
    void status;
    put();
  });

  onMount(() => {
    space.refresh();
    panel?.focus();
  });

  function openRejects(event: number) {
    router.rejectsOf = event;
    router.closeSettings();
    onclose(false);
    tabs.open(event);
  }

  function onkeydown(e: KeyboardEvent) {
    // Keys typed here never reach Cull's shortcuts.
    e.stopPropagation();
    if (e.key !== "Escape") return;
    e.preventDefault();
    onclose(true);
  }

  function outside(e: PointerEvent) {
    const at = e.target as Node;
    if (!panel?.contains(at) && !chip?.contains(at)) onclose(false);
  }
</script>

<svelte:window onpointerdown={outside} onresize={put} />

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="space" role="dialog" aria-label="Library disk" tabindex="-1" bind:this={panel} style:left="{left}px" style:width="{width}px" {onkeydown}>
  {#if away}
    <p class="away">{away}{#if fill}<span>When last seen:</span>{/if}</p>
  {/if}
  {#if disk && fill}
    <div class="sum">
      <span class="ls-free">{size(disk.free)} free</span>
      <span class="ls-total">of {diskSize(disk.total)}</span>
      <span class="ls-full" style:color={away ? "var(--faint)" : LEVEL_COLOR[fill.level]}>{fill.pct}% full</span>
    </div>
    {#if parts.length > 0}
      <div class="ls-bar" class:seen={away !== null} aria-hidden="true">
        {#each parts as p (p.key)}
          {#if p.bytes > 0}<span style:flex-basis="{p.share}%" style:background={COLOR[p.key]}></span>{/if}
        {/each}
      </div>
    {/if}
  {/if}
  {#if space.sizes}
    <div class="ls-rows">
      {#each parts as p (p.key)}
        <div class="ls-row">
          <span class="ls-dot" aria-hidden="true" style:background={COLOR[p.key]}></span>
          <span class="ls-name">{p.name}</span>
          <span class="ls-num">{p.bytes > 0 ? size(p.bytes) : "0 GB"}</span>
        </div>
      {/each}
    </div>
    <div class="ls-row recent">
      <span class="ls-name">Shot in the last 30 days</span>
      <span class="ls-num">{space.sizes.recent > 0 ? size(space.sizes.recent) : "0 GB"}</span>
    </div>
    {#if most.length > 0}
      <div class="most">
        <span class="most-h">Most rejects</span>
        {#each most as e (e.event)}
          <button type="button" title="Open {eventTitle(e)} on its rejects" onclick={() => openRejects(e.event)}>
            <span class="ls-ev">{eventTitle(e)}</span>
            <span class="ls-rej">{size(e.rejects)}</span>
          </button>
        {/each}
      </div>
    {/if}
  {/if}
</div>

<style>
  .space {
    --space-videos: #9e7d5a;
    --space-other: #6c6259;
    position: fixed;
    top: calc(var(--titlebar-h) + 6px);
    /* Over the page, the import drawer and Settings (30). */
    z-index: 45;
    box-sizing: border-box;
    max-height: calc(100vh - var(--titlebar-h) - 14px);
    overflow-y: auto;
    padding: 18px;
    border-radius: 14px;
    background: var(--panel);
    border: 1px solid var(--line-3);
    box-shadow: 0 18px 48px rgba(0, 0, 0, 0.5);
    display: flex;
    flex-direction: column;
    gap: 14px;
    font-size: 13px;
  }
  .space:focus {
    outline: none;
  }
  .away {
    margin: 0;
    color: var(--muted);
    line-height: 1.45;
    overflow-wrap: anywhere;
  }
  .away span {
    display: block;
    margin-top: 8px;
    color: var(--faint);
  }
  .sum {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 4px 8px;
  }
  .ls-free {
    font: 600 24px/1 var(--display);
    letter-spacing: -0.01em;
  }
  .ls-total {
    color: var(--faint);
  }
  .ls-full {
    margin-left: auto;
    font-weight: 600;
  }
  .ls-bar {
    display: flex;
    gap: 2px;
    height: 10px;
    border-radius: 999px;
    background: var(--line-2);
    overflow: hidden;
  }
  /* As last seen, not as it is. */
  .ls-bar.seen {
    opacity: 0.55;
  }
  .ls-bar span {
    flex: 0 0 0;
  }
  .ls-rows {
    display: flex;
    flex-direction: column;
    gap: 7px;
  }
  .ls-row {
    display: flex;
    align-items: center;
    gap: 9px;
  }
  .ls-dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 2px;
  }
  .ls-name {
    flex: 1 1 auto;
    color: var(--muted);
  }
  .ls-num {
    font-variant-numeric: tabular-nums;
  }
  .recent {
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }
  .most {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .most-h {
    margin-bottom: 2px;
    font-size: 12px;
    color: var(--faint);
  }
  .most button {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    box-sizing: border-box;
    min-height: 34px;
    padding: 0 10px;
    border: 0;
    border-radius: 8px;
    background: var(--card);
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .most button:hover {
    background: var(--hover);
  }
  .ls-ev {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ls-rej {
    color: var(--reject);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
</style>
