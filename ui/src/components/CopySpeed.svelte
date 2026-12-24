<script lang="ts">
  // "27.3 GB of 58.6 GB · 86 MB/s" and the speed's tag: the speed over the last few seconds, Slow
  // under 50 MB/s, Medium 50 to 150, Fast 150 and over.
  import type { ImportProgress, ImportSpeed } from "../lib/api";
  import { mbps, size } from "../lib/format";

  let { progress }: { progress: ImportProgress | null } = $props();

  const LABEL: Record<ImportSpeed, string> = { fast: "Fast", medium: "Medium", slow: "Slow" };
</script>

<div class="rate">
  <span
    >{progress
      ? `${size(progress.bytesDone)} of ${size(progress.bytesTotal)}${progress.mbs != null ? ` · ${mbps(progress.mbs)} MB/s` : ""}`
      : "Reading the card"}</span
  >
  {#if progress?.speed}<span class="speed {progress.speed}">{LABEL[progress.speed]}</span>{/if}
</div>

<style>
  .rate {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--muted);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  /* Fast in green, Medium plain, Slow in orange. */
  .speed {
    display: inline-flex;
    align-items: center;
    height: 18px;
    box-sizing: border-box;
    padding: 0 7px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
  }
  .speed.fast {
    background: color-mix(in srgb, var(--ok) 12%, transparent);
    color: var(--ok);
  }
  .speed.medium {
    background: var(--raise);
    color: var(--muted);
  }
  .speed.slow {
    background: rgba(238, 90, 60, 0.12);
    color: var(--reject);
  }
</style>
