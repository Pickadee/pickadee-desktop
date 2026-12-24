<script lang="ts">
  // The event's threatened sightings, beside its name: photo, species, date and place, to
  // report by hand. Nothing is sent anywhere.
  import * as api from "../lib/api";
  import { shotAt } from "../lib/format";
  import { coordinates, type Sighting } from "../lib/threatened";
  import Cover from "./Cover.svelte";
  import ThreatMark from "./ThreatMark.svelte";

  interface Props {
    sightings: Sighting[];
    /** The event's name, the place of a photo without GPS. */
    event: string;
    onopen: (photo: number) => void;
  }
  let { sightings, event, onopen }: Props = $props();

  let open = $state(false);
  let root: HTMLElement | undefined = $state();
  let places = $state<Record<number, [number, number]>>({});

  async function toggle() {
    open = !open;
    if (open) places = await api.photoPlaces(sightings.map((s) => s.photo)).catch(() => ({}));
  }
  const title = $derived(`${sightings.length} threatened ${sightings.length === 1 ? "sighting" : "sightings"}`);
</script>

<svelte:window onpointerdown={(e) => open && root && !root.contains(e.target as Node) && (open = false)} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="tl"
  bind:this={root}
  onkeydown={(e) => {
    if (open && e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      open = false;
    }
  }}
>
  <button class="tl-b" type="button" aria-haspopup="dialog" aria-expanded={open} aria-label={title} {title} onclick={toggle}
    ><ThreatMark status={sightings[0].status} /><span class="tl-n">{sightings.length}</span></button
  >
  {#if open}
    <div class="tl-pop" role="dialog" aria-label={title}>
      {#each sightings as s (`${s.photo}`)}
        <button
          class="tl-row"
          type="button"
          onclick={() => {
            open = false;
            onopen(s.photo);
          }}
        >
          <span class="tl-thumb"><Cover id={s.photo} orientation={s.orientation} alt="" ratio="1" /></span>
          <span class="tl-t">
            <span class="tl-sp"><span class="tl-name">{s.species}</span><ThreatMark status={s.status} /></span>
            {#if s.captured}<span class="tl-d">{shotAt(s.captured)}</span>{/if}
            <span class="tl-d">{places[s.photo] ? coordinates(places[s.photo]) : event}</span>
          </span>
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .tl {
    position: relative;
    flex: none;
  }
  button {
    cursor: pointer;
    border: 0;
    background: none;
    color: var(--text);
  }
  .tl-b {
    display: flex;
    align-items: center;
    gap: 5px;
    height: 32px;
    padding: 0 6px;
    border-radius: 8px;
  }
  .tl-b:hover,
  .tl-b[aria-expanded="true"] {
    background: var(--hover);
  }
  .tl-n {
    font: 12px var(--mono);
    color: var(--muted);
  }
  .tl-pop {
    position: absolute;
    top: calc(100% + 8px);
    left: 0;
    z-index: 60;
    box-sizing: border-box;
    width: 300px;
    max-height: min(420px, calc(100vh - 100px));
    overflow-y: auto;
    padding: 6px;
    border: 1px solid var(--line-3);
    border-radius: 12px;
    background: var(--card);
    box-shadow: 0 16px 40px rgba(0, 0, 0, 0.55);
  }
  .tl-row {
    display: flex;
    gap: 10px;
    width: 100%;
    padding: 6px;
    border-radius: 8px;
    text-align: left;
  }
  .tl-row:hover {
    background: var(--raise);
  }
  .tl-thumb {
    flex: none;
    width: 52px;
    height: 52px;
    border-radius: 6px;
    overflow: hidden;
    background: var(--raise);
  }
  .tl-t {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    line-height: 1.35;
  }
  .tl-sp {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }
  .tl-name,
  .tl-d {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tl-d {
    font-size: 11.5px;
    color: var(--muted);
  }
</style>
