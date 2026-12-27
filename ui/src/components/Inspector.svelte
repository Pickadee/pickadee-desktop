<script lang="ts">
  // The Cull screen's details (the boards CullIcons and CullIconsSmall), 232 px beside the
  // photo: the file and its zoom; the camera's settings; the species (the burst's most likely, or the
  // keyword once set; its names in the languages and the order Settings sets, Chinese with pinyin,
  // plan 2h; the names to pick from while the engine isn't sure); then the decision. The
  // verdict is its lit button: filled once decided, dashed while only suggested, with how and why on
  // hover. The stars are small, since the keys 1 to 5 set them. What isn't always there comes under
  // them, a line each: Accept (Space), what the engine is unsure of, Analyse again, the reject
  // reasons, the engine's eye back, and Keep all and Reject all with frames selected. Mark the eye
  // is on the photo. Nothing that only explains (the user, 22 Nov 2026). Under the decision, Export to
  // as a labelled button, and left of the file name the button that hides the panel (the board
  // CullFilters).
  import { REASONS, type PhotoAssessment, type PhotoSummary } from "../lib/api";
  import type { Decision } from "../lib/commands";
  import { LANG_TAGS, nameParts, type NamePart } from "../lib/names";
  import { speciesNames } from "../lib/names.svelte";
  import { threatOf } from "../lib/threatened";
  import { threatened } from "../lib/threatened.svelte";
  import ThreatMark from "./ThreatMark.svelte";
  import { jpegTag, shotAt } from "../lib/format";
  import Icon from "./Icon.svelte";
  import { failureText, pileTile, shownPile, suggestionLabel } from "../lib/cull";

  interface Props {
    photo: PhotoSummary;
    /** The engine's suggestion and facts; null when it has nothing for this photo. */
    assessment: PhotoAssessment | null;
    burstSize: number;
    /** How many frames are selected in the piles (Shift+click, Ctrl+click, a reason's tick). */
    selected: number;
    /** The photo's zoom: which of Fit and 100% at the eye it is at, if either. */
    zoom: "fit" | "eye" | null;
    onzoom: (eye: boolean) => void;
    /** The raw's size once it is on screen ("7008 × 4672"); null while the camera's JPEG stands in. */
    raw: string | null;
    /** A line for a moment: what the last action did, or why it couldn't. */
    note: { text: string; error: boolean } | null;
    ondecide: (change: Decision) => void;
    onaccept: () => void;
    /** Sets the species keyword (a picked name). */
    onspecies: (species: string | null) => void;
    /** Engine's eye: the user's mark comes off. */
    oneyereset: () => void;
    /** Keep all, Reject all: the selection moves, as K and X. */
    onselection: (to: "keep" | "reject") => void;
    /** Keep K, Reject X on an undecided frame or one in the other pile: it moves as K and X move it (X's reasons). */
    onframe: (to: "keep" | "reject") => void;
    /** Keep only this (Shift+K): this frame is kept, the rest of its burst rejected. */
    onkeeponly: () => void;
    /** Reject the whole burst (Shift+X). */
    onrejectall: () => void;
    /** The engine couldn't analyse the photo: Analyse again. */
    onretry: () => void;
    /** Export to can send the photo in front. */
    exportable: boolean;
    /** Export to's list is open. */
    exportOpen: boolean;
    /** Export to: the list under its button. */
    onexport: (button: HTMLButtonElement) => void;
    onhide: () => void;
  }
  let {
    photo,
    assessment,
    burstSize,
    selected,
    zoom,
    onzoom,
    raw,
    note,
    ondecide,
    onaccept,
    onspecies,
    oneyereset,
    onselection,
    onframe,
    onkeeponly,
    onrejectall,
    onretry,
    exportable,
    exportOpen,
    onexport,
    onhide,
  }: Props = $props();
  let exportBtn: HTMLButtonElement | undefined;

  const facts = $derived(assessment?.facts ?? null);
  const jpeg = $derived(jpegTag(photo.name, facts));
  const a = $derived(assessment?.assessment ?? null);
  const s = $derived(a?.suggestion ?? null);
  const pct = (v: number) => Math.min(100, Math.round(v * 100));
  /** A probability as a percentage: "91%", "<1%". */
  const pctText = (p: number) => (p < 0.005 ? "<1%" : `${pct(p)}%`);
  /** The burst's names, most likely first (up to three). */
  const guesses = $derived(a?.species ?? []);
  /** The burst's guess with the keyword's name, for its scientific name and its other names. */
  const kwGuess = $derived(photo.species ? (guesses.find((g) => g.name.toLowerCase() === photo.species!.toLowerCase()) ?? null) : null);
  const scientific = $derived(kwGuess?.scientific ?? null);

  const noSpecies = $derived(facts && !facts.subject ? "No animal to name" : "No species yet");
  /** The species shown: the keyword once set, else the burst's most likely name; null without one.
   * `parts` are its names in the languages on, in the order set: the first heads the pane, the
   * others make the line under it. */
  const sp = $derived.by((): { p: number | null; scientific: string | null; parts: NamePart[] } | null => {
    const order = speciesNames.order;
    if (photo.species) return { p: kwGuess?.p ?? null, scientific, parts: nameParts(photo.species, kwGuess?.names, order) };
    const g = guesses[0];
    return g ? { p: g.p, scientific: g.scientific ?? null, parts: nameParts(g.name, g.names, order) } : null;
  });

  /** The keyword's species is threatened. */
  const threat = $derived(threatOf(threatened.names, photo));

  const isKeep = $derived(photo.verdict === "keep");
  const isReject = $derived(photo.verdict === "reject");

  // ----- This frame: its pile (as the piles show it) and why --------------------------------------

  const tile = $derived(pileTile(photo, assessment));
  const pile = $derived(shownPile(tile));
  /** A pile to show: once decided, or once the engine has put the frame in one. */
  const hasPile = $derived(photo.verdict !== "undecided" || a !== null);
  const pileHow = $derived(photo.verdict === "undecided" ? (s?.verdict === "unsure" ? "Suggested, unsure" : "Suggested") : tile.byHand ? "Moved by you" : "Decided");
  /** Space takes the suggestion of an undecided frame; an Unsure one only in Keep, where it takes its stars. */
  const canAccept = $derived(
    photo.verdict === "undecided" &&
      s !== null &&
      (s.verdict !== "unsure" || a?.pile === "keep") &&
      // Its eye, or another of its burst, is measured again: the suggestion shown is the one before.
      !assessment?.remeasuring &&
      !assessment?.held,
  );
  /** The lit button's tooltip: how the frame got there, and the engine's reasons. */
  const lit = $derived(hasPile ? [pileHow, ...(s?.why ?? [])].join(" · ") : undefined);
  /** One line when there is more to know than the verdict. */
  const state = $derived(
    assessment?.remeasuring
      ? "Measuring again…"
      : assessment?.held
        ? "Measuring its burst again…"
        : photo.verdict !== "undecided"
          ? null
          : s?.verdict === "unsure"
            ? suggestionLabel(s, REASONS)
            : s
              ? null
              : assessment?.status === "waiting"
                ? "Analysing…"
                : assessment?.status === "failed"
                  ? null
                  : "No suggestion",
  );
  /** The stars shown: the decision's, else the suggestion's, dimmer. */
  const starsShown = $derived(isKeep ? photo.stars : photo.verdict === "undecided" && pile === "keep" ? (s?.stars ?? 0) : 0);
  const sharp = $derived(burstSize > 1 ? (a?.eyeVsBest ?? null) : null);

  const exposure = $derived([
    ["Shutter", photo.exposure ? `${photo.exposure} s` : null],
    ["Aperture", photo.fNumber ? `f/${Number(photo.fNumber.toFixed(1))}` : null],
    ["ISO", photo.iso ? `ISO ${photo.iso}` : null],
  ].filter((x): x is [string, string] => x[1] !== null));
  const focal = $derived(photo.focalMm ? `${Math.round(photo.focalMm)} mm` : null);
  const taken = $derived(photo.captured ? shotAt(photo.captured).replace(" · ", " ") : null);

  function star(n: number) {
    ondecide({ kind: "stars", stars: isKeep && photo.stars === n ? 0 : n });
  }

  function reason(key: string) {
    const on = photo.reasons.includes(key);
    const next = REASONS.map(([k]) => k).filter((k) => (k === key ? !on : photo.reasons.includes(k)));
    ondecide({ kind: "reasons", reasons: next });
  }
</script>

<!-- "Milan noir · 黑鸢 hēi yuān": the names after the main one, the characters with their pinyin. -->
{#snippet nameLine(parts: NamePart[], cls: string)}
  <span class="names {cls}"
    >{#each parts as part, i (part.lang)}{#if i > 0}<span class="names-sep">{" · "}</span>{/if}{#if part.lang !== "zh"}<span lang={LANG_TAGS[part.lang]}
          >{part.text}</span
        >{:else}<span class="zh-part"
          ><span class="zh" lang="zh-Hans">{part.text}</span>{#if part.pinyin}{" "}<i class="py">{part.pinyin}</i>{/if}</span
        >{/if}{/each}</span
  >
{/snippet}

<aside class="insp" aria-label="Details">
  <section>
    <div class="file">
      <button class="panel-hide" type="button" title="Hide the details" aria-label="Hide the details" onclick={onhide}><Icon name="right" /></button>
      <span class="fn" title={photo.name}>{photo.original}</span>
      {#if jpeg}<span class="jpeg" title={jpeg.title}>{jpeg.text}</span>
      {:else}<i class="raw" class:wait={!raw} role="img" title={raw ? `Raw, ${raw}` : "Camera preview, until the raw is read"} aria-label={raw ? "Raw" : "Camera preview"}></i>{/if}
    </div>
    <div class="zoom" role="group" aria-label="Zoom (Z)">
      <button class:on={zoom === "fit"} type="button" aria-pressed={zoom === "fit"} onclick={() => onzoom(false)}>Fit</button>
      <button class:on={zoom === "eye"} type="button" aria-pressed={zoom === "eye"} onclick={() => onzoom(true)}>100% at eye</button>
    </div>
  </section>

  {#if exposure.length || focal || taken || photo.lens}
    <section class="facts" aria-label="Camera">
      {#if exposure.length}<div>{#each exposure as [what, v] (what)}<span title={what}>{v}</span>{/each}</div>{/if}
      {#if focal || taken}<div>{#if focal}<span title="Focal length">{focal}</span>{/if}{#if taken}<span class="taken" title="Taken">{taken}</span>{/if}</div>{/if}
      {#if photo.lens}<span class="lens" title={photo.lens}>{photo.lens}</span>{/if}
    </section>
  {/if}

  <section class="sp" aria-label="Species">
    {#if sp}
      <div class="sp-top">
        <span class="sp-name disp" lang={LANG_TAGS[sp.parts[0].lang]}
          >{sp.parts[0].text}{#if sp.parts[0].pinyin}{" "}<i class="sp-py" lang="zh-Latn">{sp.parts[0].pinyin}</i>{/if}</span
        >
        {#if threat}<ThreatMark status={threat} />{/if}
        {#if sp.p !== null}<span class="sp-p" title="How sure, over the burst">{pctText(sp.p)}</span>{/if}
      </div>
      {#if sp.scientific}<i class="sp-sci">{sp.scientific}</i>{/if}
      {#if sp.parts.length > 1}{@render nameLine(sp.parts.slice(1), "sp-names")}{/if}
      {#if !photo.species && guesses.length}
        <!-- The engine isn't sure: the names to pick the keyword from. -->
        <div class="kw" role="group" aria-label="Pick the species">
          {#each guesses.slice(0, 3) as g (g.name)}
            <button class="pick" type="button" title={g.scientific} onclick={() => onspecies(g.name)}>{g.name} · {pctText(g.p)}</button>
          {/each}
        </div>
      {/if}
    {:else}
      <span class="idle">{noSpecies}</span>
    {/if}
  </section>

  <section aria-label="Decision">
    <div class="row">
      <div class="stars" class:sug={!isKeep} role="group" aria-label="Rating">
        {#each [1, 2, 3, 4, 5] as n (n)}
          {@const name = `${n} ${n === 1 ? "star" : "stars"}`}
          <button class:on={starsShown >= n} type="button" title="{name} ({n})" aria-label={name} aria-pressed={isKeep && photo.stars === n} onclick={() => star(n)}
            ><Icon name="star" size={17} /></button
          >
        {/each}
      </div>
      {#if sharp !== null}<span class="sharp" title="Eye sharpness, against the burst's sharpest"><Icon name="eye" size={14} />{pct(sharp)}%</span>
      {:else if jpeg && facts?.smallJpeg && facts.eye && burstSize > 1}<span class="sharp" title="The JPEG is too small to judge sharpness"><Icon name="eye" size={14} />–</span>{/if}
      {#if photo.verdict !== "undecided"}
        <button class="undo" type="button" title="Clear the decision" aria-label="Clear the decision" onclick={() => ondecide({ kind: "clear" })}><Icon name="undo" size={15} /></button>
      {/if}
    </div>
    <div class="verdict">
      <button
        class="vb keep"
        class:on={isKeep}
        class:sug={!isKeep && !isReject && hasPile && pile === "keep"}
        type="button"
        title={pile === "keep" ? lit : undefined}
        aria-pressed={isKeep}
        onclick={() => (isKeep ? ondecide({ kind: "verdict", verdict: "undecided" }) : onframe("keep"))}><Icon name="kept" size={14} />Keep <kbd>K</kbd></button
      >
      <button
        class="vb rej"
        class:on={isReject}
        class:sug={!isKeep && !isReject && hasPile && pile === "reject"}
        type="button"
        title={pile === "reject" ? lit : undefined}
        aria-pressed={isReject}
        onclick={() => (isReject ? ondecide({ kind: "verdict", verdict: "undecided" }) : onframe("reject"))}><Icon name="rejected" size={14} />Reject <kbd>X</kbd></button
      >
    </div>
    {#if state}<span class="idle">{state}</span>{/if}
    {#if canAccept}<button class="more" type="button" title={lit} onclick={onaccept}>Accept <kbd>Space</kbd></button>{/if}
    {#if assessment?.status === "failed"}
      <!-- Why the engine gave up on it, in plain words (as it said it on hover), and another go. -->
      <span class="idle" title={assessment.error ?? undefined}>{failureText(assessment.error)}</span>
      <button class="more" type="button" onclick={onretry}>Analyse again</button>
    {/if}
    {#if burstSize > 1}
      <button class="more" type="button" onclick={onkeeponly}>Keep only this, reject {burstSize - 1} <kbd>Shift+K</kbd></button>
      <button class="more" type="button" onclick={onrejectall}>Reject the whole burst <kbd>Shift+X</kbd></button>
    {/if}
    {#if isReject}
      <div class="reasons" role="group" aria-label="Reject reason">
        {#each REASONS as [key, label] (key)}
          {@const on = photo.reasons.includes(key)}
          <button class:on type="button" aria-pressed={on} onclick={() => reason(key)}>{label}</button>
        {/each}
      </div>
    {/if}
    {#if photo.eye}<button class="more" type="button" title="Take your mark off the eye" onclick={oneyereset}>Back to the engine's eye</button>{/if}
  </section>

  <section aria-label="Export">
    <button
      class="export"
      type="button"
      data-export-toggle
      aria-haspopup="menu"
      aria-expanded={exportOpen}
      disabled={!exportable}
      bind:this={exportBtn}
      onclick={() => exportBtn && onexport(exportBtn)}><Icon name="export" size={15} />Export to<span class="caret"><Icon name="caret" size={12} /></span></button
    >
  </section>

  {#if selected > 0}
    <section aria-label="Selection">
      <span class="idle">{selected} selected</span>
      <div class="verdict">
        <button class="vb keep" type="button" onclick={() => onselection("keep")}>Keep all <kbd>K</kbd></button>
        <button class="vb rej" type="button" onclick={() => onselection("reject")}>Reject all <kbd>X</kbd></button>
      </div>
    </section>
  {/if}

  {#if note}<p class="note" class:error={note.error} role="status">{note.text}</p>{/if}
</aside>

<style>
  .insp {
    flex: none;
    box-sizing: border-box;
    width: var(--insp-w, 232px);
    min-height: 0;
    overflow-y: auto;
    padding: 0 14px;
    background: var(--panel);
    border-left: 1px solid var(--line);
    scrollbar-width: thin;
    scrollbar-color: var(--line-3) transparent;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px 0;
  }
  section + section {
    border-top: 1px solid var(--line);
  }
  button {
    cursor: pointer;
  }
  .idle {
    font-size: 12px;
    color: var(--muted);
  }
  .file {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  /* On the side the panel meets the photo, as the column's is (the user, 16 Dec 2026). */
  .file .panel-hide {
    margin: -4px -2px -4px -8px;
  }
  .export {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    min-height: 34px;
    padding: 0 12px;
    border: 1px solid var(--line-2);
    border-radius: 8px;
    background: var(--card);
    color: var(--text);
    font-size: 13px;
    font-weight: 500;
  }
  .export:hover:not(:disabled),
  .export[aria-expanded="true"] {
    background: var(--raise);
  }
  .export:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .export .caret {
    display: inline-flex;
    color: var(--faint);
  }
  .fn {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font: 13px/1.4 var(--mono);
    color: var(--text);
  }
  /* The raw is on screen; grey while the camera's JPEG stands in for it. */
  .raw {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 2px;
    background: var(--accent);
  }
  .raw.wait {
    background: var(--faint);
  }
  /* In the square's place: no raw will come. */
  .jpeg {
    flex: none;
    margin-left: auto;
    padding: 3px 5px;
    border: 1px solid var(--line-3);
    border-radius: 4px;
    font-size: 12px;
    line-height: 1.2;
    color: var(--muted);
  }
  .zoom {
    display: flex;
    padding: 3px;
    border: 1px solid var(--line-2);
    border-radius: 8px;
    background: var(--card);
  }
  .zoom button {
    flex: 1 1 0;
    min-height: 26px;
    padding: 0 4px;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--muted);
    font-size: 12.5px;
    font-weight: 500;
    white-space: nowrap;
  }
  .zoom button.on {
    background: var(--line-2);
    color: var(--text);
  }
  .facts {
    gap: 5px;
    font: 12px/1.45 var(--mono);
    color: var(--text);
  }
  .facts div {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 0 8px;
  }
  .facts span {
    white-space: nowrap;
  }
  .taken {
    color: var(--muted);
  }
  .lens {
    overflow: hidden;
    text-overflow: ellipsis;
    font: 11.5px/1.45 var(--font);
    color: var(--faint);
  }
  .sp {
    gap: 2px;
  }
  .sp-top {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
  }
  .sp-name {
    min-width: 0;
    font-weight: 600;
    font-size: 17px;
    line-height: 1.25;
    overflow-wrap: anywhere;
  }
  /* Characters as the main name, with the fallbacks the names line uses, and their pinyin. */
  .sp-name:lang(zh-Hans) {
    font-family: "Microsoft YaHei UI", "Microsoft YaHei", "SimSun", "SimSun-ExtB", sans-serif;
  }
  .sp-py {
    font: italic 400 12.5px/1 var(--font);
    color: var(--faint);
  }
  .sp-p {
    flex: none;
    font: 11.5px/1 var(--mono);
    color: var(--faint);
  }
  .sp-sci {
    font-size: 12.5px;
    color: var(--muted);
  }
  .kw,
  .reasons {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }
  .kw {
    margin-top: 6px;
  }
  .pick,
  .reasons button {
    min-height: 26px;
    padding: 0 9px;
    border: 1px solid var(--line-3);
    border-radius: 999px;
    background: none;
    color: var(--muted);
    font-size: 11.5px;
    text-align: left;
  }
  .pick {
    color: var(--text);
  }
  .pick:hover {
    border-color: var(--accent);
  }
  .reasons button:hover {
    color: var(--text);
  }
  .reasons button.on {
    border-color: var(--reject);
    background: color-mix(in srgb, var(--reject) 10%, transparent);
    color: #f49480;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 24px;
  }
  .stars {
    display: flex;
    margin-left: -2px;
  }
  .stars button {
    display: grid;
    place-items: center;
    width: 21px;
    height: 24px;
    padding: 0;
    border: 0;
    background: none;
    color: #5d544a;
  }
  .stars button.on {
    color: var(--accent);
  }
  .stars button.on :global(path) {
    fill: currentColor;
  }
  .stars.sug button.on {
    color: var(--muted);
  }
  .stars button:hover {
    color: var(--text);
  }
  .sharp {
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font: 11.5px/1 var(--mono);
    color: var(--muted);
  }
  .undo {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    margin-right: -4px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--faint);
  }
  .stars + .undo {
    margin-left: auto;
  }
  .undo:hover {
    background: var(--hover);
    color: var(--text);
  }
  .verdict {
    display: flex;
    gap: 6px;
  }
  .vb {
    flex: 1 1 0;
    min-width: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    min-height: 34px;
    padding: 0 4px;
    border: 1px solid var(--line-2);
    border-radius: 8px;
    background: var(--card);
    color: var(--text);
    font-size: 13px;
    font-weight: 600;
    white-space: nowrap;
  }
  .vb:hover {
    background: var(--raise);
  }
  .vb.keep.on {
    border-color: color-mix(in srgb, var(--keep) 55%, transparent);
    background: color-mix(in srgb, var(--keep) 15%, transparent);
    color: var(--keep);
  }
  .vb.rej.on {
    border-color: color-mix(in srgb, var(--reject) 60%, transparent);
    background: color-mix(in srgb, var(--reject) 14%, transparent);
    color: #f49480;
  }
  .vb.keep.sug {
    border: 1px dashed color-mix(in srgb, var(--keep) 60%, transparent);
    color: var(--keep);
  }
  .vb.rej.sug {
    border: 1px dashed color-mix(in srgb, var(--reject) 65%, transparent);
    color: #f49480;
  }
  .more {
    display: inline-flex;
    align-items: center;
    align-self: flex-start;
    gap: 6px;
    min-height: 24px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--muted);
    font-size: 12px;
    text-align: left;
  }
  .more:hover {
    color: var(--text);
  }
  /* The names under a species name (plan 2h). Rare characters (小䴙䴘, CJK Extension A) need
     the SimSun fallbacks. */
  .names {
    display: block;
    font-size: 12px;
    line-height: 1.4;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .names-sep {
    color: var(--faint);
  }
  /* The characters keep their pinyin: the pair moves to the next line whole, and only wraps
     inside when it is wider than the line. */
  .zh-part {
    display: inline-block;
    max-width: 100%;
  }
  .names .zh {
    font-family: "Microsoft YaHei UI", "Microsoft YaHei", "SimSun", "SimSun-ExtB", sans-serif;
  }
  .names .py {
    font-style: italic;
    color: var(--faint);
  }
  .note {
    margin: 0;
    padding: 0 0 12px;
    font-size: 12px;
    color: var(--info);
  }
  .note.error {
    color: var(--reject);
  }
</style>
