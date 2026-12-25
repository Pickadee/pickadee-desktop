<script lang="ts">
  // The menu a right-click on a photo opens, and Export to's list on its own (the grid footer's
  // Export to, the photo view's export button): the canvas's "Photo menu" (PhotoMenu.dc.html).
  // Export to lists the programs found on this computer and the ones chosen by hand, then Choose a
  // program; the two exported to most are quick actions under it. When a photo has a denoised
  // version the list says which one goes, Denoised unless the user says Original (remembered per
  // program; a row that differs from the switch says so). State and actions: lib/export.svelte.ts.
  import { tick } from "svelte";
  import type { Params } from "../lib/commands";
  import { exporter } from "../lib/export.svelte";
  import { exportLabel, quickTitle, rowNote, switchSide } from "../lib/export";

  const W = 236;
  const EDGE = 8;
  const o = $derived(exporter.open);
  const n = $derived(o?.photos.length ?? 0);

  let { oncommand }: { oncommand: (id: string, params?: Params) => void } = $props();
  /** The menu goes, and Cull's command runs on what the menu was opened on. */
  function run(id: string, params?: Params) {
    exporter.close();
    oncommand(id, params);
  }
  const version = $derived(exporter.chose ? { version: exporter.chose } : {});
  /** Export to's list shows beside the menu. */
  let sub = $state(false);
  let root = $state<HTMLElement | undefined>();
  let menuH = $state(0);
  let listH = $state(0);
  let vw = $state(typeof window === "undefined" ? 1440 : window.innerWidth);
  let vh = $state(typeof window === "undefined" ? 900 : window.innerHeight);

  // Where it goes: at the pointer, or against the button, kept inside the window.
  const place = $derived.by(() => {
    if (!o) return null;
    const a = o.anchor;
    if (a.at === "box") {
      const left = Math.max(EDGE, Math.min(a.box.right - W, vw - EDGE - W));
      return a.below
        ? { left, top: Math.min(a.box.bottom + 8, Math.max(EDGE, vh - EDGE - listH)), flip: false }
        : { left, top: Math.max(EDGE, a.box.top - 8 - listH), flip: false };
    }
    const left = Math.max(EDGE, Math.min(a.x, vw - EDGE - W));
    const top = Math.max(EDGE, Math.min(a.y, vh - EDGE - menuH));
    // The list opens to the right, or to the left when there is no room.
    return { left, top, flip: left + W + 4 + W > vw - EDGE };
  });
  /** The list beside the menu, moved up when it would leave the window. */
  const subUp = $derived(place ? Math.min(0, vh - EDGE - (place.top + listH)) : 0);

  $effect(() => {
    if (!o) return;
    sub = false;
    // The keys are the menu's while it shows: its first item takes the focus.
    tick().then(() => items(root)[0]?.focus());
  });

  const items = (el: Element | null | undefined) => (el ? [...el.querySelectorAll<HTMLElement>('[role="menuitem"]:not([aria-disabled="true"]), .pm-ver button')] : []);

  async function openSub(focus = false) {
    if (n === 0) return;
    sub = true;
    if (focus) {
      await tick();
      items(root?.querySelector(".pm-sub"))[0]?.focus();
    }
  }

  function key(e: KeyboardEvent) {
    if (!o) return;
    // Nothing behind the menu takes a key meanwhile (K and X would decide photos).
    e.stopPropagation();
    const active = document.activeElement as HTMLElement | null;
    const inSub = !!active?.closest(".pm-sub") && o.kind === "menu";
    if (e.key === "Escape") {
      e.preventDefault();
      if (inSub) {
        sub = false;
        root?.querySelector<HTMLElement>(".pm-export")?.focus();
      } else exporter.close();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const all = items(active?.closest(".pm") ?? root);
      const i = all.indexOf(active!);
      all[(i + (e.key === "ArrowDown" ? 1 : all.length - 1)) % all.length]?.focus();
    } else if (e.key === "ArrowRight" && active?.classList.contains("pm-export")) {
      e.preventDefault();
      openSub(true);
    } else if (e.key === "ArrowLeft" && inSub) {
      e.preventDefault();
      sub = false;
      root?.querySelector<HTMLElement>(".pm-export")?.focus();
    } else if (e.key !== "Enter" && e.key !== " " && e.key !== "Tab") e.preventDefault();
  }

  // A press anywhere else closes it; the button that opened a list closes it itself (its click toggles).
  const outside = (e: Event) => {
    if (!o || !(e.target instanceof Element)) return;
    if (root?.contains(e.target) || e.target.closest("[data-export-toggle]")) return;
    exporter.close();
  };
</script>

<svelte:window
  onkeydowncapture={key}
  onpointerdowncapture={outside}
  onwheelcapture={outside}
  onblur={() => exporter.close()}
  onresize={() => {
    vw = window.innerWidth;
    vh = window.innerHeight;
    exporter.close();
  }}
/>

{#snippet list()}
  {#if exporter.denoised > 0}
    <!-- Only when a photo has a denoised version: which one goes. -->
    <div class="pm-ver" role="group" aria-label="Version">
      <button type="button" class:on={switchSide(exporter.chose) === "denoised"} aria-pressed={switchSide(exporter.chose) === "denoised"} onclick={() => (exporter.chose = "denoised")}
        >Denoised</button
      >
      <button type="button" class:on={switchSide(exporter.chose) === "original"} aria-pressed={switchSide(exporter.chose) === "original"} onclick={() => (exporter.chose = "original")}
        >Original</button
      >
    </div>
    <div class="pm-sep"></div>
  {/if}
  {#each exporter.programs as p (p.id)}
    {@const note = rowNote(p, exporter.chose, exporter.denoised)}
    <button class="pm-i" type="button" role="menuitem" title={p.name} onclick={() => o && run("export.to", { program: p.id, photos: o.photos, ...version })}
      ><span class="pm-l">{p.name}</span>{#if note}<span class="pm-n">{note}</span>{/if}</button
    >
  {/each}
  {#if exporter.programs.length}<div class="pm-sep"></div>{/if}
  <button class="pm-i pm-choose" type="button" role="menuitem" onclick={() => o && run("export.choose", { photos: o.photos, ...version })}><span class="pm-l">Choose a program…</span></button>
  <div class="pm-sep"></div>
  <button class="pm-i pm-choose" type="button" role="menuitem" onclick={() => o && run("export.crops", { photos: o.photos })}><span class="pm-l">Cropped JPEGs…</span></button>
  <button class="pm-i pm-choose" type="button" role="menuitem" onclick={() => run("export.ebird")}><span class="pm-l">eBird checklist…</span></button>
{/snippet}

{#if o && place}
  {#if o.kind === "list"}
    <div class="pm pm-fixed pm-sub" role="menu" aria-label="Export to" bind:this={root} bind:offsetHeight={listH} style:left="{place.left}px" style:top="{place.top}px">
      {@render list()}
    </div>
  {:else}
    <div class="pm-wrap" bind:this={root} style:left="{place.left}px" style:top="{place.top}px">
      <div class="pm" role="menu" aria-label="Photo" bind:offsetHeight={menuH}>
        <button
          class="pm-i pm-export"
          class:open={sub}
          type="button"
          role="menuitem"
          aria-haspopup="menu"
          aria-expanded={sub}
          aria-disabled={n === 0}
          onpointerenter={() => openSub()}
          onclick={() => (sub ? (sub = false) : openSub(true))}
          ><svg class="pm-ic" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
            ><path d="M13 4h7v7"></path><path d="M20 4l-9 9"></path><path d="M18 14.5V18a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h3.5"></path></svg
          ><span class="pm-l">{exportLabel(n)}</span><svg class="pm-go" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
            ><path d="M9 6l6 6-6 6"></path></svg
          ></button
        >
        {#if n > 0}
          <!-- Quick actions: the programs exported to most often, one click each. -->
          {#each exporter.quick as p (p.id)}
            <button class="pm-i pm-q" type="button" role="menuitem" title={quickTitle(p, n, exporter.denoised)} onpointerenter={() => (sub = false)} onclick={() => run("export.to", { program: p.id, photos: o.photos })}
              ><span class="pm-l">{p.name}</span></button
            >
          {/each}
        {/if}
        <div class="pm-sep"></div>
        <button class="pm-i" type="button" role="menuitem" onpointerenter={() => (sub = false)} onclick={() => run("photo.showInFolder", { photos: o.folder })}
          ><svg class="pm-ic" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
            ><path d="M3 7.5a2 2 0 0 1 2-2h4l2 2.2h8a2 2 0 0 1 2 2v7.8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"></path></svg
          ><span class="pm-l">Show in folder</span></button
        >
      </div>
      {#if sub}
        <div class="pm pm-sub pm-side" class:flip={place.flip} role="menu" aria-label="Export to" bind:offsetHeight={listH} style:top="{subUp}px">
          {@render list()}
        </div>
      {/if}
    </div>
  {/if}
{/if}

<style>
  .pm-wrap {
    position: fixed;
    z-index: 50;
  }
  .pm {
    box-sizing: border-box;
    width: 236px;
    padding: 6px;
    border-radius: 12px;
    background: var(--card);
    border: 1px solid var(--line-3);
    box-shadow: 0 16px 40px rgba(0, 0, 0, 0.5);
    font-size: 13px;
    line-height: 1.45;
    color: var(--text);
  }
  .pm-fixed {
    position: fixed;
    z-index: 50;
  }
  /* Over the photo in full screen (Cull's `.stage.full`). */
  :global(html.pickadee-photo-full) .pm-wrap,
  :global(html.pickadee-photo-full) .pm-fixed {
    z-index: 100050;
  }
  .pm-side {
    position: absolute;
    left: calc(100% + 4px);
  }
  .pm-side.flip {
    left: auto;
    right: calc(100% + 4px);
  }
  .pm-i {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 34px;
    padding: 0 10px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text);
    font-size: 13px;
    text-align: left;
    cursor: pointer;
  }
  .pm-i:hover,
  .pm-i:focus-visible,
  .pm-i.open {
    background: var(--hover);
    outline: none;
  }
  .pm-i[aria-disabled="true"] {
    color: var(--faint);
    cursor: default;
    background: transparent;
  }
  /* Under Export to, in line with its label. */
  .pm-q {
    padding-left: 35px;
  }
  .pm-choose {
    color: var(--muted);
  }
  .pm-ic {
    flex: 0 0 auto;
    color: var(--muted);
  }
  .pm-go {
    flex: 0 0 auto;
    color: var(--faint);
  }
  .pm-l {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pm-n {
    flex: 0 0 auto;
    font: 11px var(--mono);
    color: var(--faint);
  }
  .pm-sep {
    height: 1px;
    margin: 4px 6px;
    background: var(--line-2);
  }
  .pm-ver {
    display: flex;
    gap: 2px;
    margin: 2px 2px 0;
    padding: 3px;
    border-radius: 9px;
    background: var(--panel);
    border: 1px solid var(--line-2);
  }
  .pm-ver + .pm-sep {
    margin-top: 6px;
  }
  .pm-ver button {
    flex: 1 1 0;
    min-height: 26px;
    padding: 0 8px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--muted);
    font-size: 12.5px;
    font-weight: 500;
    cursor: pointer;
  }
  .pm-ver button.on {
    background: var(--line-2);
    color: var(--text);
  }
  .pm-ver button:focus-visible {
    outline: 1px solid var(--line-3);
  }
</style>
