<script lang="ts">
  // One species in detail (plan life-list): its portrait, its names, what the user has of it
  // (photos by event, confirmed), and where it lives among the user's countries. A photo
  // opens in its event's tab, on Cull, or on Rejects when it is in _Rejects.
  // Plan species-guide adds How to tell it (the guide's field marks and memory hook, then the
  // look-alike groups of the scope, or related species) and About (Wikipedia's lead, its
  // Description under a disclosure, the IUCN status), between the names and the photos. A
  // look-alike opens its own detail in the same scope.
  import { untrack } from "svelte";
  import * as api from "../lib/api";
  import { run } from "../lib/app.svelte";
  import { portraitUrl, thumbUrl, type About, type DexDetail, type DexPack, type DexSighting, type MemberView } from "../lib/api";
  import { compact, confusedTitle, dexNumber, fromWikipedia, GROUP_LABELS, isCountry, IUCN_NAMES, observations, relatedTitle } from "../lib/dex";
  import { count, dateOf, plural } from "../lib/format";
  import { sightingsByEvent } from "../lib/match";
  import { LANG_TAGS, nameParts } from "../lib/names";
  import { speciesNames } from "../lib/names.svelte";
  import GroupIcon from "./GroupIcon.svelte";
  import GuideGroup from "./GuideGroup.svelte";
  import GuideMember from "./GuideMember.svelte";
  import GuideRemember from "./GuideRemember.svelte";
  import PackCount from "./PackCount.svelte";

  let {
    detail,
    scope = "world",
    scopeName = "",
    scopeSize = 0,
    worldSize,
    failure = null,
    overlay = false,
    onclose,
    onopen,
    onmember,
    onpack,
  }: {
    detail: DexDetail | null;
    /** The life list's scope ("world", "none" or a country code), which the guide was asked for. */
    scope?: string;
    scopeName?: string;
    scopeSize?: number;
    worldSize: number;
    failure?: string | null;
    /** A sheet over the grid (narrow windows). */
    overlay?: boolean;
    onclose: () => void;
    onopen: (s: DexSighting) => void;
    /** A look-alike or related species was clicked: its key. */
    onmember?: (key: string) => void;
    /** Its pack was clicked. */
    onpack?: (pack: DexPack) => void;
  } = $props();

  const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

  const guide = $derived(detail?.guide ?? null);
  /** The groups of a region (White egrets in France) before those for everywhere (herons' necks in
   * flight). The engine already gives them so; the stable sort keeps its order and is a no-op. */
  const groups = $derived(guide ? [...guide.groups].sort((a, b) => Number(a.where.length === 0) - Number(b.where.length === 0)) : []);
  const inCountry = $derived(isCountry(scope));
  /** The scientific name About asks Wikipedia for; a keyword that matches no taxon has none. */
  const scientific = $derived(detail?.row.scientific ?? null);
  let about = $state<About | null>(null);
  let aboutLoading = $state(false);
  let aboutError = $state<string | null>(null);
  /** Counts About's requests, so an older answer never replaces a newer one. */
  let aboutSeq = 0;

  /** Null once read, else why not. */
  async function loadAbout(sci: string, refresh: boolean): Promise<string | null> {
    const n = ++aboutSeq;
    aboutLoading = true;
    aboutError = null;
    try {
      const a = await api.speciesAbout(sci, refresh);
      if (n === aboutSeq) about = a;
      return null;
    } catch (e) {
      if (n === aboutSeq) aboutError = message(e);
      return message(e);
    } finally {
      if (n === aboutSeq) aboutLoading = false;
    }
  }

  /** The article asked for again. */
  export const readAgain = async () => (scientific ? loadAbout(scientific, true) : "It has no article.");

  // A new species: its About, once (a new scope keeps it).
  $effect(() => {
    const sci = scientific;
    untrack(() => {
      about = null;
      aboutError = null;
      aboutLoading = false;
      aboutSeq++;
      if (sci) loadAbout(sci, false);
    });
  });

  const note = $derived(about?.note ?? null);
  /** No notes and no group: Wikipedia's description stands in under How to tell it. */
  const wikiInGuide = $derived(!!guide && guide.marks.length === 0 && guide.groups.length === 0 && (note?.description.length ?? 0) > 0);
  const openMember = (m: MemberView) => m.key && onmember?.(m.key);

  function openLink(e: MouseEvent, url: string) {
    e.preventDefault();
    run("lifeList.article", { url });
  }

  const row = $derived(detail?.row ?? null);
  /** The species as the scope's country shows it (its number there), from the detail itself: a
   * look-alike opened from a group may not be on the grid's loaded page. */
  const scopeRow = $derived(detail?.scopeRow ?? null);
  /** The photos by event, latest first. */
  const byEvent = $derived(sightingsByEvent(detail?.sightings ?? []));
  const first = $derived(detail?.sightings.length ? detail.sightings[detail.sightings.length - 1] : null);
  const last = $derived(detail?.sightings[0] ?? null);
  /** Its names in the languages on, in the order set: the first is the title. */
  const shown = $derived(row ? nameParts(row.name, row.names, speciesNames.order) : []);
  const taxonomy = $derived([row?.family, detail?.order].filter(Boolean).join(" · "));
</script>

<aside class="dd" class:overlay aria-label="Species">
  <div class="dd-bar">
    <span class="dd-nums">
      {#if row}
        <span class="dd-num mono">{dexNumber(row.number, worldSize)}</span><span class="dd-where">in the world</span>
        {#if scopeRow && scopeName}
          <span class="dd-num mono">{dexNumber(scopeRow.number, scopeSize)}</span><span class="dd-where">in {scopeName}</span>
        {/if}
      {/if}
    </span>
    <button class="dd-x" type="button" aria-label="Close" title="Close (Esc)" onclick={onclose}>
      <svg width="12" height="12" viewBox="0 0 10 10" fill="none" aria-hidden="true"
        ><path d="M2 2l6 6M8 2L2 8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"></path></svg
      >
    </button>
  </div>

  {#if failure}
    <p class="dd-fail" role="alert">{failure}</p>
  {:else if !detail || !row}
    <p class="dd-wait">Loading…</p>
  {:else}
    <div class="dd-pic">
      {#if row.best !== null}
        <img src={portraitUrl(row.best)} alt={row.name} />
      {:else}
        <span class="dd-ph"><GroupIcon group={row.group} size={150} stroke={0.9} /></span>
      {/if}
    </div>

    <header class="dd-names">
      {#each shown as part, i (part.lang)}
        {#if i === 0}
          <h2 class={part.lang === "zh" ? "dd-zh head" : "dd-en"} lang={LANG_TAGS[part.lang]}>{part.text}</h2>
          {#if part.pinyin}<span class="dd-py" lang="zh-Latn">{part.pinyin}</span>{/if}
        {:else if part.lang === "zh"}
          <span class="dd-zh" lang="zh-Hans">{part.text}</span>
          {#if part.pinyin}<span class="dd-py" lang="zh-Latn">{part.pinyin}</span>{/if}
        {:else}
          <span class="dd-fr" class:after-zh={shown[i - 1].lang === "zh"} lang={LANG_TAGS[part.lang]}>{part.text}</span>
        {/if}
      {/each}
      {#if row.scientific && row.scientific !== row.name}<span class="dd-sci">{row.scientific}</span>{/if}
      <span class="dd-tax">{taxonomy ? `${taxonomy} · ` : ""}{GROUP_LABELS[row.group]}</span>
    </header>

    {#if detail.pack}
      {@const pack = detail.pack}
      <button class="dd-pack" type="button" title="Open the pack" onclick={() => onpack?.(pack)}>
        <span class="dd-packname">{pack.title}</span>
        {#if inCountry && pack.scope === "world"}<span class="dd-where">in the world</span>{/if}
        <PackCount {pack} />
      </button>
    {/if}

    <div class="dd-chips">
      {#if row.seen}
        <span class="dd-chip on">Seen {plural(row.photos, "time")} at {plural(byEvent.length, "event")}</span>
        <span class="dd-chip" class:engine={!row.confirmed} title={row.confirmed ? undefined : "Named by the engine: open a photo to confirm or correct it"}
          >{row.confirmed ? "Confirmed by you" : "Named by the engine"}</span
        >
      {:else}
        <span class="dd-chip">Not seen yet</span>
        {#if row.observations !== null}<span class="dd-chip">{observations(row.observations)} in the world</span>{/if}
      {/if}
    </div>

    {#if row.seen && first && last}
      <dl class="dd-when">
        <dt>First seen</dt>
        <dd>{dateOf(first.day)} <span class="dd-ev">{first.eventName}</span></dd>
        <dt>Last seen</dt>
        <dd>{dateOf(last.day)} <span class="dd-ev">{last.eventName}</span></dd>
        {#if detail.seenIn.length}
          <dt>Seen in</dt>
          <dd>{detail.seenIn.map((c) => c.name).join(", ")}</dd>
        {/if}
      </dl>
    {/if}

    {#if guide && row.group !== "other"}
      <section class="dd-sec dd-guide" aria-label="How to tell it">
        <h3 class="dd-label">How to tell it</h3>
        {#if guide.marks.length}
          <ul class="dd-marks">
            {#each guide.marks as mark, i (i)}<li>{mark}</li>{/each}
          </ul>
          {#if guide.remember}<GuideRemember text={guide.remember} />{/if}
        {:else if guide.groups.length === 0}
          <p class="dd-none">No ID notes for this species yet.</p>
          {#if wikiInGuide && note}
            <div class="dd-wiki">
              <span class="dd-wikihead">{fromWikipedia(note.section)}</span>
              {#each note.description as p, i (i)}<p class="dd-para">{p}</p>{/each}
            </div>
          {/if}
        {/if}

        {#if groups.length}
          <h4 class="dd-sub">{confusedTitle(inCountry)}</h4>
          {#each groups as g (g.id)}
            <GuideGroup group={g} {inCountry} showWhere={!inCountry} hideRemember={g.remember === guide.remember} onopen={openMember} />
          {/each}
        {:else if guide.related.length}
          <h4 class="dd-sub">{relatedTitle(inCountry)}</h4>
          <div class="dd-related">
            {#each guide.related as m (m.scientific)}
              <GuideMember {m} {inCountry} onopen={openMember} />
            {/each}
          </div>
        {/if}

        {#if guide.marks.length || guide.groups.length}
          <p class="dd-foot">ID notes written by AI from field-guide knowledge. Check them against a field guide.</p>
        {/if}
      </section>
    {/if}

    {#if scientific}
      <section class="dd-sec dd-about" aria-label="About" aria-busy={aboutLoading}>
        <div class="dd-labelrow">
          <h3 class="dd-label">About</h3>
          {#if note?.iucn}
            <span class="dd-iucn iucn-{note.iucn}" title="IUCN Red List: {IUCN_NAMES[note.iucn]}"
              ><span class="dd-iucn-k">IUCN</span> {note.iucn}<span class="sr"> {IUCN_NAMES[note.iucn]}</span></span
            >
          {/if}
        </div>
        {#if aboutLoading && !about}
          <div class="dd-skel" aria-label="Loading what Wikipedia says">
            <span></span><span></span>
          </div>
        {:else if aboutError}
          <p class="dd-off">{aboutError} <button class="dd-link" type="button" onclick={() => run("lifeList.readAgain")}>Retry</button></p>
        {:else if about?.offline}
          <p class="dd-off">
            {about.offline}
            {#if aboutLoading}<span class="dd-retrying">Trying again…</span>{:else}<button class="dd-link" type="button" onclick={() => run("lifeList.readAgain")}>Retry</button>{/if}
          </p>
        {:else if note}
          {#each note.lead as p, i (i)}<p class="dd-para">{p}</p>{/each}
          {#if note.description.length && !wikiInGuide}
            <details class="dd-more">
              <summary
                ><svg class="dd-caret" width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true"
                  ><path d="M3.5 2 7 5 3.5 8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"></path></svg
                >More from Wikipedia{note.section ? ` · ${note.section}` : ""}</summary
              >
              {#each note.description as p, i (i)}<p class="dd-para">{p}</p>{/each}
            </details>
          {/if}
          <div class="dd-source">
            <span>From Wikipedia · CC BY-SA</span>
            <span class="dd-links">
              <a href={note.url} onclick={(e) => openLink(e, note.url)}>{note.title}</a>
              {#if note.frUrl}<a href={note.frUrl} lang="fr" onclick={(e) => openLink(e, note.frUrl!)}>Wikipédia</a>{/if}
              {#if note.zhUrl}<a href={note.zhUrl} lang="zh" onclick={(e) => openLink(e, note.zhUrl!)}>维基百科</a>{/if}
            </span>
          </div>
        {:else if about?.missing}
          <p class="dd-note">English Wikipedia has no article under <i>{scientific}</i>.</p>
        {/if}
      </section>
    {/if}

    {#if row.seen && first && last}
      <section class="dd-sec" aria-label="Photos">
        <h3 class="dd-label">Photos <span class="dd-count">{count(detail.sightings.length)}</span></h3>
        {#each byEvent as g (g.event)}
          <div class="dd-event">
            <div class="dd-evhead"><span class="dd-evname">{g.name}</span><span class="dd-evday">{dateOf(g.day)} · {g.photos.length}</span></div>
            <div class="dd-thumbs">
              {#each g.photos as s (s.photo)}
                <button
                  class="dd-thumb"
                  type="button"
                  data-photo={s.photo}
                  data-event={s.event}
                  title="Open in {s.inRejects ? 'Rejects' : 'Cull'}: {g.name}"
                  onclick={() => onopen(s)}
                >
                  <img src={thumbUrl(s.photo)} alt="" loading="lazy" decoding="async" />
                </button>
              {/each}
            </div>
          </div>
        {/each}
      </section>
    {/if}

    <section class="dd-sec" aria-label="Lives in your countries">
      <h3 class="dd-label">Lives in your countries</h3>
      {#if detail.livesIn.length}
        <ul class="dd-lives">
          {#each detail.livesIn as l (l.code)}
            <li>
              <span class="dd-lname">{l.name}</span>
              <span class="dd-cc mono">{l.code}</span>
              <span class="dd-obs mono">{compact(l.observations)}</span>
            </li>
          {/each}
        </ul>
        <p class="dd-note">Openly licensed records on GBIF.</p>
      {:else}
        <p class="dd-note">{row.group === "other" ? "This keyword matches no species in the lists." : "None of your countries lists it."}</p>
      {/if}
    </section>
  {/if}
</aside>

<style>
  .dd {
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 14px 18px 28px;
    min-width: 0;
  }
  .dd-bar {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 32px;
  }
  .dd-nums {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 4px 6px;
    min-width: 0;
    font-size: 12px;
    color: var(--faint);
  }
  .dd-num {
    padding: 1px 7px;
    border-radius: 6px;
    background: var(--card);
    border: 1px solid var(--line-2);
    font-size: 11.5px;
    color: var(--text);
  }
  .dd-where {
    margin-right: 6px;
  }
  .dd-x {
    margin-left: auto;
    flex: none;
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 8px;
    border: 1px solid var(--line-2);
    background: transparent;
    color: var(--muted);
    cursor: pointer;
    padding: 0;
  }
  .dd-x:hover {
    color: var(--text);
    background: #1c1815;
  }
  .dd-wait,
  .dd-fail {
    margin: 0;
    font-size: 13px;
    color: var(--faint);
  }
  .dd-fail {
    color: var(--reject);
  }
  .dd-pic {
    aspect-ratio: 1 / 1;
    border-radius: 14px;
    overflow: hidden;
    background: #070605;
    border: 1px solid var(--line);
  }
  .dd-pic img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .dd-ph {
    display: grid;
    place-items: center;
    width: 100%;
    height: 100%;
    color: color-mix(in srgb, var(--line-3) 70%, transparent);
    background: radial-gradient(circle at 50% 42%, #221e1a 0%, #13100e 58%, #0b0a09 100%);
  }
  .dd-names {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .dd-en {
    margin: 0;
    font-family: var(--display);
    font-weight: 600;
    font-size: 24px;
    line-height: 1.15;
    letter-spacing: -0.01em;
  }
  .dd-fr {
    font-size: 14px;
    color: var(--muted);
  }
  .dd-zh {
    margin-top: 8px;
    font-size: 28px;
    line-height: 1.15;
    color: var(--text);
  }
  /* Characters as the title; a name after the characters and their pinyin stands off them. */
  .dd-zh.head {
    margin: 0;
    font-weight: 600;
  }
  .dd-fr.after-zh {
    margin-top: 8px;
  }
  .dd-py {
    font-size: 13px;
    color: var(--muted);
  }
  .dd-sci {
    margin-top: 8px;
    font-style: italic;
    font-size: 13.5px;
    color: var(--muted);
  }
  .dd-tax {
    font-size: 12px;
    color: var(--faint);
  }
  .dd-pack {
    display: flex;
    align-items: baseline;
    gap: 8px;
    padding: 9px 12px;
    border-radius: 10px;
    border: 1px solid var(--line-2);
    background: var(--card);
    font-size: 13px;
    text-align: left;
    cursor: pointer;
  }
  .dd-pack:hover {
    background: var(--hover);
    border-color: var(--line-3);
  }
  .dd-packname {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dd-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .dd-chip {
    font-size: 12px;
    padding: 3px 10px;
    border-radius: 999px;
    border: 1px solid var(--line-3);
    color: var(--muted);
  }
  .dd-chip.on {
    color: var(--accent);
    border-color: color-mix(in srgb, var(--accent) 50%, transparent);
    background: color-mix(in srgb, var(--accent) 8%, transparent);
  }
  .dd-chip.engine {
    border-style: dashed;
  }
  .dd-when {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 6px 14px;
    margin: 0;
    font-size: 13px;
  }
  .dd-when dt {
    color: var(--faint);
  }
  .dd-when dd {
    margin: 0;
    min-width: 0;
  }
  .dd-ev {
    color: var(--muted);
    margin-left: 4px;
  }
  .dd-sec {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .dd-label {
    margin: 0;
    font-size: 11px;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--faint);
    font-weight: 600;
  }
  .dd-count {
    margin-left: 4px;
    letter-spacing: 0;
    color: var(--muted);
  }
  .dd-event {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .dd-evhead {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
    font-size: 12.5px;
  }
  .dd-evname {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dd-evday {
    flex: none;
    color: var(--faint);
    font-size: 12px;
  }
  .dd-thumbs {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 6px;
  }
  .dd-thumb {
    position: relative;
    padding: 0;
    border: 1px solid transparent;
    border-radius: 6px;
    overflow: hidden;
    background: #1c1815;
    cursor: pointer;
  }
  .dd-thumb:hover {
    border-color: var(--line-3);
  }
  .dd-thumb img {
    display: block;
    width: 100%;
    aspect-ratio: 1 / 1;
    object-fit: cover;
  }
  .dd-lives {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
  }
  .dd-lives li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 0;
    border-bottom: 1px solid var(--line);
    font-size: 13px;
  }
  .dd-lname {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dd-cc {
    padding: 0 5px;
    border-radius: 4px;
    border: 1px solid var(--line-3);
    font-size: 10.5px;
    color: var(--muted);
  }
  .dd-obs {
    margin-left: auto;
    font-size: 12px;
    color: var(--text);
  }
  .dd-note {
    margin: 0;
    font-size: 12px;
    color: var(--faint);
  }

  /* How to tell it and About (plan species-guide). */
  .dd-guide {
    gap: 12px;
  }
  .dd-marks {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .dd-marks li {
    position: relative;
    padding-left: 16px;
    font-size: 13.5px;
    line-height: 1.5;
    color: var(--text);
  }
  .dd-marks li::before {
    content: "";
    position: absolute;
    left: 3px;
    top: 0.62em;
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: color-mix(in srgb, var(--accent) 75%, transparent);
  }
  .dd-none {
    margin: 0;
    font-size: 13px;
    color: var(--muted);
  }
  .dd-wiki {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding-left: 12px;
    border-left: 2px solid var(--line-3);
  }
  .dd-wikihead {
    font-size: 11.5px;
    color: var(--faint);
  }
  .dd-sub {
    margin: 4px 0 -2px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--muted);
  }
  .dd-related {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 0 -8px;
  }
  .dd-foot {
    margin: 0;
    font-size: 11.5px;
    line-height: 1.45;
    color: var(--faint);
  }
  .dd-labelrow {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    min-height: 22px;
  }
  .dd-para {
    margin: 0;
    font-size: 13px;
    line-height: 1.55;
    color: #dbd4cb;
  }
  .dd-iucn {
    display: inline-flex;
    align-items: baseline;
    gap: 5px;
    padding: 1px 8px;
    border-radius: 999px;
    border: 1px solid color-mix(in srgb, var(--tone) 45%, transparent);
    background: color-mix(in srgb, var(--tone) 10%, transparent);
    color: var(--tone);
    font-family: var(--mono);
    font-size: 11px;
    font-weight: 600;
    cursor: default;
    --tone: var(--muted);
  }
  .dd-iucn-k {
    font-family: var(--font);
    font-weight: 500;
    font-size: 10px;
    letter-spacing: 0.06em;
    opacity: 0.8;
  }
  /* The Red List's own colours: least concern is green. */
  .iucn-LC {
    --tone: #74c26e;
  }
  .iucn-NT {
    --tone: #b9d96b;
  }
  .iucn-VU {
    --tone: #f6c24c;
  }
  .iucn-EN {
    --tone: #ff9a52;
  }
  .iucn-CR {
    --tone: #ff6b5e;
  }
  .iucn-EW {
    --tone: #c99bf0;
  }
  .iucn-EX {
    --tone: #cdc6bc;
  }
  .iucn-DD {
    --tone: var(--faint);
  }
  .dd-skel {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 2px 0;
  }
  .dd-skel span {
    display: block;
    height: 11px;
    border-radius: 6px;
    background: linear-gradient(90deg, #1d1916 0%, #27221e 40%, #1d1916 80%);
    background-size: 200% 100%;
    animation: dd-shimmer 1.4s linear infinite;
  }
  .dd-skel span:last-child {
    width: 68%;
  }
  @keyframes dd-shimmer {
    from {
      background-position: 100% 0;
    }
    to {
      background-position: -100% 0;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .dd-skel span {
      animation: none;
    }
  }
  .dd-off {
    margin: 0;
    font-size: 13px;
    line-height: 1.5;
    color: var(--muted);
  }
  .dd-link {
    margin-left: 4px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent);
    font-size: 13px;
    font-weight: 500;
    cursor: pointer;
  }
  .dd-retrying {
    margin-left: 4px;
    color: var(--faint);
  }
  .dd-more {
    display: flex;
    flex-direction: column;
  }
  .dd-more summary {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    width: max-content;
    padding: 2px 0;
    list-style: none;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--muted);
    cursor: pointer;
  }
  .dd-more summary::-webkit-details-marker {
    display: none;
  }
  .dd-more summary:hover {
    color: var(--text);
  }
  .dd-more[open] summary {
    margin-bottom: 8px;
  }
  .dd-more[open] .dd-caret {
    transform: rotate(90deg);
  }
  .dd-more .dd-para + .dd-para {
    margin-top: 8px;
  }
  .dd-caret {
    transition: transform 0.15s ease;
  }
  .dd-source {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 4px 12px;
    font-size: 11.5px;
    color: var(--faint);
  }
  .dd-links {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 4px 12px;
  }
  .dd-links a {
    color: var(--muted);
    text-decoration: underline;
    text-decoration-color: var(--line-3);
    text-underline-offset: 3px;
  }
  .dd-links a:hover {
    color: var(--accent);
    text-decoration-color: currentColor;
  }
</style>
