<script lang="ts">
  // Events' line after events followed their folders by themselves: one is named with its new
  // folder and Undo; several are counted, with the list under Show. Closing it, or Undo, reads Home
  // again (relinking.svelte.ts).
  import * as api from "../lib/api";
  import type { HomeData } from "../lib/api";
  import { followedLine } from "../lib/relink";
  import { relinking } from "../lib/relinking.svelte";

  let { followed }: { followed: HomeData["followed"] } = $props();

  const line = $derived(followedLine(followed));
  let open = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);

  async function run(what: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await what();
      await relinking.changed();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
  const undo = (id: number) => run(() => api.undoRelink(id));
  const close = () => run(() => api.closeFollowed(Math.max(...followed.map((f) => f.id))));
</script>

{#if line}
  <div class="moved">
    <div class="top">
      <svg class="tick" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
        ><path d="M5 12.5l4.5 4.5L19 7.5"></path></svg
      >
      <span class="text" role="status"
        >{#if error}<span class="err">{error}</span>{:else}<b>{line.strong}</b> {line.rest}{#if line.folder !== null}{" "}<code>{line.folder}</code>{/if}{/if}</span
      >
      {#if followed.length === 1}
        <button class="btn btn-ghost small" type="button" disabled={busy} onclick={() => undo(followed[0].id)}>Undo</button>
      {:else}
        <button class="btn btn-ghost small" type="button" aria-expanded={open} onclick={() => (open = !open)}>
          {open ? "Hide" : "Show"}
          <svg class:up={open} width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
            ><path d="M6 9l6 6 6-6"></path></svg
          >
        </button>
      {/if}
      <button class="x" type="button" aria-label="Close" title="Close" disabled={busy} onclick={close}>
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18"></path></svg>
      </button>
    </div>
    {#if followed.length > 1 && open}
      <ul>
        {#each followed as f (f.id)}
          <li>
            <span class="name">{f.name}</span>
            <span class="to"><code title={f.folder}>{f.folder}</code></span>
            <button class="btn small quiet" type="button" aria-label="Undo {f.name}" disabled={busy} onclick={() => undo(f.id)}>Undo</button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
{/if}

<style>
  .moved {
    border: 1px solid var(--line-2);
    border-radius: 12px;
    background: var(--card);
  }
  .top {
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 48px;
    padding: 6px 8px 6px 16px;
  }
  .tick {
    flex: none;
    color: var(--ok);
  }
  .text {
    flex: 1 1 auto;
    min-width: 0;
    font-size: 13.5px;
    color: var(--muted);
  }
  b {
    font-weight: 600;
    color: var(--text);
  }
  code {
    font: 12.5px/1.45 var(--mono);
    color: var(--text);
    overflow-wrap: anywhere;
  }
  .err {
    color: var(--reject);
  }
  .small {
    min-height: 0;
    height: 32px;
    padding: 0 12px;
    border-radius: 9px;
    font-size: 13px;
  }
  .small:disabled,
  .x:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .up {
    transform: rotate(180deg);
  }
  .quiet {
    height: 30px;
    background: transparent;
    color: var(--muted);
  }
  .quiet:hover:not(:disabled) {
    background: var(--hover);
    color: var(--text);
  }
  .x {
    flex: none;
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    padding: 0;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--faint);
    cursor: pointer;
  }
  .x:hover:not(:disabled) {
    background: var(--hover);
    color: var(--text);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0 0 4px;
  }
  li {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 40px;
    padding: 0 8px 0 16px;
    border-top: 1px solid var(--line);
  }
  .name {
    flex: 0 0 200px;
    font-size: 13px;
    font-weight: 600;
  }
  .name,
  .to {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .to {
    flex: 1 1 auto;
  }
  .to code {
    overflow-wrap: normal;
  }
</style>
