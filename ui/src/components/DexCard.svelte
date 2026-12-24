<script lang="ts">
  // One species on the life list (plan life-list), like a field guide's plate: its number, its
  // portrait (the best photo in the scope, cropped around the animal) or the group's silhouette,
  // its names in the languages and the order Settings sets (lib/names.ts), and what the
  // user has of it here or how often it is observed here.
  import { portraitUrl, type DexRow } from "../lib/api";
  import { dexNumber, observations } from "../lib/dex";
  import { cardNames, LANG_TAGS } from "../lib/names";
  import { speciesNames } from "../lib/names.svelte";
  import { dateOf, plural } from "../lib/format";
  import GroupIcon from "./GroupIcon.svelte";

  let {
    row,
    size,
    here,
    selected = false,
    gold = false,
    rare = false,
    onselect,
  }: {
    row: DexRow;
    /** The scope's list size, for the number's digits. */
    size: number;
    /** "here" in a country, "" in the world. */
    here: string;
    selected?: boolean;
    /** In a pack: a photo of it was kept. */
    gold?: boolean;
    /** In a pack: not needed to complete it. */
    rare?: boolean;
    onselect: () => void;
  } = $props();

  const shown = $derived(cardNames(row.name, row.scientific, row.names, speciesNames.order));
</script>

<button
  class="dc"
  class:unseen={!row.seen}
  class:sel={selected}
  class:gold
  type="button"
  data-key={row.key}
  aria-pressed={selected}
  onclick={onselect}
>
  <span class="dc-pic">
    {#if row.seen && row.best !== null}
      <img src={portraitUrl(row.best)} alt="" loading="lazy" decoding="async" />
      <!-- The exception wears the badge: a species you confirmed on a photo (the engine names most). -->
      {#if row.confirmed}
        <span class="dc-confirmed" title="You confirmed this species on a photo">confirmed</span>
      {/if}
    {:else}
      <span class="dc-ph">
        <span class="dc-sil"><GroupIcon group={row.group} size={92} stroke={1.05} /></span>
        <span class="dc-q">?</span>
      </span>
    {/if}
    <span class="dc-num mono">{dexNumber(row.number, size)}</span>
    {#if rare}<span class="dc-rare">rare</span>{/if}
    {#if gold}<span class="sr">Gold</span>{/if}
  </span>
  <span class="dc-body">
    <span class="dc-name" lang={LANG_TAGS[shown.head.lang]}>{shown.head.text}{#if shown.head.pinyin}<i class="dc-py" lang="zh-Latn">{shown.head.pinyin}</i>{/if}</span>
    {#each shown.lines as line, i (i)}
      <span class="dc-line" class:it={line.lang === null} lang={line.lang ? LANG_TAGS[line.lang] : undefined}>{line.text || " "}</span>
    {/each}
    <span class="dc-foot">
      {#if row.seen}
        <span class="dc-meta">{plural(row.photos, "photo")}{row.lastDay ? ` · ${dateOf(row.lastDay)}` : ""}</span>
      {:else}
        <span class="dc-meta">{row.observations !== null ? `${observations(row.observations)}${here ? ` ${here}` : ""}` : "Not on any list"}</span>
        {#if row.seenElsewhere.length > 0}
          <span class="dc-else" title="Seen in {row.seenElsewhere.join(', ')}">Seen in {row.seenElsewhere.join(", ")}</span>
        {/if}
      {/if}
    </span>
  </span>
</button>

<style>
  .dc {
    display: flex;
    flex-direction: column;
    min-width: 0;
    padding: 0;
    border-radius: 12px;
    border: 1px solid var(--line-2);
    background: var(--card);
    text-align: left;
    cursor: pointer;
    overflow: hidden;
    transition:
      border-color 0.12s,
      transform 0.12s;
  }
  .dc:hover {
    border-color: var(--line-3);
  }
  .dc.sel {
    border-color: var(--accent);
    box-shadow:
      0 0 0 1px var(--accent),
      0 0 18px color-mix(in srgb, var(--accent) 18%, transparent);
  }
  .dc:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .dc-pic {
    position: relative;
    display: block;
    aspect-ratio: 1 / 1;
    background: #070605;
    overflow: hidden;
  }
  .dc-pic img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .dc-ph {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    background: radial-gradient(circle at 50% 42%, #221e1a 0%, #13100e 58%, #0b0a09 100%);
  }
  .dc-sil {
    color: color-mix(in srgb, var(--line-3) 70%, transparent);
    display: grid;
    place-items: center;
  }
  .dc-q {
    position: absolute;
    right: 12px;
    bottom: 6px;
    font-family: var(--display);
    font-weight: 600;
    font-size: 40px;
    line-height: 1;
    color: rgba(243, 238, 230, 0.07);
  }
  .dc-num {
    position: absolute;
    left: 8px;
    top: 8px;
    padding: 2px 7px;
    border-radius: 6px;
    background: rgba(14, 12, 11, 0.78);
    font-size: 11px;
    letter-spacing: 0.02em;
    color: #d3ccc2;
    backdrop-filter: blur(4px);
  }
  /* A gold card: framed, picture and all. */
  .dc.gold {
    border-color: color-mix(in srgb, var(--accent) 60%, transparent);
  }
  .dc.gold .dc-pic::after {
    content: "";
    position: absolute;
    inset: 0;
    box-shadow: inset 0 0 0 3px var(--accent);
  }
  .dc-confirmed,
  .dc-rare {
    position: absolute;
    padding: 1px 7px;
    border-radius: 999px;
    border: 1px solid rgba(243, 238, 230, 0.16);
    background: rgba(14, 12, 11, 0.62);
    font-size: 10.5px;
    color: rgba(243, 238, 230, 0.72);
    letter-spacing: 0.02em;
    backdrop-filter: blur(4px);
  }
  .dc-confirmed {
    right: 8px;
    top: 8px;
  }
  .dc-rare {
    left: 8px;
    bottom: 8px;
  }
  .dc-body {
    flex: 1 1 auto;
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding: 10px 12px 11px;
    min-width: 0;
  }
  .dc-name {
    font-family: var(--display);
    font-weight: 600;
    font-size: 15px;
    line-height: 1.25;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* The pinyin of a main name in characters. */
  .dc-py {
    margin-left: 6px;
    font: italic 400 12px/1 var(--font);
    color: var(--faint);
  }
  .dc-line {
    font-size: 12.5px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dc-line.it {
    font-style: italic;
  }
  .dc-foot {
    display: flex;
    flex-direction: column;
    gap: 1px;
    margin-top: auto;
    padding-top: 7px;
    font-size: 12px;
    color: var(--faint);
    min-width: 0;
  }
  .dc-meta,
  .dc-else {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dc-else {
    color: color-mix(in srgb, var(--accent) 70%, var(--muted));
  }
  .dc.unseen .dc-name {
    color: var(--faint);
  }
  .dc.unseen .dc-line {
    color: var(--faint);
  }
</style>
