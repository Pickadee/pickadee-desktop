<script lang="ts">
  // Pickadee's own title bar (plan shell-a), from the mockup's `.k-tb`: the eye mark and "Pickadee", the
  // one search bar in the middle (SearchBar: events, animals, photos; Ctrl+K), then
  // the library's chip, the engine's chip only when it warns, and a gear
  // (Settings). The window has no Windows title bar: tauri-plugin-frame draws the minimise,
  // maximise and close buttons over the bar's right end, with Snap Layouts on maximise, and the bar
  // leaves them room. The bar is the drag region, its buttons apart (Tauri's "deep" region, in which
  // buttons still click): dragging it moves the window and a double-click maximises it.
  // Outside the app three placeholders stand in for the window buttons, so screenshots look like
  // the window. During the first run (`bare`) it is the eye mark and "Pickadee" alone.
  // While Cull is on screen the bar is the event's: the mark without the word, then
  // the event's name and menu (EventBar), and the search folded to its icon. With the sidebar open
  // beside Cull the mark and the word take its width, so the name starts where the sidebar ends; beside
  // its icons the mark alone does. While the sidebar's Events row isn't there in words, "Events"
  // before the name leads back to them. The name is never cut
  // while the chips' words can give way first (`level`).
  //
  // The chip shows the device the engine runs on, with its detector, eye models and species model
  // in the title, and warns when something is off (lib/engine.ts and the one status poll in
  // lib/engine.svelte.ts, both shared with Settings' Engine and models). The gear opens and closes Settings, a layer below the bar; while it shows the
  // gear is accent-coloured and the search closes it before doing its own thing.
  import { onMount, tick as rendered, untrack } from "svelte";
  import { inApp } from "../lib/api";
  import { analysisOf, chipOf, webgl as probeWebgl, type Webgl } from "../lib/engine";
  import { engine } from "../lib/engine.svelte";
  import { count, eventTitle } from "../lib/format";
  import { cullBar } from "../lib/cullbar.svelte";
  import { LEVEL_COLOR } from "../lib/space";
  import { storageChip } from "../lib/storage";
  import { storage } from "../lib/storage.svelte";
  import { router } from "../lib/router.svelte";
  import { shell } from "../lib/shell.svelte";
  import { run } from "../lib/app.svelte";
  import { modelsChip } from "../lib/models";
  import { models } from "../lib/models.svelte";
  import { update } from "../lib/update.svelte";
  import { updateView } from "../lib/update";
  import BulbulMark from "./BulbulMark.svelte";
  import EventBar from "./EventBar.svelte";
  import LibrarySpace from "./LibrarySpace.svelte";
  import SearchBar from "./SearchBar.svelte";

  /** The first run's bar: the logo and the window buttons only. */
  let { bare = false }: { bare?: boolean } = $props();

  const settingsOn = $derived(router.settingsOpen);
  /** Home's import drawer veils the page below the bar, not the bar itself: its search and gear are
   * disabled meanwhile. Not `inert`: a click would fall through to the drag
   * region and a double-click there would maximise; Tauri's drag script never drags from a button,
   * disabled or not. The window buttons and dragging the empty bar still work. Settings veils the
   * page too, but leaves the bar working. */
  const veiled = $derived(shell.veiled);

  /** The WebView's WebGL renderer, for raw viewing; null until probed (and outside the app). */
  let webgl = $state<Webgl | null>(null);
  // The mock's engine shows here only when it is on the CPU (`?scenario=engine-cpu`).
  const chip = $derived(
    inApp || engine.status?.device?.provider === "cpu" ? chipOf(engine.status, webgl) : { text: "Mock data", warn: false, title: undefined },
  );

  onMount(() => {
    if (inApp) webgl = probeWebgl();
    // Outside the app the first run's engine has not started, as before the mock had a status.
    if (!inApp && bare) return;
    return engine.watch();
  });

  // The analysis under way: "Analysing 412 of 1,184" with a ring for the share, while
  // photos wait; it counts the photos an import has still to copy, and goes with the last photo.
  // A handful of photos (one measured again after an eye mark) shows nothing.
  const work = $derived(analysisOf(engine.status, 5));
  /** The ring's circumference (r 6) and the part drawn. */
  const RING = 2 * Math.PI * 6;
  const dash = (share: number) => `${(RING * share).toFixed(2)} ${RING.toFixed(2)}`;

  // Where the photos live, whether it answers (storage.rs, lib/storage.svelte.ts) and how full its
  // disk is (lib/space.ts): a bar in green, yellow or red, with the free space in figures from
  // yellow on; grey at the last known fill while the folder is away. Its click looks at the folder
  // again and opens its panel (LibrarySpace); under a veil it only looks. The time in its title
  // ("offline for 4 min") moves on with a minute's tick.
  let now = $state(Date.now());
  const place = $derived(storageChip(storage.status, now));
  let storeChip: HTMLButtonElement | undefined = $state();
  let spaceOpen = $state(false);
  function openSpace() {
    now = Date.now();
    storage.look();
    spaceOpen = !spaceOpen && !veiled;
  }
  $effect(() => {
    if (veiled) spaceOpen = false;
  });
  onMount(() => {
    const stop = storage.watch();
    const tick = setInterval(() => (now = Date.now()), 60_000);
    return () => {
      stop();
      clearInterval(tick);
    };
  });

  // The plugin's window buttons aren't Tab stops and never take the focus, like Windows' own. The
  // plugin puts them first in the page, so they would be the first three Tab stops, and Enter or
  // Space after a click would minimise or close again.
  onMount(() => {
    if (!inApp) return;
    const noFocus = (e: MouseEvent) => {
      if (e.target instanceof Element && e.target.closest("[id^='frame-tb-']")) e.preventDefault();
    };
    document.addEventListener("mousedown", noFocus, true);
    const untab = () => {
      const buttons = ["frame-tb-minimize", "frame-tb-maximize", "frame-tb-close"].map((id) => document.getElementById(id));
      for (const b of buttons) if (b) b.tabIndex = -1;
      return buttons.every(Boolean);
    };
    // The plugin adds them once the page has loaded, which can be after the bar mounts.
    const watch: MutationObserver | null = untab() ? null : new MutationObserver(() => untab() && watch?.disconnect());
    watch?.observe(document.body, { childList: true, subtree: true });
    return () => {
      document.removeEventListener("mousedown", noFocus, true);
      watch?.disconnect();
    };
  });

  // An update downloaded (lib/update.svelte.ts): "Restart to update" before the library.
  const pill = $derived(updateView(update.report, now).pill);
  onMount(() => update.watch());

  // The models not here yet: how far their download is, or that it needs a look.
  const missing = $derived(modelsChip(models.report));
  onMount(() => models.watch());

  // ----- The event's bar: what gives way so its name stays whole ----------------------------------
  const culling = $derived(!bare && router.screen === "cull" && cullBar.host !== null);
  /** The sidebar's width, or its icons': beside Cull the brand is as wide. */
  const besideW = $derived(shell.folded ? 64 : shell.sideW);
  /** 1: the library's and the analysis' words go. */
  let level = $state(0);
  const MAX_LEVEL = 1;
  let barW = $state(0);
  let nameEl: HTMLElement | undefined = $state();
  /** What changes the bar's width needs. */
  const barNeeds = $derived.by(() => {
    const h = cullBar.host;
    if (!culling || !h) return "";
    return [barW, besideW, shell.folded, h.card ? eventTitle(h.card) : "", h.card?.missing, pill ? 1 : 0, work ? String(work.total).length : 0, place.state, chip.warn].join("|");
  });
  let fitting = 0;
  async function fit() {
    const run = ++fitting;
    level = 0;
    await rendered();
    while (run === fitting && level < MAX_LEVEL && nameEl && nameEl.scrollWidth > nameEl.clientWidth) {
      level++;
      await rendered();
    }
  }
  $effect(() => {
    if (barNeeds && nameEl) untrack(fit);
  });
  /** In the event's bar, the words the chips lose first. */
  const tight = $derived(culling && level >= 1);
</script>

<header class="tb" class:app={inApp} class:culling data-tauri-drag-region="deep" bind:clientWidth={barW}>
  <div class="tb-brand" class:icons={culling && shell.folded} style:width={culling ? `${besideW}px` : undefined}>
    <BulbulMark size={22} />
    {#if !culling || !shell.folded}<span class="tb-word">Pickadee</span>{/if}
  </div>
  {#if culling && shell.folded}
    <button class="tb-back" type="button" title="All events (Ctrl+1)" aria-keyshortcuts="Control+1" disabled={veiled || settingsOn} onclick={() => run("go.events")}>
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
        ><path d="M15 6l-6 6 6 6"></path></svg
      >Events
    </button>
  {/if}
  {#if culling}<EventBar off={veiled || settingsOn} bind:nameEl />{/if}
  <div class="tb-fill"></div>
  {#if !bare}
    <SearchBar disabled={veiled} compact={culling} />
    {#if !culling}<div class="tb-fill"></div>{/if}
    <div class="tb-tools">
      {#if pill}
        <button class="upd" type="button" title={pill} aria-label={pill} disabled={update.restarting} onclick={() => run("update.restart")}>
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
            ><path d="M20 11a8 8 0 1 0-2.3 5.7"></path><path d="M20 5v6h-6"></path></svg
          >
          {#if !tight}Restart to update{/if}
        </button>
      {/if}
      {#if missing}
        <button class="gpu store" type="button" title={missing.title} aria-label={missing.title} disabled={veiled} onclick={() => run("settings.open", { section: "engine" })}>
          {#if missing.share !== null}
            <svg class="ring" width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true"
              ><circle class="ring-track" cx="8" cy="8" r="6" stroke-width="2.5"></circle><circle
                class="ring-arc"
                cx="8"
                cy="8"
                r="6"
                stroke-width="2.5"
                stroke-dasharray={dash(missing.share)}
              ></circle></svg
            >
          {:else}
            <span class="pulse" class:low={missing.warn} class:idle={!missing.warn}></span>
          {/if}
          {missing.text}
        </button>
      {/if}
      {#if work}
        <span class="gpu work" title={work.title}>
          <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true"
            ><circle class="ring-track" cx="8" cy="8" r="6" stroke-width="2.5"></circle><circle
              class="ring-arc"
              cx="8"
              cy="8"
              r="6"
              stroke-width="2.5"
              stroke-linecap="round"
              stroke-dasharray={dash(work.analysed / work.total)}
            ></circle></svg
          >
          {#if !tight}
            Analysing
            <span class="work-n">{count(work.analysed)} of {count(work.total)}</span>
          {/if}
        </span>
      {/if}
      <button
        class="gpu store"
        class:dot={tight && place.state !== "offline"}
        class:offline={place.state === "offline"}
        type="button"
        title={place.title}
        aria-label="{place.text}: {place.title}"
        aria-haspopup="dialog"
        aria-expanded={spaceOpen}
        bind:this={storeChip}
        onclick={openSpace}
        ><span class="pulse" class:warn={place.state === "offline"} class:idle={place.state === "checking"}></span>{#if !tight || place.state === "offline"}{place.text}{/if}{#if place.fill && !tight}<span
            class="disk"
            aria-hidden="true"
            ><i style:width="{place.fill.pct}%" style:background={place.fill.level ? LEVEL_COLOR[place.fill.level] : "var(--faint)"}></i></span
          >{/if}{#if place.free && !tight}<span class="disk-free" class:red={place.fill?.level === "full"}>{place.free}</span>{/if}</button
      >
      <!-- The engine shows only when something is wrong with it (the user, 22 Nov 2026). -->
      {#if chip.warn}<span class="gpu" title={chip.title}><span class="pulse warn"></span>{chip.text}</span>{/if}
      <button
        class="tb-icon"
        id="tb-gear"
        class:on={settingsOn}
        type="button"
        title="Settings (Ctrl+,)"
        aria-label="Settings"
        aria-haspopup="dialog"
        aria-expanded={settingsOn}
        aria-keyshortcuts="Control+Comma"
        disabled={veiled}
        onclick={() => run("settings.toggle")}
      >
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" aria-hidden="true"
          ><path
            d="M10.19 5.24L10.66 2.49L13.34 2.49L13.81 5.24L15.5 5.94L17.78 4.33L19.67 6.22L18.06 8.5L18.76 10.19L21.51 10.66L21.51 13.34L18.76 13.81L18.06 15.5L19.67 17.78L17.78 19.67L15.5 18.06L13.81 18.76L13.34 21.51L10.66 21.51L10.19 18.76L8.5 18.06L6.22 19.67L4.33 17.78L5.94 15.5L5.24 13.81L2.49 13.34L2.49 10.66L5.24 10.19L5.94 8.5L4.33 6.22L6.22 4.33L8.5 5.94Z"
            stroke="currentColor"
            stroke-width="1.7"
            stroke-linejoin="round"
          ></path><circle cx="12" cy="12" r="3" stroke="currentColor" stroke-width="1.7"></circle></svg
        >
      </button>
    </div>
  {/if}
  {#if !inApp}
    <div class="tb-caps-mock" aria-hidden="true">
      <span
        ><svg width="10" height="10" viewBox="0 0 10 10"><path d="M0 5h10" stroke="currentColor" stroke-width="1"></path></svg></span
      >
      <span
        ><svg width="10" height="10" viewBox="0 0 10 10"
          ><rect x=".5" y=".5" width="9" height="9" fill="none" stroke="currentColor" stroke-width="1"></rect></svg
        ></span
      >
      <span
        ><svg width="10" height="10" viewBox="0 0 10 10"><path d="M0 0l10 10M10 0 0 10" stroke="currentColor" stroke-width="1"></path></svg></span
      >
    </div>
  {/if}
</header>

{#if spaceOpen}
  <LibrarySpace
    status={storage.status}
    away={place.away}
    chip={storeChip}
    onclose={(toChip) => {
      spaceOpen = false;
      if (toChip) storeChip?.focus();
    }}
  />
{/if}

<style>
  /* 44 px with its line, the height of the plugin's buttons. */
  .tb {
    flex: none;
    box-sizing: border-box;
    height: var(--titlebar-h);
    display: flex;
    align-items: center;
    background: var(--panel);
    border-bottom: 1px solid var(--line);
  }
  /* In the app the plugin's three 46 px buttons (main.rs) sit over the right end. Not its
     --tauri-frame-controls-width: the plugin measures that once, and in a developer run before
     Pickadee's styles apply, so it can be 12 px short until the window is resized. */
  .tb.app {
    padding-right: 138px;
  }
  .tb-brand {
    flex: none;
    white-space: nowrap;
    display: flex;
    align-items: center;
    gap: 9px;
    height: 100%;
    padding: 0 14px 0 16px;
    font: 700 16px/1 var(--display);
    letter-spacing: -0.01em;
  }
  /* As wide as the sidebar, whose edge goes on up through the bar. */
  .tb.culling .tb-brand {
    box-sizing: border-box;
    padding: 0 14px 0 16px;
    border-right: 1px solid var(--line);
  }
  .tb.culling .tb-brand.icons {
    justify-content: center;
    padding: 0;
  }
  .tb-back {
    flex: none;
    margin-left: 8px;
    display: flex;
    align-items: center;
    gap: 5px;
    height: 32px;
    padding: 0 10px 0 6px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--muted);
    font-size: 13px;
    font-weight: 500;
    cursor: pointer;
  }
  .tb-back:hover {
    background: var(--hover);
    color: var(--text);
  }
  .tb-back:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .tb-fill {
    flex: 1 1 auto;
    align-self: stretch;
  }
  /* Somewhere to drag the window by, whatever the name's length. */
  .tb.culling .tb-fill {
    min-width: 12px;
  }
  /* Under the import drawer. */
  .tb-icon:disabled {
    opacity: 0.45;
    cursor: default;
  }
  /* Its right edge is the line before the window buttons. */
  .tb-tools {
    align-self: stretch;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 0 10px 0 8px;
    border-right: 1px solid var(--line);
  }
  .tb-icon {
    box-sizing: border-box;
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    padding: 0;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--muted);
    cursor: pointer;
  }
  .tb-icon:hover:not(:disabled) {
    color: var(--text);
    background: var(--hover);
  }
  /* The gear while Settings shows, under the pointer too. */
  .tb-icon.on,
  .tb-icon.on:hover:not(:disabled) {
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  .tb-icon.on:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 18%, transparent);
  }
  /* pickadee.css's chip, at the title bar's height. */
  .gpu {
    flex: none;
    box-sizing: border-box;
    height: 28px;
    gap: 7px;
    padding: 0 10px;
    margin: 0 4px;
    white-space: nowrap;
  }
  /* The analysis' count: a ring that fills from the top, and the numbers in the text colour. */
  .ring,
  .work svg {
    flex: none;
    transform: rotate(-90deg);
  }
  .ring-track {
    stroke: var(--line-2);
  }
  .ring-arc {
    stroke: var(--accent);
  }
  .work-n {
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }
  .pulse.warn {
    background: var(--reject);
    box-shadow: 0 0 0 3px rgba(238, 90, 60, 0.18);
  }
  .pulse.low {
    background: var(--low);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--low) 18%, transparent);
  }
  /* The storage chip: a button (it looks again), drawn as the engine's chip. */
  .store {
    font: inherit;
    font-size: 12px;
    background: transparent;
    cursor: pointer;
  }
  /* Alone, its dot is still a button to the library's panel. */
  .store.dot {
    justify-content: center;
    width: 28px;
    margin: 0;
    padding: 0;
    border-color: transparent;
  }
  .store:hover {
    border-color: var(--line-3);
    color: var(--text);
  }
  .disk {
    display: block;
    width: 44px;
    height: 6px;
    border-radius: 999px;
    background: var(--line-3);
    overflow: hidden;
  }
  .disk i {
    display: block;
    height: 100%;
    border-radius: 999px;
  }
  .disk-free {
    color: var(--text);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .disk-free.red {
    color: var(--reject);
  }
  /* Narrower than the window goes: the bar alone. */
  @media (max-width: 700px) {
    .disk-free {
      display: none;
    }
  }
  .store.offline {
    color: var(--reject);
    background: color-mix(in srgb, var(--reject) 10%, transparent);
    border-color: color-mix(in srgb, var(--reject) 45%, var(--line-2));
  }
  /* The update pill: the accent, filled. */
  .upd {
    flex: none;
    box-sizing: border-box;
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 28px;
    margin: 0 4px;
    padding: 0 11px;
    border: 0;
    border-radius: 999px;
    background: var(--accent);
    color: var(--ground);
    font: inherit;
    font-size: 12px;
    font-weight: 600;
    white-space: nowrap;
    cursor: pointer;
  }
  .upd:hover:not(:disabled) {
    filter: brightness(1.08);
  }
  .upd:disabled {
    opacity: 0.6;
    cursor: default;
  }
  .pulse.idle {
    background: var(--faint);
    box-shadow: none;
  }
  .tb-caps-mock {
    align-self: stretch;
    display: flex;
  }
  .tb-caps-mock > span {
    width: 46px;
    display: grid;
    place-items: center;
    color: var(--muted);
  }
</style>
