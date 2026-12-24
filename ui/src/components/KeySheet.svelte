<script lang="ts">
  // Every key of Cull's photo view, over the lower part of the photo (the board
  // CullKeyBarAll): ? or the keyboard icon over the
  // frames opens and closes it, Esc closes it. The keys still work under it.
  import { SHEET } from "../lib/keys";
  import Icon from "./Icon.svelte";

  let { onclose }: { onclose: () => void } = $props();
</script>

<div class="sheet" role="dialog" aria-label="All keys">
  <div class="head">
    <b>Keys</b>
    <button class="panel-hide" type="button" title="Close (Esc)" aria-label="Close the keys" onclick={onclose}><Icon name="close" size={14} /></button>
  </div>
  <div class="cols">
    {#each SHEET as c (c.name)}
      <section>
        <h3>{c.name}</h3>
        <dl>
          {#each c.keys as [cap, label] (cap)}
            <dt><kbd class:keep={cap === "K"} class:reject={cap === "X"}>{cap}</kbd></dt>
            <dd>{label}</dd>
          {/each}
        </dl>
      </section>
    {/each}
  </div>
</div>

<style>
  .sheet {
    position: absolute;
    left: 50%;
    bottom: 12px;
    z-index: 5;
    transform: translateX(-50%);
    box-sizing: border-box;
    /* Clear of the photo's tools in its corner. */
    width: min(1080px, calc(100% - 120px));
    max-height: calc(100% - 24px);
    overflow-y: auto;
    padding: 16px 18px 18px;
    border: 1px solid var(--line-3);
    border-radius: 12px;
    background: color-mix(in srgb, var(--panel) 96%, transparent);
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.5);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 10px;
  }
  .head b {
    font: 600 15px/1.45 var(--display);
  }
  .cols {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(170px, 1fr));
    gap: 16px 24px;
  }
  h3 {
    margin: 0 0 8px;
    font-size: 12px;
    font-weight: 600;
    color: var(--text);
  }
  dl {
    margin: 0;
    display: grid;
    grid-template-columns: 74px minmax(0, 1fr);
    align-items: center;
    gap: 6px 8px;
    font-size: 12px;
    color: var(--muted);
  }
  dd {
    margin: 0;
  }
  kbd.keep {
    color: var(--keep);
  }
  kbd.reject {
    color: var(--reject);
  }
</style>
