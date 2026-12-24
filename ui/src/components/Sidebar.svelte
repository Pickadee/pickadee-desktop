<script lang="ts">
  // The sidebar (plan shell-a, the mockup's `.k-side`, reworked on the design canvas): the Life list
  // first (the page says how many species), then Events with its count, which is All events (Home),
  // and under it, full width and with no label, the events you opened, each with its cover, title
  // and step. Life list goes above because the open events can be many: it must never be pushed
  // out of sight. A caret at the end of the Events row collapses that list (remembered,
  // sideevents.svelte.ts). Only the list scrolls; the two rows stay on top and the foot at the bottom.
  // At the foot, the card in the reader (CardBox), and above it a camera plugged in by USB in a mode
  // that can't be read (CameraBox). The fold button ends the Life list's row.
  // It is open on every screen, Cull's grid included, until the user folds it (Ctrl+B); beside Cull's
  // photo or videos it is folded until the user opens it (shell.svelte.ts). Folded, it keeps the icons and
  // the open events' covers, even with the list collapsed, since the caret isn't there to bring
  // them back; the one on screen is ringed in the accent, and the titles move into tooltips.
  // Keys (from the tab strip it replaces): Ctrl+Tab and Ctrl+Shift+Tab cycle, Ctrl+W closes the
  // event on screen, Ctrl+1 is All events, Ctrl+2 to Ctrl+8 the events in order, Ctrl+9 the last.
  // Ctrl+B folds, Ctrl+, opens or closes Settings (Ctrl+K and Ctrl+Shift+F are the title bar's
  // SearchBar). A middle click closes
  // an event. Under the import drawer the sidebar takes no clicks and only Ctrl+B
  // works. Under Settings it takes no clicks either; the keys that go somewhere close Settings
  // first, Ctrl+W closes only Settings, and Ctrl+B still folds.
  import { onMount, tick, untrack } from "svelte";
  import * as api from "../lib/api";
  import type { EventCard } from "../lib/api";
  import { count, dayRange, eventTitle, plural } from "../lib/format";
  import { stepNow } from "../lib/library";
  import { EVENT_SCREENS, router } from "../lib/router.svelte";
  import { shell } from "../lib/shell.svelte";
  import { sideEvents } from "../lib/sideevents.svelte";
  import { tabs } from "../lib/tabs.svelte";
  import CameraBox from "./CameraBox.svelte";
  import CardBox from "./CardBox.svelte";
  import Cover from "./Cover.svelte";

  const folded = $derived(shell.folded);
  const allOn = $derived(router.screen === "home");
  const eventScreen = $derived(EVENT_SCREENS.includes(router.screen));
  const eventsOn = $derived(allOn || eventScreen);
  const lifeOn = $derived(router.screen === "lifelist");

  let aside = $state<HTMLElement | null>(null);

  const titleOf = (id: number) => {
    const c = tabs.cards[id];
    return c ? eventTitle(c) : `Event ${id}`;
  };
  /** "Mangrove egrets · Sat 23 May 2026 · 87 photos"; an event without a name shows its dates once. */
  const tooltip = (c: EventCard | undefined, id: number) =>
    c
      ? [c.name, dayRange(c.firstDay, c.lastDay), plural(c.photos, "photo")]
          .filter(Boolean)
          .join(" · ")
      : `Event ${id}`;

  /** "38 / 87" while culling (decided / photos), another step by its name ("Rejects · 8 to confirm"),
   * or "Done". The current step first; a step running in the background (Analyse) only when none is current. */
  function stepLine(c: EventCard | undefined): string {
    if (!c) return "";
    const s = stepNow(c);
    if (!s) return "Done";
    const cull = s.name === "Cull" ? /^([\d,]+) of ([\d,]+) decided$/.exec(s.count) : null;
    if (cull) return `${cull[1]} / ${cull[2]}`;
    return s.count ? `${s.name} · ${s.count}` : s.name;
  }

  // Where Ctrl+Tab and Ctrl+1–9 lead, as tabs.cycle and tabs.jump go: an open event, null for All
  // events, undefined for nowhere.
  function cycleTarget(dir: 1 | -1): number | null {
    const all: (number | null)[] = [null, ...tabs.ordered];
    return all[(all.indexOf(tabs.active) + dir + all.length) % all.length];
  }
  function jumpTarget(n: number): number | null | undefined {
    if (n === 1) return null;
    const shown = tabs.ordered;
    return n === 9 ? shown[shown.length - 1] : shown[n - 2];
  }
  /** The screen would change: another event, or All events from elsewhere. */
  const goesSomewhere = (to: number | null | undefined) =>
    to === undefined ? false : to === null ? router.screen !== "home" : to !== tabs.active;

  function key(e: KeyboardEvent) {
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    const k = e.key.toLowerCase();
    const fold = !e.shiftKey && (e.code === "KeyB" || k === "b");
    // Under the import drawer, only Ctrl+B.
    if (shell.veiled && !fold) return;
    const digit = /^Digit([1-9])$/.exec(e.code)?.[1] ?? (/^[1-9]$/.test(e.key) ? e.key : null);
    // The keys that go somewhere close Settings first; one that would stay put leaves it open.
    const leave = () => router.closeSettings();
    if (e.key === "Tab") {
      if (goesSomewhere(cycleTarget(e.shiftKey ? -1 : 1))) leave();
      tabs.cycle(e.shiftKey ? -1 : 1);
      e.preventDefault();
      return;
    }
    if (e.shiftKey) return;
    if (e.code === "KeyW" || k === "w") {
      // A held key closes one thing, not one per repeat: Settings when it shows (the layer on top),
      // else the event on screen.
      if (!e.repeat) {
        if (router.settingsOpen) leave();
        else if (tabs.active !== null) tabs.close(tabs.active);
      }
    } else if (digit) {
      if (goesSomewhere(jumpTarget(Number(digit)))) leave();
      tabs.jump(Number(digit));
    } else if (fold) {
      if (!e.repeat) shell.toggleFold();
    } else if (e.code === "Comma" || e.key === ",") {
      if (!e.repeat) router.toggleSettings();
    } else return;
    e.preventDefault();
  }

  /** A middle click closes the event (and never starts the browser's autoscroll). */
  function middle(e: MouseEvent, id: number) {
    if (e.button !== 1) return;
    e.preventDefault();
    if (e.type === "auxclick") tabs.close(id);
  }

  /** The ×: closes the event; the focus moves to the next row, else the previous, else All events. */
  async function closeRow(id: number) {
    const i = tabs.ordered.indexOf(id);
    tabs.close(id); // the row goes at once; showing a neighbour may take a moment
    await tick();
    const rows = aside?.querySelectorAll<HTMLElement>(".open .kid-main") ?? [];
    (rows[i] ?? rows[i - 1] ?? aside?.querySelector<HTMLElement>(".all-main"))?.focus();
  }

  // ----- The Events count: Home's, or counted again when the library's reading finds events. ---

  let lastCount = 0;
  let countTimer: ReturnType<typeof setTimeout> | null = null;
  /** At most every 10 s while the library is read; Home counts its own. */
  function countSoon() {
    if (countTimer !== null || router.screen === "home") return;
    countTimer = setTimeout(
      () => {
        countTimer = null;
        lastCount = Date.now();
        shell.recount();
      },
      Math.max(0, lastCount + 10_000 - Date.now()),
    );
  }

  onMount(() => {
    // Home counts the events whenever it reads them; a start on another screen counts them here.
    if (router.screen !== "home") shell.recount();
    const sub = api.on("nas-scan", countSoon);
    return () => {
      sub.then((off) => off());
      if (countTimer !== null) clearTimeout(countTimer);
    };
  });
</script>

<svelte:window onkeydown={key} />

{#snippet foldIcon(open: boolean)}
  <svg class="ico" width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
    ><rect x="3.5" y="4.5" width="17" height="15" rx="2.5"></rect><path d={open ? "M9.5 4.5v15M13.5 10l2 2-2 2" : "M9.5 4.5v15M15.5 10l-2 2 2 2"}></path></svg
  >
{/snippet}

<aside class="side" class:fold={folded} class:still={eventScreen || shell.sizing} style:--side-w="{shell.sideW}px" aria-label="Sidebar" inert={shell.veiled || router.settingsOpen} bind:this={aside}>
  <nav class="side-nav" aria-label="Pickadee">
    <!-- The sidebar's own fold button (Ctrl+B): the right end of its top row when open, the rail's
         first icon when folded. -->
    {#if folded}
      <button class="nav" type="button" title="Open the sidebar (Ctrl+B)" aria-label="Open the sidebar" aria-expanded="false" aria-keyshortcuts="Control+B" onclick={() => shell.toggleFold()}>
        {@render foldIcon(true)}
      </button>
    {/if}
    <div class="nav-row">
    <button
      class="nav"
      class:on={lifeOn}
      class:here={lifeOn}
      type="button"
      title={folded ? "Life list" : undefined}
      aria-label={folded ? "Life list" : undefined}
      aria-current={lifeOn ? "page" : undefined}
      onclick={() => router.go("lifelist")}
    >
      <svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
        ><circle cx="7" cy="15.5" r="3.6"></circle><circle cx="17" cy="15.5" r="3.6"></circle><path
          d="M10.6 15.5h2.8M4.6 12.4 6.5 5.5h3l.9 4M19.4 12.4 17.5 5.5h-3l-.9 4"
        ></path></svg
      >
      <span class="nav-l">Life list</span>
    </button>
    {#if !folded}
      <button class="caret" type="button" title="Fold the sidebar (Ctrl+B)" aria-label="Fold the sidebar" aria-expanded="true" aria-keyshortcuts="Control+B" onclick={() => shell.toggleFold()}>
        {@render foldIcon(false)}
      </button>
    {/if}
    </div>
    <div class="nav-row">
    <button
      class="nav all-main"
      class:on={eventsOn}
      class:here={allOn}
      type="button"
      title={folded ? "All events" : undefined}
      aria-label={folded ? "Events" : undefined}
      aria-current={allOn ? "page" : undefined}
      onclick={() => tabs.home()}
    >
      <svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" aria-hidden="true"
        ><rect x="3.5" y="3.5" width="7" height="7" rx="1.6"></rect><rect x="13.5" y="3.5" width="7" height="7" rx="1.6"></rect><rect
          x="3.5"
          y="13.5"
          width="7"
          height="7"
          rx="1.6"
        ></rect><rect x="13.5" y="13.5" width="7" height="7" rx="1.6"></rect></svg
      >
      <span class="nav-l">Events</span>
      {#if shell.eventCount !== null}<span class="cnt">{count(shell.eventCount)}</span>{/if}
    </button>
    {#if !folded}
      <button
        class="caret"
        class:shut={sideEvents.collapsed}
        type="button"
        aria-expanded={!sideEvents.collapsed}
        aria-label={sideEvents.collapsed ? "Expand the open events" : "Collapse the open events"}
        title={sideEvents.collapsed ? "Expand" : "Collapse"}
        onclick={() => sideEvents.toggle()}
      >
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
          ><path d="M6 9l6 6 6-6"></path></svg
        >
      </button>
    {/if}
    </div>
    <div class="kids">
      {#if tabs.list.length > 0 && (folded || !sideEvents.collapsed)}
        <ul class="open" aria-label="Open events">
          {#each tabs.ordered as id (id)}
            {@const c = tabs.cards[id]}
            {@const title = titleOf(id)}
            {@const on = tabs.active === id}
            <li class="kid" class:on title={tooltip(c, id)}>
              <button
                class="kid-main"
                type="button"
                aria-current={on ? "page" : undefined}
                aria-label={folded ? title : undefined}
                onclick={() => tabs.show(id)}
                onmousedown={(e) => middle(e, id)}
                onauxclick={(e) => middle(e, id)}
              >
                {#if c && c.cover !== null}
                  <span class="thumb"><Cover id={c.cover} orientation={c.coverOrientation} alt="" ratio="1" /></span>
                {:else}
                  <span class="thumb"></span>
                {/if}
                <span class="kid-t">
                  <span class="kid-n">{title}</span>
                  <span class="kid-s">{stepLine(c)}</span>
                </span>
              </button>
              <button
                class="x"
                type="button"
                aria-label="Close {title}"
                title={on ? "Close (Ctrl+W): it stays in All events" : "Close: it stays in All events"}
                onclick={() => closeRow(id)}
                onauxclick={(e) => middle(e, id)}
              >
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" aria-hidden="true"
                  ><path d="M6 6l12 12M18 6 6 18"></path></svg
                >
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </nav>

  <div class="side-foot">
    <CameraBox {folded} />
    <CardBox {folded} />
  </div>
</aside>

<style>
  /* 248 px open unless the user drags its edge (shell.sideW), 64 px folded; the sections scroll
     between the top and the foot. */
  .side {
    flex: none;
    box-sizing: border-box;
    width: var(--side-w, 248px);
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 8px 8px;
    background: var(--panel);
    border-right: 1px solid var(--line);
    overflow: hidden;
    transition: width 0.2s;
  }
  .side.fold {
    width: 64px;
  }
  /* Beside an event screen the width changes at once: animating it would resize Cull's canvas on
     every frame and reset its pan. */
  .side.still {
    transition: none;
  }
  /* The two rows are fixed; only .kids scrolls. */
  .side-nav {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    overflow: hidden;
  }
  .nav-row {
    flex: none;
    position: relative;
  }
  .nav-row .nav {
    padding-right: 36px;
  }
  .caret {
    position: absolute;
    top: 7px;
    right: 7px;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--faint);
  }
  .caret:hover {
    background: var(--line-2);
    color: var(--text);
  }
  .caret svg {
    transition: transform 0.15s;
  }
  .caret.shut svg {
    transform: rotate(-90deg);
  }
  .ico {
    width: 16px;
    height: 16px;
    flex: none;
    display: block;
  }
  button {
    cursor: pointer;
  }
  button:focus-visible {
    outline-offset: -2px;
  }

  /* A section: Events, Life list. */
  .nav {
    flex: none;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    height: 36px;
    padding: 0 10px;
    border: 0;
    border-radius: 9px;
    background: none;
    color: var(--muted);
    font-weight: 500;
    font-size: 13.5px;
    text-align: left;
  }
  .nav:hover {
    background: var(--hover);
    color: var(--text);
  }
  .nav.on {
    color: var(--text);
  }
  .nav.on.here {
    background: var(--raise);
  }
  .nav-l {
    white-space: nowrap;
  }
  .cnt {
    margin-left: auto;
    font: 500 11.5px/1 var(--mono);
    color: var(--faint);
  }

  /* Under Events (All events), full width: the open events. */
  .kids {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 6px 0 8px;
    overflow-x: hidden;
    overflow-y: auto;
    scrollbar-width: thin;
    scrollbar-color: var(--line-3) transparent;
  }
  .open {
    list-style: none;
    margin: 0 0 0 6px;
    padding: 0 0 0 6px;
    border-left: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .kid {
    display: flex;
    align-items: center;
    border-radius: 8px;
    color: var(--muted);
  }
  .kid:hover {
    background: var(--hover);
    color: var(--text);
  }
  .kid.on {
    background: var(--raise);
    color: var(--text);
  }
  .kid-main {
    flex: 1 1 auto;
    min-width: 0;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 9px;
    min-height: 34px;
    padding: 4px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: inherit;
    text-align: left;
  }
  .thumb {
    flex: none;
    position: relative;
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: 6px;
    overflow: hidden;
    background: var(--raise);
  }
  .kid-t {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    line-height: 1.25;
  }
  .kid-n {
    font-size: 13px;
    font-weight: 500;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .kid-s {
    font-size: 11.5px;
    color: var(--faint);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .kid.on .kid-s {
    color: var(--accent);
  }
  /* The ×: on hover, and on the event on screen. */
  .x {
    flex: none;
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    margin-right: 6px;
    padding: 0;
    border: 0;
    border-radius: 5px;
    background: none;
    color: var(--faint);
    opacity: 0;
  }
  .kid:hover .x,
  .kid.on .x,
  .x:focus-visible {
    opacity: 1;
  }
  .x:hover {
    background: var(--line-2);
    color: var(--text);
  }

  /* The foot: the card in the reader. */
  .side-foot {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  /* Folded: the icons and the open events' covers at 34 px. */
  .fold .nav {
    justify-content: center;
    padding: 0;
  }
  .fold .nav-l,
  .fold .cnt,
  .fold .kid-t,
  .fold .x {
    display: none;
  }
  .fold .kids {
    margin: 2px 0 8px;
    padding: 4px 0 0;
    border-left: 0;
    align-items: center;
    gap: 6px;
  }
  .fold .kids::before {
    content: "";
    width: 18px;
    height: 1px;
    margin-bottom: 2px;
    background: var(--line-3);
  }
  .fold .open {
    margin: 0;
    padding: 0;
    border-left: 0;
    align-items: center;
    gap: 6px;
  }
  .fold .kid-main {
    justify-content: center;
    padding: 3px;
  }
  .fold .thumb {
    width: 34px;
    height: 34px;
    border-radius: 8px;
  }
  /* The ring is the box's own shadow, so the cover stays clipped to the rounded corners. */
  .fold .kid.on .thumb {
    box-shadow: 0 0 0 2px var(--accent);
  }
  @media (prefers-reduced-motion: reduce) {
    .side {
      transition: none;
    }
  }
</style>
