<script lang="ts">
  // A threatened species: a small quiet mark, its status on hover. Not a colour of its
  // own: red and green mean reject and keep.
  import { IUCN_NAMES } from "../lib/dex";
  import type { ThreatStatus } from "../lib/threatened";

  let { status }: { status: ThreatStatus } = $props();
  const label = $derived(`${IUCN_NAMES[status]} (IUCN Red List)`);
</script>

<span class="threat" role="img" aria-label={label} title={label}
  ><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round" aria-hidden="true"
    ><path d="M12 3l9 9-9 9-9-9z"></path><circle cx="12" cy="12" r="2" fill="currentColor" stroke="none"></circle></svg
  ></span
>

<style>
  .threat {
    flex: none;
    display: inline-grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: 5px;
    border: 1px solid var(--line-3);
    background: var(--ground);
    color: var(--info);
  }
</style>
