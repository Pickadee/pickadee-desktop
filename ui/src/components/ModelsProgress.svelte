<script lang="ts">
  // The models' download above the first run's buttons: how far it is or why it stopped, its one
  // button, and a thin bar that stands in for the footer's line.
  import { models } from "../lib/models.svelte";
  import { run } from "../lib/app.svelte";
  import { ACTION_COMMANDS, ACTIONS, modelsView } from "../lib/models";

  const view = $derived(modelsView(models.report));
</script>

{#if view}
  <div class="down">
    <div class="row">
      {#if view.tone === "ok"}
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
          ><path d="M5 12.5l4.5 4.5L19 7.5"></path></svg
        >
      {/if}
      <b class:warn={view.tone === "warn"} role="status">{view.title}</b>
      {#if view.tone !== "ok"}<span class="what">{view.detail}</span>{/if}
      {#if view.action}
        {@const action = view.action}
        <button type="button" onclick={() => run(...ACTION_COMMANDS[action])}>{ACTIONS[action]}</button>
      {/if}
    </div>
    {#if models.error}<p class="err" role="alert">{models.error}</p>{/if}
    <span class="bar" aria-hidden="true"><i style:width="{(view.tone === 'ok' ? 1 : (view.share ?? 0)) * 100}%"></i></span>
  </div>
{/if}

<style>
  .down {
    flex: none;
    max-width: 600px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    column-gap: 12px;
    min-height: 32px;
    font-size: 13px;
    color: var(--muted);
  }
  .row svg {
    color: var(--ok);
  }
  .row b {
    font-weight: 600;
    color: var(--text);
  }
  .row b.warn {
    color: var(--low);
  }
  .what {
    font-variant-numeric: tabular-nums;
  }
  .row button {
    margin-left: auto;
    min-height: 32px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent);
    font-size: 13px;
    white-space: nowrap;
    cursor: pointer;
  }
  .row button:hover {
    color: var(--text);
  }
  .err {
    margin: 0;
    font-size: 13px;
    color: var(--reject);
  }
  .bar {
    display: block;
    height: 3px;
    border-radius: 9px;
    background: var(--line-2);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    border-radius: 9px;
    background: var(--accent);
    transition: width 0.4s ease;
  }
  @media (prefers-reduced-motion: reduce) {
    .bar i {
      transition: none;
    }
  }
</style>
