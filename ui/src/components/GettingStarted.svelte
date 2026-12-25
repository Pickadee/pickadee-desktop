<script lang="ts">
  // Home's Getting started (plan shell-a, the mockup's `.k-strip` with `.k-gs`): "Getting started ·
  // 2 of 4 done", four items ticked as they come true, and a × that hides it for good.
  // 1. Connect your NAS: it is reachable and Pickadee found events there, or the catalog already holds
  //    events found there (an existing user's first start of this version).
  // 2. Check the engine: it has a detector and a species model, or is idle with nothing waiting.
  // 3. Cull one burst: some event's Cull step has progress.
  // 4. Confirm your rejects: some event's Rejects step is done.
  // The next item (the first not ticked) is ringed in the accent; ticked ones are struck through.
  // It hides once all four are ticked; in the app that is for good too, so a NAS out of reach later
  // doesn't bring it back (on the developer server each scenario starts afresh). It shows only once
  // the NAS's status (Home's, kept up to date) is read and Pickadee isn't listing the NAS, and the
  // engine's (the shared watch) is settled, not starting (`gettingStartedReady`): before that it
  // would show items unticked that are done.
  import { onMount } from "svelte";
  import { inApp } from "../lib/api";
  import type { EventCard, NasStatus } from "../lib/api";
  import { run } from "../lib/app.svelte";
  import { engine } from "../lib/engine.svelte";
  import { gettingStarted, gettingStartedReady } from "../lib/library";

  let { events, nas, nasRead }: { events: EventCard[]; nas: NasStatus | null; nasRead: boolean } = $props();

  const KEY = "pickadee.gettingStarted";

  function readHidden(): boolean {
    try {
      return localStorage.getItem(KEY) === "hidden";
    } catch {
      return false;
    }
  }

  let hidden = $state(readHidden());

  export function hide() {
    hidden = true;
    try {
      localStorage.setItem(KEY, "hidden");
    } catch {
      /* storage unavailable: hidden for this session */
    }
  }

  onMount(() => engine.watch());

  const done = $derived(gettingStarted(events, nas, engine.status));
  const items = $derived([
    { label: "Choose your library", done: done.nas },
    { label: "Check the engine", done: done.engine },
    { label: "Cull one burst · K keeps, X rejects", done: done.cull },
    { label: "Confirm your rejects", done: done.rejects },
  ]);
  const ticked = $derived(items.filter((i) => i.done).length);
  const next = $derived(items.findIndex((i) => !i.done));
  const ready = $derived(nasRead && engine.loaded && gettingStartedReady(nas, engine.status));

  // Everything done: in the app it stays hidden from now on.
  $effect(() => {
    if (ready && ticked === items.length && inApp && !hidden) hide();
  });
</script>

{#if ready && !hidden && ticked < items.length}
  <section class="gs" aria-labelledby="gs-title">
    <div class="gs-t">
      <h2 id="gs-title">Getting started</h2>
      <span>{ticked} of {items.length} done</span>
    </div>
    <ol class="gs-steps">
      {#each items as item, i (item.label)}
        <li class="gs-step" class:ok={item.done} class:next={i === next}>
          <span class="tick" aria-hidden="true">
            {#if item.done}
              <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"
                ><path d="M5 12.5l4.5 4.5L19 7.5"></path></svg
              >
            {/if}
          </span>
          {#if item.done}<span class="sr">Done:</span>{/if}
          {item.label}
        </li>
      {/each}
    </ol>
    <button class="x" type="button" title="Hide" aria-label="Hide Getting started" onclick={() => run("events.hideGuide")}>
      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"
        ><path d="M6 6l12 12M18 6 6 18"></path></svg
      >
    </button>
  </section>
{/if}

<style>
  .gs {
    display: flex;
    align-items: center;
    gap: 16px 24px;
    padding: 12px 14px 12px 16px;
    border-radius: 12px;
    border: 1px solid var(--line-2);
    background: var(--card);
  }
  .gs-t {
    flex: none;
    display: flex;
    flex-direction: column;
    line-height: 1.35;
  }
  .gs-t h2 {
    margin: 0;
    font-weight: 600;
    font-size: 13.5px;
  }
  .gs-t span {
    font-size: 12.5px;
    color: var(--muted);
  }
  .gs-steps {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 8px 18px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .gs-step {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12.5px;
    color: var(--muted);
    white-space: nowrap;
  }
  .gs-step.ok {
    color: var(--faint);
    text-decoration: line-through;
    text-decoration-color: var(--line-3);
  }
  .gs-step.next {
    color: var(--text);
  }
  .tick {
    flex: none;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    box-sizing: border-box;
    border-radius: 50%;
    border: 1px solid var(--line-3);
  }
  .gs-step.ok .tick {
    border-color: transparent;
    background: color-mix(in srgb, var(--ok) 20%, transparent);
    color: var(--ok);
  }
  .gs-step.next .tick {
    border-color: var(--accent);
  }
  .x {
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
    color: var(--faint);
    cursor: pointer;
  }
  .x:hover {
    background: var(--line-2);
    color: var(--text);
  }
</style>
