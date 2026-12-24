<script lang="ts">
  // Beside a card's box while the pointer or the keyboard is on it: the import's times,
  // how many photos are copied and analysed, the size and the speed. A click on the box opens the
  // drawer, which has the rest. Fixed, since the sidebar cuts what leaves it: `x` and `bottom` are
  // its left and bottom edges on the screen.
  import { card, type Slot } from "../lib/card.svelte";
  import { analysisOf } from "../lib/engine";
  import { engine } from "../lib/engine.svelte";
  import { count, plural } from "../lib/format";
  import { brings, countOf, drive } from "../lib/importing";
  import CopySpeed from "./CopySpeed.svelte";
  import CountMeter from "./CountMeter.svelte";
  import ImportTimeline from "./ImportTimeline.svelte";

  let { slot, id, x, bottom }: { slot: Slot; id: string; x: number; bottom: number } = $props();

  $effect(() => engine.watch());
  const phase = $derived(card.phase(slot));
  const copied = $derived(countOf(slot));
  const work = $derived(analysisOf(engine.status));
</script>

<div class="peek" {id} role="tooltip" style:left="{x}px" style:bottom="{bottom}px">
  <div class="head">
    <b>{brings(slot)}</b>
    <span>From {drive(slot.path)}</span>
  </div>
  <div class="time"><ImportTimeline time={slot.time} /></div>
  {#if phase !== "waiting"}
    <div class="part">
      <CountMeter label={copied.label} text={copied.text} pct={copied.pct} small />
      {#if phase === "copying"}<CopySpeed progress={slot.progress} />{/if}
    </div>
    {#if work}<CountMeter label="Analysed" text="{count(work.analysed)} of {plural(work.total, 'photo')}" pct={work.pct} small />{/if}
  {/if}
</div>

<style>
  .peek {
    position: fixed;
    z-index: 22;
    box-sizing: border-box;
    width: 380px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 16px;
    border-radius: 12px;
    background: var(--card);
    border: 1px solid var(--line-3);
    box-shadow: 0 16px 40px rgba(0, 0, 0, 0.5);
    /* It only tells: the box under the pointer stays the thing to click. */
    pointer-events: none;
  }
  .head {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .head b {
    font: 600 16px/1.2 var(--display);
  }
  .head span {
    font-size: 13px;
    color: var(--muted);
  }
  /* Its words under the bar stay clear of the next count. */
  .time:not(:last-child) {
    margin-bottom: 8px;
  }
  .part {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
</style>
