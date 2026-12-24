<script lang="ts">
  // The raw histogram: red, green and blue photosites on a gamma 2.2 scale, with clipping shares.
  // `caption={false}` leaves the shares out (the Cull inspector words them itself).
  let {
    bins,
    highlights,
    shadows,
    caption = true,
    height = 72,
  }: { bins: number[][]; highlights: number[]; shadows: number[]; caption?: boolean; height?: number } = $props();

  const colors = ["#ff5a4f", "#5fd068", "#4f8dff"];
  const width = 256;

  function path(counts: number[], max: number): string {
    const step = width / counts.length;
    const points = counts.map((c, i) => `${(i * step).toFixed(1)},${(height - (Math.sqrt(c) / Math.sqrt(max)) * height).toFixed(1)}`);
    return `M0,${height} L${points.join(" L")} L${width},${height} Z`;
  }

  const max = $derived(Math.max(1, ...bins.flatMap((b) => b.slice(1, -1))));
  const pct = (v: number) => (v * 100).toFixed(v >= 0.1 ? 0 : 1);
</script>

<figure class="histogram">
  <svg viewBox="0 0 {width} {height}" preserveAspectRatio="none" role="img" aria-label="Raw histogram" style:height="{height}px">
    {#each bins as counts, i (i)}
      <path d={path(counts, max)} fill={colors[i]} fill-opacity="0.45" />
    {/each}
  </svg>
  {#if caption}
    <figcaption>
      <span>Shadows {shadows.map(pct).join(" / ")}%</span>
      <span>Highlights {highlights.map(pct).join(" / ")}%</span>
    </figcaption>
  {/if}
</figure>

<style>
  .histogram {
    margin: 0;
  }
  svg {
    display: block;
    width: 100%;
    height: 72px;
    background: var(--ground);
    border-radius: 6px;
    mix-blend-mode: normal;
  }
  figcaption {
    display: flex;
    justify-content: space-between;
    font-size: 11px;
    color: var(--muted);
    margin-top: 4px;
  }
</style>
