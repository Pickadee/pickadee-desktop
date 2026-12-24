<script lang="ts">
  // An import's time, the way Windows and macOS show a copy: the time left over one plain
  // bar, the time elapsed under its start, the hour it will be done under its end. The clear after
  // the copy is in all three. Without an estimate the bar is empty, and so is a waiting card's, which
  // says when it starts and how long it takes.
  import { wordsOf, type ImportTime } from "../lib/eta";

  let { time }: { time: ImportTime | null } = $props();

  const pct = $derived(time?.pct ?? 0);
  const words = $derived(wordsOf(time));
</script>

<div
  class="timeline"
  role="progressbar"
  aria-label="Import time"
  aria-valuemin="0"
  aria-valuemax="100"
  aria-valuenow={Math.round(pct)}
  aria-valuetext={time?.say ?? words.head}
>
  <span class="head" class:unsure={!words.sure}>{words.head}</span>
  <span class="track"><span class="gone" style:width="{pct}%"></span></span>
  <span class="ends"><span>{words.begin}</span><span>{words.end}</span></span>
</div>

<style>
  .timeline {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 9px;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .head {
    font: 600 20px/1.2 var(--display);
    color: var(--text);
  }
  .head.unsure {
    color: var(--muted);
  }
  .track {
    display: block;
    height: 8px;
    border-radius: 999px;
    background: var(--line-3);
    overflow: hidden;
  }
  .gone {
    display: block;
    height: 100%;
    border-radius: 999px;
    background: var(--accent);
  }
  .ends {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    min-height: 1.45em;
    font-size: 13px;
    line-height: 1.45;
    color: var(--muted);
  }
</style>
