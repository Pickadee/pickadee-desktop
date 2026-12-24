<script lang="ts">
  // The accent swatches (Settings' General, the first run's Culling step): a radio group. A click
  // picks one; the arrow keys move the pick and Home and End go to the ends, as in any radio
  // group; Tab reaches the picked one only. `onpick` applies it (and Settings saves it).
  import { ACCENTS, accentOf } from "../lib/router.svelte";

  let { value, labelledby, onpick }: { value: string; labelledby: string; onpick: (color: string) => void } = $props();

  let buttons = $state<HTMLButtonElement[]>([]);
  /** The picked swatch: an accent no longer offered shows as the one the app uses for it. */
  const at = $derived(ACCENTS.findIndex((a) => a.color === accentOf(value)));

  function key(e: KeyboardEvent) {
    const n = ACCENTS.length;
    const from = Math.max(0, at);
    const to =
      e.key === "ArrowRight" || e.key === "ArrowDown"
        ? (from + 1) % n
        : e.key === "ArrowLeft" || e.key === "ArrowUp"
          ? (from - 1 + n) % n
          : e.key === "Home"
            ? 0
            : e.key === "End"
              ? n - 1
              : -1;
    if (to < 0) return;
    e.preventDefault();
    onpick(ACCENTS[to].color);
    buttons[to]?.focus();
  }
</script>

<div class="swatches" role="radiogroup" aria-labelledby={labelledby}>
  {#each ACCENTS as a, i (a.color)}
    <button
      type="button"
      class="swatch"
      class:on={i === at}
      style:--swatch={a.color}
      role="radio"
      aria-checked={i === at}
      aria-label={a.name}
      title={a.name}
      tabindex={i === Math.max(0, at) ? 0 : -1}
      bind:this={buttons[i]}
      onclick={() => onpick(a.color)}
      onkeydown={key}
    ></button>
  {/each}
</div>

<style>
  .swatches {
    display: flex;
    gap: 10px;
  }
  .swatch {
    width: 26px;
    height: 26px;
    border-radius: 50%;
    border: 0;
    padding: 0;
    background: var(--swatch);
    cursor: pointer;
  }
  /* Rings on the forms' card background. */
  .swatch.on {
    box-shadow:
      0 0 0 2px var(--card),
      0 0 0 4px var(--text);
  }
</style>
