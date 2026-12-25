<script lang="ts">
  // The photo beside the first run's steps. It gains what each part of the models finds once that part
  // is in: the animal and its eye, its name, then a search.
  let { animal, species, search }: { animal: boolean; species: boolean; search: boolean } = $props();

  let w = $state(560);
  let h = $state(856);
  // The marks are placed on the photo drawn 2000 px wide, around the bird. A taller panel draws it
  // larger, so it still covers it; a narrower one smaller, so the animal's box stays inside.
  const scale = $derived(Math.max(h / 1010, Math.min(1, w / 470)));
</script>

<figure class="ob-img" bind:clientWidth={w} bind:clientHeight={h}>
  <div class="at" style:transform="scale({scale})">
    <img src="/firstrun/cormorant.jpg" alt="A great cormorant swimming, its beak open" />
    {#if animal}
      <span class="mark box" aria-hidden="true"></span>
      <span class="mark eye" aria-hidden="true"></span>
    {/if}
    {#if species}<span class="mark name">Great cormorant</span>{/if}
  </div>
  {#if search}
    <figcaption class="words">
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"
        ><circle cx="11" cy="11" r="6.5"></circle><path d="m16 16 4.5 4.5"></path></svg
      >bird calling on the water
    </figcaption>
  {/if}
</figure>

<style>
  .ob-img {
    position: relative;
    margin: 0;
    overflow: hidden;
    background: var(--card);
    border-right: 1px solid var(--line);
  }
  /* The photo's point 1109, 784 sits here: the bird's middle. */
  .at {
    position: absolute;
    left: 50%;
    top: 46%;
    width: 0;
    height: 0;
  }
  .at img {
    position: absolute;
    left: -1109px;
    top: -784px;
    width: 2000px;
    height: 1334px;
    max-width: none;
    display: block;
  }
  .mark {
    position: absolute;
    box-sizing: border-box;
    animation: arrive 0.5s ease-out;
  }
  .box {
    left: -197px;
    top: -162px;
    width: 392px;
    height: 324px;
    border: 2px solid var(--text);
    border-radius: 6px;
  }
  .eye {
    left: -112px;
    top: -127px;
    width: 36px;
    height: 36px;
    border: 2px solid var(--accent);
    border-radius: 50%;
  }
  .name {
    left: -197px;
    top: 172px;
    padding: 6px 10px;
    border-radius: 7px;
    background: color-mix(in srgb, var(--ground) 86%, transparent);
    font: 600 13px/1.2 var(--font);
    white-space: nowrap;
  }
  .words {
    position: absolute;
    left: 32px;
    right: 32px;
    bottom: 32px;
    display: flex;
    align-items: center;
    gap: 10px;
    box-sizing: border-box;
    height: 42px;
    padding: 0 14px;
    border-radius: 10px;
    border: 1px solid var(--line-3);
    background: color-mix(in srgb, var(--ground) 92%, transparent);
    font-size: 14px;
    animation: arrive 0.5s ease-out;
  }
  .words svg {
    flex: none;
    color: var(--muted);
  }
  @keyframes arrive {
    from {
      opacity: 0;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .mark,
    .words {
      animation: none;
    }
  }
</style>
