<script lang="ts">
  // The Videos view's details, where the photo view has its own (Inspector) and laid out as they are:
  // the file with the button that hides the panel, Proxy or Original at the zoom's place, the camera's
  // facts, then the decision (the board CullVideosLeft).
  import type { VideoSummary } from "../lib/api";
  import type { Params } from "../lib/commands";
  import { longDay, shotAt, size } from "../lib/format";
  import Icon from "./Icon.svelte";

  interface Props {
    clip: VideoSummary | null;
    /** The file that plays, when there are two to pick from. */
    plays: "proxy" | "original" | null;
    /** "3840×2160 · 50p", once known. */
    format: string | null;
    note: { lines: string[]; error: boolean } | null;
    oncommand: (id: string, params?: Params) => void;
  }
  let { clip, plays, format, note, oncommand }: Props = $props();

  const inRejects = $derived(clip?.location === "rejects");
</script>

<aside class="insp" aria-label="Details">
  <section>
    <div class="file">
      <button class="panel-hide" type="button" title="Hide the details" aria-label="Hide the details" onclick={() => oncommand("panel.hide", { panel: "details" })}><Icon name="right" /></button>
      {#if clip}<span class="fn" title={clip.name}>{clip.original}</span>{/if}
    </div>
    {#if plays}
      <div class="zoom" role="group" aria-label="Plays">
        <button class:on={plays === "proxy"} type="button" aria-pressed={plays === "proxy"} onclick={() => oncommand("video.source", { source: "proxy" })}>Proxy</button>
        <button class:on={plays === "original"} type="button" aria-pressed={plays === "original"} onclick={() => oncommand("video.source", { source: "original" })}>Original</button>
      </div>
    {/if}
  </section>

  {#if clip}
    <section class="facts" aria-label="Camera">
      <div>{#if format}<span title="Format">{format}</span>{/if}<span title="Size">{size(clip.size)}</span></div>
      {#if clip.camera || clip.captured}
        <div>
          {#if clip.camera}<span title="Camera">{clip.camera}</span>{/if}
          {#if clip.captured}<span class="taken" title="Taken {longDay(clip.captured.slice(0, 10))}, {clip.captured.slice(11, 19)}">{shotAt(clip.captured).replace(" · ", " ")}</span>{/if}
        </div>
      {/if}
      {#if clip.lens}<span class="lens" title={clip.lens}>{clip.lens}</span>{/if}
    </section>

    <section aria-label="Decision">
      <div class="row">
        <div class="stars" role="group" aria-label="Rating">
          {#each [1, 2, 3, 4, 5] as n (n)}
            {@const name = `${n} ${n === 1 ? "star" : "stars"}`}
            <button
              class:on={clip.stars >= n}
              type="button"
              title="{name} ({n})"
              aria-label={name}
              aria-pressed={clip.stars === n}
              onclick={() => (clip.stars === n ? oncommand("photo.unrate") : oncommand("photo.rate", { stars: n }))}><Icon name="star" size={17} /></button
            >
          {/each}
        </div>
        {#if clip.verdict !== "undecided"}
          <button class="undo" type="button" title="Clear the decision" aria-label="Clear the decision" onclick={() => oncommand("photo.clear")}><Icon name="undo" size={15} /></button>
        {/if}
      </div>
      <div class="verdict">
        {#if inRejects}
          <button class="vb" type="button" title="Back into the event's Video folder, kept" onclick={() => oncommand("photo.keep")}>Restore <kbd>K</kbd></button>
        {:else}
          <button class="vb keep" class:on={clip.verdict === "keep"} type="button" aria-pressed={clip.verdict === "keep"} onclick={() => oncommand("photo.keep")}><Icon name="kept" size={14} />Keep <kbd>K</kbd></button>
        {/if}
        <button class="vb rej" class:on={clip.verdict === "reject"} type="button" aria-pressed={clip.verdict === "reject"} onclick={() => oncommand("photo.reject")}><Icon name="rejected" size={14} />Reject <kbd>X</kbd></button>
      </div>
    </section>

    <section aria-label="This clip">
      <button class="more" type="button" onclick={() => oncommand("photo.showInFolder")}>Show in folder</button>
      <button class="more" type="button" onclick={() => oncommand("clip.openInPlayer")}>Open in the default player</button>
    </section>
  {/if}

  {#if note}
    <div class="note" class:error={note.error} role="status">{#each note.lines as line, i (i)}<p>{line}</p>{/each}</div>
  {/if}
</aside>

<style>
  /* As Inspector's: a change to one goes to the other. */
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
  .file {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .file .panel-hide {
    margin: -4px -2px -4px -8px;
  }
  .fn {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font: 13px/1.4 var(--mono);
    color: var(--text);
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
    color: color-mix(in srgb, var(--faint) 60%, transparent);
  }
  .stars button.on {
    color: var(--accent);
  }
  .stars button.on :global(path) {
    fill: currentColor;
  }
  .stars button:hover {
    color: var(--text);
  }
  .undo {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    margin-left: auto;
    margin-right: -4px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--faint);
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
  .more {
    align-self: flex-start;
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
  .note {
    padding: 0 0 12px;
    font-size: 12px;
    color: var(--info);
    overflow-wrap: anywhere;
  }
  .note p {
    margin: 0;
  }
  .note.error {
    color: var(--reject);
  }
</style>
