<script lang="ts">
  // The open event in the title bar while Cull is on screen (the board
  // CullFilters): its whole name, with a menu for its place, its dates and its folder. The menu
  // starts with the open events, newest shoot first, and All events, so another event is a click
  // away without the sidebar (the user, 16 Dec 2026). The views and
  // what they show are at the top of Cull's column (ViewColumn), the panels hide from their own
  // buttons, and Export to is beside Keep and Reject, so the bar has room to name the event. An
  // event whose folder isn't there says so after its name, and its menu has "Locate folder…". Rename
  // turns into a field in the menu: Enter saves the name, Esc leaves it as it was.
  import { isEmpty } from "../lib/api";
  import { cullBar } from "../lib/cullbar.svelte";
  import * as api from "../lib/api";
  import { dayRange, eventTitle, plural, size } from "../lib/format";
  import { openKey } from "../lib/library";
  import { tabs } from "../lib/tabs.svelte";
  import Cover from "./Cover.svelte";
  import { removal } from "../lib/removal.svelte";
  import { relinking } from "../lib/relinking.svelte";
  import { Rescan } from "../lib/rescan.svelte";
  import { space } from "../lib/space.svelte";
  import { shell } from "../lib/shell.svelte";
  import { storage } from "../lib/storage.svelte";
  import Icon from "./Icon.svelte";
  import RegionPicker from "./RegionPicker.svelte";
  import ThreatList from "./ThreatList.svelte";

  interface Props {
    /** A dialog or Settings is over the page. */
    off: boolean;
    /** The name's element, which TitleBar measures. */
    nameEl?: HTMLElement;
  }
  let { off, nameEl = $bindable() }: Props = $props();

  const host = $derived(cullBar.host);
  const card = $derived(host?.card ?? null);

  // ----- The menu ---------------------------------------------------------------------------------
  let open = $state(false);
  let root: HTMLElement | undefined = $state();
  let button: HTMLElement | undefined = $state();
  $effect(() => {
    if (off) open = false;
  });
  function outside(e: PointerEvent) {
    if (open && root && !root.contains(e.target as Node)) open = false;
  }
  function escape(e: KeyboardEvent) {
    if (e.key !== "Escape" || !open) return;
    e.preventDefault();
    open = false;
  }

  const rescan = new Rescan();
  /** What the event takes on disk; read again as files come in. */
  const bytes = $derived(card ? (space.of(card.id)?.bytes ?? 0) : 0);
  const files = $derived(card ? `${card.id} ${card.photos} ${card.videos}` : "");
  $effect(() => {
    if (files) space.refresh();
  });
  const hasFolder = $derived(card !== null && !isEmpty(card) && !card.missing);

  // ----- Rename ------------------------------------------------------------------------------------
  /** The name being typed; null when it isn't being renamed. */
  let typed: string | null = $state(null);
  let saving = $state(false);
  /** Why the name wasn't changed, or what its folder is called now. */
  let renamed: { text: string; error: boolean } | null = $state(null);
  $effect(() => {
    if (open) return;
    typed = null;
    renamed = null;
  });
  function rename() {
    typed = card?.name ?? "";
    renamed = null;
  }
  async function save(e: SubmitEvent) {
    e.preventDefault();
    const [was, on, name] = [card, host, typed?.trim()];
    if (!was || !on || name === undefined || saving) return;
    if (name === was.name) {
      typed = null;
      return;
    }
    saving = true;
    renamed = null;
    try {
      const c = await api.renameEvent(was.id, name);
      tabs.refresh(c.id, c);
      if (host === on) {
        // The region guessed from the name may be another: the species' names with it.
        on.regionChanged({ card: c, changed: 0 });
        typed = null;
        if (c.folder !== was.folder) renamed = { text: `Folder: ${c.folder.split(/[\\/]/).pop()}`, error: false };
      }
    } catch (e) {
      if (host === on) renamed = { text: String(e), error: true };
    } finally {
      saving = false;
    }
  }
  function nameKey(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    // The field's, not the menu's.
    e.preventDefault();
    e.stopPropagation();
    typed = null;
    renamed = null;
  }
  function focused(el: HTMLInputElement) {
    el.focus();
    el.select();
  }

  // ----- Other events -----------------------------------------------------------------------------
  const others = $derived(tabs.ordered);
  function go(id: number | null) {
    open = false;
    if (id === null) tabs.home();
    else if (id !== card?.id) tabs.show(id);
  }
</script>

<svelte:window onpointerdown={outside} />

{#if host}
  <!-- A disabled fieldset: its buttons take no click under a dialog, and stay buttons for the drag region. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <fieldset class="eb" disabled={off} bind:this={root} onkeydown={escape}>
    <!-- Beside the open sidebar the bar draws its edge there instead. -->
    <span class="eb-sep" class:bare={!shell.folded}></span>
    <div class="eb-ev">
      <button
        bind:this={button}
        class="eb-name"
        class:on={open}
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open}
        title={card ? eventTitle(card) : undefined}
        onclick={() => (open = !open)}
      >
        <span class="eb-title" bind:this={nameEl}>{card ? eventTitle(card) : ""}</span>
        <Icon name="caret" size={12} />
      </button>
      {#if open && card}
        <div class="eb-pop eb-menu" role="dialog" aria-label={eventTitle(card)}>
          <div class="eb-evs" role="group" aria-label="Events">
            {#each others as id, i (id)}
              {@const c = tabs.cards[id]}
              {@const k = openKey(i, others.length)}
              <button class="eb-item eb-evt" class:here={id === card.id} type="button" aria-current={id === card.id ? "page" : undefined} onclick={() => go(id)}>
                {#if c && c.cover !== null}
                  <span class="eb-thumb"><Cover id={c.cover} orientation={c.coverOrientation} alt="" ratio="1" /></span>
                {:else}
                  <span class="eb-thumb"></span>
                {/if}
                <span class="eb-evt-t">
                  <span class="eb-evt-n">{c ? eventTitle(c) : `Event ${id}`}</span>
                  {#if c && c.name}<span class="eb-evt-d">{dayRange(c.firstDay, c.lastDay)}</span>{/if}
                </span>
                {#if k}<kbd>{k}</kbd>{/if}
              </button>
            {/each}
          </div>
          <button class="eb-item eb-all" type="button" onclick={() => go(null)}><span>All events</span><kbd>Ctrl+1</kbd></button>
          <hr />
          <p class="eb-about">
            {dayRange(card.firstDay, card.lastDay)}<br />{plural(card.photos, "photo")}{#if card.videos > 0}{" · "}{plural(card.videos, "video")}{/if}{#if bytes > 0}{" · "}<span
                title={storage.offline ? "When the library was last seen" : undefined}>{size(bytes)}</span
              >{/if}
          </p>
          <div class="eb-region"><RegionPicker event={card.id} region={card.region} onchange={(r) => host.regionChanged(r)} /></div>
          <hr />
          {#if typed !== null}
            <form class="eb-form" onsubmit={save}>
              <input
                class="eb-field"
                type="text"
                aria-label="Event name"
                placeholder={dayRange(card.firstDay, card.lastDay)}
                maxlength="80"
                spellcheck="false"
                autocomplete="off"
                readonly={saving}
                bind:value={typed}
                onkeydown={nameKey}
                use:focused
              />
              <button class="eb-save" type="submit" title="Rename (Enter)" aria-label="Rename" disabled={saving}><Icon name="kept" /></button>
            </form>
          {:else}
            <button class="eb-item" type="button" title={card.origin === "imported" ? "Its folder is renamed with it" : undefined} onclick={rename}
              ><Icon name="pencil" />Rename</button
            >
          {/if}
          {#if renamed}<p class="eb-said" class:err={renamed.error} role="status">{renamed.text}</p>{/if}
          {#if card.missing && !card.away}
            <button
              class="eb-item"
              type="button"
              onclick={() => {
                open = false;
                // The dialog gives the focus back to the event's name.
                button?.focus();
                relinking.ask(card);
              }}><Icon name="folder" />Locate folder…</button
            >
          {:else if hasFolder}
            <button
              class="eb-item"
              type="button"
              onclick={() => {
                open = false;
                api.openEventFolder(card.id).catch(() => {});
              }}><Icon name="folder" />Open the folder</button
            >
            <button class="eb-item" type="button" aria-busy={rescan.running} disabled={rescan.running} onclick={() => rescan.run(card.id, (c) => host.rescanned(c))}
              ><span class="eb-ico" class:spin={rescan.running}><Icon name="rescan" /></span>Rescan the folder</button
            >
          {/if}
          <button
            class="eb-item eb-remove"
            type="button"
            title="Its photos stay where they are, untouched"
            onclick={() => {
              open = false;
              removal.ask(card);
            }}><Icon name="remove" />Remove from Pickadee</button
          >
          {#if rescan.note}<p class="eb-said" class:err={rescan.note.error} role="status">{rescan.note.text}</p>{/if}
        </div>
      {:else if rescan.note}
        <p class="eb-pop eb-said" class:err={rescan.note.error} role="status">{rescan.note.text}</p>
      {/if}
    </div>
    {#if card && host.threatened.length}
      <ThreatList sightings={host.threatened} event={eventTitle(card)} onopen={(id) => host.openPhoto(id)} />
    {/if}
    {#if card?.missing}<span class="eb-tag">{card.away ? "Its drive isn’t connected" : "Folder not found"}</span>{/if}
  </fieldset>
{/if}

<style>
  .eb {
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
    align-self: stretch;
    display: flex;
    align-items: center;
    /* Only the name gives way, and last of all. */
    flex: 0 1 auto;
  }
  .eb:disabled {
    opacity: 0.45;
  }
  .eb:disabled button {
    cursor: default;
  }
  .eb-sep {
    flex: none;
    width: 1px;
    height: 20px;
    margin: 0 8px;
    background: var(--line-2);
  }
  .eb-sep.bare {
    width: 0;
    margin: 0 8px 0 0;
  }
  button {
    cursor: pointer;
  }
  .eb-ev {
    position: relative;
    flex: 0 1 auto;
    min-width: 60px;
  }
  .eb-name {
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    height: 32px;
    padding: 0 6px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--muted);
  }
  .eb-name:hover,
  .eb-name.on {
    background: var(--hover);
  }
  .eb-title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font: 600 15px/1.3 var(--display);
    color: var(--text);
  }
  /* It gives way before the name does. */
  .eb-tag {
    flex: 0 1000 auto;
    min-width: 0;
    margin-left: 4px;
    padding: 3px 9px;
    border-radius: 999px;
    border: 1px solid var(--line-3);
    color: var(--muted);
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .eb button:focus-visible {
    outline-offset: -2px;
  }

  .eb-pop {
    position: absolute;
    top: calc(100% + 8px);
    z-index: 60;
    box-sizing: border-box;
    border: 1px solid var(--line-3);
    border-radius: 12px;
    background: var(--card);
    box-shadow: 0 16px 40px rgba(0, 0, 0, 0.55);
  }
  .eb-menu {
    left: 0;
    width: 300px;
    padding: 6px;
  }
  /* Many open events scroll; the event's own part below stays in reach. */
  .eb-evs {
    max-height: min(360px, calc(100vh - 420px));
    min-height: 96px;
    overflow-y: auto;
    scrollbar-width: thin;
  }
  .eb-evt {
    min-height: 44px;
    padding: 4px 6px;
  }
  .eb-thumb {
    flex: none;
    width: 30px;
    height: 30px;
    border-radius: 6px;
    overflow: hidden;
    background: var(--raise);
  }
  .eb-evt-t {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    line-height: 1.3;
  }
  .eb-evt-n {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .eb-evt-d {
    font-size: 11.5px;
    color: var(--muted);
  }
  .eb-evt.here .eb-evt-n {
    color: var(--accent);
  }
  .eb-all {
    justify-content: space-between;
  }
  .eb-menu kbd {
    flex: none;
    margin-left: auto;
    padding: 1px 5px;
    border: 1px solid var(--line-3);
    border-radius: 4px;
    font: 11px/1.4 var(--mono, ui-monospace, monospace);
    color: var(--muted);
  }
  .eb-about {
    margin: 0;
    padding: 6px 10px 8px;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--muted);
  }
  .eb-region {
    padding: 0 8px 8px;
  }
  /* The place's list hangs low: fewer rows in a short window. */
  .eb-region :global(.rp-list) {
    max-height: min(288px, calc(100vh - 460px));
  }
  .eb-menu hr {
    height: 1px;
    margin: 0 0 6px;
    border: 0;
    background: var(--line-2);
  }
  .eb-item {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 34px;
    padding: 0 10px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--text);
    font-size: 13px;
    text-align: left;
  }
  .eb-item:hover:not(:disabled) {
    background: var(--raise);
  }
  .eb-item:disabled {
    color: var(--faint);
  }
  .eb-form {
    display: flex;
    gap: 4px;
    padding: 0 4px 4px;
  }
  .eb-field {
    box-sizing: border-box;
    flex: 1 1 auto;
    min-width: 0;
    height: 34px;
    padding: 0 10px;
    border: 1px solid var(--line-3);
    border-radius: 8px;
    background: var(--ground);
    color: var(--text);
    font-size: 13px;
  }
  .eb-field::placeholder {
    color: var(--faint);
  }
  .eb-save {
    flex: none;
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--text);
  }
  .eb-save:hover:not(:disabled) {
    background: var(--raise);
  }
  .eb-save:disabled {
    color: var(--faint);
  }
  .eb-remove:hover:not(:disabled) {
    color: var(--reject);
  }
  .eb-ico.spin {
    animation: eb-spin 0.9s linear infinite;
  }
  @keyframes eb-spin {
    to {
      transform: rotate(360deg);
    }
  }
  /* What the rescan changed, for a few seconds: in the menu, or under the name once it is closed. */
  .eb-said {
    margin: 0;
    overflow-wrap: anywhere;
    padding: 6px 10px 8px;
    font-size: 12.5px;
    color: var(--muted);
  }
  .eb-said.eb-pop {
    left: 0;
    width: max-content;
    max-width: min(520px, calc(100vw - 200px));
    padding: 8px 12px;
    color: var(--text);
  }
  .eb-said.err {
    color: var(--reject);
  }
</style>
