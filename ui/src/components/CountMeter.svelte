<script lang="ts">
  // One of an import's counts: its name, how many of how many, the percentage and the bar.
  // The copy (or the clear) and the analysis use the same shape, so the two read as a pair.
  let { label, text, pct, small = false }: { label: string; text: string; pct: number; small?: boolean } = $props();
</script>

<div class="count" class:small>
  <div class="head">
    <b>{label}</b>
    <span>{text}</span>
    <span class="pct">{pct}%</span>
  </div>
  <div class="meter" role="progressbar" aria-label={label} aria-valuemin="0" aria-valuemax="100" aria-valuenow={pct} aria-valuetext={text}>
    <span style:width="{pct}%"></span>
  </div>
</div>

<style>
  .count {
    display: flex;
    flex-direction: column;
    gap: 9px;
  }
  .head {
    display: flex;
    align-items: baseline;
    gap: 10px;
    font-size: 14px;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .head b {
    flex: 0 0 68px;
    font-weight: 600;
  }
  .pct {
    margin-left: auto;
    color: var(--muted);
  }
  .meter {
    height: 6px;
    border-radius: 999px;
    background: var(--line-2);
    overflow: hidden;
  }
  .meter span {
    display: block;
    height: 100%;
    border-radius: 999px;
    background: var(--accent);
  }
  .small {
    gap: 7px;
  }
  .small .head {
    font-size: 13px;
  }
  .small .head b {
    flex-basis: 62px;
  }
  .small .meter {
    height: 5px;
  }
</style>
