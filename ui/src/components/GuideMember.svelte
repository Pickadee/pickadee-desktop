<script lang="ts">
  // One look-alike in a group, or a related species (plan species-guide): its portrait when seen
  // (else its group's silhouette, with a tick on the corner when seen), its name and the next one
  // in the languages Settings sets (lib/names.ts),
  // and how it differs from the others. The species the detail is about is highlighted and opens
  // nothing; so does a member with no life-list entry. In a country, one that doesn't live there says "Not here", dimmed.
  import { portraitUrl, type MemberView } from "../lib/api";
  import { memberMarks } from "../lib/dex";
  import { LANG_TAGS, nameParts, partLine } from "../lib/names";
  import { speciesNames } from "../lib/names.svelte";
  import GroupIcon from "./GroupIcon.svelte";

  let {
    m,
    inCountry = false,
    onopen,
  }: {
    m: MemberView;
    /** The scope is a country: "Not here" shows for a member it doesn't list. */
    inCountry?: boolean;
    onopen?: (m: MemberView) => void;
  } = $props();

  const marks = $derived(memberMarks(m, inCountry));
  const opens = $derived(!!onopen && m.key !== null && !m.this);
  const parts = $derived(nameParts(m.name, m.names, speciesNames.order));
</script>

{#snippet body()}
  <span class="gm-pic" aria-hidden="true">
    {#if m.best !== null}
      <img src={portraitUrl(m.best)} alt="" loading="lazy" decoding="async" />
    {:else}
      <span class="gm-sil"><GroupIcon group={m.group} size={22} stroke={1.3} /></span>
    {/if}
    {#if marks.seen}
      <span class="gm-tick" title="You've seen it"
        ><svg width="10" height="10" viewBox="0 0 12 12" fill="none" aria-hidden="true"
          ><path d="M2.6 6.3 5 8.6 9.5 3.6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"></path></svg
        ></span
      >
    {/if}
  </span>
  <span class="gm-text">
    <span class="gm-names">
      <span class="gm-name" class:it={m.key === null && parts[0].lang === "en"} lang={LANG_TAGS[parts[0].lang]}
        >{parts[0].text}{#if parts[0].pinyin}<i class="gm-py" lang="zh-Latn">{parts[0].pinyin}</i>{/if}</span
      >
      {#if parts[1]}<span class="gm-fr" lang={LANG_TAGS[parts[1].lang]}>{partLine(parts[1])}</span>{/if}
    </span>
    {#if m.line}<span class="gm-line">{m.line}</span>{/if}
  </span>
  {#if marks.notHere}
    <span class="gm-side gm-nothere">Not here</span>
  {/if}
  {#if marks.label}<span class="sr">{marks.label}</span>{/if}
{/snippet}

{#if opens}
  <button class="gm" class:dim={marks.notHere} type="button" title="Open {m.name}" data-key={m.key} onclick={() => onopen?.(m)}>
    {@render body()}
  </button>
{:else}
  <div class="gm" class:self={m.this} class:dim={marks.notHere} aria-current={m.this ? "true" : undefined} data-key={m.key}>
    {@render body()}
  </div>
{/if}

<style>
  .gm {
    /* The containing block of its screen-reader text (.sr is absolute). */
    position: relative;
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    box-sizing: border-box;
    padding: 6px 8px;
    border: 0;
    border-radius: 9px;
    background: transparent;
    text-align: left;
    color: var(--text);
  }
  button.gm {
    cursor: pointer;
  }
  button.gm:hover {
    background: var(--hover);
  }
  .gm.self {
    background: color-mix(in srgb, var(--accent) 9%, transparent);
    box-shadow: inset 2px 0 0 var(--accent);
  }
  .gm.dim .gm-pic,
  .gm.dim .gm-text {
    opacity: 0.62;
  }
  /* --faint on the highlight is under 4.5:1. */
  .gm.self .gm-fr {
    color: var(--muted);
  }
  .gm-pic {
    position: relative;
    flex: none;
    width: 34px;
    height: 34px;
    border-radius: 8px;
    overflow: visible;
  }
  .gm-pic img {
    display: block;
    width: 34px;
    height: 34px;
    border-radius: 8px;
    object-fit: cover;
    background: #070605;
  }
  .gm-sil {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: 8px;
    color: color-mix(in srgb, var(--line-3) 60%, var(--muted));
    background: radial-gradient(circle at 50% 42%, #241f1c 0%, #151210 70%);
    border: 1px solid var(--line);
    box-sizing: border-box;
  }
  .gm-tick {
    position: absolute;
    right: -4px;
    bottom: -4px;
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--accent);
    color: var(--ground);
    box-shadow: 0 0 0 2px var(--card);
  }
  .gm.self .gm-tick {
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 9%, var(--card));
  }
  .gm-text {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .gm-names {
    display: flex;
    align-items: baseline;
    gap: 7px;
    min-width: 0;
  }
  .gm-name {
    flex: none;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    font-weight: 600;
  }
  .gm-name.it {
    font-style: italic;
    font-weight: 500;
  }
  .gm-py {
    margin-left: 5px;
    font: italic 400 11.5px/1 var(--font);
    color: var(--faint);
  }
  .gm-fr {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    color: var(--faint);
  }
  .gm-line {
    font-size: 12.5px;
    line-height: 1.4;
    color: var(--muted);
  }
  .gm-side {
    flex: none;
    align-self: center;
    font-size: 11.5px;
    color: var(--muted);
    white-space: nowrap;
  }
  .gm-nothere {
    padding: 1px 7px;
    border-radius: 999px;
    border: 1px dashed var(--line-3);
    color: var(--faint);
    font-size: 11px;
  }
</style>
