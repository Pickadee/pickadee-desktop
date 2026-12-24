<script lang="ts">
  // The app shell (plan shell-a): Pickadee's title bar, then the sidebar (Events with the open events
  // under it, the Life list) beside the screen the router shows. Settings is a layer over both,
  // below the title bar; the screen behind it stays as it was (Cull keeps its photo), and it and the
  // sidebar take no input meanwhile.
  // `?view=viewer` opens plan 1d's developer viewer on its own; `?screen=settings[&section=<s>]`
  // opens Settings on General (or section s: library, handoff, engine, keys, about), and
  // `?settings[=<s>]` opens it over whichever screen the other switches show. `?screen=cull&event=<id>`
  // opens an event (for checks; it opens under Events). The open events come back from the catalog on
  // start and are saved there as they change. `?screen=lifelist&scope=FR&entry=black%20kite` opens
  // the life list (plan life-list) on a scope and a species; `?screen=search&q=<query>` Search on a
  // query (scene search); `?screen=dxo` and `?screen=lightroom` the hand-off lists. `?fold=folded` (or `open`) sets the
  // sidebar for this page only, for screenshots, which can't press Ctrl+B.
  // A fresh install (no config file, no event in its catalog) opens on the first run instead of the
  // sidebar and the screen, below a bare title bar; the open events are restored and the card
  // watched only once it has ended ("Go to Events"). Until the app says whether it is one, only the
  // bare bar shows.
  // `?firstrun[=<step>]` opens it on the dev server.
  import { onMount } from "svelte";
  import * as api from "./lib/api";
  import { card } from "./lib/card.svelte";
  import { applyNames } from "./lib/names.svelte";
  import { applyAccent, EVENT_SCREENS, router, SETTINGS_SECTIONS, type SettingsSection } from "./lib/router.svelte";
  import { shell } from "./lib/shell.svelte";
  import { tabs } from "./lib/tabs.svelte";
  import { removal } from "./lib/removal.svelte";
  import { relinking } from "./lib/relinking.svelte";
  import FolderDialog from "./components/FolderDialog.svelte";
  import RemoveDialog from "./components/RemoveDialog.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import Splitter from "./components/Splitter.svelte";
  import { SIDE_DEFAULT } from "./lib/layout";
  import TitleBar from "./components/TitleBar.svelte";
  import Cull from "./views/Cull.svelte";
  import DevViewer from "./views/DevViewer.svelte";
  import FirstRun from "./views/FirstRun.svelte";
  import Home from "./views/Home.svelte";
  import LifeList from "./views/LifeList.svelte";
  import Search from "./views/Search.svelte";
  import Settings from "./views/Settings.svelte";

  const params = new URLSearchParams(location.search);
  const direct = params.get("view") === "viewer";
  const screen = params.get("screen");
  const sectionOf = (s: string | null): SettingsSection => SETTINGS_SECTIONS.find((x) => x === s) ?? "general";
  if (screen === "settings") router.settings(sectionOf(params.get("section")));
  if (params.has("settings") && !direct) router.settings(sectionOf(params.get("settings")));
  if (screen === "lifelist" || screen === "search") router.go(screen);
  const fold = params.get("fold");
  if (fold === "folded" || fold === "open") {
    shell.choice = shell.cullChoice = fold;
  }

  if (screen === "cull" && params.get("event") && !direct) tabs.open(Number(params.get("event")));

  const eventScreen = $derived(EVENT_SCREENS.includes(router.screen));
  /** Screens that fill the window and scroll inside their own columns. */
  const fills = $derived(eventScreen || router.screen === "lifelist");

  /** The first run shows (plan shell-a); null until the app has said. */
  let firstRun = $state<boolean | null>(direct ? false : null);
  /** The sidebar's width when a drag of its edge began. */
  let sideFrom = 0;

  /** The shell's own start: the card in the reader, and the events open when Pickadee last ran. */
  function startShell() {
    card.start();
    // A photo Training asked to open when it started Desktop: after the saved events, over them.
    tabs
      .restore()
      .catch(() => {})
      .then(() => api.takeOpenPhoto())
      .then((p) => p && openPhoto(p))
      .catch(() => {});
  }

  /** Training's Open in Pickadee: the photo's event in Cull, at that photo. */
  function openPhoto(p: api.OpenPhoto) {
    router.closeSettings();
    tabs.open(p.event, p.photo);
  }

  /** "Go to Events": the shell shows, and Home takes the focus (its search field, else a heading). */
  function firstRunDone() {
    shell.arriving = true;
    firstRun = false;
    startShell();
  }

  onMount(() => {
    api.settings().then((s) => {
      applyAccent(s.accent);
      applyNames(s.species_names);
    });
    if (direct) return;
    api
      .firstRun()
      .catch(() => false)
      .then((first) => {
        firstRun = first;
        if (!first) startShell();
      });
    // Asked while Desktop runs (the start argument handed to this one); not during the first run.
    const off = api.on<api.OpenPhoto>("open-photo", (p) => {
      if (firstRun === false) openPhoto(p);
    });
    return () => {
      off.then((f) => f());
    };
  });

  // The tabs are saved in the catalog once the saved ones have been read, 200 ms after a change.
  $effect(() => {
    if (!tabs.restored) return;
    const list = [...tabs.list];
    const active = tabs.active;
    const t = setTimeout(() => api.saveOpenTabs(list, active).catch(() => {}), 200);
    return () => clearTimeout(t);
  });
</script>

{#if direct}
  <DevViewer />
{:else}
  <div class="shell">
    <TitleBar bare={firstRun !== false} />
    {#if firstRun}
      <FirstRun ondone={firstRunDone} />
    {:else if firstRun === false}
      <div class="row">
        <Sidebar />
        {#if !shell.folded}
          <!-- The sidebar's edge: drag it to resize, double-click for the default. It straddles the
               border, taking no room of its own. -->
          <div class="side-edge">
            <Splitter
              axis="x"
              label="Resize the sidebar"
              onstart={() => ((sideFrom = shell.sideW), (shell.sizing = true))}
              ondrag={(d) => shell.resize(sideFrom + d)}
              ondone={() => ((shell.sizing = false), shell.resize(shell.sideW, true))}
              onreset={() => shell.resize(SIDE_DEFAULT, true)}
            />
          </div>
        {/if}
        <!-- Not a <main>: each screen has its own. -->
        <div class="screen" class:fills inert={router.settingsOpen || relinking.asking !== null}>
          {#if router.screen === "home"}
            <Home />
          {:else if router.screen === "lifelist"}
            <LifeList />
          {:else if router.screen === "search"}
            <Search />
          {:else if router.screen === "cull" && router.event !== null}
            {#key router.event}
              <Cull event={router.event} />
            {/key}
          {/if}
        </div>
      </div>
      <Settings />
    {/if}
  </div>
  {#if removal.asking && firstRun === false}
    <RemoveDialog card={removal.asking} />
  {/if}
  {#if relinking.asking && firstRun === false}
    <FolderDialog locate={relinking.asking} onclose={() => relinking.close()} />
  {/if}
{/if}

<style>
  /* The title bar stays at the top and the screen scrolls beside the sidebar below it, so no page
     scrollbar runs beside the window buttons (it would push them off their Snap Layouts spot). */
  .shell {
    position: relative;
    height: 100vh;
    display: flex;
    flex-direction: column;
  }
  /* Its own stacking context, so nothing in it (an event header's popover) shows over Settings. */
  .row {
    position: relative;
    flex: 1 1 0;
    min-height: 0;
    display: flex;
    isolation: isolate;
  }
  .side-edge {
    flex: none;
    display: flex;
    margin: 0 -6px;
    position: relative;
    z-index: 5;
  }
  .screen {
    flex: 1 1 0;
    min-width: 0;
    min-height: 0;
    overflow: auto;
    scrollbar-width: thin;
    scrollbar-color: var(--line-3) transparent;
  }
  /* Cull and the life list fill it and scroll inside their own columns. (Not
     `.fill`: pickadee.css styles that for the stepper.) */
  .screen.fills {
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  /* They take the screen beside the sidebar, not a whole window of their own. */
  .screen.fills > :global(.cull),
  .screen.fills > :global(.dex) {
    flex: 1 1 0;
    min-height: 0;
    height: auto;
  }
</style>
