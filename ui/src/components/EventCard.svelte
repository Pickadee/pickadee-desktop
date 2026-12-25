<script lang="ts">
  // One event on Home, ported from the mockup (Main.dc.html, `.ev`). The whole card opens the event.
  // An event with no cover yet has a folder placeholder; one with no photo says so and has no bar; one whose folder isn't found keeps its cover, faded, and has no bar: "Folder not
  // found" with "Locate folder…", or a folder it may have moved to with Relink and "Not this one", or
  // "Its drive isn’t connected". One bar
  // for the share decided, and "3 of 360 decided" under it (no steps, no write badge: the user,
  // 22 Nov 2026); "N kept" only once something is. `onanalyse`: a found event not analysed yet
  // offers "Analyse".
  // `onremove`: "Remove from Pickadee" (removal.svelte.ts), on the cover under the pointer.
  // `size`: what the event takes on disk, at the end of the date's line, and what its rejects take
  // at the end of the decided line, from 1 GB up; `asLastSeen` while the library is away:
  // they go faint and the card's title says so.
  import { tick } from "svelte";
  import * as api from "../lib/api";
  import type { EventCard, EventSize } from "../lib/api";
  import { count, dayRange, plural, size as bytes } from "../lib/format";
  import { decidedOf } from "../lib/library";
  import { offerLine } from "../lib/relink";
  import { relinking } from "../lib/relinking.svelte";
  import { REJECTS_SHOWN_FROM } from "../lib/space";
  import Cover from "./Cover.svelte";

  let {
    event,
    size,
    asLastSeen = false,
    onopen,
    onanalyse,
    onremove,
  }: {
    event: EventCard;
    size?: EventSize;
    asLastSeen?: boolean;
    onopen: (e: EventCard) => void;
    onanalyse?: (e: EventCard) => void;
    /** "Remove from Pickadee" on the cover's bottom left, under the pointer. */
    onremove?: (e: EventCard) => void;
  } = $props();

  const decided = $derived(decidedOf(event));
  const rejects = $derived(size && size.rejects >= REJECTS_SHOWN_FROM ? bytes(size.rejects) : null);
  const dates = $derived(dayRange(event.firstDay, event.lastDay));
  const found = $derived(event.origin === "found");
  const unread = $derived(found && event.readAt === null && event.photos === 0);
  /** No photo in it (not a folder waiting to be read). */
  const empty = $derived(event.photos === 0 && !unread && !event.missing);
  const line = $derived(unread ? "In the library · not read yet" : decided.text);
  const offer = $derived(event.away ? null : event.offer);

  /** Relink or "Not this one" is running; why the last one failed. */
  let busy = $state(false);
  let card: HTMLElement | undefined = $state();
  let failed = $state<{ offer: number; why: string } | null>(null);
  async function answer(id: number, what: (offer: number) => Promise<void>) {
    busy = true;
    failed = null;
    try {
      await what(id);
      await relinking.changed();
    } catch (e) {
      failed = { offer: id, why: String(e) };
    } finally {
      busy = false;
      await tick();
      // The button pressed was disabled, or is gone: the keyboard stays on this card.
      if (document.activeElement === document.body) card?.querySelector<HTMLElement>(".ev-open")?.focus();
    }
  }
</script>

<article class="ev" class:missing={event.missing} bind:this={card}>
  <div class="ev-cover">
    {#if event.cover === null && !event.missing}
      <!-- No photo read yet (or none at all): a folder. -->
      <div class="ev-folder" aria-hidden="true">
        <svg width="34" height="34" viewBox="0 0 24 24" fill="none"
          ><path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.2h7a2 2 0 0 1 2 2v7.8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"
          ></path></svg
        >
      </div>
    {:else}
      <!-- A missing event's cover too: kept on this computer it shows, else the plain dark box. -->
      <Cover id={event.cover} orientation={event.coverOrientation} alt="Cover of {event.name || dates}" ratio="16 / 10" lazy />
      {#if event.days > 1}<span class="ev-badge">{found ? `${event.days} shoot days` : `Joined · ${event.days} shoot days`}</span>{/if}
    {/if}
    {#if found && !event.analyse && !event.missing && event.photos > 0 && onanalyse}
      <button class="ev-analyse" type="button" title="Analyse its photos now, without opening it" onclick={() => onanalyse(event)}>Analyse</button>
    {/if}
    {#if onremove}
      <button
        class="ev-remove"
        type="button"
        title="Remove from Pickadee: its photos stay where they are, untouched"
        aria-label="Remove {event.name || dates} from Pickadee"
        onclick={() => onremove(event)}
      >
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
          ><path d="M3 12s3.3-6 9-6c1.6 0 3 .5 4.2 1.2M21 12s-3.3 6-9 6c-1.6 0-3-.5-4.2-1.2"></path><path d="M4 4l16 16"></path></svg
        >
      </button>
    {/if}
  </div>
  <div class="ev-body">
    <span class="ev-date"
      ><span>{event.name ? dates : "No name yet"}</span>{#if size && size.bytes > 0}<span
          class="ev-size"
          class:seen={asLastSeen}>{bytes(size.bytes)}</span
        >{/if}</span
    >
    <h3 class="ev-name">
      <button class="ev-open" type="button" title={asLastSeen && size && size.bytes > 0 ? "Sizes when the library was last seen" : undefined} onclick={() => onopen(event)}>{event.name || dates}</button>
    </h3>
    {#if event.missing}
      <span class="ev-status">
        {#if offer}Moved to <code>{offer.folder}</code>?{:else}{event.away ? "Its drive isn’t connected" : "Folder not found"}{/if}
      </span>
      {#if offer}
        {#if failed?.offer === offer.id}
          <span class="ev-meta err" role="alert">{failed.why}</span>
        {:else}
          <span class="ev-meta">{offerLine(offer)}</span>
        {/if}
        <div class="ev-find">
          <button class="btn btn-primary" type="button" disabled={busy} onclick={() => answer(offer.id, api.acceptOffer)}>Relink</button>
          <button class="btn btn-ghost" type="button" disabled={busy} onclick={() => answer(offer.id, api.refuseOffer)}>Not this one</button>
        </div>
      {:else if !event.away}
        <div class="ev-find">
          <button class="btn btn-ghost" type="button" onclick={() => relinking.ask(event)}>Locate folder…</button>
        </div>
      {/if}
    {:else if empty}
      <span class="ev-meta">{event.videos > 0 ? plural(event.videos, "video") : found ? "No photos in its folder" : "No photos yet"}</span>
    {:else}
      <!-- "1 kept · 4 videos": the videos only on an event that has some. -->
      {#if event.keepers > 0 || event.videos > 0}<span class="ev-meta"
          >{[event.keepers > 0 ? `${count(event.keepers)} kept` : "", event.videos > 0 ? plural(event.videos, "video") : ""]
            .filter(Boolean)
            .join(" · ")}</span
        >{/if}
    {/if}
    <!-- An empty folder has nothing to decide. -->
    {#if !empty && !event.missing}
      {#if !unread}<span class="ev-bar" aria-hidden="true"><i style:width="{Math.round(decided.share * 100)}%"></i></span>{/if}
      <span class="ev-row">
        <span class="ev-status" class:cur={!unread && decided.share < 1}>{line}</span>
        {#if rejects}<span class="ev-rej" class:seen={asLastSeen}>{rejects} rejected</span>{/if}
      </span>
    {/if}
  </div>
</article>

<style>
  .ev {
    position: relative;
    transition: border-color 0.12s;
  }
  .ev:hover {
    border-color: var(--line-3);
  }
  .ev:has(.ev-open:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .ev-open {
    all: unset;
    cursor: pointer;
  }
  /* The name's button covers the whole card, so the card is one click target. */
  .ev-open::after {
    content: "";
    position: absolute;
    inset: 0;
  }
  .ev-open:focus-visible {
    outline: none;
  }
  /* A folder with no cover yet: a quiet ground, no accent. */
  .ev-folder {
    aspect-ratio: 16 / 10;
    display: grid;
    place-items: center;
    color: var(--faint);
    background:
      repeating-linear-gradient(135deg, transparent 0 14px, rgba(255, 255, 255, 0.025) 14px 15px),
      linear-gradient(160deg, #171412, #0f0d0c);
  }
  /* The date, and the event's size at the line's end. */
  .ev-date {
    display: flex;
    justify-content: space-between;
    gap: 10px;
  }
  .ev-size {
    white-space: nowrap;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .ev-row {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 2px 10px;
  }
  .ev-rej {
    margin-left: auto;
    font-size: 13px;
    font-weight: 500;
    color: var(--reject);
    font-variant-numeric: tabular-nums;
  }
  .ev-size.seen,
  .ev-rej.seen {
    color: var(--faint);
  }
  /* The share decided: one bar (no steps). */
  .ev-bar {
    display: block;
    height: 4px;
    margin-top: 10px;
    border-radius: 999px;
    background: var(--line-2);
    overflow: hidden;
  }
  .ev-bar i {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  /* On the cover's bottom right, above the card-wide button so it can be pressed on its own. */
  .ev-analyse {
    position: absolute;
    right: 12px;
    bottom: 12px;
    z-index: 1;
    padding: 5px 11px;
    border-radius: 999px;
    border: 1px solid transparent;
    background: rgba(14, 12, 11, 0.82);
    color: var(--text);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
  }
  .ev-analyse:hover {
    border-color: color-mix(in srgb, var(--accent) 60%, transparent);
    color: var(--accent);
  }
  /* Shown on the card under the pointer (or the keyboard), so a hundred cards don't all shout it. */
  .ev-analyse {
    opacity: 0;
    transition: opacity 0.12s;
  }
  .ev:hover .ev-analyse,
  .ev:focus-within .ev-analyse {
    opacity: 1;
  }
  /* "Remove from Pickadee" on the cover's bottom left, shown as Analyse is. */
  .ev-remove {
    position: absolute;
    left: 12px;
    bottom: 12px;
    z-index: 1;
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border-radius: 999px;
    border: 1px solid transparent;
    background: rgba(14, 12, 11, 0.82);
    color: var(--muted);
    cursor: pointer;
    opacity: 0;
    transition: opacity 0.12s;
  }
  .ev-remove:hover {
    border-color: color-mix(in srgb, var(--reject) 60%, transparent);
    color: var(--reject);
  }
  .ev:hover .ev-remove,
  .ev:focus-within .ev-remove,
  .ev-remove:focus-visible {
    opacity: 1;
  }
  /* A folder that isn't found: the cover alone is faded; the event still opens for its decisions. */
  .ev.missing .ev-cover :global(img) {
    opacity: 0.35;
    filter: grayscale(0.6);
  }
  .ev.missing .ev-size {
    color: var(--faint);
  }
  .ev.missing .ev-status {
    margin-top: 0;
    color: var(--muted);
  }
  code {
    font: 12.5px/1.45 var(--mono);
    color: var(--text);
    overflow-wrap: anywhere;
  }
  .err {
    color: var(--reject);
    overflow-wrap: anywhere;
  }
  /* Above the card-wide button. */
  .ev-find {
    position: relative;
    z-index: 1;
    align-self: flex-start;
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 6px;
  }
  .ev-find .btn {
    min-height: 0;
    height: 32px;
    padding: 0 12px;
    border-radius: 9px;
    font-size: 13px;
  }
  .ev-find .btn:disabled {
    opacity: 0.5;
    cursor: default;
    filter: none;
  }
</style>
