<script lang="ts">
  // The cards in the readers, at the sidebar's foot (plan shell-a, the mockup's `.k-device`): a box
  // for each, by drive. A box says:
  // - being read: "Reading the card…";
  // - new photos: "1,184 new photos", with Import (All events, with the import drawer open); the
  //   card's new videos on a line under them, "26 new videos", only when it has some;
  // - an import copying from it: the time left and the photos left, over the bar of its
  //   time; once the photos are in, the videos left;
  // - the card cleared after the import: the time left and how many files are to clear;
  // - waiting for the card before it: the photos it brings and the hour it starts;
  // - an import that finished while its drawer was hidden: "Imported 1,184 photos" (and "and 26
  //   videos" under it when it brought some), until the result is seen (a click shows it);
  // - nothing new: muted, "Nothing new: every photo is already in the library" ("every photo and
  //   video" on a card with videos);
  // - unreadable: orange, "Pickadee can't read this card", the error in the title, and Try again (a click
  //   anywhere on the box reads it again).
  // Pointing at a card that imports or waits, or reaching it with the keyboard, shows more beside it
  // (CardPeek); a click opens the drawer, which has everything. The others' title has the whole
  // sentence. Screen readers hear the state as it changes, not the running count. Folded, the box is
  // its icon in the state's colour, a ring round it for how far the import is, and a click on it
  // does what the box's button does.
  import { card, type Slot } from "../lib/card.svelte";
  import { count, listDays, media, plural } from "../lib/format";
  import { countOf, drive } from "../lib/importing";
  import { shell } from "../lib/shell.svelte";
  import { tabs } from "../lib/tabs.svelte";
  import CardPeek from "./CardPeek.svelte";

  let { folded }: { folded: boolean } = $props();

  /** `live2` is a second line under `live` (the card's videos); `heard2` is how a screen reader hears
   * it after `live`, when that differs. `when` is the time left, or when it starts, and `shown` what
   * the box shows in place of `live`, which is then only heard. */
  type Box = { kind: string; name: string; live: string; live2?: string; heard2?: string; title?: string; when?: string; shown?: string };

  function boxOf(s: Slot): Box {
    const name = `Card in ${drive(s.path)}`;
    const phase = card.phase(s);
    if (phase === "copying" || phase === "clearing")
      return {
        kind: "importing",
        name,
        live: phase === "clearing" ? "Clearing the card…" : "Importing…",
        shown: countOf(s).left,
        when: s.time?.left ? `${s.time.left} left` : undefined,
      };
    if (phase === "waiting")
      return {
        kind: "waiting",
        name,
        live: "Waits for the card before it",
        shown: s.scan ? media(s.scan.newPhotos, s.scan.newVideos, { sep: " · " }) : "",
        when: s.time?.start ? `Starts ${s.time.start}` : "Next",
      };
    if (s.done) {
      const photos = s.done.imported;
      const videos = s.done.videosImported ?? 0;
      return {
        kind: "imported",
        name,
        live: photos > 0 || videos === 0 ? `Imported ${plural(photos, "photo")}` : `Imported ${plural(videos, "video")}`,
        live2: photos > 0 && videos > 0 ? `and ${plural(videos, "video")}` : undefined,
        title: `${name} · Imported ${media(photos, videos)} · See the result`,
      };
    }
    if (s.error !== null)
      return { kind: "error", name, live: "Pickadee can't read this card", title: `${name} · Pickadee could not read this card: ${s.error}` };
    const scan = s.scan;
    if (!scan) return { kind: "reading", name, live: "Reading the card…", title: `${name} · Reading the card…` };
    const head = [name, scan.camera].filter(Boolean).join(" · ");
    if (scan.newPhotos === 0 && scan.newVideos === 0)
      return scan.videos > 0
        ? {
            kind: "none",
            name,
            live: "Nothing new: every photo and video is already in the library",
            title: `${head} · Every photo and video on this card is already in the library.`,
          }
        : { kind: "none", name, live: "Nothing new: every photo is already in the library", title: `${head} · Every photo on this card is already in the library.` };
    const days = scan.days.filter((d) => d.newPhotos > 0 || d.newVideos > 0).map((d) => d.day);
    const both = scan.newPhotos > 0 && scan.newVideos > 0;
    return {
      kind: "new",
      name,
      live: scan.newPhotos > 0 ? plural(scan.newPhotos, "new photo") : plural(scan.newVideos, "new video"),
      live2: both ? plural(scan.newVideos, "new video") : undefined,
      heard2: both ? `and ${plural(scan.newVideos, "new video")}` : undefined,
      title: `${head} · ${media(scan.newPhotos, scan.newVideos, { adj: "new" })} from ${plural(days.length, "shoot day")}, ${listDays(days)}. The card is only read, never written.`,
    };
  }

  /** Shows All events with the import drawer open for the card. */
  function importCard(s: Slot) {
    if (!s.scan) return;
    shell.importCard = s.path;
    tabs.home();
  }

  /** Shows All events with the import's drawer: its progress, or its result. */
  function showImport(s: Slot) {
    peek = null;
    card.show(s.path);
    tabs.home();
  }

  /** The card whose import shows beside its box, and where. */
  let peek = $state<{ path: string; x: number; bottom: number } | null>(null);
  let soon: ReturnType<typeof setTimeout> | null = null;

  /** Not at once: the pointer often only crosses a box on its way. */
  function point(s: Slot, box: HTMLElement, wait: number) {
    away();
    const at = () => {
      const r = box.getBoundingClientRect();
      const side = box.closest("aside")?.getBoundingClientRect();
      peek = { path: s.path, x: (side?.right ?? r.right) + 8, bottom: window.innerHeight - r.bottom };
    };
    if (wait === 0) at();
    else soon = setTimeout(at, wait);
  }

  /** Reached with the keyboard; not when the focus comes back to the box as the drawer hides. */
  const tabbedTo = (e: FocusEvent) => e.relatedTarget !== null && (e.target as HTMLElement).matches(":focus-visible");

  function away() {
    if (soon !== null) clearTimeout(soon);
    soon = null;
    peek = null;
  }

  /** A card that imports or waits has more to show beside its box. */
  const tells = (b: Box) => b.kind === "importing" || b.kind === "waiting";
  $effect(() => away);
</script>

{#each card.slots as s (s.path)}
  {@const box = boxOf(s)}
  {@const more = tells(box)}
  <!-- The listeners only show more beside the box; its button does the rest, by keyboard too. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="device"
    class:muted={box.kind === "none"}
    class:err={box.kind === "error"}
    class:fold={folded}
    class:busy={box.kind === "importing"}
    title={box.title}
    role="group"
    aria-label={box.name}
    data-card-box={s.path}
    onpointerenter={(e) => more && point(s, e.currentTarget, 150)}
    onpointerleave={away}
    onfocusin={(e) => more && tabbedTo(e) && point(s, e.currentTarget, 0)}
    onfocusout={away}
    onkeydown={(e) => {
      if (e.key === "Escape" && peek) {
        e.stopPropagation();
        away();
      }
    }}
  >
    <span class="device-i" style:--done="{s.time?.pct ?? 0}%">
      <svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
        ><path d="M7 3.5h7.5L19 8v11.4c0 .6-.5 1.1-1.1 1.1H6.1c-.6 0-1.1-.5-1.1-1.1V5.6c0-1.1.9-2.1 2-2.1z"></path><path d="M9 7v3M12 7v3M15 7.5V10"></path></svg
      >
    </span>
    <span class="device-t">
      <span class="name-row"><b>{box.name}</b>{#if box.when}<span class="when" aria-hidden="true">{box.when}</span>{/if}</span>
      <!-- Only the state is live; the running count isn't read out on every file. -->
      <span class="line"
        ><span class:sr={box.shown !== undefined} aria-live="polite"
          >{box.live}{#if box.live2}<span class="sr">{` ${box.heard2 ?? box.live2}`}</span>{/if}</span
        >{#if box.shown !== undefined}<span class="count" aria-hidden="true">{box.shown}</span>{/if}</span
      >
      <!-- The second line is heard with the first, in the live region. -->
      {#if box.live2}<span class="line" aria-hidden="true">{box.live2}</span>{/if}
    </span>
    {#if box.kind === "new"}
      <button class="device-btn" type="button" aria-label="Import the card in {drive(s.path)}" onclick={() => importCard(s)}>Import</button>
    {:else if box.kind === "error"}
      <button class="device-btn retry stretch" type="button" onclick={() => s.read()}>Try again</button>
    {:else if more || box.kind === "imported"}
      <button
        class="device-btn cover"
        type="button"
        aria-describedby={peek?.path === s.path ? "card-peek" : undefined}
        onclick={() => showImport(s)}>{more ? "Show the import" : "See the result"}</button
      >
    {/if}
    {#if box.kind === "importing"}
      <!-- The import's time, as in the drawer; the words for it are in the button's description. -->
      <span class="time-bar" aria-hidden="true"
        ><span class="gone" style:width="{s.time?.pct ?? 0}%"></span></span
      >
    {/if}
    {#if more && peek?.path === s.path}<CardPeek slot={s} id="card-peek" x={peek.x} bottom={peek.bottom} />{/if}
  </div>
{/each}

<style>
  .device {
    position: relative;
    box-sizing: border-box;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 10px;
    padding: 10px;
    border-radius: 10px;
    background: color-mix(in srgb, var(--info) 8%, var(--card));
    border: 1px solid color-mix(in srgb, var(--info) 22%, transparent);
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
    background: color-mix(in srgb, var(--info) 14%, transparent);
    color: var(--info);
  }
  .device-t {
    flex: 1 1 0;
    min-width: 0;
    line-height: 1.3;
  }
  .name-row {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
    font-size: 12.5px;
  }
  .device-t b {
    min-width: 0;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* The line wraps: "Nothing new: every photo is already in the library" takes two. */
  .line {
    display: block;
    font-size: 11.5px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .count {
    font-variant-numeric: tabular-nums;
  }
  /* The time left beside the name; the hour a waiting card starts, quieter. */
  .when {
    flex: none;
    white-space: nowrap;
    color: var(--muted);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .busy .when {
    color: var(--text);
  }
  .time-bar {
    position: relative;
    flex: 1 0 100%;
    height: 4px;
    border-radius: 999px;
    background: var(--line-3);
    overflow: hidden;
  }
  .gone {
    position: absolute;
    inset: 0 auto 0 0;
    border-radius: 999px;
    background: var(--accent);
  }
  .device-btn {
    flex: none;
    height: 28px;
    padding: 0 10px;
    border: 0;
    border-radius: 7px;
    background: var(--info);
    color: #0e0c0b;
    font-weight: 600;
    font-size: 12px;
    white-space: nowrap;
    cursor: pointer;
  }
  .device-btn:hover {
    background: color-mix(in srgb, var(--info) 85%, #fff);
  }
  .device-btn:focus-visible {
    outline-offset: -2px;
  }
  /* A visible button whose click is the whole box's (Try again). */
  .stretch::after {
    content: "";
    position: absolute;
    inset: -1px;
    border-radius: 10px;
  }
  .stretch:focus-visible {
    outline: none;
  }
  .stretch:focus-visible::after {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  /* A button that is the whole box, with no look of its own (Show the import, See the result; and
     every button when folded). Out of the flow, so it takes no gap: the icon stays centred. */
  .device-btn.cover,
  .fold .device-btn {
    position: absolute;
    inset: -1px;
    width: auto;
    height: auto;
    padding: 0;
    border-radius: 10px;
    font-size: 0;
    color: transparent;
    background: transparent;
    box-shadow: none;
  }
  .fold .stretch::after {
    content: none;
  }
  .fold .stretch:focus-visible {
    outline: 2px solid var(--accent);
  }
  .device:has(.stretch, .cover):hover,
  .device:has(.cover:focus-visible),
  .device.fold:has(.device-btn):hover {
    border-color: color-mix(in srgb, var(--info) 45%, transparent);
  }
  .device.err:has(.stretch):hover {
    border-color: color-mix(in srgb, var(--reject) 45%, transparent);
  }

  /* Nothing new on the card: the box steps back. */
  .device.muted {
    background: var(--card);
    border-color: var(--line-2);
  }
  .muted .device-i {
    background: var(--raise);
    color: var(--faint);
  }
  /* A card Pickadee can't read, in the reject orange. */
  .device.err {
    background: color-mix(in srgb, var(--reject) 8%, var(--card));
    border-color: color-mix(in srgb, var(--reject) 22%, transparent);
  }
  .err .device-i {
    background: color-mix(in srgb, var(--reject) 14%, transparent);
    color: var(--reject);
  }
  .err .line {
    color: var(--reject);
  }
  .retry {
    background: transparent;
    color: var(--reject);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--reject) 45%, transparent);
  }
  .retry:hover {
    background: color-mix(in srgb, var(--reject) 12%, transparent);
  }

  /* Folded: the icon, in the state's colour; the words stay for screen readers and the title. */
  .device.fold {
    justify-content: center;
    width: 100%;
    padding: 8px;
  }
  /* The ring round the icon is the bar. */
  .fold .time-bar {
    display: none;
  }
  .fold.busy .device-i {
    border-radius: 50%;
    background: color-mix(in srgb, var(--info) 14%, var(--card));
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--info) 8%, var(--card));
    position: relative;
  }
  .fold.busy .device-i::before {
    content: "";
    position: absolute;
    inset: -4px;
    border-radius: 50%;
    background: conic-gradient(var(--accent) var(--done), var(--line-3) 0);
    mask: radial-gradient(closest-side, transparent calc(100% - 2.5px), #000 calc(100% - 2px));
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
