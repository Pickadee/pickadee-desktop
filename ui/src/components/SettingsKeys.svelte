<script lang="ts">
  // Settings' Keyboard (plan shell-a): the keys that work everywhere (the sidebar's, from
  // Sidebar.svelte, and the search bar's, from SearchBar.svelte), then Cull's. A static list.
  import { SETTINGS_KEYS } from "../lib/keys";
</script>

<dl class="keys">
  {#each SETTINGS_KEYS as [k, what] (k)}
    <div class="key-row">
      <dt><kbd class="kbd">{k}</kbd></dt>
      <dd>{what}</dd>
    </div>
  {/each}
</dl>

<style>
  .keys {
    margin: 0;
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line-2);
    border-radius: 12px;
    background: var(--card);
  }
  .key-row {
    display: grid;
    grid-template-columns: 160px minmax(0, 1fr);
    gap: 16px;
    align-items: center;
    padding: 12px 16px;
    border-top: 1px solid var(--line);
  }
  .key-row:first-child {
    border-top: 0;
  }
  dt,
  dd {
    margin: 0;
  }
  dd {
    color: var(--muted);
    font-size: 13px;
  }
  .kbd {
    font: 500 11px/1 var(--mono);
    color: var(--muted);
    padding: 4px 6px;
    border-radius: 4px;
    border: 1px solid var(--line-3);
    background: var(--ground);
    white-space: nowrap;
  }
</style>
