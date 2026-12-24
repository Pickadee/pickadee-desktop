<script lang="ts">
  // The Events page's title row (plan shell-a, the mockup's `.k-lib-head`): "Events", then a line
  // of how many events and photos, and when the NAS was read ("NAS read 4 min ago", aging with
  // `now`) or what the NAS reading is doing (in orange when it isn't reachable); on the right the
  // search over names and countries, Look again (plan nas-events) and Add folder (a folder of the
  // library as an event, FolderDialog).
  // The line's parts wrap whole, each with its " · " in front; a part that starts a line has it
  // clipped away, so no line starts or ends on a separator. Screen readers skip the separators; the
  // NAS's state is read out by Home's status line, not here.
  import type { EventCard, NasStatus } from "../lib/api";
  import { lastRead, nasLine } from "../lib/events";
  import { ago, plural, size } from "../lib/format";
  import { librarySize } from "../lib/space";
  import { space } from "../lib/space.svelte";

  let {
    events,
    nas,
    now,
    query = $bindable(""),
    field = $bindable(null),
    onlookagain,
    onaddfolder,
  }: {
    events: EventCard[];
    nas: NasStatus | null;
    /** The time now (ms), a minute at most behind. */
    now: number;
    query?: string;
    /** The search field, for Home to focus. */
    field?: HTMLInputElement | null;
    onlookagain: () => void;
    /** "Add folder": a folder of the library as an event. */
    onaddfolder: () => void;
  } = $props();

  const photos = $derived(events.reduce((n, e) => n + e.photos, 0));
  /** What every event takes on disk. */
  const bytes = $derived(space.sizes ? librarySize(space.sizes) : 0);
  /** When the NAS was last read: the newest time an event's photos were read. */
  const read = $derived(lastRead(events));
  /** "Reading your NAS events: 14 of 40 · Camargue, …", looking, or not reachable; null when idle. */
  const nasText = $derived(nasLine(nas));
</script>

<header class="head">
  <div class="title">
    <h1 class="h1">Events</h1>
    <p class="sub">
      <span class="parts">
        <span class="part">{plural(events.length, "event")}</span>
        <span class="part">{plural(photos, "photo")}</span>
        {#if bytes > 0}<span class="part">{size(bytes)}</span>{/if}
        {#if nasText}
          <span class="nas" class:warn={nasText.warn}>
            {#each nasText.text.split(" · ") as piece, i (i)}
              <span class="part nas-part">{#if i === 0 && !nasText.warn}<span class="pulse"></span>{/if}{piece}</span>
            {/each}
          </span>
        {:else if read}
          <span class="part">library read {ago(read, now)}</span>
        {/if}
      </span>
    </p>
  </div>
  <div class="tools">
    <label class="search">
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true"
        ><circle cx="11" cy="11" r="6.5" stroke="currentColor" stroke-width="2"></circle><path d="M16 16l4.5 4.5" stroke="currentColor" stroke-width="2" stroke-linecap="round"
        ></path></svg
      >
      <input bind:this={field} bind:value={query} type="search" placeholder="Search names and countries" aria-label="Search events" />
    </label>
    <button class="btn btn-ghost look" type="button" disabled={nas?.looking} onclick={onlookagain}>
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true"
        ><path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3" stroke="currentColor" stroke-width="2" stroke-linecap="round"></path><path
          d="M19.5 4.5v4h-4"
          stroke="currentColor"
          stroke-width="2"
          stroke-linecap="round"
          stroke-linejoin="round"
        ></path></svg
      >{nas?.looking ? "Looking…" : "Look again"}
    </button>
    <button class="btn btn-ghost look" type="button" title="Make a folder of the library an event" onclick={onaddfolder}>
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true"
        ><path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.2h7a2 2 0 0 1 2 2v7.8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" stroke="currentColor" stroke-width="2" stroke-linejoin="round"
        ></path><path d="M12 11v5M9.5 13.5h5" stroke="currentColor" stroke-width="2" stroke-linecap="round"></path></svg
      >Add folder
    </button>
  </div>
</header>

<style>
  .head {
    display: flex;
    align-items: flex-end;
    flex-wrap: wrap;
    gap: 14px 20px;
  }
  .title {
    flex: 1 1 240px;
    min-width: 0;
  }
  .h1 {
    margin: 0;
    font: 600 28px/1.05 var(--display);
    letter-spacing: -0.02em;
  }
  .sub {
    margin: 6px 0 0;
    font-size: 13px;
    color: var(--faint);
    overflow: hidden;
  }
  /* The parts sit 12 px left of the line, so the separator of a part that starts a line falls
     outside it and is clipped; between parts it shows. */
  .parts {
    display: flex;
    flex-wrap: wrap;
    margin-left: -12px;
  }
  .part {
    position: relative;
    padding-left: 12px;
    white-space: nowrap;
  }
  .part::before {
    content: "·" / "";
    position: absolute;
    left: 4px;
    color: var(--faint);
  }
  /* What the NAS reading does, its pieces as parts; the box itself draws nothing. */
  .nas {
    display: contents;
    color: var(--muted);
  }
  .nas.warn {
    color: var(--reject);
  }
  /* A piece longer than the line wraps within itself. */
  .nas-part {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    white-space: normal;
  }
  /* Clear of the line's left edge, so its glow isn't clipped. */
  .nas-part .pulse {
    flex: none;
    margin-left: 3px;
  }
  .tools {
    display: flex;
    align-items: center;
    gap: 10px;
    flex: 0 1 540px;
    min-width: 0;
    margin-left: auto;
  }
  /* The life list's search field. */
  .search {
    flex: 1 1 220px;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 36px;
    padding: 0 10px;
    border-radius: 10px;
    border: 1px solid var(--line-3);
    background: var(--ground);
    color: var(--faint);
  }
  .search:focus-within {
    border-color: var(--accent);
  }
  .search input {
    flex: 1 1 auto;
    min-width: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 13px;
  }
  .search input::placeholder {
    color: var(--faint);
  }
  .look {
    min-height: 36px;
    padding: 0 14px;
    font-size: 13px;
  }
  .look:disabled {
    opacity: 0.6;
    cursor: default;
  }
</style>
