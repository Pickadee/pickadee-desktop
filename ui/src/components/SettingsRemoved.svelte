<script lang="ts">
  // Settings › Library and NAS › Removed events (removal.svelte.ts): the events taken out of Pickadee,
  // the latest first, each with "Bring back", which puts it back in every list as it was (its
  // decisions, analysis and checkpoint never left the catalog).
  import { onMount } from "svelte";
  import * as api from "../lib/api";
  import type { RemovedEvent } from "../lib/api";
  import { dayRange, longDay, plural } from "../lib/format";
  import { removal } from "../lib/removal.svelte";

  let list = $state<RemovedEvent[] | null>(null);
  let error = $state<string | null>(null);
  let bringing = $state<number | null>(null);
  /** "Kingfisher is back in All events." for screen readers and a moment on screen. */
  let said = $state("");

  async function load() {
    try {
      list = await api.removedEvents();
      error = null;
    } catch (e) {
      error = String(e);
    }
  }

  const title = (e: RemovedEvent) => e.name || longDay(e.firstDay);

  async function bringBack(e: RemovedEvent) {
    bringing = e.id;
    try {
      await removal.bringBack(e.id);
      said = `${title(e)} is back in All events.`;
      await load();
    } catch (err) {
      error = String(err);
    } finally {
      bringing = null;
    }
  }

  onMount(load);
</script>

<!-- Only while there is one to bring back (or a word to say about the last one). -->
{#if (list && list.length > 0) || error || said}
<section class="rm" aria-labelledby="rm-h">
  <div class="rm-head">
    <h4 class="rm-h" id="rm-h">Removed events</h4>
    <p class="rm-p">Taken out of Pickadee with “Remove from Pickadee”. Their photos are still where they were, untouched, and their decisions are kept.</p>
  </div>
  {#if error}<p class="rm-err" role="alert">{error}</p>{/if}
  {#if list && list.length > 0}
    <ul class="rm-list">
      {#each list as e (e.id)}
        <li class="rm-row">
          <span class="rm-t">
            <b>{title(e)}</b>
            <span>{[e.name ? dayRange(e.firstDay, e.lastDay) : "", plural(e.photos, "photo"), e.origin === "found" ? "found in the library" : ""].filter(Boolean).join(" · ")}</span>
          </span>
          <button class="rm-btn" type="button" disabled={bringing !== null} onclick={() => bringBack(e)}>{bringing === e.id ? "Bringing back…" : "Bring back"}</button>
        </li>
      {/each}
    </ul>
  {/if}
  <span class="rm-said" role="status">{said}</span>
</section>
{/if}

<style>
  .rm {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-top: 22px;
  }
  .rm-h {
    margin: 0;
    font: 600 14px/1.3 var(--font);
  }
  .rm-p {
    margin: 4px 0 0;
    font-size: 12.5px;
    color: var(--faint);
  }
  .rm-list {
    list-style: none;
    margin: 0;
    padding: 0;
    border-radius: 12px;
    border: 1px solid var(--line-2);
    background: var(--card);
  }
  .rm-row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 14px;
  }
  .rm-row + .rm-row {
    border-top: 1px solid var(--line);
  }
  .rm-t {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .rm-t b {
    font-weight: 500;
    font-size: 13.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .rm-t span {
    font-size: 12px;
    color: var(--faint);
  }
  .rm-btn {
    flex: none;
    height: 30px;
    padding: 0 12px;
    border-radius: 8px;
    border: 1px solid var(--line-3);
    background: none;
    color: var(--text);
    font: inherit;
    font-size: 12.5px;
    cursor: pointer;
  }
  .rm-btn:hover {
    border-color: var(--accent);
    color: var(--accent);
  }
  .rm-btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .rm-err {
    margin: 0;
    color: var(--reject);
    font-size: 13px;
  }
  .rm-said {
    font-size: 12.5px;
    color: var(--muted);
  }
  .rm-said:empty {
    display: none;
  }
</style>
