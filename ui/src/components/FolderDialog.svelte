<script lang="ts">
  // "Add a folder" (spec §5.1): browse the library's folders on the NAS and make one an event,
  // without a card. The trail climbs back up; a row opens its folder; the foot says
  // what the folder on show would be ("Ecuador · Mon 1 Apr 2019") and makes it an event, or why it
  // can't be one, or opens it when it is an event already. The event is read only, as found events
  // are: nothing on the NAS is created, moved or renamed. Only folders inside the library show.
  //
  // With `locate`, "Locate folder": the same list and trail, over the library or this computer's drives.
  // Each folder opened is counted at once (how many of the event's photos it has); Relink makes it
  // the event's folder.
  import { onMount, tick } from "svelte";
  import * as api from "../lib/api";
  import type { EventCard, FolderListing, LocateCheck, LocateListing } from "../lib/api";
  import { pickNote, pickTitle, refTitle } from "../lib/folders";
  import { eventTitle } from "../lib/format";
  import { footLines, inLibrary, latest } from "../lib/relink";
  import { relinking } from "../lib/relinking.svelte";

  let {
    locate,
    onclose,
    onadded,
    onopen,
  }: { locate?: EventCard; onclose: () => void; onadded?: (event: number) => void; onopen?: (event: number) => void } = $props();

  let listing = $state<FolderListing | LocateListing | null>(null);
  /** Locate: this computer's drives rather than the library, and what the folder on show has. */
  let pc = $state(false);
  let check = $state<LocateCheck | "looking" | null>(null);
  let library = $state("");
  let loading = $state(true);
  let adding = $state(false);
  let error = $state<string | null>(null);
  let box: HTMLElement | undefined = $state();
  let list: HTMLElement | undefined = $state();
  /** A slow answer never replaces a later folder's. */
  const ask = latest();

  const here = $derived(listing && "here" in listing ? listing.here : null);
  const foot = $derived(footLines(check));

  async function go(path: string | null) {
    if (adding) return;
    const mine = ask();
    loading = true;
    error = null;
    check = null;
    try {
      const l = locate ? await api.locateFolders(locate.id, path, pc) : await api.libraryFolders(path!);
      if (!mine()) return;
      listing = l;
      await tick();
      list?.scrollTo({ top: 0 });
      if (locate) countIn(l, mine);
    } catch (e) {
      if (!mine()) return;
      error = String(e);
      // The folder still on show is counted again.
      if (locate && listing) countIn(listing, mine);
    } finally {
      if (mine()) loading = false;
    }
  }

  /** The library itself and the list of drives aren't counted. */
  async function countIn(l: LocateListing | FolderListing, mine: () => boolean) {
    const plain = (p: string) => p.replace(/[\\/]+$/, "").toLowerCase();
    library ||= (await api.settings()).library;
    if (!mine() || !locate || l.path === null || l.trail.length < 2 || plain(l.path) === plain(library)) return;
    check = "looking";
    try {
      const c = await api.locateCheck(locate.id, l.path);
      if (mine()) check = c;
    } catch (e) {
      if (!mine()) return;
      check = null;
      error = String(e);
    }
  }

  function browse() {
    if (adding) return;
    pc = !pc;
    listing = null;
    go(null);
  }

  /** Not while it relinks: nobody would be told that it failed. */
  function close() {
    if (!locate || !adding) onclose();
  }

  async function relink() {
    if (!locate || !listing?.path || !foot.can || adding) return;
    adding = true;
    error = null;
    try {
      await api.relinkTo(locate.id, listing.path);
    } catch (e) {
      error = String(e);
      adding = false;
      return;
    }
    relinking.changed().catch(() => {});
    onclose();
  }

  async function add() {
    if (!listing?.path || !here || here.refusal || adding) return;
    adding = true;
    error = null;
    try {
      onadded?.(await api.addFolderEvent(listing.path));
    } catch (e) {
      error = String(e);
      adding = false;
    }
  }

  function key(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    } else if (e.key === "Backspace" && listing && listing.trail.length > 1 && !(e.target instanceof HTMLInputElement)) {
      e.preventDefault();
      go(listing.trail[listing.trail.length - 2].path);
    }
  }

  onMount(() => {
    box?.focus();
    if (locate) api.settings().then((s) => (library = s.library));
    go(null);
  });
</script>

<svelte:window onkeydown={key} />

<div class="fd-back" aria-hidden="true" onclick={close}></div>
<div class="fd" class:locate role="dialog" aria-modal="true" aria-labelledby="fd-title" tabindex="-1" bind:this={box}>
  <header class="fd-head">
    {#if locate}
      <h2 id="fd-title" class="fd-title">Locate {eventTitle(locate)}</h2>
      <span class="fd-sub">It was in <code>{inLibrary(locate.folder, library)}</code></span>
    {:else}
      <span class="eyebrow">From the library</span>
      <h2 id="fd-title" class="fd-title">Add a folder as an event</h2>
      <span class="fd-sub">Pick a folder in your library. Pickadee reads its photos where they are and never moves or renames them.</span>
    {/if}
  </header>

  {#if listing}
    <nav class="fd-trail" aria-label="Folder">
      {#each listing.trail as c, i (i)}
        {#if i > 0}<span class="fd-sep" aria-hidden="true">›</span>{/if}
        {#if i === listing.trail.length - 1}
          <span class="fd-crumb on" aria-current="location">{c.name}</span>
        {:else}
          <button class="fd-crumb" type="button" onclick={() => go(c.path)}>{c.name}</button>
        {/if}
      {/each}
    </nav>
  {/if}

  <div class="fd-list" bind:this={list} aria-busy={loading}>
    {#if listing && listing.folders.length > 0}
      <ul>
        {#each listing.folders as f (f.path)}
          <li>
            <button class="fd-row" type="button" onclick={() => go(f.path)}>
              <svg class="fd-ico" width="16" height="16" viewBox="0 0 24 24" fill="none" aria-hidden="true"
                ><path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.2h7a2 2 0 0 1 2 2v7.8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"
                ></path></svg
              >
              <span class="fd-name">{f.name}</span>
              {#if f.event}<span class="fd-badge" title="Already the event {refTitle(f.event)}">Event</span>{/if}
              <svg class="fd-go" width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true"
                ><path d="M9 6l6 6-6 6" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"></path></svg
              >
            </button>
          </li>
        {/each}
      </ul>
    {:else if listing && !loading}
      <p class="fd-empty">No folders in here.</p>
    {:else if loading && !pc}
      <p class="fd-empty">Reading the library…</p>
    {/if}
  </div>

  <footer class="fd-foot">
    {#if error}<p class="fd-err" role="alert">{error}</p>{/if}
    {#if locate}
      <div class="fd-count" role="status">
        <span class="fd-count-title {foot.tone}">{foot.title}</span>
        <span class="fd-count-note" class:refused={foot.refused}>{foot.note}</span>
      </div>
    {:else if here}
      <div class="fd-pick" class:refused={here.refusal && !here.event}>
        <span class="fd-pick-title">{pickTitle(here)}</span>
        <span class="fd-pick-note">{pickNote(here)}</span>
      </div>
    {:else if listing}
      <p class="fd-hint">Open the folder you want as an event.</p>
    {/if}
    <div class="fd-actions">
      {#if locate}
        <button class="btn btn-ghost fd-pc" type="button" onclick={browse}>{pc ? "Browse the library…" : "Browse this computer…"}</button>
      {/if}
      <button class="btn btn-ghost" type="button" disabled={!!locate && adding} onclick={close}>Cancel</button>
      {#if locate}
        <button class="btn btn-primary" type="button" disabled={!foot.can || adding || loading} onclick={relink}>Relink</button>
      {:else if here?.event}
        {@const ev = here.event}
        <button class="btn btn-primary" type="button" onclick={() => onopen?.(ev.id)}>Open the event</button>
      {:else}
        <button class="btn btn-primary" type="button" disabled={!here || !!here.refusal || adding || loading} onclick={add}>
          {adding ? "Adding…" : "Make it an event"}
        </button>
      {/if}
    </div>
  </footer>
</div>

<style>
  /* The veil starts below the title bar, the box is centred under it. */
  .fd-back {
    position: fixed;
    inset: var(--titlebar-h) 0 0 0;
    background: rgba(7, 6, 5, 0.62);
    z-index: 30;
  }
  .fd {
    position: fixed;
    top: calc(50% + var(--titlebar-h) / 2);
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(600px, calc(100vw - 48px));
    height: min(640px, calc(100vh - var(--titlebar-h) - 48px));
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 24px;
    border-radius: 18px;
    background: var(--panel);
    border: 1px solid var(--line-2);
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.5);
    z-index: 31;
    outline: none;
  }
  .fd-head {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .fd-title {
    margin: 0;
    font-family: var(--display);
    font-weight: 600;
    font-size: 24px;
    letter-spacing: -0.01em;
  }
  .fd-sub {
    color: var(--muted);
    font-size: 13px;
  }
  .fd-trail {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px 4px;
    font-size: 13px;
    min-width: 0;
  }
  .fd-sep {
    color: var(--faint);
  }
  .fd-crumb {
    max-width: 100%;
    padding: 3px 6px;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--muted);
    font: inherit;
    overflow-wrap: anywhere;
    text-align: left;
    cursor: pointer;
  }
  .fd-crumb:hover {
    background: var(--hover);
    color: var(--text);
  }
  .fd-crumb.on {
    color: var(--text);
    font-weight: 600;
    cursor: default;
  }
  .fd-list {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    scrollbar-width: thin;
    scrollbar-color: #362f29 transparent;
    border-radius: 12px;
    border: 1px solid var(--line-2);
    background: var(--card);
  }
  .fd-list ul {
    list-style: none;
    margin: 0;
    padding: 4px;
  }
  .fd-row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 38px;
    padding: 0 10px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--text);
    font: inherit;
    font-size: 13.5px;
    text-align: left;
    cursor: pointer;
  }
  .fd-row:hover {
    background: var(--hover);
  }
  .fd-ico {
    flex: none;
    color: var(--faint);
  }
  .fd-name {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .fd-badge {
    flex: none;
    padding: 2px 7px;
    border-radius: 999px;
    border: 1px solid var(--line-3);
    color: var(--muted);
    font-size: 11px;
  }
  .fd-go {
    flex: none;
    color: var(--faint);
  }
  .fd-empty {
    margin: 0;
    padding: 18px 14px;
    color: var(--faint);
    font-size: 13px;
  }
  .fd-foot {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding-top: 14px;
    border-top: 1px solid var(--line);
  }
  .fd-pick {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .fd-pick-title {
    font-family: var(--display);
    font-weight: 600;
    font-size: 15px;
    overflow-wrap: anywhere;
  }
  .fd-pick-note,
  .fd-hint {
    margin: 0;
    font-size: 12.5px;
    color: var(--muted);
  }
  .fd-pick.refused .fd-pick-note {
    color: var(--reject);
  }
  .fd-actions {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
  }
  .fd-err {
    margin: 0;
    color: var(--reject);
    font-size: 13px;
    overflow-wrap: anywhere;
  }
  /* Locate folder: the old folder, the count and its buttons as drawn. */
  code {
    font: 12.5px/1.45 var(--mono);
    color: var(--text);
    overflow-wrap: anywhere;
  }
  .locate .fd-foot {
    gap: 14px;
  }
  .fd-count {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-height: 40px;
  }
  .fd-count-title {
    font-weight: 600;
    font-size: 14px;
    color: var(--text);
  }
  .fd-count-title.ok {
    color: var(--ok);
  }
  .fd-count-title.muted {
    color: var(--muted);
  }
  .fd-count-note {
    font-size: 12.5px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .fd-count-note.refused {
    color: var(--reject);
  }
  .locate .btn {
    padding: 0 16px;
    border-radius: 9px;
    font-size: 13px;
  }
  .fd-pc {
    margin-right: auto;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
    filter: none;
  }
</style>
