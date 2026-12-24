<script lang="ts">
  // The one search bar (spec 2026-11-18-unified-search-design.md), in the middle of the title bar:
  // events, animals (species seen), packs of the life list, files (photos by name, camera and lens) and photos by what they
  // show, in a dropdown as you type. Arrows
  // move through it, Enter opens the highlighted item (or, on nothing, the results page), Esc
  // closes it and a second Esc clears the field. Ctrl+K, Ctrl+Shift+F and / (outside fields, Cull,
  // Rejects and the Life list, whose / is their own) focus it from anywhere; using it closes Settings. Below 900 px it is a magnifier that widens with the focus.
  // The bar sits in the title bar's drag region: it opts out, so its clicks never drag the window.
  // `?bar=<text>` types into it on start, for screenshots of the dropdown.
  import { onMount, tick } from "svelte";
  import { portraitUrl } from "../lib/api";
  import { engine } from "../lib/engine.svelte";
  import { dayRange, eventTitle, plural } from "../lib/format";
  import { fileLine, flatItems, photoLine, step, type Item } from "../lib/match";
  import { router } from "../lib/router.svelte";
  import { DROP, search } from "../lib/search.svelte";
  import { shell } from "../lib/shell.svelte";
  import Cover from "./Cover.svelte";
  import GroupIcon from "./GroupIcon.svelte";
  import PackCount from "./PackCount.svelte";

  /** `compact`: folded to its icon whatever the window's width (the event's bar, in Cull). */
  let { disabled = false, compact = false }: { disabled?: boolean; compact?: boolean } = $props();

  let field = $state<HTMLInputElement | null>(null);
  let focused = $state(false);
  const narrow = $derived(compact || shell.width < 900);

  const evs = $derived(search.events.items);
  const animals = $derived(search.animals.items);
  const photos = $derived(search.photos.items.slice(0, DROP.photos));
  const packs = $derived(search.packs);
  const files = $derived(search.files.items);
  const items = $derived(flatItems(evs, animals, files, photos, packs));
  const offAnimals = $derived(evs.length);
  const offPacks = $derived(offAnimals + animals.length);
  const offFiles = $derived(offPacks + packs.length);
  const offPhotos = $derived(offFiles + files.length);
  const offAll = $derived(offPhotos + photos.length);
  const line = $derived(photoLine(search.photos, search.query.trim(), engine.status?.sceneLoading ?? false, files.length));
  /** The engine's own count as it goes; else what the last answer said (outside the app). */
  const waiting = $derived(engine.status?.sceneWaiting ?? search.photos.waiting);
  const eventsError = $derived(search.events.state === "error" ? `Events didn't load: ${search.events.error}` : null);
  const animalsError = $derived(search.animals.state === "error" ? `The life list didn't answer: ${search.animals.error}` : null);
  const filesError = $derived(search.files.state === "error" ? `Files weren't searched: ${search.files.error}` : null);
  const showEvents = $derived(evs.length > 0 || search.events.state === "error");
  const showAnimals = $derived(animals.length > 0 || search.animals.state === "error");
  const showPhotos = $derived(photos.length > 0 || line !== null || waiting > 0);
  const idOf = (i: number) => `sb-item-${i}`;

  function focusBar() {
    router.closeSettings();
    field?.focus();
    field?.select();
  }

  // The bar is on top of Settings: using it closes Settings, a click as much as a shortcut.
  function onfocus() {
    focused = true;
    router.closeSettings();
    search.loadEvents();
    if (search.query.trim()) search.open = true;
  }

  function onblur() {
    focused = false;
    search.close();
  }

  function choose(item: Item | undefined) {
    search.pick(item);
    field?.blur();
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      search.open = search.query.trim() !== "";
      search.highlight = step(search.highlight, e.key === "ArrowDown" ? 1 : -1, items.length);
    } else if (e.key === "Enter") {
      e.preventDefault();
      // A closed dropdown has no highlight to open: Enter is then the results page.
      if (search.query.trim()) choose(search.open ? items[search.highlight] : undefined);
    } else if (e.key === "Escape") {
      e.preventDefault();
      if (search.open) search.close();
      else {
        search.type("");
        field?.blur();
      }
    }
  }

  // The highlighted item stays in view inside the dropdown.
  $effect(() => {
    const h = search.highlight;
    if (h >= 0) tick().then(() => document.getElementById(idOf(h))?.scrollIntoView({ block: "nearest" }));
  });

  const typing = (t: EventTarget | null) =>
    t instanceof HTMLElement && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName));

  /** Screens where `/` is their own key: Cull's and Rejects' cull keys, the Life list's search. */
  const OWN_SLASH = ["cull", "rejects", "lifelist"];

  function globalKey(e: KeyboardEvent) {
    if (disabled || e.altKey || e.defaultPrevented) return;
    const ctrl = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    const hit =
      (ctrl && !e.shiftKey && (e.code === "KeyK" || k === "k")) ||
      (ctrl && e.shiftKey && (e.code === "KeyF" || k === "f")) ||
      (!ctrl && e.key === "/" && !typing(e.target) && !OWN_SLASH.includes(router.screen));
    if (!hit) return;
    e.preventDefault();
    focusBar();
  }

  onMount(() => {
    window.addEventListener("keydown", globalKey);
    const start = new URLSearchParams(location.search).get("bar");
    if (start) {
      search.loadEvents().then(() => {
        focusBar();
        search.type(start);
      });
    }
    return () => window.removeEventListener("keydown", globalKey);
  });
</script>

<div class="sb" class:narrow class:compact class:focused data-tauri-drag-region="false">
  <label class="sb-field">
    <svg class="sb-glass" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"
      ><circle cx="11" cy="11" r="6.5"></circle><path d="m16 16 4.5 4.5"></path></svg
    >
    <input
      bind:this={field}
      value={search.query}
      oninput={(e) => search.type(e.currentTarget.value)}
      {onfocus}
      {onblur}
      onkeydown={keydown}
      type="text"
      placeholder="Search events, animals, files, scenes…"
      aria-label="Search events, animals and photos"
      title="Search (Ctrl+K)"
      role="combobox"
      aria-expanded={search.open}
      aria-controls="sb-list"
      aria-autocomplete="list"
      aria-keyshortcuts="Control+K Control+Shift+F /"
      aria-activedescendant={search.open && search.highlight >= 0 ? idOf(search.highlight) : undefined}
      autocomplete="off"
      spellcheck="false"
      {disabled}
    />
    {#if focused && search.query}
      <button
        class="sb-clear"
        type="button"
        aria-label="Clear the search"
        onmousedown={(e) => e.preventDefault()}
        onclick={() => {
          search.type("");
          field?.focus();
        }}
        ><svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true"
          ><path d="M2 2l8 8M10 2 2 10" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"></path></svg
        ></button
      >
    {:else if !focused}
      <kbd class="sb-kbd">Ctrl K</kbd>
    {/if}
  </label>

  {#if search.open && !disabled}
    <!-- Clicks inside keep the focus in the field: the field drives the list (aria-activedescendant). -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="sb-drop" onmousedown={(e) => e.preventDefault()}>
      <div id="sb-list" role="listbox" aria-label="Search results">
        {#if showEvents}
          <div role="group" aria-labelledby="sb-g-events">
            <div class="sb-label" id="sb-g-events">Events</div>
            <!-- Said by the status region below the list, as the photos' lines are. -->
            {#if eventsError}<p class="sb-line warn" aria-hidden="true">{eventsError}</p>{/if}
            {#each evs as ev, i (ev.id)}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div class="sb-row" class:hi={search.highlight === i} id={idOf(i)} role="option" tabindex="-1" aria-selected={search.highlight === i} onclick={() => choose({ kind: "event", id: ev.id })}>
                <span class="sb-thumb"><Cover thumb="only" id={ev.cover} alt="" ratio="3 / 2" /></span>
                <span class="sb-main"><span class="sb-name">{eventTitle(ev)}</span><span class="sb-sub">{dayRange(ev.firstDay, ev.lastDay)}</span></span>
                <span class="sb-count">{plural(ev.photos, "photo")}</span>
              </div>
            {/each}
          </div>
        {/if}
        {#if showAnimals}
          <div role="group" aria-labelledby="sb-g-animals">
            <div class="sb-label" id="sb-g-animals">Animals</div>
            {#if animalsError}<p class="sb-line warn" aria-hidden="true">{animalsError}</p>{/if}
            {#each animals as a, i (a.key)}
              {@const at = offAnimals + i}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div class="sb-row" class:hi={search.highlight === at} id={idOf(at)} role="option" tabindex="-1" aria-selected={search.highlight === at} onclick={() => choose({ kind: "animal", key: a.key })}>
                <span class="sb-thumb round">{#if a.best !== null}<img src={portraitUrl(a.best)} alt="" loading="lazy" decoding="async" />{/if}</span>
                <span class="sb-main"><span class="sb-name">{a.name}</span>{#if a.scientific}<span class="sb-sub"><i>{a.scientific}</i></span>{/if}</span>
                <span class="sb-count">{plural(a.photos, "photo")}</span>
              </div>
            {/each}
          </div>
        {/if}
        {#if packs.length}
          <div role="group" aria-labelledby="sb-g-packs">
            <div class="sb-label" id="sb-g-packs">Packs</div>
            {#each packs as p, i (p.id)}
              {@const at = offPacks + i}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div class="sb-row" class:hi={search.highlight === at} id={idOf(at)} role="option" tabindex="-1" aria-selected={search.highlight === at} onclick={() => choose({ kind: "pack", scope: p.scope, id: p.id })}>
                <span class="sb-thumb round">{#if p.best.length}<img src={portraitUrl(p.best[0])} alt="" loading="lazy" decoding="async" />{:else}<GroupIcon group={p.group} size={32} stroke={1.2} />{/if}</span>
                <span class="sb-main"><span class="sb-name">{p.title}</span><span class="sb-sub">{p.place}</span></span>
                <PackCount pack={p} />
              </div>
            {/each}
          </div>
        {/if}
        {#if files.length > 0 || filesError}
          <div role="group" aria-labelledby="sb-g-files">
            <div class="sb-label" id="sb-g-files">Files</div>
            {#if filesError}<p class="sb-line warn" aria-hidden="true">{filesError}</p>{/if}
            {#each files as f, i (f.photo)}
              {@const at = offFiles + i}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div class="sb-row" class:hi={search.highlight === at} id={idOf(at)} role="option" tabindex="-1" aria-selected={search.highlight === at} onclick={() => choose({ kind: "photo", photo: f.photo, event: f.event })}>
                <span class="sb-thumb"><Cover thumb="only" id={f.photo} orientation={f.orientation} alt="" ratio="3 / 2" /></span>
                <span class="sb-main"><span class="sb-name">{f.name}</span><span class="sb-sub">{fileLine(f)}</span></span>
              </div>
            {/each}
          </div>
        {/if}
        {#if showPhotos}
          <div role="group" aria-labelledby="sb-g-photos">
            <div class="sb-label" id="sb-g-photos">Photos</div>
            {#if photos.length}
              <div class="sb-tiles">
                {#each photos as h, i (h.photo)}
                  {@const at = offPhotos + i}
                  <!-- svelte-ignore a11y_click_events_have_key_events -->
                  <div class="sb-tile" class:hi={search.highlight === at} id={idOf(at)} role="option" tabindex="-1" aria-selected={search.highlight === at} aria-label="{h.eventName}, {plural(h.frames, 'frame')}" title="Open in Cull: {h.eventName}" onclick={() => choose({ kind: "photo", photo: h.photo, event: h.event })}>
                    <Cover thumb="only" id={h.photo} alt="" ratio="3 / 2" />
                  </div>
                {/each}
              </div>
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div class="sb-row sb-all" class:hi={search.highlight === offAll} id={idOf(offAll)} role="option" tabindex="-1" aria-selected={search.highlight === offAll} onclick={() => choose({ kind: "all" })}>
                See all {plural(search.photos.items.length, "photo")} <span class="sb-enter">↵</span>
              </div>
            {/if}
          </div>
        {/if}
      </div>
      <!-- The photos' lines, last in the dropdown, outside the listbox; said by the live region below. -->
      <div class="sb-status" aria-hidden="true">
        {#if line}<p class="sb-line" class:warn={search.photos.state === "error"}>{line}</p>{/if}
        {#if waiting > 0}<p class="sb-line faint">{plural(waiting, "burst")} still to look at</p>{/if}
      </div>
    </div>
  {/if}
  <!-- One live region that is always in the page, so its first message is announced: the photos' lines,
       the waiting count and the other groups' errors (shown in their groups, hidden from readers there). -->
  <div class="sb-sr" role="status" aria-live="polite">
    {#if search.open && !disabled}
      {#if eventsError}<span>{eventsError}</span>{/if}
      {#if animalsError}<span>{animalsError}</span>{/if}
      {#if filesError}<span>{filesError}</span>{/if}
      {#if line}<span>{line}</span>{/if}
      {#if waiting > 0}<span>{plural(waiting, "burst")} still to look at</span>{/if}
    {/if}
  </div>
</div>

<style>
  /* It gives way to the bar's chips (the analysis' count) before anything wraps. */
  .sb {
    position: relative;
    z-index: 50;
    flex: 0 1 auto;
    min-width: 0;
    width: min(760px, 52vw);
  }
  .sb-field {
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 9px;
    height: 38px;
    padding: 0 8px 0 12px;
    border-radius: 10px;
    /* A raised field on the bar, so it reads at a glance; sunken under the focus. */
    border: 1px solid var(--line-3);
    background: var(--card);
    color: var(--muted);
    cursor: text;
    transition:
      background-color 0.15s,
      border-color 0.15s,
      box-shadow 0.15s;
  }
  .sb-field:hover {
    border-color: color-mix(in srgb, var(--line-3) 70%, var(--muted));
    background: var(--raise);
  }
  .sb.focused .sb-field {
    border-color: var(--accent);
    background: var(--ground);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 25%, transparent);
    color: var(--muted);
  }
  .sb-glass {
    flex: none;
  }
  .sb-field input {
    flex: 1 1 auto;
    min-width: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 14px;
  }
  .sb-field input::placeholder {
    color: var(--faint);
  }
  .sb-field input:disabled {
    cursor: default;
  }
  .sb:has(input:disabled) {
    opacity: 0.45;
  }
  .sb-kbd {
    flex: none;
    font: 500 11px/1 var(--mono);
    color: var(--faint);
    padding: 3px 5px;
    border-radius: 4px;
    border: 1px solid var(--line-3);
    background: var(--ground);
    white-space: nowrap;
  }
  .sb-clear {
    flex: none;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--muted);
    cursor: pointer;
  }
  .sb-clear:hover {
    background: var(--hover);
    color: var(--text);
  }
  /* Narrow: a magnifier until it has the focus, then wide over the bar's middle. */
  .sb.narrow:not(.focused) {
    flex: none;
    width: 34px;
  }
  .sb.narrow:not(.focused) .sb-field {
    padding: 0;
    justify-content: center;
  }
  .sb.compact:not(.focused) .sb-field {
    height: 32px;
    border-color: transparent;
    background: none;
  }
  .sb.compact:not(.focused) .sb-field:hover {
    background: var(--hover);
    color: var(--text);
  }
  .sb.narrow:not(.focused) input {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
  }
  .sb.narrow:not(.focused) .sb-kbd {
    display: none;
  }
  .sb.narrow.focused {
    position: absolute;
    left: 50%;
    transform: translateX(-50%);
    width: min(760px, calc(100vw - 32px));
  }
  .sb-drop {
    position: absolute;
    top: calc(100% + 8px);
    left: 50%;
    transform: translateX(-50%);
    box-sizing: border-box;
    width: max(100%, min(480px, calc(100vw - 32px)));
    max-height: 70vh;
    overflow-y: auto;
    scrollbar-width: thin;
    scrollbar-color: #362f29 transparent;
    padding: 6px;
    border-radius: 12px;
    border: 1px solid var(--line-3);
    background: var(--panel);
    box-shadow: 0 18px 48px rgba(0, 0, 0, 0.45);
  }
  .sb-label {
    padding: 8px 10px 4px;
    font: 600 10.5px/1 var(--mono);
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--faint);
  }
  .sb-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 10px;
    border-radius: 8px;
    box-shadow: inset 2px 0 0 transparent;
    cursor: pointer;
    font-size: 13px;
  }
  .sb-row:hover,
  .sb-row.hi {
    background: var(--hover);
  }
  .sb-row.hi {
    box-shadow: inset 2px 0 0 var(--accent);
  }
  .sb-thumb {
    flex: none;
    width: 42px;
    border-radius: 5px;
    overflow: hidden;
    background: var(--card);
  }
  .sb-thumb.round {
    width: 32px;
    height: 32px;
    border-radius: 50%;
  }
  .sb-thumb.round img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .sb-main {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .sb-name,
  .sb-sub {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sb-sub {
    font-size: 11.5px;
    color: var(--faint);
  }
  .sb-count {
    flex: none;
    font-size: 11.5px;
    color: var(--faint);
  }
  .sb-tiles {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 6px;
    padding: 4px 6px;
  }
  .sb-tile {
    border-radius: 7px;
    overflow: hidden;
    outline: 2px solid transparent;
    outline-offset: 1px;
    cursor: pointer;
  }
  .sb-tile:hover {
    outline-color: var(--line-3);
  }
  .sb-tile.hi {
    outline-color: var(--accent);
  }
  .sb-all {
    margin-top: 4px;
    color: var(--accent);
    font-weight: 500;
  }
  .sb-enter {
    margin-left: auto;
    color: var(--faint);
    font: 500 12px/1 var(--mono);
  }
  .sb-line {
    margin: 0;
    padding: 6px 10px;
    font-size: 12.5px;
    color: var(--muted);
  }
  .sb-line.warn {
    color: var(--reject);
  }
  .sb-line.faint {
    color: var(--faint);
  }
  /* Read out, not shown (it shows in its group). */
  .sb-sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  @media (max-width: 520px) {
    .sb-tiles {
      grid-template-columns: repeat(2, 1fr);
    }
  }
</style>
