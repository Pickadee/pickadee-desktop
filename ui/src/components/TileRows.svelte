<script module lang="ts">
  /** Grids to measure again after a scroll: once a frame for them all, however many scenes. */
  const toMeasure = new Set<() => void>();
  let frame = 0;
  function measureSoon(fn: () => void) {
    toMeasure.add(fn);
    frame ||= requestAnimationFrame(() => {
      frame = 0;
      const fns = [...toMeasure];
      toMeasure.clear();
      for (const f of fns) f();
    });
  }
</script>

<script lang="ts">
  // A grid of Cull's grid view that builds only the tiles near the screen (fast-events stage A,
  // spec §5.4; the arithmetic is lib/window.ts): rows within two screens of the view are tiles,
  // the rest is padding of their height, so a 2,600-photo event holds about as many tiles as a
  // 300-photo one and the scrollbar is as before. The rows of the photos in `keep` (the focused
  // tile, the selected one) are built wherever they are, a spacer standing for the rows between,
  // so keyboard focus isn't lost as the grid scrolls. EventGrid gives the scroller and its scroll.
  // `aim` is the photo to bring to the middle when the grid opens or `aim` changes (the photo
  // view's), never when the tiles move under it.
  import { onDestroy, tick, type Snippet } from "svelte";
  import type { GridTile } from "../lib/grid";
  import { rowsOf, scrollFor, windowOf, withRows } from "../lib/window";

  interface Props {
    tiles: GridTile[];
    scroller: HTMLElement | undefined;
    /** The scroller's scrollTop and height, px. */
    scroll: number;
    view: number;
    /** The tiles' least width, px (GRID_SIZES). */
    min: number;
    label: string;
    aim: number | null;
    /** Photos whose rows stay built wherever the grid is scrolled. */
    keep?: number[];
    tile: Snippet<[GridTile]>;
  }
  let { tiles, scroller, scroll, view, min, label, aim, keep = [], tile }: Props = $props();

  let el = $state<HTMLElement | undefined>();
  let width = $state(0);
  /** Where this grid starts in the scroller, px. */
  let top = $state(0);
  function measure() {
    if (el && scroller) top = el.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop;
  }
  // Read again as the size or the tiles change, at once.
  $effect(() => {
    void width;
    void view;
    void tiles.length;
    measure();
  });
  // And as the grid scrolls, since what is above may have changed (a scene folded): `top` doesn't
  // move with the scroll itself, so once a frame is enough.
  $effect(() => {
    void scroll;
    measureSoon(measure);
  });
  onDestroy(() => toMeasure.delete(measure));

  const rows = $derived(rowsOf(width, min));
  const win = $derived(windowOf(tiles.length, rows, top, scroll, view));
  const kept = $derived(keep.length ? tiles.flatMap((t, i) => (keep.includes(t.id) ? [i] : [])) : []);
  const layout = $derived(withRows(tiles.length, rows, win, kept));
  /**
   * The tiles built and the spacers between their runs, as one list: a tile keeps its element
   * when the runs join or part (focus stays on it).
   */
  const built = $derived(
    layout.parts.flatMap((p, k) => [
      ...(k ? [{ gap: p.space, key: `gap:${layout.parts[k - 1].to}` }] : []),
      ...tiles.slice(p.from, p.to).map((t) => ({ t, key: t.role + t.id })),
    ]),
  );

  let aimed: number | null | undefined = undefined;
  $effect(() => {
    if (!scroller || width === 0 || view === 0 || aim === aimed) return;
    aimed = aim;
    const id = aim;
    // Once the DOM has this width's padding: until then the scroller may be too short to go there.
    void tick().then(() => {
      const i = id === null ? -1 : tiles.findIndex((t) => t.id === id);
      if (i < 0 || !scroller) return;
      measure();
      scroller.scrollTop = scrollFor(i, rows, top, view);
    });
  });
</script>

<div
  class="ggrid"
  bind:this={el}
  bind:clientWidth={width}
  role="listbox"
  aria-multiselectable="true"
  aria-label={label}
  style:--tile-min="{min}px"
  style:padding-top="{layout.before}px"
  style:padding-bottom="{layout.after}px"
>
  {#each built as b (b.key)}{#if "t" in b}{@render tile(b.t)}{:else}<div class="gspace" aria-hidden="true" style:height="{b.gap}px"></div>{/if}{/each}
</div>

<style>
  .ggrid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--tile-min), 1fr));
    gap: 6px;
  }
  /* The rows between two runs of built tiles: a grid row of its own across every column. */
  .gspace {
    grid-column: 1 / -1;
  }
</style>
