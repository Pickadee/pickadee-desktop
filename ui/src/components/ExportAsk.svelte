<script lang="ts">
  // "2 of 3 photos are already denoised" (the canvas's CullWarn.dc.html): a program on Pickadee's list
  // of denoisers would get denoised versions, and the user never chose a version for it. Send
  // originals or Send denoised exports, and the answer is kept for that program, so it asks once
  // per program; Esc, Cancel or a click beside it sends nothing.
  import { onMount } from "svelte";
  import type { Params } from "../lib/commands";
  import { exporter } from "../lib/export.svelte";
  import { askText, askTitle } from "../lib/export";

  let { oncommand }: { oncommand: (id: string, params?: Params) => void } = $props();
  const a = $derived(exporter.ask);
  const r = $derived(exporter.report);
  let first: HTMLButtonElement | undefined = $state();
  const cancel = () => oncommand("export.cancel");
  /** Cropped JPEGs: the photos asked about, or the ones whose species is unsure. */
  let unsure = $state(false);

  function key(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      cancel();
    }
  }

  onMount(() => first?.focus());
</script>

<svelte:window onkeydown={key} />

{#if r}
  <div class="ea-back" aria-hidden="true" onclick={cancel}></div>
  <div class="ea" role="dialog" aria-modal="true" aria-labelledby="ea-title" aria-describedby="ea-text">
    <div class="ea-say">
      <h2 id="ea-title" class="ea-title">{r.kind === "ebird" ? "eBird checklist" : "Cropped JPEGs"}</h2>
      <p id="ea-text" class="ea-text">{r.kind === "ebird" ? "The file says where and when the birds were seen." : "These files say where the photos were taken."}</p>
    </div>
    {#if r.kind === "crops" && r.unsure.length}
      <div class="ea-which" role="radiogroup" aria-label="Which photos">
        <label><input type="radio" name="ea-which" checked={!unsure} onchange={() => (unsure = false)} />{r.photos.length} chosen</label>
        <label><input type="radio" name="ea-which" checked={unsure} onchange={() => (unsure = true)} />{r.unsure.length} with an unsure species</label>
      </div>
    {/if}
    <div class="ea-actions">
      <button class="btn ea-cancel" type="button" onclick={cancel}>Cancel</button>
      <button class="btn btn-primary" type="button" bind:this={first} onclick={() => oncommand("export.write", { unsure })}>Choose folder…</button>
    </div>
  </div>
{:else if a}
  <div class="ea-back" aria-hidden="true" onclick={cancel}></div>
  <div class="ea" role="alertdialog" aria-modal="true" aria-labelledby="ea-title" aria-describedby="ea-text">
    <div class="ea-say">
      <h2 id="ea-title" class="ea-title">{askTitle(a.denoised, a.photos.length)}</h2>
      <p id="ea-text" class="ea-text">{askText(a.program.name, a.denoised)}</p>
    </div>
    <div class="ea-actions">
      <button class="btn ea-cancel" type="button" onclick={cancel}>Cancel</button>
      <button class="btn btn-ghost" type="button" onclick={() => oncommand("export.answer", { version: "denoised" })}>Send denoised</button>
      <button class="btn btn-primary" type="button" bind:this={first} onclick={() => oncommand("export.answer", { version: "original" })}>{a.photos.length === 1 ? "Send original" : "Send originals"}</button>
    </div>
  </div>
{/if}

<style>
  .ea-back {
    position: fixed;
    inset: var(--titlebar-h) 0 0 0;
    background: rgba(7, 6, 5, 0.55);
    backdrop-filter: blur(2px);
    z-index: 40;
  }
  .ea {
    position: fixed;
    top: calc(50% + var(--titlebar-h) / 2);
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(460px, calc(100vw - 48px));
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 18px;
    padding: 24px;
    border-radius: 18px;
    background: var(--panel);
    border: 1px solid var(--line-2);
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.5);
    z-index: 41;
  }
  /* Over the photo in full screen (Cull's `.stage.full`). */
  :global(html.pickadee-photo-full) .ea-back {
    z-index: 100040;
  }
  :global(html.pickadee-photo-full) .ea {
    z-index: 100041;
  }
  .ea-say {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .ea-title {
    margin: 0;
    font: 600 20px/1.2 var(--display);
    letter-spacing: -0.01em;
    overflow-wrap: anywhere;
  }
  .ea-text {
    margin: 0;
    font-size: 14px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .ea-which {
    display: flex;
    flex-direction: column;
    gap: 8px;
    font-size: 14px;
  }
  .ea-which label {
    display: flex;
    align-items: center;
    gap: 8px;
    cursor: pointer;
  }
  .ea-which input {
    accent-color: var(--accent);
  }
  .ea-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 10px;
  }
  .ea-cancel {
    margin-right: auto;
    padding: 0 14px;
    border-color: transparent;
    background: transparent;
    color: var(--muted);
  }
</style>
