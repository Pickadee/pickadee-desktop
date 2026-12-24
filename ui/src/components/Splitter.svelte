<script lang="ts">
  // A panel edge the user drags to resize what is on either side (Cull's rail, inspector, piles and
  // the line between Keep and Reject). The parent keeps the size: `onstart` when a drag begins,
  // `ondrag` with how far the pointer has moved since (px, along the axis), `ondone` when it ends.
  // A double-click puts the default back. Focused, the arrow keys move it 16 px (Shift: 64).
  interface Props {
    /** "x": a vertical edge that moves sideways; "y": a horizontal one that moves up and down. */
    axis: "x" | "y";
    label: string;
    onstart: () => void;
    ondrag: (delta: number) => void;
    ondone: () => void;
    onreset: () => void;
  }
  let { axis, label, onstart, ondrag, ondone, onreset }: Props = $props();

  let from: number | null = $state(null);

  function down(e: PointerEvent) {
    if (e.button !== 0) return;
    e.preventDefault();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    from = axis === "x" ? e.clientX : e.clientY;
    onstart();
  }
  function move(e: PointerEvent) {
    if (from === null) return;
    ondrag((axis === "x" ? e.clientX : e.clientY) - from);
  }
  function up() {
    if (from === null) return;
    from = null;
    ondone();
  }
  function key(e: KeyboardEvent) {
    const back = axis === "x" ? "ArrowLeft" : "ArrowUp";
    const on = axis === "x" ? "ArrowRight" : "ArrowDown";
    if (e.key !== back && e.key !== on) return;
    // The arrows move the splitter, not the photo or the burst (Cull's keys).
    e.preventDefault();
    e.stopPropagation();
    onstart();
    ondrag((e.key === on ? 1 : -1) * (e.shiftKey ? 64 : 16));
    ondone();
  }
</script>

<!-- A focusable separator is a widget in ARIA (it moves with the arrow keys), which Svelte's check doesn't know. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  class="splitter {axis}"
  class:dragging={from !== null}
  role="separator"
  aria-orientation={axis === "x" ? "vertical" : "horizontal"}
  aria-label={label}
  title="{label} · double-click resets"
  tabindex="0"
  onpointerdown={down}
  onpointermove={move}
  onpointerup={up}
  onpointercancel={up}
  onlostpointercapture={up}
  ondblclick={onreset}
  onkeydown={key}
>
  <span class="grip"></span>
</div>
{#if from !== null}
  <!-- While dragging, the whole window shows the resize cursor and nothing gets selected. -->
  <div class="veil {axis}"></div>
{/if}

<style>
  .splitter {
    position: relative;
    flex: none;
    z-index: 4;
    outline: none;
  }
  .splitter.x {
    width: 12px;
    cursor: col-resize;
  }
  .splitter.y {
    height: 12px;
    cursor: row-resize;
  }
  .splitter::after {
    content: "";
    position: absolute;
    background: transparent;
    border-radius: 2px;
    transition: background 0.12s;
  }
  .splitter.x::after {
    left: 5px;
    width: 2px;
    top: 8px;
    bottom: 8px;
  }
  .splitter.y::after {
    top: 5px;
    height: 2px;
    left: 8px;
    right: 8px;
  }
  .splitter:hover::after,
  .splitter:focus-visible::after,
  .splitter.dragging::after {
    background: var(--accent);
  }
  .grip {
    position: absolute;
    border-radius: 3px;
    background: var(--line-3);
    opacity: 0;
    transition: opacity 0.12s;
    pointer-events: none;
  }
  .x .grip {
    left: 3px;
    top: 50%;
    width: 6px;
    height: 28px;
    margin-top: -14px;
  }
  .y .grip {
    top: 3px;
    left: 50%;
    height: 6px;
    width: 28px;
    margin-left: -14px;
  }
  .splitter:hover .grip,
  .splitter.dragging .grip {
    opacity: 1;
  }
  .veil {
    position: fixed;
    inset: 0;
    z-index: 100;
    user-select: none;
  }
  .veil.x {
    cursor: col-resize;
  }
  .veil.y {
    cursor: row-resize;
  }
</style>
