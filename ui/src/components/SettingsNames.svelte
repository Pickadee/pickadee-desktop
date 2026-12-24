<script lang="ts">
  // Settings, General: the languages a species is named in, and their order (the board
  // SettingsNames.dc.html). The ones on come first, numbered in the order set; the ones off follow.
  // A switch turns a language on (it joins the end) or off; the arrows move one a place up or
  // down. The last one on can't be turned off. Each change is applied and saved by Settings.
  import { tick } from "svelte";
  import { LANG_EXAMPLES, LANG_LABELS, LANG_TAGS, langRows, moveLang, toggleLang, type Lang } from "../lib/names";

  let {
    order,
    labelledby,
    onchange,
  }: {
    /** The languages on, in their order. */
    order: Lang[];
    labelledby: string;
    onchange: (order: Lang[]) => void;
  } = $props();

  const rows = $derived(langRows(order));
  let list = $state<HTMLElement | null>(null);

  /** An arrow moves its language, and the focus follows it to its new row. */
  function move(lang: Lang, by: -1 | 1) {
    const next = moveLang(order, lang, by);
    const i = next.indexOf(lang);
    onchange(next);
    tick().then(() => {
      const row = list?.querySelector<HTMLElement>(`[data-lang="${lang}"]`);
      const up = row?.querySelector<HTMLButtonElement>(".mv.up");
      const down = row?.querySelector<HTMLButtonElement>(".mv.down");
      // At an end its own arrow is disabled: the other one takes the focus.
      const to = by === -1 ? (i > 0 ? up : down) : i < next.length - 1 ? down : up;
      to?.focus();
    });
  }
</script>

<ol class="langs" aria-labelledby={labelledby} bind:this={list}>
  {#each rows as r (r.lang)}
    <li class="lang" class:on={r.on} class:first={r.rank === 1} data-lang={r.lang}>
      <span class="lang-rank mono" aria-hidden="true">{r.rank || ""}</span>
      <button
        class="s-switch"
        class:on={r.on}
        type="button"
        role="switch"
        aria-checked={r.on}
        aria-label={LANG_LABELS[r.lang]}
        aria-disabled={r.last}
        title={r.last ? "At least one language stays on" : undefined}
        onclick={() => !r.last && onchange(toggleLang(order, r.lang))}><span class="s-knob"></span></button
      >
      <span class="lang-name" lang={LANG_TAGS[r.lang]}>{LANG_LABELS[r.lang]}</span>
      <span class="lang-eg" lang={LANG_TAGS[r.lang]}
        >{LANG_EXAMPLES[r.lang].text}{#if LANG_EXAMPLES[r.lang].pinyin}{" "}<i class="py" lang="zh-Latn">{LANG_EXAMPLES[r.lang].pinyin}</i>{/if}</span
      >
      <span class="lang-move">
        <button class="mv up" type="button" aria-label="Move {LANG_LABELS[r.lang]} up" title="Up" disabled={!r.canUp} onclick={() => move(r.lang, -1)}>
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
            ><path d="M6 15l6-6 6 6"></path></svg
          >
        </button>
        <button class="mv down" type="button" aria-label="Move {LANG_LABELS[r.lang]} down" title="Down" disabled={!r.canDown} onclick={() => move(r.lang, 1)}>
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
            ><path d="M6 9l6 6 6-6"></path></svg
          >
        </button>
      </span>
    </li>
  {/each}
</ol>

<style>
  .langs {
    margin: 0;
    padding: 0;
    list-style: none;
    max-width: 460px;
    border: 1px solid var(--line-2);
    border-radius: 10px;
    background: var(--ground);
    overflow: hidden;
  }
  .lang {
    display: grid;
    grid-template-columns: 22px 40px 92px minmax(0, 1fr) auto;
    align-items: center;
    gap: 12px;
    height: 46px;
    padding: 0 8px 0 12px;
    border-top: 1px solid var(--line);
  }
  .lang:first-child {
    border-top: 0;
  }
  /* Its place among the ones on; an empty ring when off. The first wears the accent. */
  .lang-rank {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    box-sizing: border-box;
    border-radius: 50%;
    border: 1px solid var(--line-2);
    font: 600 11.5px/1 var(--mono);
    color: var(--faint);
  }
  .lang.on .lang-rank {
    border-color: var(--line-3);
    background: var(--raise);
    color: var(--text);
  }
  .lang.first .lang-rank {
    border-color: var(--accent);
    background: var(--accent);
    color: var(--ground);
  }
  /* Settings' switch (Settings.svelte's `.s-switch`), here for this list. */
  .s-switch {
    position: relative;
    flex: none;
    width: 40px;
    height: 22px;
    padding: 0;
    border: 1px solid var(--line-3);
    border-radius: 999px;
    background: #241f1b;
    cursor: pointer;
  }
  .s-knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--faint);
    transition: left 0.2s ease;
  }
  .s-switch.on {
    border-color: var(--accent);
    background: var(--accent);
  }
  .s-switch.on .s-knob {
    left: 20px;
    background: var(--ground);
  }
  /* The last one on: it stays on. */
  .s-switch[aria-disabled="true"] {
    opacity: 0.55;
    cursor: default;
  }
  .lang-name {
    font-size: 13px;
    font-weight: 600;
    color: var(--faint);
    white-space: nowrap;
  }
  .lang.on .lang-name {
    color: var(--text);
  }
  .lang-eg {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12.5px;
    color: #5e554c;
  }
  .lang.on .lang-eg {
    color: var(--muted);
  }
  .lang.first .lang-eg {
    color: var(--text);
  }
  .lang-eg .py {
    font-style: italic;
    color: var(--faint);
  }
  .lang-move {
    display: flex;
    gap: 2px;
  }
  .mv {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border: 0;
    border-radius: 7px;
    background: none;
    color: var(--muted);
    cursor: pointer;
  }
  .mv:hover:not(:disabled) {
    background: var(--hover);
    color: var(--text);
  }
  .mv:disabled {
    opacity: 0.25;
    cursor: default;
  }
  @media (prefers-reduced-motion: reduce) {
    .s-knob {
      transition: none;
    }
  }
</style>
