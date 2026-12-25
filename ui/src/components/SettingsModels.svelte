<script lang="ts">
  // Settings' Models row: whether they are here, their download, and the folder they are in.
  import { onMount } from "svelte";
  import { run } from "../lib/app.svelte";
  import { ACTION_COMMANDS, ACTIONS, modelsView, sizeOf } from "../lib/models";
  import { models } from "../lib/models.svelte";

  const view = $derived(modelsView(models.report));
  const report = $derived(models.report);
  onMount(() => models.watch());
</script>

{#if view && report}
  <div class="models">
    <div class="what">
      <b class:warn={view.tone === "warn"} role="status">{view.title}</b>
      <span>{view.detail}</span>
      {#if view.share !== null}<span class="bar" aria-hidden="true"><i style:width="{view.share * 100}%"></i></span>{/if}
      {#if report.state !== "none"}<span class="folder" title={report.folder}>{report.folder}</span>{/if}
      {#if models.error}<span class="err" role="alert">{models.error}</span>{/if}
    </div>
    {#if report.state !== "downloading" && report.state !== "offline" && view.action !== "folder"}
      <button type="button" onclick={() => run("models.chooseFolder")}>Use a folder…</button>
    {/if}
    {#if view.action}
      {@const action = view.action}
      <button type="button" class:pri={action === "download"} onclick={() => run(...ACTION_COMMANDS[action])}
        >{action === "download" ? `Download ${sizeOf(report.total - report.done)}` : ACTIONS[action]}</button
      >
    {/if}
  </div>
{/if}

<style>
  .models {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 13px 16px;
    border: 1px solid var(--line-2);
    border-radius: 12px;
    background: var(--card);
  }
  .what {
    flex: 1;
    min-width: 0;
    line-height: 1.4;
  }
  .what b {
    display: block;
    font-weight: 600;
    font-size: 13.5px;
  }
  .what b.warn {
    color: var(--low);
  }
  .what span {
    display: block;
    font-size: 12.5px;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .what .folder {
    margin-top: 2px;
    font: 12px/1.4 var(--mono);
    color: var(--faint);
    overflow-wrap: anywhere;
  }
  .what .err {
    color: var(--reject);
  }
  .what .bar {
    height: 4px;
    margin: 8px 0 6px;
    border-radius: 9px;
    background: var(--line-2);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    border-radius: 9px;
    background: var(--accent);
  }
  button {
    flex: none;
    height: 34px;
    padding: 0 14px;
    border-radius: 9px;
    border: 1px solid var(--line-3);
    background: transparent;
    font-weight: 600;
    font-size: 13px;
    white-space: nowrap;
    cursor: pointer;
  }
  button:hover {
    background: var(--hover);
  }
  button.pri {
    border-color: transparent;
    background: var(--accent);
    color: var(--ground);
  }
  button.pri:hover {
    filter: brightness(1.07);
  }
</style>
