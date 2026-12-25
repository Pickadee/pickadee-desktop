<script lang="ts">
  // An event's cover: the camera's JPEG of one photo, turned upright by the photo's EXIF orientation
  // (the preview is served as stored), cropped to fill a box of the given aspect ratio. One that
  // can't be read shows the plain box, and asks again when the NAS comes back (covers.svelte.ts).
  // The 320 px thumbnail is already upright and mostly kept on this computer. Search shows up to a hundred
  // covers at once: `thumb="only"` in its small boxes, `thumb="first"` in the results' large
  // tiles, where the preview comes over it.
  import { previewUrl, thumbUrl } from "../lib/api";
  import { covers } from "../lib/covers.svelte";

  let {
    id,
    orientation = 1,
    alt,
    ratio,
    lazy = false,
    thumb,
  }: { id: number | null; orientation?: number; alt: string; ratio: string; lazy?: boolean; thumb?: "only" | "first" } = $props();

  // Cameras write 1, 3, 6 and 8 (see viewer/geometry.ts); others are shown as stored.
  const turn = $derived(({ 3: 180, 6: 90, 8: -90 } as Record<number, number>)[orientation] ?? 0);
  /** The photo whose JPEG couldn't be read, and when (`covers.retry` then): the plain box shows, not
   * a broken image and its alt, until the NAS comes back. */
  let failed = $state<{ id: number; retry: number } | null>(null);
  covers.start();
</script>

<div class="cover" style:aspect-ratio={ratio}>
  {#if id !== null && thumb}
    {#key `${id} ${covers.retry}`}
      <img src={thumbUrl(id)} alt={thumb === "only" ? alt : ""} loading={lazy ? "lazy" : undefined} onerror={(e) => ((e.currentTarget as HTMLElement).style.visibility = "hidden")} />
    {/key}
  {/if}
  {#if id !== null && thumb !== "only" && !(failed?.id === id && failed.retry === covers.retry)}
    <img
      src={previewUrl(id)}
      {alt}
      loading={lazy ? "lazy" : undefined}
      class:quarter={turn === 90 || turn === -90}
      style:--turn="{turn}deg"
      onerror={() => (failed = { id, retry: covers.retry })}
    />
  {/if}
</div>

<style>
  .cover {
    position: relative;
    width: 100%;
    overflow: hidden;
    container-type: size;
    background: #070605;
  }
  .cover img {
    position: absolute;
    top: 50%;
    left: 50%;
    width: 100%;
    height: 100%;
    aspect-ratio: auto;
    object-fit: cover;
    image-orientation: none;
    transform: translate(-50%, -50%) rotate(var(--turn, 0deg));
  }
  /* A quarter turn swaps the sides: lay the image out in the box's height by width, then turn it. */
  .cover img.quarter {
    width: 100cqh;
    height: 100cqw;
  }
</style>
