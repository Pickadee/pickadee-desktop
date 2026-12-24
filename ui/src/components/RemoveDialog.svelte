<script lang="ts">
  // "Remove from Pickadee?" (removal.svelte.ts): what goes (the event, from every list) and what stays
  // (its photos on the NAS, untouched, and its decisions in the catalog), and where it comes back
  // from. Enter or the button removes it; Esc, Cancel or a click beside it keeps it.
  import { onMount } from "svelte";
  import { isEmpty } from "../lib/api";
  import type { EventCard } from "../lib/api";
  import { eventTitle, plural } from "../lib/format";
  import { removal } from "../lib/removal.svelte";

  let { card }: { card: EventCard } = $props();

  let busy = $state(false);
  let error = $state<string | null>(null);
  let removeBtn: HTMLButtonElement | undefined = $state();

  /** What stays, in the event's own terms. */
  const stays = $derived(
    isEmpty(card)
      ? "It has no photos and no folder yet."
      : card.photos > 0
        ? `Its ${plural(card.photos, "photo")} stay where they are, untouched, and their decisions stay in Pickadee's catalog.`
        : "Its folder stays where it is, untouched.",
  );

  async function remove() {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await removal.remove(card);
    } catch (e) {
      error = String(e);
      busy = false;
    }
  }

  function key(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      removal.cancel();
    }
  }

  onMount(() => removeBtn?.focus());
</script>

<svelte:window onkeydown={key} />

<div class="rd-back" aria-hidden="true" onclick={() => removal.cancel()}></div>
<div class="rd" role="alertdialog" aria-modal="true" aria-labelledby="rd-title" aria-describedby="rd-text">
  <h2 id="rd-title" class="rd-title">Remove {eventTitle(card)} from Pickadee?</h2>
  <div id="rd-text" class="rd-text">
    <p>It leaves Home, the sidebar, the search and the life list, and Pickadee stops reading and analysing it.</p>
    <p>{stays} Nothing in the library is moved, renamed or deleted.</p>
    <p class="rd-back-note">Settings › Library › Removed events brings it back as it was.</p>
  </div>
  {#if error}<p class="rd-err" role="alert">{error}</p>{/if}
  <div class="rd-actions">
    <button class="btn btn-ghost" type="button" onclick={() => removal.cancel()}>Cancel</button>
    <button class="btn btn-primary" type="button" disabled={busy} bind:this={removeBtn} onclick={remove}>{busy ? "Removing…" : "Remove from Pickadee"}</button>
  </div>
</div>

<style>
  .rd-back {
    position: fixed;
    inset: var(--titlebar-h) 0 0 0;
    background: rgba(7, 6, 5, 0.62);
    z-index: 30;
  }
  .rd {
    position: fixed;
    top: calc(50% + var(--titlebar-h) / 2);
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(460px, calc(100vw - 48px));
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 22px 24px;
    border-radius: 16px;
    background: var(--panel);
    border: 1px solid var(--line-2);
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.5);
    z-index: 31;
  }
  .rd-title {
    margin: 0;
    font: 600 20px/1.2 var(--display);
    letter-spacing: -0.01em;
    overflow-wrap: anywhere;
  }
  .rd-text p {
    margin: 0 0 8px;
    font-size: 13.5px;
    line-height: 1.5;
    color: var(--muted);
  }
  .rd-text .rd-back-note {
    margin: 0;
    color: var(--faint);
    font-size: 12.5px;
  }
  .rd-err {
    margin: 0;
    color: var(--reject);
    font-size: 13px;
    overflow-wrap: anywhere;
  }
  .rd-actions {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
    margin-top: 4px;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
