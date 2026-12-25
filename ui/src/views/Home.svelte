<script lang="ts" module>
  import type { HomeData as KeptHome } from "../lib/api";
  /** Home's last data, kept while the app runs: Events draws from it at once, then reads the
   * catalog again (fast-events stage A, spec §5.4). */
  let kept: KeptHome | null = null;
</script>

<script lang="ts">
  // Home: the Events page (spec §10.1; plan shell-a, the mockup's `.k-lib`), the library first.
  // - The title row (EventsHead): "Events", how many events and photos, and when the NAS was read
  //   (or what the NAS reading is doing); the search over names and countries, and Look again.
  // - The events that followed their folder by themselves (MovedLine).
  // - Filter chips with counts: All, In progress, Not culled, and Not found while an event is
  //   missing. They combine with the search; under either, a line says how many events show of how many, or why none do.
  // - Getting started, until it is done or hidden.
  // - Continue (up to three events under way, the checkpoint's first), only on the whole library, not
  //   on a search or a filter.
  // - Every event by year, newest first. What shows where is lib/library.ts's libraryView.
  // "NAS read …" follows a one-minute clock. A permanent status line (for screen readers) says what the NAS reading does.
  // Importing happens in a drawer; the cards in the readers show in the sidebar, whose Import asks
  // for the drawer through `shell.importCard`. The cards, their scans and imports come from the
  // shared store (card.svelte.ts); the drawer shows one card at a time, opens only when the user asks
  // for it, and can be hidden while a card copies. With no events yet, a card in the reader is offered
  // for import here too. Home tells the shell whether the drawer is open and how many events there
  // are.
  // Developer switches: `?autoimport[=<card path>]` opens the import for the card as soon as it is
  // scanned and presses Import once; `?screen=import` only opens it. `?filter=<progress|unculled>` and `?search=<text>` start on a filter or a search (for screenshots).
  import { onMount, tick, untrack } from "svelte";
  import * as api from "../lib/api";
  import type { HomeData, NasStatus } from "../lib/api";
  import { card as reader } from "../lib/card.svelte";
  import { byYear, nasLine, nasState, search } from "../lib/events";
  import { count, media, plural } from "../lib/format";
  import { drive as driveOf } from "../lib/importing";
  import { EVENT_FILTERS, libraryView, type Filter } from "../lib/library";
  import { screenDrawn } from "../lib/perf";
  import { relinking } from "../lib/relinking.svelte";
  import { removal } from "../lib/removal.svelte";
  import { shell } from "../lib/shell.svelte";
  import { space } from "../lib/space.svelte";
  import { storage } from "../lib/storage.svelte";
  import { fill, run } from "../lib/app.svelte";
  import ContinueCard from "../components/ContinueCard.svelte";
  import EventCard from "../components/EventCard.svelte";
  import EventsHead from "../components/EventsHead.svelte";
  import FolderDialog from "../components/FolderDialog.svelte";
  import GettingStarted from "../components/GettingStarted.svelte";
  import ImportPanel from "../components/ImportPanel.svelte";
  import MovedLine from "../components/MovedLine.svelte";

  const params = new URLSearchParams(location.search);
  const autoImport = params.has("autoimport");
  let openOnScan = autoImport || params.get("screen") === "import";

  let data = $state.raw<HomeData | null>(kept);
  let library = $state("");
  /** The import drawer; `auto` presses Import once (a developer check). */
  let panel = $state<{ auto: boolean } | null>(null);
  /** "Add folder": the dialog that makes a folder of the library an event. */
  let folderDialog = $state(false);

  let nas = $state<NasStatus | null>(null);
  /** The NAS's status has been asked for once, whether or not it answered. */
  let nasRead = $state(false);
  let query = $state(params.get("search") ?? "");
  let filter = $state<Filter>(EVENT_FILTERS.find(([f]) => f === params.get("filter"))?.[0] ?? "all");
  let searchField = $state<HTMLInputElement | null>(null);
  /** Country names by code, for the search; empty without country lists. */
  let countryNames = $state<Record<string, string>>({});
  /** The time now, a minute at most behind: "NAS read …" ages. */
  let now = $state(Date.now());

  const events = $derived(data?.events ?? []);
  /** The events a card's photos can go into: not a found one that is read only, nor a missing one. */
  const joinable = $derived(events.filter((e) => e.writes && !e.missing));
  const view = $derived(libraryView(events, { filter, query, resume: data?.resume ?? null }, (list, q) => search(list, q, countryNames)));
  /** The year groups, newest first, as the catalog orders them. */
  const years = $derived(byYear(view.shown));
  const nasText = $derived(nasLine(nas));
  /** What the NAS reading does, for screen readers: only the state, not each event read. */
  const nasStatus = $derived(nasState(nas));

  const filterName = $derived(EVENT_FILTERS.find(([f]) => f === filter)?.[1] ?? "");
  const EMPTY: Record<Filter, string> = {
    all: "",
    progress: "No event is under way.",
    unculled: "Every event is culled.",
    missing: "",
  };
  /** Under a search, "3 events of 49" (of the filter's events under a filter too); under either,
   * why none show; nothing on the whole library. */
  const found = $derived.by(() => {
    const q = query.trim();
    if (view.shown.length > 0) return q ? `${plural(view.shown.length, "event")} of ${count(view.of)}` : "";
    if (q) return filter === "all" ? `No event's name or country has “${q}”.` : `No event under ${filterName} has “${q}” in its name or country.`;
    return EMPTY[filter];
  });

  // "Not found" goes with the last missing event.
  $effect(() => {
    if (filter === "missing" && data && view.counts.missing === 0) filter = "all";
  });

  /** The first card in a reader, offered here while there are no events yet. */
  const first = $derived(reader.slots.find((s) => s.inReader) ?? null);
  /** "E:" for it. */
  const drive = $derived(first ? driveOf(first.path) : "");

  /** Reading the events failed and none were read before: no search field is coming. */
  let readFailed = $state(false);

  async function refresh() {
    try {
      data = await api.home();
      kept = data;
      // The sizes after the cards, which don't wait for them.
      space.refresh();
    } catch (e) {
      if (data === null) readFailed = true;
      throw e;
    }
    readFailed = false;
    shell.eventCount = data.events.length;
    screenDrawn("home", null, data.events.length);
  }

  // Engine results arrive one photo at a time: refresh the cards at most once every 2 s.
  let refreshTimer: ReturnType<typeof setTimeout> | null = null;
  function refreshSoon() {
    if (refreshTimer !== null) return;
    refreshTimer = setTimeout(() => {
      refreshTimer = null;
      refresh();
    }, 2000);
  }

  // "Go to Events" at the end of the first run: the focus moves here, not left on the page's body.
  // The search field once the events are read; with none yet (the NAS still being read), the card
  // panel's heading, or the page itself while Pickadee looks at the NAS.
  let page = $state<HTMLElement | null>(null);
  $effect(() => {
    if (!shell.arriving) return;
    if (data === null && !readFailed) return;
    const field = searchField;
    if (events.length > 0 && !field) return; // the title row is still on its way
    shell.arriving = false;
    untrack(() => {
      if (field) field.focus();
      else (page?.querySelector<HTMLElement>("#first-title") ?? page)?.focus();
    });
  });

  // The developer switches: the drawer opens once the card's scan has new photos or videos.
  $effect(() => {
    const s = reader.slots.find((s) => s.scan !== null && s.scan.newPhotos + s.scan.newVideos > 0);
    if (!openOnScan || !s) return;
    untrack(() => {
      if (panel) return;
      openOnScan = false;
      openPanel(s.path, autoImport);
    });
  });

  // The sidebar's Import: the drawer opens on the card's scan, already read. One already open (an
  // import running) stays as it is. The request ends here, or when Home goes (see onMount).
  $effect(() => {
    const want = shell.importCard;
    if (want === null || !reader.slot(want)?.scan) return;
    untrack(() => {
      if (!panel) openPanel(want);
    });
    shell.importCard = null;
  });

  // An import copying, or finished, shows in the drawer once its box in the sidebar is clicked
  // (`reader.show`), never by itself.
  $effect(() => {
    if (!reader.active || reader.dismissed || reader.shown === null) return;
    untrack(() => {
      if (!panel) panel = { auto: false };
    });
  });
  // The drawer's card was pulled out before its import: the drawer goes with it.
  $effect(() => {
    if (!panel || reader.shown === null || reader.slot(reader.shown)) return;
    untrack(() => {
      panel = null;
      reader.shown = null;
      reader.dismissed = reader.active;
    });
  });

  /** "Keep culling" (or Esc, or a click beside it) while the drawer copies: it hides, the import
   * goes on, and the sidebar's card box brings it back. */
  function hidePanel() {
    const from = reader.current?.path;
    reader.dismissed = true;
    panel = null;
    shell.drawerOpen = false;
    focusAfterDrawer(from);
  }

  /** The drawer went: the focus goes to the card box's button in the sidebar (the one that brings
   * it back), else where "Go to Events" puts it (Home's search field, the card panel's heading or
   * the page), never to the page's body. They take it once the drawer's veil is gone (the sidebar
   * inert under it). Not the title bar's search: its focus would open its dropdown. */
  async function focusAfterDrawer(card?: string) {
    await tick();
    const boxes = [...document.querySelectorAll<HTMLElement>("[data-card-box]")];
    const box = boxes.find((b) => b.dataset.cardBox === card) ?? boxes[0];
    const to =
      box?.querySelector<HTMLElement>("button") ?? searchField ?? page?.querySelector<HTMLElement>("#first-title") ?? page;
    to?.focus();
  }

  // An import ended: its events are new or grew.
  let lastEnded = reader.ended;
  $effect(() => {
    const n = reader.ended;
    if (n === lastEnded) return;
    lastEnded = n;
    untrack(refresh);
  });

  // An event removed from Pickadee (or brought back from Settings): the cards, Continue and
  // the counts are read again at once.
  let lastRemoval = removal.version;
  $effect(() => {
    const v = removal.version;
    if (v === lastRemoval) return;
    lastRemoval = v;
    untrack(() => refresh().catch(() => {}));
  });

  // An event's folder changed (a relink, an undo, a refusal).
  let lastRelink = relinking.version;
  $effect(() => {
    const v = relinking.version;
    if (v === lastRelink) return;
    lastRelink = v;
    untrack(() => refresh().catch(() => {}));
  });

  // The folder dialog veils the page as the drawer does.
  $effect(() => {
    shell.folderOpen = folderDialog;
    return () => (shell.folderOpen = false);
  });

  let guide = $state<GettingStarted | undefined>();
  // What the app's commands do here (appcommands.ts).
  onMount(() =>
    fill("events", {
      filter: (f) => (filter = f),
      find: (text) => (query = text),
      addFolder: () => (folderDialog = true),
      hideGuide: () => guide?.hide(),
      card: (id) => events.find((e) => e.id === id),
      refresh,
      // It is listed and opens (read first, in the background).
      added(id) {
        closeFolders();
        refresh().catch(() => {});
        run("event.open", { event: id });
      },
    }),
  );

  /** The dialog's veil goes at once, not once the page is drawn: what runs next needs it gone. */
  function closeFolders() {
    folderDialog = shell.folderOpen = false;
  }

  // The title bar's buttons and the sidebar sit outside the drawer's veil: they are disabled while
  // it is open.
  $effect(() => {
    shell.drawerOpen = panel !== null;
    return () => (shell.drawerOpen = false);
  });

  function openPanel(path: string, auto = false) {
    reader.show(path);
    panel = { auto };
  }

  /** The drawer closes and Home stays: the focus moves on from it. */
  function closePanel() {
    const from = reader.current?.path;
    endPanel();
    focusAfterDrawer(from);
  }

  /** The drawer closes; an event opening from it takes the screen (and the focus) itself. */
  function endPanel() {
    panel = null;
    // At once, as for the folder dialog.
    shell.drawerOpen = false;
    reader.closed();
  }

  async function lookAgain() {
    if (nas) nas = { ...nas, looking: true, offline: false };
    await run("events.lookAgain");
  }

  onMount(() => {
    // Drawn from the last data at once; the catalog's comes after.
    if (data !== null) {
      shell.eventCount = data.events.length;
      screenDrawn("home", null, data.events.length, "snapshot");
    }
    refresh();
    const clock = setInterval(() => (now = Date.now()), 60_000);
    api.settings().then((s) => (library = s.library));
    api
      .nasStatus()
      .then((s) => (nas = s))
      .catch(() => {})
      .finally(() => (nasRead = true));
    api
      .countries()
      .then((list) => (countryNames = Object.fromEntries(list.map((c) => [c.code, c.name]))))
      .catch(() => {});
    const subs = [
      // The NAS's events: found ones join the list and read ones fill in, at most every 2 s.
      api.on<NasStatus>("nas-scan", (s) => {
        nas = s;
        refreshSoon();
      }),
      api.on("engine", () => refreshSoon()),
    ];
    return () => {
      clearInterval(clock);
      subs.forEach((s) => s.then((off) => off()));
      if (refreshTimer !== null) clearTimeout(refreshTimer);
      shell.importCard = null;
    };
  });
</script>

{#snippet head(title: string, sub: string, id?: string)}
  <div class="sec-h"><h2 {id}>{title}</h2>{#if sub}<span>{sub}</span>{/if}</div>
{/snippet}

<main class="lib" tabindex="-1" inert={shell.veiled} bind:this={page}>
  <!-- Always there, so a change in what the NAS reading does is read out. -->
  <span class="sr" role="status">{nasStatus}</span>
  {#if events.length > 0}
    <EventsHead {events} {nas} {now} bind:query bind:field={searchField} onlookagain={lookAgain} onaddfolder={() => run("events.addFolder")} />

    <MovedLine followed={data?.followed ?? []} />

    <div class="chips" role="group" aria-label="Filter events">
      {#each EVENT_FILTERS.filter(([f]) => f !== "missing" || view.counts.missing > 0) as [f, label] (f)}
        <button class="chip" class:on={filter === f} type="button" aria-pressed={filter === f} onclick={() => run("events.show", { show: f })}>
          {label} <span class="mono">{count(view.counts[f])}</span>
        </button>
      {/each}
    </div>
    <!-- How many a search finds, or why nothing shows; empty on the whole library. -->
    <p class="found" aria-live="polite">{found}</p>

    <GettingStarted bind:this={guide} {events} {nas} {nasRead} />

    {#if view.continuing.length > 0}
      <section aria-labelledby="h-continue">
        {@render head("Continue", "", "h-continue")}
        <div class="cont">
          {#each view.continuing as e (e.id)}
            <ContinueCard event={e} onopen={(e) => run("event.open", { event: e.id })} />
          {/each}
        </div>
      </section>
    {/if}

    {#each years as y (y.year)}
      <section>
        {@render head(y.year, plural(y.events.length, "event"))}
        <div class="grid">
          {#each y.events as e (e.id)}
            <EventCard event={e} size={space.of(e.id)} asLastSeen={storage.offline} onopen={(e) => run("event.open", { event: e.id })} onanalyse={(e) => run("event.analyse", { event: e.id })} onremove={(e) => run("event.remove", { event: e.id })} />
          {/each}
        </div>
      </section>
    {/each}
  {:else if data && !nas?.looking}
    <section class="first" aria-labelledby="first-title">
      <span class="card-in-icon" aria-hidden="true">
        <svg width="24" height="24" viewBox="0 0 24 24" fill="none"
          ><path d="M7 3h8l4 4v13a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"
          ></path><path d="M10 3v4M13 3v4M16 4v3" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"></path></svg
        >
      </span>
      {#if !first}
        <h1 class="first-title" id="first-title" tabindex="-1">Insert a card to start</h1>
        <p class="first-text">
          Pickadee copies it to <span class="mono">{library || "your library"}</span> and checks every file.
        </p>
      {:else if first.error !== null}
        <!-- The card box in the sidebar says why, and reads it again. -->
        <h1 class="first-title" id="first-title" tabindex="-1">Pickadee can't read the card in {drive}</h1>
        <p class="first-text">Try it again from the card box at the foot of the sidebar.</p>
      {:else if !first.scan}
        <h1 class="first-title" id="first-title" tabindex="-1">Reading the card in {drive}…</h1>
        <p class="first-text">
          Pickadee copies it to <span class="mono">{library || "your library"}</span> and checks every file.
        </p>
      {:else if first.scan.newPhotos + first.scan.newVideos > 0}
        <h1 class="first-title" id="first-title" tabindex="-1">Your card is in {drive}</h1>
        <p class="first-text">
          {media(first.scan.newPhotos, first.scan.newVideos, { adj: "new" })}. Pickadee copies them to <span class="mono">{library || "your library"}</span> and checks every
          file.
        </p>
        <button class="btn btn-primary" type="button" onclick={() => run("card.open", { card: first.path })}>Import</button>
      {:else}
        <h1 class="first-title" id="first-title" tabindex="-1">Nothing new on the card in {drive}</h1>
        <p class="first-text">{first.scan.videos > 0 ? "Every photo and video on it is already in the library." : "Every photo on it is already in the library."}</p>
      {/if}
      {#if nasText}<p class="nas-line" class:warn={nasText.warn}>{nasText.text}</p>{/if}
    </section>
  {/if}
</main>

{#if folderDialog}
  <FolderDialog
    onclose={() => {
      closeFolders();
      focusAfterDrawer();
    }}
    onopen={(id) => {
      closeFolders();
      run("event.open", { event: id });
    }}
  />
{/if}

{#if panel && reader.current}
  <ImportPanel
    slot={reader.current}
    events={joinable}
    auto={panel.auto}
    onclose={closePanel}
    onhide={hidePanel}
    onopenevent={(id) => {
      endPanel();
      run("event.open", { event: id });
    }}
  />
{/if}

<style>
  /* The mockup's `.k-lib`. */
  .lib {
    box-sizing: border-box;
    max-width: 1376px;
    margin: 0 auto;
    padding: 24px 28px 40px;
    display: flex;
    flex-direction: column;
    gap: 22px;
  }
  /* The page and the card panel's heading take the focus only when the first run hands it over:
     no ring around the whole page or a heading. */
  .lib:focus,
  .lib :global(.first-title:focus) {
    outline: none;
  }
  .nas-line {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    color: var(--muted);
  }
  .nas-line.warn {
    color: var(--reject);
  }

  /* The filters (the mockup's `.k-chips`). */
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 12px;
    border-radius: 999px;
    border: 1px solid var(--line-2);
    background: none;
    color: var(--muted);
    font-size: 12.5px;
    cursor: pointer;
  }
  .chip:hover {
    color: var(--text);
    border-color: var(--line-3);
  }
  .chip.on {
    background: var(--raise);
    color: var(--text);
    border-color: var(--line-3);
  }
  .chip .mono {
    color: var(--faint);
    font-size: 11.5px;
  }
  /* Under the chips, 10 px down; empty, it takes no room (its margin eats the column's gap). */
  .found {
    margin: -12px 0 0;
    font-size: 13px;
    color: var(--faint);
  }
  .found:empty {
    margin-top: -22px;
  }

  /* A section's heading (the mockup's `.k-sec-h`): Continue, each year. */
  .sec-h {
    display: flex;
    align-items: baseline;
    gap: 10px;
    margin-bottom: 12px;
  }
  .sec-h h2 {
    margin: 0;
    font: 600 17px/1 var(--display);
    letter-spacing: -0.005em;
  }
  .sec-h span {
    font-size: 12.5px;
    color: var(--faint);
  }
  /* Continue: three at most, side by side at any width (the cards grow compact when narrow). */
  .cont {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 14px;
  }

  /* No events yet. */
  .first {
    align-self: center;
    max-width: 560px;
    margin: 72px auto;
    padding: 40px 36px;
    border-radius: 18px;
    background: var(--card);
    border: 1px solid var(--line-2);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 14px;
    text-align: center;
  }
  .first-title {
    margin: 0;
    font-family: var(--display);
    font-weight: 600;
    font-size: 28px;
    letter-spacing: -0.01em;
  }
  .first-text {
    margin: 0;
    color: var(--muted);
    font-size: 14px;
  }
  .first-text .mono {
    color: var(--text);
    font-size: 13px;
    overflow-wrap: anywhere;
  }
  .first .nas-line {
    margin: 0;
    font-size: 13px;
  }
</style>
