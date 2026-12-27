<script lang="ts">
  // Developer viewer: pick an event, step through its photos, and check the raw viewer.
  // Keys: ← → photo, Z fit / 100% at eye, O clipping overlay, C pin for compare, E mark the eye.
  // URL: `?view=viewer&event=<id>&photo=<index>&zoom&overlay&compare=<index>` opens in that state;
  // `&auto=<n>` steps through n photos. Timings go to %TEMP%\pickadee-viewer.log.

  import { onMount } from "svelte";
  import * as api from "../lib/api";
  import { shutter } from "../lib/format";
  import type { SensorFrame } from "../lib/viewer/pipeline";
  import { log, thumbUrl } from "../lib/viewer/source";
  import RawView from "../components/RawView.svelte";
  import Histogram from "../components/Histogram.svelte";

  const params = new URLSearchParams(location.search);
  const auto = Number(params.get("auto") ?? 0);

  let events: api.EventSummary[] = $state([]);
  let eventId = $state(Number(params.get("event") ?? 0));
  let list: api.PhotoSummary[] = $state([]);
  let index = $state(0);
  let zoomed = $state(params.has("zoom"));
  let overlay = $state(params.has("overlay"));
  let marking = $state(false);
  let pinned: api.PhotoSummary | null = $state(null);
  let frame: Omit<SensorFrame, "data"> | null = $state(null);
  let lines: string[] = $state([]);
  let waiters: ((t: Record<string, number | string>) => void)[] = [];

  const current = $derived(list[index] ?? null);

  async function openEvent(id: number) {
    eventId = id;
    list = await api.photos(id);
    index = 0;
  }

  $effect(() => {
    if (!list.length) return;
    const ahead = list.slice(index + 1, index + 4).map((p) => p.id);
    const behind = list.slice(Math.max(0, index - 1), index).map((p) => p.id);
    const previews = list.slice(index + 1, index + 11).map((p) => p.id);
    // The compare pin is on screen too: its read must not be stopped as unwanted.
    const pin = pinned && pinned.id !== current?.id ? [pinned.id] : [];
    api.prefetch([...pin, ...ahead, ...behind], previews, current?.id);
  });

  function timings(t: Record<string, number | string>) {
    const line = Object.entries(t).map(([k, v]) => `${k}=${v}`).join(" ");
    lines = [line, ...lines].slice(0, 30);
    log(line);
    waiters.shift()?.(t);
  }

  async function mark(x: number, y: number) {
    if (!current) return;
    await api.markEye(current.id, x, y);
    list[index] = { ...current, eye: [x, y] };
    marking = false;
  }

  function key(e: KeyboardEvent) {
    if (e.key === "ArrowRight") index = Math.min(index + 1, list.length - 1);
    else if (e.key === "ArrowLeft") index = Math.max(index - 1, 0);
    else if (e.key === "z" || e.key === "Z") zoomed = !zoomed;
    else if (e.key === "o" || e.key === "O") overlay = !overlay;
    else if (e.key === "e" || e.key === "E") marking = !marking;
    else if (e.key === "c" || e.key === "C") pinned = pinned ? null : current;
    else return;
    e.preventDefault();
  }

  onMount(async () => {
    events = await api.events();
    if (!eventId && events.length) eventId = events.reduce((a, b) => (b.photos > a.photos ? b : a)).id;
    if (eventId) await openEvent(eventId);
    await log(`=== viewer open ${location.search} event=${eventId}`);
    const portrait = list.flatMap((p, i) => (p.orientation === 6 || p.orientation === 8 ? [i] : []));
    await log(`photos=${list.length} portrait=${portrait.join(",")}`);
    index = Math.min(Number(params.get("photo") ?? 0), Math.max(list.length - 1, 0));
    const pin = params.get("compare");
    if (pin !== null) pinned = list[Number(pin)] ?? null;
    if (auto > 0) {
      await log(`=== viewer run ${new Date().toISOString()} event=${eventId}`);
      for (let i = 0; i < Math.min(auto, list.length); i++) {
        const done = new Promise((resolve) => waiters.push(resolve));
        index = i;
        await done;
        await new Promise((r) => setTimeout(r, 400)); // like a person looking, so read-ahead can work
      }
      zoomed = true;
      await new Promise((r) => setTimeout(r, 500));
      await log("done");
    }
  });
</script>

<svelte:window onkeydown={key} />

<main class="dev">
  <header>
    <h1>Viewer</h1>
    <select bind:value={eventId} onchange={() => openEvent(eventId)} aria-label="Event">
      {#each events as e (e.id)}
        <option value={e.id}>{e.firstDay} {e.name || "(no name)"} · {e.photos}</option>
      {/each}
    </select>
    <span class="keys">← → photo · Z 100% at eye · O clipping · C compare · E mark eye</span>
  </header>
  <section class="stage" class:compare={pinned}>
    {#if pinned}
      <RawView photo={pinned} {zoomed} {overlay} />
    {/if}
    <RawView photo={current} {zoomed} {overlay} {marking} onmark={mark} onframe={(f) => (frame = f)} ontimings={timings} />
  </section>
  <aside>
    {#if current}
      <p class="name">{current.name}</p>
      <p class="exif">ISO {current.iso ?? "?"} · {shutter(current.exposure) ?? "? s"} · f/{current.fNumber ?? "?"} · {current.focalMm ?? "?"} mm</p>
    {/if}
    {#if frame && frame.id === current?.id}
      <Histogram bins={frame.histogram.bins} highlights={frame.histogram.highlights} shadows={frame.histogram.shadows} />
    {/if}
    <pre>{lines.join("\n")}</pre>
  </aside>
  <nav class="strip">
    {#each list as p, i (p.id)}
      <button class:on={i === index} onclick={() => (index = i)} aria-label={p.name}>
        <img src={thumbUrl(p.id)} alt="" loading="lazy" />
      </button>
    {/each}
  </nav>
</main>

<style>
  .dev {
    display: grid;
    grid-template-columns: 1fr 320px;
    grid-template-rows: auto 1fr 96px;
    height: 100vh;
    gap: 8px;
    padding: 8px;
    box-sizing: border-box;
  }
  header {
    grid-column: 1 / -1;
    display: flex;
    gap: 12px;
    align-items: center;
  }
  h1 {
    margin: 0;
    font-size: 16px;
  }
  select {
    background: var(--panel);
    color: var(--text);
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 4px 8px;
  }
  .keys {
    color: var(--muted);
    font-size: 12px;
  }
  .stage {
    display: grid;
    min-height: 0;
    border-radius: 8px;
    overflow: hidden;
  }
  .stage.compare {
    grid-template-columns: 1fr 1fr;
    gap: 4px;
  }
  aside {
    min-height: 0;
    overflow: auto;
    font-size: 12px;
  }
  .name {
    font-family: ui-monospace, monospace;
    margin: 0 0 4px;
  }
  .exif {
    color: var(--muted);
    margin: 0 0 8px;
  }
  pre {
    white-space: pre-wrap;
    font-size: 11px;
    color: var(--muted);
  }
  .strip {
    grid-column: 1 / -1;
    display: flex;
    gap: 4px;
    overflow-x: auto;
  }
  .strip button {
    flex: none;
    padding: 0;
    border: 2px solid transparent;
    border-radius: 4px;
    background: none;
    cursor: pointer;
  }
  .strip button.on {
    border-color: var(--accent);
  }
  .strip img {
    display: block;
    height: 84px;
  }
</style>
