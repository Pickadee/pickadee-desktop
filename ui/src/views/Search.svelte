<script lang="ts">
  // The results page of the one search (spec 2026-11-18-unified-search-design.md), behind the title
  // bar's SearchBar. It answers either a text query (Enter or See all), with chips All, Events,
  // Animals, Files and Photos and the photos' scope, or one species' photos by event (an animal picked).
  // A photo opens in Cull on that frame (a reject in Rejects). The page stays as it was while you
  // go to Cull and back. `?screen=search&q=<query>` searches on start and `&species=<key>` shows a
  // species, for checks; the mock's `?scene=none|waiting|nomodel|loading` gives the other states.
  import { onMount } from "svelte";
  import { thumbUrl, portraitUrl, type DexSighting } from "../lib/api";
  import { engine } from "../lib/engine.svelte";
  import { count, dateOf, dayRange, eventTitle, plural } from "../lib/format";
  import { fileLine, photoLine, sightingsByEvent } from "../lib/match";
  import { run } from "../lib/app.svelte";
  import { FILES, search, type Chip } from "../lib/search.svelte";
  import { tabs } from "../lib/tabs.svelte";
  import Cover from "../components/Cover.svelte";
  import GroupIcon from "../components/GroupIcon.svelte";
  import PackCount from "../components/PackCount.svelte";

  const page = $derived(search.page);
  const q = $derived(page?.kind === "query" ? page : null);
  const sp = $derived(page?.kind === "species" ? page : null);

  /** The open events, for the scope. */
  const scopes = $derived(tabs.ordered.map((id) => ({ id, name: tabs.cards[id] ? eventTitle(tabs.cards[id]) : `Event ${id}` })));
  /** An event closed since it was chosen: back to every event. */
  $effect(() => {
    if (q && q.event !== null && !tabs.list.includes(q.event)) search.rescope(null);
  });
  const scopeName = $derived(q?.event == null ? "every event" : (scopes.find((s) => s.id === q.event)?.name ?? "this event"));
  /** The engine's own count as it goes; else what the last answer said. */
  const waiting = $derived(engine.status?.sceneWaiting ?? q?.photos.waiting ?? 0);
  /** Every burst found is from one event (or the search is scoped to one). */
  const oneEvent = $derived(q !== null && new Set(q.photos.items.map((h) => h.event)).size <= 1);
  const line = $derived(q ? photoLine(q.photos, q.query, engine.status?.sceneLoading ?? false, q.files.items.length) : null);

  const chips = $derived<[Chip, string, number | string | null][]>(
    q
      ? [
          ["all", "All", null],
          ["events", "Events", q.events.length],
          ["animals", "Animals", q.animals.state === "done" ? q.animals.items.length : null],
          ...(q.packs.length || q.chip === "packs" ? [["packs", "Packs", q.packs.length] as [Chip, string, number]] : []),
          ["files", "Files", q.files.state === "done" ? (q.files.items.length === FILES ? `${FILES}+` : q.files.items.length) : null],
          ["photos", "Photos", q.photos.state === "done" ? q.photos.items.length : null],
        ]
      : [],
  );
  const shows = (c: Chip) => q?.chip === "all" || q?.chip === c;
  /** Under All, a few of each; under a chip, all of it. */
  const cap = (n: number) => (q?.chip === "all" ? n : Infinity);
  /** Nothing at all to show under the chip on screen, once every group has answered. */
  const empty = $derived(
    q !== null &&
      q.animals.state !== "busy" &&
      q.files.state !== "busy" &&
      q.photos.state !== "busy" &&
      !(shows("events") && q.events.length) &&
      !(shows("animals") && q.animals.items.length) &&
      !(shows("packs") && q.packs.length) &&
      !(shows("files") && q.files.items.length) &&
      !(shows("photos") && q.photos.items.length),
  );

  const groups = $derived(sp?.detail ? sightingsByEvent(sp.detail.sightings) : []);
  const openSighting = (s: DexSighting) => run("event.open", { event: s.event, photo: s.photo });

  onMount(() => {
    const stop = engine.watch();
    const params = new URLSearchParams(location.search);
    const text = params.get("q");
    const species = params.get("species");
    if (species && !search.page) search.showSpecies(species, null);
    else if (text && !search.page) {
      search.loadEvents().then(() => {
        search.type(text);
        search.close();
        search.showQuery();
      });
    }
    return stop;
  });
</script>

<main class="fs" aria-labelledby="fs-title">
  {#if !page}
    <header class="fs-head">
      <h1 class="fs-h1" id="fs-title">Search</h1>
      <p class="fs-sub">Type in the bar at the top (Ctrl+K): an event, an animal, or the moment in a sentence, in any language.</p>
    </header>
  {:else if q}
    <header class="fs-head">
      <h1 class="fs-h1" id="fs-title">“{q.query}”</h1>
      <p class="fs-sub" role="status">
        {#if q.photos.state === "done" && q.photos.items.length}
          <span
            >{plural(q.photos.items.length, "burst")} in {oneEvent && q.event == null ? q.photos.items[0].eventName : scopeName}, best first · {count(q.photos.searched)} frames looked at</span
          >
        {:else if line}
          <span class:fs-warn={q.photos.state === "error"}>{line}</span>
        {/if}
        {#if waiting > 0}<span class="fs-faint">{plural(waiting, "burst")} still to look at: they show once the engine has seen them.</span>{/if}
      </p>
    </header>
    <div class="fs-bar">
      <div class="fs-chips" role="tablist" aria-label="Show">
        {#each chips as [c, label, n] (c)}
          <button class="fs-chip" class:on={q.chip === c} type="button" role="tab" aria-selected={q.chip === c} onclick={() => run("search.part", { part: c })}
            >{label}{#if n !== null}<span class="fs-n">{n}</span>{/if}</button
          >
        {/each}
      </div>
      <label class="fs-scope">
        <span class="fs-faint">Photos in</span>
        <select value={q.event ?? ""} onchange={(e) => run("search.in", e.currentTarget.value === "" ? {} : { event: Number(e.currentTarget.value) })}>
          <option value="">All events</option>
          {#each scopes as s (s.id)}
            <option value={s.id}>{s.name}</option>
          {/each}
        </select>
      </label>
    </div>

    {#if shows("events") && q.events.length}
      <section class="fs-sec" aria-label="Events">
        {#if q.chip === "all"}<h2 class="fs-h2">Events</h2>{/if}
        <ul class="fs-list">
          {#each q.events.slice(0, cap(4)) as ev (ev.id)}
            <li>
              <button class="fs-row" type="button" onclick={() => run("event.open", { event: ev.id })}>
                <span class="fs-rthumb"><Cover thumb="only" id={ev.cover} alt="" ratio="3 / 2" /></span>
                <span class="fs-rmain"><span class="fs-rname">{eventTitle(ev)}</span><span class="fs-faint">{dayRange(ev.firstDay, ev.lastDay)}</span></span>
                <span class="fs-faint">{plural(ev.photos, "photo")}</span>
              </button>
            </li>
          {/each}
        </ul>
      </section>
    {/if}
    {#if shows("animals") && q.animals.items.length}
      <section class="fs-sec" aria-label="Animals">
        {#if q.chip === "all"}<h2 class="fs-h2">Animals</h2>{/if}
        <ul class="fs-list">
          {#each q.animals.items.slice(0, cap(6)) as a (a.key)}
            <li>
              <button class="fs-row" type="button" onclick={() => run("search.species", { species: a.key })}>
                <span class="fs-rthumb round">{#if a.best !== null}<img src={portraitUrl(a.best)} alt="" loading="lazy" decoding="async" />{/if}</span>
                <span class="fs-rmain"><span class="fs-rname">{a.name}</span>{#if a.scientific}<i class="fs-faint">{a.scientific}</i>{/if}</span>
                <span class="fs-faint">{plural(a.photos, "photo")}</span>
              </button>
            </li>
          {/each}
        </ul>
      </section>
    {:else if shows("animals") && q.animals.state === "error"}
      <p class="fs-warn">The life list didn't answer: {q.animals.error}</p>
    {/if}
    {#if shows("packs") && q.packs.length}
      <section class="fs-sec" aria-label="Packs">
        {#if q.chip === "all"}<h2 class="fs-h2">Packs</h2>{/if}
        <ul class="fs-list">
          {#each q.packs.slice(0, cap(6)) as p (p.id)}
            <li>
              <button class="fs-row" type="button" onclick={() => run("lifeList.pack", { pack: p.id, place: p.scope })}>
                <span class="fs-rthumb round">{#if p.best.length}<img src={portraitUrl(p.best[0])} alt="" loading="lazy" decoding="async" />{:else}<GroupIcon group={p.group} size={32} stroke={1.2} />{/if}</span>
                <span class="fs-rmain"><span class="fs-rname">{p.title}</span><span class="fs-faint">{p.place}</span></span>
                <PackCount pack={p} />
              </button>
            </li>
          {/each}
        </ul>
      </section>
    {/if}
    {#if shows("files") && q.files.items.length}
      <section class="fs-sec" aria-label="Files">
        {#if q.chip === "all"}<h2 class="fs-h2">Files</h2>{/if}
        <ul class="fs-list">
          {#each q.files.items.slice(0, cap(6)) as f (f.photo)}
            <li>
              <button class="fs-row" type="button" title={fileLine(f)} onclick={() => run("event.open", { event: f.event, photo: f.photo })}>
                <span class="fs-rthumb"><Cover thumb="only" id={f.photo} orientation={f.orientation} alt="" ratio="3 / 2" lazy /></span>
                <span class="fs-rmain"><span class="fs-rname">{f.name}</span><span class="fs-faint fs-rname">{fileLine(f)}</span></span>
              </button>
            </li>
          {/each}
        </ul>
      </section>
    {:else if shows("files") && q.files.state === "error"}
      <p class="fs-warn">Files weren't searched: {q.files.error}</p>
    {/if}
    {#if shows("photos") && q.photos.items.length}
      <section class="fs-sec" aria-label="Photos">
        {#if q.chip === "all"}<h2 class="fs-h2">Photos</h2>{/if}
        <ol class="fs-grid" aria-label="Photos, best first">
          {#each q.photos.items as h, i (h.photo)}
            <li>
              <button class="fs-tile" type="button" title="Open in Cull: {h.eventName}" onclick={() => run("event.open", { event: h.event, photo: h.photo })}>
                <span class="fs-img"><Cover thumb="first" id={h.photo} orientation={h.orientation} alt="" ratio="3 / 2" lazy={i > 11} /></span>
                <span class="fs-meta">
                  <!-- The event only when the bursts come from more than one: the line above names a single one. -->
                  {#if !oneEvent}<span class="fs-ev">{h.eventName}</span>{/if}
                  <span class="fs-faint">{plural(h.frames, "frame")}</span>
                </span>
              </button>
            </li>
          {/each}
        </ol>
      </section>
    {:else if q.chip === "photos" && line}
      <p class="fs-none" class:fs-warn={q.photos.state === "error"}>{line}</p>
    {/if}
    {#if empty && q.chip !== "photos"}
      <p class="fs-none">Nothing found for “{q.query}”.</p>
    {/if}
  {:else if sp}
    <header class="fs-head fs-species">
      {#if sp.row?.best != null}<img class="fs-portrait" src={portraitUrl(sp.row.best)} alt="" />{/if}
      <div>
        <h1 class="fs-h1" id="fs-title">{sp.row?.name ?? "…"}</h1>
        <p class="fs-sub">
          {#if sp.row?.scientific}<i>{sp.row.scientific}</i>{/if}
          {#if sp.detail}<span>{plural(sp.detail.sightings.length, "photo")} in {plural(groups.length, "event")}</span>{/if}
          <button class="fs-link" type="button" onclick={() => run("lifeList.species", { species: sp.key, place: "world" })}>Life list card ↗</button>
        </p>
      </div>
    </header>
    {#if sp.error}
      <p class="fs-warn">{sp.error}</p>
    {/if}
    {#each groups as g (g.event)}
      <section class="fs-sec" aria-label={g.name}>
        <h2 class="fs-h2">{g.name} <span class="fs-faint">{dateOf(g.day)} · {plural(g.photos.length, "photo")}</span></h2>
        <ul class="fs-grid">
          {#each g.photos as s (s.photo)}
            <li>
              <button class="fs-tile" type="button" title="Open in {s.inRejects ? 'Rejects' : 'Cull'}: {g.name}" onclick={() => openSighting(s)}>
                <span class="fs-img"
                  ><img src={thumbUrl(s.photo)} alt="" loading="lazy" decoding="async" />{#if s.inRejects}<span class="fs-badge">In rejects</span>{/if}</span
                >
              </button>
            </li>
          {/each}
        </ul>
      </section>
    {/each}
  {/if}
</main>

<style>
  .fs {
    box-sizing: border-box;
    max-width: 1376px;
    margin: 0 auto;
    padding: 24px 28px 40px;
    display: flex;
    flex-direction: column;
    gap: 18px;
  }
  .fs-h1 {
    margin: 0;
    font: 600 28px/1.1 var(--display);
    letter-spacing: -0.02em;
    overflow-wrap: anywhere;
  }
  .fs-sub {
    margin: 6px 0 0;
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 14px;
    font-size: 13px;
    color: var(--muted);
  }
  .fs-species {
    display: flex;
    align-items: center;
    gap: 16px;
  }
  .fs-portrait {
    width: 64px;
    height: 64px;
    border-radius: 50%;
    object-fit: cover;
    flex: none;
  }
  .fs-link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }
  .fs-link:hover {
    text-decoration: underline;
  }
  .fs-warn {
    color: var(--reject);
  }
  .fs-faint {
    color: var(--faint);
    font-size: 12px;
  }
  .fs-none {
    margin: 0;
    font-size: 13px;
    color: var(--muted);
  }
  .fs-bar {
    display: flex;
    flex-wrap: wrap;
    gap: 10px 16px;
    align-items: center;
    justify-content: space-between;
  }
  .fs-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .fs-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 12px;
    border-radius: 999px;
    border: 1px solid var(--line-2);
    background: none;
    color: var(--muted);
    font: inherit;
    font-size: 12.5px;
    cursor: pointer;
  }
  .fs-chip:hover {
    border-color: var(--line-3);
    color: var(--text);
  }
  .fs-chip.on {
    border-color: var(--accent);
    color: var(--text);
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  .fs-n {
    font: 500 11px/1 var(--mono);
    color: var(--faint);
  }
  .fs-scope {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .fs-scope select {
    min-height: 32px;
    max-width: 240px;
    padding: 0 10px;
    border-radius: 8px;
    border: 1px solid var(--line-3);
    background: var(--ground);
    color: var(--text);
    font: inherit;
    font-size: 12.5px;
  }
  .fs-sec {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .fs-h2 {
    margin: 0;
    font: 600 14px/1.2 var(--display);
  }
  .fs-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
    gap: 6px;
  }
  .fs-row {
    box-sizing: border-box;
    width: 100%;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 10px;
    border: 1px solid var(--line-2);
    border-radius: 10px;
    background: var(--card);
    color: inherit;
    font: inherit;
    font-size: 13px;
    text-align: left;
    cursor: pointer;
  }
  .fs-row:hover {
    border-color: var(--line-3);
  }
  .fs-rthumb {
    flex: none;
    width: 54px;
    border-radius: 6px;
    overflow: hidden;
  }
  .fs-rthumb.round {
    width: 40px;
    height: 40px;
    border-radius: 50%;
    background: var(--ground);
  }
  .fs-rthumb.round img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .fs-rmain {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .fs-rname {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .fs-grid {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
    gap: 12px;
  }
  .fs-tile {
    display: flex;
    flex-direction: column;
    width: 100%;
    padding: 0;
    border: 1px solid var(--line-2);
    border-radius: 10px;
    overflow: hidden;
    background: var(--card);
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .fs-tile:hover {
    border-color: var(--line-3);
  }
  .fs-tile:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .fs-img {
    position: relative;
    display: block;
    overflow: hidden;
    aspect-ratio: 3 / 2;
  }
  /* A reject's mark, over its photo so every tile keeps one height. */
  .fs-badge {
    position: absolute;
    left: 8px;
    bottom: 8px;
    padding: 3px 8px;
    border-radius: 999px;
    background: rgba(14, 12, 11, 0.78);
    color: var(--reject);
    font-size: 11.5px;
    font-weight: 500;
  }
  .fs-img > img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  /* The whole Cover, not its picture: Cover places and turns that with a transform of its own. */
  .fs-img > :global(.cover),
  .fs-img > img {
    transition: transform 0.25s ease;
  }
  .fs-tile:hover .fs-img > :global(.cover),
  .fs-tile:hover .fs-img > img {
    transform: scale(1.03);
  }
  .fs-meta {
    display: flex;
    align-items: baseline;
    gap: 8px;
    padding: 8px 10px 9px;
    font-size: 12.5px;
    min-width: 0;
  }
  .fs-ev {
    flex: 1 1 auto;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  @media (prefers-reduced-motion: reduce) {
    .fs-img > :global(.cover),
    .fs-img > img {
      transition: none;
    }
  }
  @media (max-width: 520px) {
    .fs {
      padding: 16px 16px 32px;
    }
    .fs-grid {
      grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    }
    .fs-list {
      grid-template-columns: 1fr;
    }
  }
</style>
