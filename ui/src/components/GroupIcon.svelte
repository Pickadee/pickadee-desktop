<script lang="ts">
  // Line silhouettes for the life list's groups (plan life-list), drawn by hand on one 24-unit
  // grid: a perched bird, a walking mammal, a lizard and a frog seen from above, a dragonfly, and a
  // dot for keywords that match no taxon. They take the text colour.
  import type { DexGroup } from "../lib/api";

  let { group, size = 24, stroke = 1.5 }: { group: DexGroup; size?: number; stroke?: number } = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width={stroke}
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  {#if group === "birds"}
    <circle cx="15.6" cy="7.4" r="2.6" />
    <path d="M18.1 6.7 21 7.5 18 8.5" />
    <path d="M13.3 9.2C9 9.6 6 12.3 4.9 15.6L2.6 18l4.1-.9c1.7 1.3 4 1.8 6.2 1.4 3.6-.7 5.6-3.8 5-8.4" />
    <path d="M8.4 13.4c1.9-1 4.2-1 6 .2" />
    <path d="M10.6 18.6 10 21.2M13.6 18.1l.6 3.1" />
    <circle cx="16.3" cy="6.9" r=".5" fill="currentColor" stroke="none" />
  {:else if group === "mammals"}
    <path d="M5.6 11.4c1.6-1.2 4-1.7 7-1.6 1.6 0 2.9-.2 3.9-.9" />
    <path d="M16.5 8.9 16.9 5l1.7 2 1.5-1.8.4 3.5 1.9 2.1c.3.4.1 1-.4 1.1l-2.3.4c-.5 1.2-1.4 2.2-2.6 2.8" />
    <path d="M5.6 11.4c-1 .8-1.4 2.1-1.1 3.4.2 1 .8 1.8 1.6 2.3l-.5 3.4M8.9 17.4l.2 3.2M14.4 16.9l-.4 3.7M16.9 15.3l1 5.3" />
    <path d="M6.1 17.1c2.6.7 5.6.6 8.3-.2 1-.3 1.8-.9 2.5-1.6" />
    <path d="M5 12C3.4 11.7 2.4 10.4 2.6 8.6c.1-1 .7-1.6 1.4-1.8" />
    <circle cx="18.9" cy="9" r=".45" fill="currentColor" stroke="none" />
  {:else if group === "reptiles"}
    <path d="M12 2.4c1 0 1.7 1 1.6 2.3l-.3 2.6c.5 1.9.5 4 0 5.9-.6 2.3-.3 4.6 1 6.4 1 1.3 2.6 1.9 4.2 1.5" />
    <path d="M12 2.4c-1 0-1.7 1-1.6 2.3l.3 2.6c-.5 1.9-.5 4 0 5.9.4 1.6.8 3.1 1.6 4.4" />
    <path d="M13.3 8.3l2.8-1.8 1 1.2M10.7 8.3 7.9 6.5l-1 1.2M13.1 13.6l2.7 2 -.6 1.4M10.9 13.6l-2.7 2 .6 1.4" />
  {:else if group === "amphibians"}
    <path d="M7.6 9.3c-.9-.6-1.2-1.6-.9-2.6.4-1 1.4-1.6 2.4-1.4.9.2 1.5.8 1.7 1.6h2.4c.2-.8.8-1.4 1.7-1.6 1-.2 2 .4 2.4 1.4.3 1-.1 2-.9 2.6" />
    <path d="M7.6 9.3C6.4 10.6 6 12.4 6.4 14.3c.6 2.6 2.9 4.3 5.6 4.3s5-1.7 5.6-4.3c.4-1.9 0-3.7-1.2-5" />
    <path d="M7 15.6 4.6 17l-.4 2.3M17 15.6l2.4 1.4.4 2.3M7.2 11.6 4.3 11 3.4 9M16.8 11.6l2.9-.6.9-2" />
    <circle cx="9.3" cy="7.2" r=".5" fill="currentColor" stroke="none" />
    <circle cx="14.7" cy="7.2" r=".5" fill="currentColor" stroke="none" />
  {:else if group === "dragonflies"}
    <circle cx="12" cy="3.6" r="1.5" />
    <ellipse cx="12" cy="7.2" rx="1.25" ry="2" />
    <path d="M12 9.3v12.4" />
    <path d="M10.9 6.4C8.6 4.6 5.2 3.6 2.9 4.3c-.9.3-.9 1.3 0 1.7 2.2.9 5.2 1.3 8 .9" />
    <path d="M13.1 6.4c2.3-1.8 5.7-2.8 8-2.1.9.3.9 1.3 0 1.7-2.2.9-5.2 1.3-8 .9" />
    <path d="M10.9 8.2c-2.4.2-5.4 1.2-7.4 2.8-.7.6-.4 1.5.5 1.5 2.4 0 5.2-1.3 6.9-3" />
    <path d="M13.1 8.2c2.4.2 5.4 1.2 7.4 2.8.7.6.4 1.5-.5 1.5-2.4 0-5.2-1.3-6.9-3" />
  {:else}
    <circle cx="12" cy="12" r="6.5" stroke-dasharray="2 2.4" />
    <circle cx="12" cy="12" r="2.4" fill="currentColor" stroke="none" />
  {/if}
</svg>
