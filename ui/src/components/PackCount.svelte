<script lang="ts">
  // How far a pack is: its regular cards collected out of all of them, green with a tick once
  // complete, then the gold ones and the rare ones, each only when the pack has some.
  import type { DexPack } from "../lib/api";
  import { packDone } from "../lib/dex";
  import { count } from "../lib/format";

  let { pack }: { pack: DexPack } = $props();
  const done = $derived(packDone(pack));
</script>

<span class="pc">
  {#if pack.regular > 0}
    <span class="pc-n mono" class:done>
      {#if done}<svg width="11" height="11" viewBox="0 0 12 12" fill="none" role="img" aria-label="Complete"
          ><path d="M2 6.5 4.8 9.2 10 3" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"></path></svg
        >{/if}{count(pack.collected)}<span class="pc-of">/{count(pack.regular)}</span>
    </span>
  {/if}
  {#if pack.gold > 0}<span class="pc-gold" title="Gold cards"><i aria-hidden="true"></i><span class="sr">Gold</span><span class="mono">{count(pack.gold)}</span></span>{/if}
  {#if pack.rare > 0}<span class="pc-rare">rare <span class="mono">{count(pack.rareCollected)}/{count(pack.rare)}</span></span>{/if}
</span>

<style>
  .pc {
    flex: none;
    display: inline-flex;
    align-items: baseline;
    gap: 10px;
    font-size: 12px;
    color: var(--faint);
    white-space: nowrap;
  }
  .pc-n {
    color: var(--text);
  }
  .pc-n svg {
    margin-right: 5px;
  }
  .pc-of {
    color: var(--faint);
  }
  .pc-n.done,
  .pc-n.done .pc-of {
    color: var(--ok);
  }
  .pc-gold {
    display: inline-flex;
    align-items: baseline;
    gap: 5px;
    color: var(--accent);
  }
  .pc-gold i {
    width: 8px;
    height: 10px;
    border-radius: 2px;
    background: var(--accent);
    align-self: center;
  }
</style>
