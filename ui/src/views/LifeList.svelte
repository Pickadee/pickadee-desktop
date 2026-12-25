<script module lang="ts">
  import type { DexGroup, DexShow, DexSort } from "../lib/api";

  /** What survives leaving the screen and coming back: the scope, the segment and the filters. */
  const kept: {
    scope: string;
    show: DexShow;
    sort: DexSort;
    group: DexGroup | null;
    text: string;
    confirmedOnly: boolean;
    newOnly: boolean;
    selected: string | null;
    /** The packs show instead of the species; `pack` is the open one. */
    packs: boolean;
    pack: string | null;
  } = { scope: "world", show: "seen", sort: "number", group: null, text: "", confirmedOnly: false, newOnly: false, selected: null, packs: false, pack: null };
</script>

<script lang="ts">
  // The life list (plan life-list): every species the user has photographed, in the world and in
  // each country visited, set against the species known there and numbered like a
  // field guide. The rail picks the place, the toolbar what to show (Seen, Left to see, All), the
  // grid shows a card per species (120 at a time, more as it scrolls), and the detail opens on the
  // right. Packs shows the same species as packs of cards to complete (DexPacks).
  // Keys: arrows move in the grid, Enter opens the detail, Esc closes it, / searches.
  // Checks: `?screen=lifelist&scope=FR&entry=black%20kite` opens a scope and a species, `&packs` the
  // packs and `&pack=kingfishers` one of them.
  import { onMount, tick, untrack } from "svelte";
  import * as api from "../lib/api";
  import type { DexDetail, DexPack, DexRow, DexSighting, LifeSummary, Tally } from "../lib/api";
  import { DEFAULT_SORT, GROUP_LABELS, SORT_LABELS } from "../lib/dex";
  import { count, dateOf, plural } from "../lib/format";
  import { fill as fillIn, run } from "../lib/app.svelte";
  import { appCommandOf } from "../lib/appcommands";
  import { router } from "../lib/router.svelte";
  import { shell } from "../lib/shell.svelte";
  import DexCard from "../components/DexCard.svelte";
  import DexDetailView from "../components/DexDetail.svelte";
  import DexPacks from "../components/DexPacks.svelte";
  import DexRail from "../components/DexRail.svelte";
  import GroupIcon from "../components/GroupIcon.svelte";

  const PAGE = 120;
  /** A failure's text: the app's message (an Error's in mock mode). */
  const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

  const params = new URLSearchParams(location.search);
  if (params.get("screen") === "lifelist" && !(globalThis as { __dexChecked?: boolean }).__dexChecked) {
    // The check URL applies once per page load, then the screen keeps its own state.
    (globalThis as { __dexChecked?: boolean }).__dexChecked = true;
    if (params.get("scope")) kept.scope = params.get("scope")!;
    if (params.get("show") === "seen" || params.get("show") === "left" || params.get("show") === "all") {
      kept.show = params.get("show") as DexShow;
      kept.sort = DEFAULT_SORT[kept.show];
    }
    if (params.get("entry")) kept.selected = params.get("entry")!.toLowerCase();
    if (params.get("q")) kept.text = params.get("q")!;
    if (params.has("new")) kept.newOnly = true;
    kept.pack = params.get("pack");
    kept.packs = params.has("packs") || kept.pack !== null;
  }
  // Search opens a species here: in the segment it is in there, with no filter that could hide its card.
  if (router.dex) {
    const d = router.dex;
    router.dex = null;
    const show: DexShow = d.seenHere ? "seen" : "left";
    Object.assign(kept, { scope: d.scope, show, sort: DEFAULT_SORT[show], group: null, text: "", confirmedOnly: false, newOnly: false, selected: d.entry, packs: false, pack: null });
  }

  let summary = $state<LifeSummary | null>(null);
  let failure = $state<string | null>(null);
  let scope = $state(kept.scope);
  let show = $state<DexShow>(kept.show);
  let sort = $state<DexSort>(kept.sort);
  let group = $state<DexGroup | null>(kept.group);
  let text = $state(kept.text);
  let query = $state(kept.text);
  let confirmedOnly = $state(kept.confirmedOnly);
  let newOnly = $state(kept.newOnly);
  let rows = $state<DexRow[]>([]);
  let total = $state(0);
  let loading = $state(false);
  let loaded = $state(false);
  let pageError = $state<string | null>(null);
  let selected = $state<string | null>(kept.selected);
  let open = $state(kept.selected !== null);
  let packs = $state(kept.packs);
  let pack = $state(kept.pack);
  let detail = $state<DexDetail | null>(null);
  let detailError = $state<string | null>(null);
  /** The life list's own width, beside the sidebar (the window's, before plan shell-a). Seeded with
   * the window less the sidebar, so the first paint already has the right layout. */
  let width = $state(typeof window === "undefined" ? 1440 : window.innerWidth - (shell.folded ? 64 : 248));
  let gridEl = $state<HTMLElement | null>(null);
  let scroller = $state<HTMLElement | null>(null);
  let sentinel = $state<HTMLElement | null>(null);
  let search = $state<HTMLInputElement | null>(null);
  let searchWidth = $state(0);

  /** Under 1100 px the countries become chips and the species a sheet: as in a 1100 px window
   * before the sidebar, now measured on the list itself. */
  const narrow = $derived(width < 1100);

  // Remember the state for the next visit.
  $effect(() => {
    Object.assign(kept, { scope, show, sort, group, text, confirmedOnly, newOnly, selected: open ? selected : null, packs, pack });
    router.lifeScope = scope === "none" ? { code: "world", name: "World" } : { code: scope, name: scopeName };
  });

  // Search opens a pack here, also when this screen is already the one on show.
  $effect(() => {
    const p = router.pack;
    if (!p) return;
    router.pack = null;
    untrack(() => {
      pickScope(p.scope);
      openPack(p.id);
      open = false;
    });
  });

  const place = $derived(summary?.places.find((p) => p.code === scope) ?? null);
  const scopeName = $derived(scope === "world" ? "World" : scope === "none" ? "No country" : (place?.name ?? scope));
  const tally = $derived.by((): Tally | null => {
    if (!summary) return null;
    if (scope === "world") return summary.world;
    if (scope === "none") return summary.unplaced?.tally ?? { seen: 0, known: 0, groups: [] };
    return place?.tally ?? null;
  });
  /** The segment counts follow the group chip. */
  const counts = $derived.by(() => {
    const t = group ? tally?.groups.find((g) => g.group === group) : tally;
    const seen = t?.seen ?? 0;
    const known = t?.known ?? 0;
    return { seen, left: Math.max(0, known - seen), all: known };
  });
  /** The search or a toggle narrows the list below the tab's count. */
  const filtered = $derived(text.trim() !== "" || confirmedOnly || (show === "left" && newOnly));
  /** The scope's list size, for the cards' number digits. */
  const size = $derived(scope === "world" || scope === "none" ? (summary?.world.known ?? 0) : (tally?.known ?? 0));
  const here = $derived(scope === "world" || scope === "none" ? "" : "here");
  onMount(() => {
    api
      .lifeListSummary()
      .then((s) => {
        // Most visits' countries are guesses from the event's name: only those with a species seen are listed.
        s.places = s.places.filter((p) => p.tally.seen > 0);
        summary = s;
        // A scope that is no longer a place goes back to the world.
        if (scope !== "world" && !(scope === "none" ? s.unplaced : s.places.some((p) => p.code === scope))) scope = "world";
      })
      .catch((e) => (failure = message(e)));
  });

  // The search waits for typing to pause.
  $effect(() => {
    const t = text;
    const timer = setTimeout(() => (query = t), 220);
    return () => clearTimeout(timer);
  });

  /** Counts queries, so an older answer never replaces a newer one. */
  let seq = 0;
  const currentQuery = (offset: number): api.DexQuery => ({
    scope,
    show,
    group,
    text: query,
    confirmedOnly,
    newOnly: show === "left" && newOnly,
    sort,
    offset,
    limit: PAGE,
  });

  // A new query: the first page again.
  $effect(() => {
    if (failure || packs) return;
    const q = currentQuery(0);
    const n = ++seq;
    untrack(() => {
      loading = true;
      pageError = null;
    });
    api
      .lifeListPage(q)
      .then((p) => {
        if (n !== seq) return;
        rows = p.rows;
        total = p.total;
        loading = false;
        loaded = true;
        scroller?.scrollTo({ top: 0 });
        tick().then(fill);
      })
      .catch((e) => {
        if (n !== seq) return;
        pageError = message(e);
        loading = false;
      });
  });

  /** The next page, when the end of the grid comes near. */
  function more() {
    if (loading || rows.length >= total) return;
    const n = seq;
    loading = true;
    api
      .lifeListPage(currentQuery(rows.length))
      .then((p) => {
        if (n !== seq) return;
        rows = [...rows, ...p.rows];
        total = p.total;
        loading = false;
        tick().then(fill);
      })
      .catch((e) => {
        if (n !== seq) return;
        pageError = message(e);
        loading = false;
      });
  }

  /** Loads more while the sentinel is still in view (a tall window shows the whole first page). */
  function fill() {
    if (!sentinel || !scroller) return;
    const s = sentinel.getBoundingClientRect();
    const v = scroller.getBoundingClientRect();
    if (s.top < v.bottom + 600) more();
  }

  $effect(() => {
    if (!sentinel || !scroller) return;
    const io = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && more(), {
      root: scroller,
      rootMargin: "0px 0px 600px 0px",
    });
    io.observe(sentinel);
    return () => io.disconnect();
  });

  // The detail of the selected species, while open.
  let detailSeq = 0;
  $effect(() => {
    const key = open ? selected : null;
    // The detail's guide shows the look-alikes of the scope.
    const inScope = scope;
    const n = ++detailSeq;
    untrack(() => {
      detailError = null;
      if (detail && detail.row.key !== key) detail = null;
    });
    if (key === null) return;
    api
      .lifeListEntry(key, inScope)
      .then((d) => {
        if (n !== detailSeq) return;
        detail = d;
        if (!d) detailError = `No species "${key}" in the life list`;
      })
      .catch((e) => n === detailSeq && (detailError = message(e)));
  });

  function pickScope(s: string) {
    if (s === scope) return;
    scope = s;
    group = null;
    selected = null;
    open = false;
    if (s === "none") packs = false;
  }

  function pickGroup(g: DexGroup | null) {
    group = g;
    pack = null;
  }

  /** The packs (null), or one of them. */
  function openPack(id: string | null) {
    packs = true;
    pack = id;
    if (id === null) return;
    group = null;
    text = "";
  }

  /** The open species' pack; a sheet over the grid gives way to it. */
  function packOfDetail(p: DexPack) {
    run("lifeList.place", { place: p.scope });
    run("lifeList.pack", { pack: p.id });
    if (narrow) run("lifeList.closeSpecies");
  }

  function pickShow(s: DexShow) {
    packs = false;
    if (s === show) return;
    show = s;
    sort = DEFAULT_SORT[s];
  }

  function select(key: string) {
    selected = key;
    open = true;
  }

  let detailEl = $state<HTMLElement | null>(null);
  /** A look-alike in the detail opens its own detail, in the same scope, from its top. */
  function openMember(key: string) {
    run("lifeList.species", { species: key });
    detailEl?.scrollTo({ top: 0 });
  }

  /** A photo opens in its event's tab, at that photo. */
  function openPhoto(s: DexSighting) {
    run("event.open", { event: s.event, photo: s.photo });
  }

  /** The cards in one row of the grid, from their positions. */
  function columns(): number {
    const cards = gridEl?.querySelectorAll<HTMLElement>(".dc");
    if (!cards || cards.length === 0) return 1;
    const top = cards[0].offsetTop;
    let n = 0;
    for (const c of cards) {
      if (c.offsetTop !== top) break;
      n++;
    }
    return Math.max(1, n);
  }

  function move(by: number) {
    if (rows.length === 0) return;
    const i = rows.findIndex((r) => r.key === selected);
    const j = i < 0 ? 0 : Math.min(rows.length - 1, Math.max(0, i + by));
    selected = rows[j].key;
    tick().then(() => {
      const el = gridEl?.querySelector<HTMLElement>(`.dc[data-key="${CSS.escape(rows[j].key)}"]`);
      el?.focus({ preventScroll: true });
      el?.scrollIntoView({ block: "nearest" });
    });
    if (j >= rows.length - columns() * 2) more();
  }

  /** In the packs, the arrows go to the nearest card that way: each family starts a new row. */
  function moveInPacks(k: string) {
    const all = [...(scroller?.querySelectorAll<HTMLElement>(".dc, .dp") ?? [])];
    const i = all.indexOf(document.activeElement as HTMLElement);
    let to = all[i < 0 ? 0 : k === "ArrowRight" ? i + 1 : i - 1];
    if (i >= 0 && (k === "ArrowDown" || k === "ArrowUp")) {
      const [x, y] = [all[i].offsetLeft, all[i].offsetTop];
      const beyond = all.filter((c) => (k === "ArrowDown" ? c.offsetTop > y : c.offsetTop < y));
      const row = beyond[k === "ArrowDown" ? 0 : beyond.length - 1]?.offsetTop;
      const off = (c: HTMLElement) => Math.abs(c.offsetLeft - x);
      to = beyond.filter((c) => c.offsetTop === row).sort((a, b) => off(a) - off(b))[0];
    }
    if (!to) return;
    if (to.dataset.key) selected = to.dataset.key;
    to.focus({ preventScroll: true });
    to.scrollIntoView({ block: "nearest" });
  }

  let detailView = $state<{ readAgain(): Promise<string | null> } | null>(null);
  // What the app's commands do here (appcommands.ts).
  onMount(() =>
    fillIn("lifeList", {
      get places() {
        return ["world", ...(summary?.places.map((p) => p.code) ?? []), ...(summary?.unplaced ? ["none"] : [])];
      },
      get species() {
        return selected;
      },
      scope: pickScope,
      show: pickShow,
      group: pickGroup,
      sort: (by) => (sort = by),
      find: (t) => (text = t),
      confirmed: (on) => (confirmedOnly = on),
      newOnly: (on) => (newOnly = on),
      select,
      pack(id) {
        if (scope === "none") return "The events without a country have no packs.";
        openPack(id);
        return null;
      },
      move(to) {
        if (packs) moveInPacks({ left: "ArrowLeft", right: "ArrowRight", up: "ArrowUp", down: "ArrowDown" }[to]);
        else move({ left: -1, right: 1, up: -columns(), down: columns() }[to]);
      },
      canBack: () => open || (packs && pack !== null),
      back() {
        if (open) open = false;
        else openPack(null);
      },
      close: () => (open = false),
      focusSearch: () => search?.focus(),
      readAgain: async () => detailView?.readAgain() ?? "No species is open.",
    }),
  );
  const showPack = (id: string | null) => (id === null ? run("lifeList.packs") : run("lifeList.pack", { pack: id }));
  const goPlace = (code: string) => run("lifeList.place", { place: code });
  const openSpecies = (key: string) => run("lifeList.species", { species: key });
  const closeSpecies = () => run("lifeList.closeSpecies");

  function key(e: KeyboardEvent) {
    // Settings or a dialog shows over the life list: the keys are theirs, and so is a key
    // one of them already acted on (the Esc that closed Settings).
    if (e.defaultPrevented || router.settingsOpen || shell.veiled) return;
    const target = e.target as HTMLElement | null;
    const typing = target?.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target?.tagName ?? "");
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (typing) {
      if (e.key !== "Escape") return;
      target?.blur();
      e.preventDefault();
      return;
    }
    const id = appCommandOf("lifelist", e)?.command.id;
    if (!id) return;
    // In the packs Enter is the focused card's own; elsewhere it needs a species selected.
    if (e.key === "Enter" && (packs || selected === null)) return;
    if (e.key === "Escape" && !open && !(packs && pack !== null)) return;
    run(id);
    e.preventDefault();
  }

  const emptyText = $derived.by(() => {
    if (!loaded || loading || total > 0) return "";
    if (query.trim()) return `Nothing matches “${query.trim()}”`;
    if (summary && summary.photos === 0 && show !== "left") return "No species yet. Keywords from Cull appear here.";
    if (show === "seen") return scope === "world" ? "No species yet. Keywords from Cull appear here." : `Nothing seen in ${scopeName} yet.`;
    if (show === "left") return newOnly ? "Every species left here was seen somewhere else." : `Everything known in ${scopeName} has been seen.`;
    return "Nothing to show.";
  });
</script>

<svelte:window onkeydown={key} />

<div class="dex" class:narrow bind:clientWidth={width}>
  {#if !narrow && summary}
    <div class="dex-rail">
      <DexRail {summary} {scope} onpick={goPlace} />
    </div>
  {/if}

  <main class="dex-main">
    {#if failure}
      <div class="dex-fail" role="alert">
        <h1 class="dex-title">Life list</h1>
        <p>{failure}</p>
        <p class="dex-hint">The life list needs the models (Settings › Engine and models).</p>
      </div>
    {:else}
      <header class="dex-head">
        {#if narrow && summary}
          <DexRail {summary} {scope} chips onpick={goPlace} />
        {/if}
        <div class="dex-titlerow">
          <h1 class="dex-title">{scopeName}</h1>
        </div>
        <!-- The place's tally and visits are on its rail row; a narrow window's chips only
             carry the tally, so it says the rest here. -->
        {#if (narrow && place) || (scope === "none" && summary?.unplaced)}
          <p class="dex-visit">
            {#if place}
              Last visit {place.lastDay ? dateOf(place.lastDay) : ""}{place.events > 1 ? ` · ${plural(place.events, "event")}` : ""}
            {:else}
              Set the country on these events' region chip to place them.
            {/if}
          </p>
        {/if}
        {#if tally && tally.groups.length > 0}
          <div class="dex-groups" role="group" aria-label="Groups">
            <button class="dex-chip" class:on={group === null} type="button" aria-pressed={group === null} onclick={() => run("lifeList.group")}>
              All <span class="mono">{count(tally.seen)}/{count(tally.known)}</span>
            </button>
            {#each tally.groups as g (g.group)}
              <button
                class="dex-chip"
                class:on={group === g.group}
                type="button"
                aria-pressed={group === g.group}
                onclick={() => run("lifeList.group", group === g.group ? {} : { group: g.group })}
              >
                {GROUP_LABELS[g.group]} <span class="mono">{count(g.seen)}/{count(g.known)}</span>
              </button>
            {/each}
          </div>
        {/if}
      </header>

      <div class="dex-tools">
        <div class="dex-seg" role="group" aria-label="Show">
          <button class="dex-segb" class:on={!packs && show === "seen"} type="button" aria-pressed={!packs && show === "seen"} onclick={() => run("lifeList.show", { show: "seen" })}>
            Seen <span class="mono">{count(counts.seen)}</span>
          </button>
          <button class="dex-segb" class:on={!packs && show === "left"} type="button" aria-pressed={!packs && show === "left"} onclick={() => run("lifeList.show", { show: "left" })}>
            Left to see <span class="mono">{count(counts.left)}</span>
          </button>
          <button class="dex-segb" class:on={!packs && show === "all"} type="button" aria-pressed={!packs && show === "all"} onclick={() => run("lifeList.show", { show: "all" })}>
            All <span class="mono">{count(counts.all)}</span>
          </button>
          {#if scope !== "none"}
            <button class="dex-segb" class:on={packs} type="button" aria-pressed={packs} onclick={() => showPack(null)}>Packs</button>
          {/if}
        </div>
        {#if !packs}
          <label class="dex-sort" title="Sort">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true"
              ><path d="M7 4v16M7 20l-3-3M7 20l3-3M17 20V4M17 4l-3 3M17 4l3 3" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"
              ></path></svg
            >
            <span class="sr">Sort</span>
            <select value={sort} onchange={(e) => run("lifeList.sort", { by: e.currentTarget.value })}>
              {#each Object.entries(SORT_LABELS) as [value, label] (value)}
                <option {value}>{label}</option>
              {/each}
            </select>
          </label>
        {/if}
        {#if !packs || pack === null}
          <label class="dex-search" bind:clientWidth={searchWidth}>
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true"
              ><circle cx="11" cy="11" r="6.5" stroke="currentColor" stroke-width="2"></circle><path
                d="M16 16l4.5 4.5"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
              ></path></svg
            >
            <input bind:this={search} bind:value={text} type="search" placeholder={packs ? "Search packs" : "Search species"} aria-label={packs ? "Search packs by name or scientific family" : "Search species in English, French, Chinese or pinyin"} />
            <!-- The "/" hint gives its room to the placeholder when the field is short. -->
            {#if !text && searchWidth >= 340}<kbd>/</kbd>{/if}
          </label>
        {/if}
        {#if !packs}
          <div class="dex-toggles">
            <label class="dex-toggle"><input type="checkbox" checked={confirmedOnly} onchange={(e) => run("lifeList.confirmed", { on: e.currentTarget.checked })} /><span>Confirmed only</span></label>
            {#if show === "left"}
              <label class="dex-toggle"><input type="checkbox" checked={newOnly} onchange={(e) => run("lifeList.newOnly", { on: e.currentTarget.checked })} /><span>New species only</span></label>
            {/if}
          </div>
          <!-- The count only when the search or a toggle narrows the tab's own count. -->
          {#if loaded && filtered}<span class="dex-total">{plural(total, "species", "species")}</span>{/if}
        {/if}
      </div>

      <div class="dex-scroll" bind:this={scroller}>
        {#if packs}
          <DexPacks {scope} {scopeName} {group} {text} {pack} {size} {here} {selected} onpack={showPack} onselect={openSpecies} />
        {:else}
          {#if pageError}
            <p class="dex-empty err" role="alert">{pageError}</p>
          {:else if emptyText}
            <div class="dex-empty">
              <span class="dex-empty-icon"><GroupIcon group={group ?? "birds"} size={40} stroke={1.2} /></span>
              <p>{emptyText}</p>
            </div>
          {/if}
          <div class="dex-grid" bind:this={gridEl}>
            {#each rows as row (row.key)}
              <DexCard {row} {size} {here} selected={row.key === selected} onselect={() => openSpecies(row.key)} />
            {/each}
          </div>
          <div class="dex-sentinel" bind:this={sentinel} aria-hidden="true">
            {#if loading && rows.length > 0}Loading…{/if}
          </div>
        {/if}
      </div>
    {/if}
  </main>

  {#if open && selected !== null && !failure}
    {#if narrow}<button class="dex-scrim" type="button" aria-label="Close the species" onclick={closeSpecies}></button>{/if}
    <div class="dex-detail" class:sheet={narrow} bind:this={detailEl}>
      <DexDetailView
        bind:this={detailView}
        {detail}
        {scope}
        onmember={openMember}
        onpack={packOfDetail}
        scopeName={place?.name ?? ""}
        scopeSize={tally?.known ?? 0}
        worldSize={summary?.world.known ?? 0}
        failure={detailError}
        overlay={narrow}
        onclose={closeSpecies}
        onopen={openPhoto}
      />
    </div>
  {/if}
</div>

<style>
  .dex {
    position: relative;
    display: flex;
    min-height: 0;
    background: var(--ground);
  }
  .dex-rail {
    flex: 0 0 272px;
    min-height: 0;
    overflow-y: auto;
    background: var(--panel);
    border-right: 1px solid var(--line);
    scrollbar-width: thin;
    scrollbar-color: #362f29 transparent;
  }
  .dex-main {
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .dex-head {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 20px 28px 0;
  }
  .dex.narrow .dex-head {
    padding: 14px 20px 0;
  }
  .dex-titlerow {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 6px 12px;
  }
  .dex-title {
    margin: 0;
    font-family: var(--display);
    font-weight: 600;
    font-size: 30px;
    line-height: 1.1;
    letter-spacing: -0.02em;
  }
  .dex-visit {
    margin: -2px 0 0;
    font-size: 13px;
    color: var(--faint);
  }
  .dex-groups {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 4px;
  }
  .dex-chip {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    min-height: 30px;
    padding: 0 12px;
    border-radius: 999px;
    border: 1px solid #362f29;
    background: transparent;
    font-size: 12.5px;
    color: var(--muted);
    cursor: pointer;
  }
  .dex-chip .mono {
    font-size: 11px;
    color: var(--faint);
  }
  .dex-chip:hover {
    color: var(--text);
  }
  .dex-chip.on {
    background: var(--line);
    color: var(--text);
    border-color: #484039;
  }
  .dex-chip.on .mono {
    color: var(--accent);
  }
  .dex-tools {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 12px;
    padding: 14px 28px;
    border-bottom: 1px solid var(--line);
  }
  .dex.narrow .dex-tools {
    padding: 12px 20px;
  }
  /* A narrow window keeps the toolbar on one line where it can: tighter segments. */
  .dex.narrow .dex-segb {
    padding: 0 10px;
  }
  .dex-seg {
    display: inline-flex;
    padding: 3px;
    border-radius: 10px;
    background: var(--card);
    border: 1px solid var(--line-2);
  }
  .dex-segb {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    min-height: 34px;
    padding: 0 12px;
    border-radius: 8px;
    border: 0;
    background: transparent;
    color: var(--muted);
    font-weight: 500;
    font-size: 13px;
    cursor: pointer;
    white-space: nowrap;
  }
  .dex-segb .mono {
    font-size: 11.5px;
    color: var(--faint);
  }
  .dex-segb.on {
    background: var(--line-2);
    color: var(--text);
  }
  .dex-segb.on .mono {
    color: var(--accent);
  }
  .dex-sort {
    position: relative;
    display: inline-flex;
    align-items: center;
    color: var(--faint);
  }
  .dex-sort svg {
    position: absolute;
    left: 10px;
    pointer-events: none;
  }
  .dex-sort select {
    min-height: 36px;
    padding: 0 8px 0 30px;
    border-radius: 10px;
    border: 1px solid var(--line-3);
    background: var(--ground);
    color: var(--text);
    font: inherit;
    font-size: 13px;
    color-scheme: dark;
    cursor: pointer;
  }
  .dex-search {
    flex: 1 1 260px;
    max-width: 380px;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 36px;
    padding: 0 10px;
    border-radius: 10px;
    border: 1px solid var(--line-3);
    background: var(--ground);
    color: var(--faint);
  }
  .dex-search:focus-within {
    border-color: var(--accent);
  }
  .dex-search input {
    flex: 1 1 auto;
    min-width: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 13px;
  }
  .dex-search input::placeholder {
    color: var(--faint);
  }
  .dex-search kbd {
    display: inline-grid;
    place-items: center;
    min-width: 18px;
    height: 18px;
    border-radius: 5px;
    border: 1px solid var(--line-3);
    border-bottom-width: 2px;
    background: #1c1815;
    font-family: var(--mono);
    font-size: 11px;
    color: #d3ccc2;
    box-sizing: border-box;
  }
  .dex-toggles {
    display: flex;
    gap: 14px;
  }
  .dex-toggle {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    font-size: 13px;
    color: var(--muted);
    cursor: pointer;
    white-space: nowrap;
  }
  .dex-toggle input {
    width: 15px;
    height: 15px;
    margin: 0;
    accent-color: var(--accent);
  }
  .dex-total {
    margin-left: auto;
    font-size: 12px;
    color: var(--faint);
    white-space: nowrap;
  }
  .dex-scroll {
    flex: 1 1 0;
    min-height: 0;
    overflow-y: auto;
    padding: 18px 28px 28px;
    scrollbar-width: thin;
    scrollbar-color: #362f29 transparent;
  }
  .dex.narrow .dex-scroll {
    padding: 16px 20px 24px;
  }
  .dex-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(176px, 1fr));
    gap: 14px;
  }
  .dex-sentinel {
    min-height: 24px;
    padding-top: 14px;
    font-size: 12px;
    color: var(--faint);
    text-align: center;
  }
  .dex-empty {
    display: flex;
    align-items: center;
    gap: 14px;
    margin: 4px 0 18px;
    padding: 18px 20px;
    border-radius: 12px;
    border: 1px dashed var(--line-3);
    font-size: 14px;
    color: var(--muted);
  }
  .dex-empty p {
    margin: 0;
  }
  .dex-empty-icon {
    flex: none;
    display: grid;
    place-items: center;
    width: 56px;
    height: 56px;
    border-radius: 12px;
    background: radial-gradient(circle at 50% 42%, #221e1a 0%, #13100e 70%);
    color: color-mix(in srgb, var(--line-3) 90%, var(--muted));
  }
  .dex-empty.err,
  .dex-fail p {
    color: var(--reject);
  }
  .dex-empty.err {
    display: block;
    border-style: solid;
    border-color: color-mix(in srgb, var(--reject) 35%, transparent);
  }
  .dex-fail .dex-hint {
    color: var(--faint);
    font-size: 13px;
  }
  .dex-fail {
    padding: 28px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .dex-fail p {
    margin: 0;
    max-width: 720px;
    font-size: 14px;
  }
  .dex-detail {
    flex: 0 0 400px;
    min-height: 0;
    overflow-y: auto;
    background: var(--panel);
    border-left: 1px solid var(--line);
    scrollbar-width: thin;
    scrollbar-color: #362f29 transparent;
  }
  .dex-detail.sheet {
    position: absolute;
    z-index: 20;
    top: 0;
    right: 0;
    bottom: 0;
    width: 400px;
    max-width: 100%;
    box-shadow: -24px 0 48px rgba(0, 0, 0, 0.55);
  }
  .dex-scrim {
    position: absolute;
    z-index: 19;
    inset: 0;
    padding: 0;
    border: 0;
    background: rgba(7, 6, 5, 0.45);
    cursor: default;
  }
  @media (max-width: 699px) {
    .dex-detail.sheet {
      width: 100%;
    }
  }
</style>
