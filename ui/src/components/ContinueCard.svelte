<script lang="ts">
  // One event in Home's Continue row (plan shell-a, the mockup's `.k-ccard`): a 96×64 cover, the
  // name, how far its cull is in the accent ("38 of 87 decided"), its days and one thin bar. The whole card opens the event at its checkpoint; its title holds the whole name and
  // step. A narrow card (three side by side in a 1024 px window) has a smaller cover and tighter
  // padding, and its step may take two lines.
  import type { EventCard } from "../lib/api";
  import { dayRange, eventTitle } from "../lib/format";
  import { decidedOf } from "../lib/library";
  import Cover from "./Cover.svelte";

  let { event, onopen }: { event: EventCard; onopen: (e: EventCard) => void } = $props();

  const title = $derived(eventTitle(event));
  const decided = $derived(decidedOf(event));
  const stepText = $derived(decided.text);
</script>

<!-- The title has what a narrow card may cut: the whole name and step. -->
<button class="cc" type="button" title={[title, stepText].filter(Boolean).join(" · ")} onclick={() => onopen(event)}>
  <span class="cc-in">
    <span class="cc-cover"><Cover id={event.cover} orientation={event.coverOrientation} alt="" ratio="3 / 2" /></span>
    <span class="cc-t">
      <span class="cc-n">{title}</span>
      {#if stepText}<span class="cc-s">{stepText}</span>{/if}
      <span class="cc-d">{dayRange(event.firstDay, event.lastDay)}</span>
      <span class="cc-bar" aria-hidden="true"><i style:width="{Math.round(decided.share * 100)}%"></i></span>
    </span>
  </span>
</button>

<style>
  .cc {
    container-type: inline-size;
    box-sizing: border-box;
    display: block;
    min-width: 0;
    width: 100%;
    padding: 0;
    border-radius: 12px;
    border: 1px solid var(--line-2);
    background: var(--card);
    color: var(--text);
    text-align: left;
    cursor: pointer;
    transition: border-color 0.12s;
  }
  .cc:hover {
    border-color: var(--line-3);
  }
  .cc-in {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 10px;
  }
  .cc-cover {
    flex: none;
    width: 96px;
    height: 64px;
    border-radius: 8px;
    overflow: hidden;
  }
  .cc-t {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .cc-n,
  .cc-s,
  .cc-d {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cc-n {
    font: 600 14px/1.2 var(--display);
  }
  .cc-s {
    font-size: 12px;
    color: var(--accent);
  }
  .cc-d {
    font-size: 11.5px;
    color: var(--faint);
  }
  /* One thin bar: the share decided. */
  .cc-bar {
    display: block;
    height: 3px;
    margin-top: 4px;
    border-radius: 999px;
    background: var(--line-2);
    overflow: hidden;
  }
  .cc-bar i {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  @container (max-width: 300px) {
    .cc-in {
      gap: 10px;
      padding: 8px;
    }
    .cc-cover {
      width: 64px;
      height: 44px;
      border-radius: 6px;
    }
    /* The step may take two lines rather than lose its end. */
    .cc-s {
      white-space: normal;
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 2;
      line-clamp: 2;
    }
  }
</style>
