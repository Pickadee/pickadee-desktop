<script lang="ts">
  // A camera plugged in by USB in a mode Pickadee can't read (approved on the design
  // canvas 6 Dec 2026): in MTP or PTP mode it has no drive letter, so it never shows as a card. Its
  // box sits at the sidebar's foot, above the card's, in the unreadable card's orange: the name
  // Windows gives it ("ILCE-1M2"), that it can't be read, and what to do. A camera whose maker has
  // a Mass Storage mode (Sony, Fujifilm, Panasonic, OM System, Ricoh): switch to it, or use a card
  // reader; one whose maker hasn't (Canon, Nikon): a card reader. No button: there is nothing to
  // retry, and the box goes when the camera is unplugged or switched. The title has the whole
  // sentence. Folded, it is the camera icon in orange; the words stay for screen readers.
  import type { UsbCamera } from "../lib/api";
  import { card } from "../lib/card.svelte";

  let { folded }: { folded: boolean } = $props();

  /** What the box says about one camera. */
  function words(c: UsbCamera) {
    return c.massStorage
      ? {
          why: "Can't be read in this mode",
          todo: "Switch its USB mode to Mass Storage, or use a card reader",
          title: `${c.name} · Plugged in by USB in a mode Pickadee can't read (MTP or PTP). Switch the camera's USB mode to Mass Storage, or put its card in a card reader.`,
        }
      : {
          why: "Can't be read by USB",
          todo: "Put its card in a card reader",
          title: `${c.name} · Pickadee can't read this camera by USB. Put its card in a card reader.`,
        };
  }
</script>

{#each card.cameras as c (c.id)}
  {@const w = words(c)}
  <div class="device" class:fold={folded} title={w.title} role="status" data-camera-box>
    <span class="device-i">
      <svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
        ><path d="M3.5 9c0-1.1.9-2 2-2h2.3l1.5-2.2h5.4L16.2 7h2.3c1.1 0 2 .9 2 2v8.5c0 1.1-.9 2-2 2h-13c-1.1 0-2-.9-2-2z"></path><circle cx="12" cy="13" r="3.6"
        ></circle></svg
      >
    </span>
    <span class="device-t">
      <b>{c.name}</b>
      <span class="line why">{w.why}</span>
      <span class="line todo">{w.todo}</span>
    </span>
  </div>
{/each}

<style>
  /* The card box's shape (CardBox.svelte), in its unreadable orange. */
  .device {
    position: relative;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px;
    border-radius: 10px;
    background: color-mix(in srgb, var(--reject) 8%, var(--card));
    border: 1px solid color-mix(in srgb, var(--reject) 22%, transparent);
    color: var(--text);
  }
  .ico {
    width: 16px;
    height: 16px;
    flex: none;
    display: block;
  }
  .device-i {
    flex: none;
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: 9px;
    background: color-mix(in srgb, var(--reject) 14%, transparent);
    color: var(--reject);
  }
  .device-t {
    flex: 1 1 auto;
    min-width: 0;
    line-height: 1.3;
  }
  .device-t b {
    display: block;
    font-size: 12.5px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .line {
    display: block;
    font-size: 11.5px;
    overflow-wrap: anywhere;
  }
  .why {
    color: var(--reject);
  }
  .todo {
    margin-top: 2px;
    color: var(--muted);
  }

  /* Folded: the icon, in orange; the words stay for screen readers and the title. */
  .device.fold {
    justify-content: center;
    width: 100%;
    padding: 8px;
  }
  .fold .device-t {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
