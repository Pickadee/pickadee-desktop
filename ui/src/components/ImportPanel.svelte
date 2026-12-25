<script lang="ts">
  // Importing a card (spec §6.3, §6.4): a drawer over Home. Choose: days that already have an
  // event go back to it; new days become events, joined with their neighbours by the Join links,
  // named, or joined to an existing event. Copying: the time left over a bar, the
  // time elapsed and the hour the card is done under it, the clear included; then two sections of one shape, the
  // photos copied (with the size, the speed and the file) and the photos analysed. "Keep culling",
  // Esc or a click beside the drawer hides it and the import goes on (the card's box in the sidebar
  // shows it and brings the drawer back). Clearing: after a whole import, the card's photos are
  // checked and removed: Cleared takes Copied's place. Waiting: another card imports, and
  // this one starts after it, at about the hour shown; "Don't import" takes it out. Done: how many
  // photos came in, how many were cleared from the card and those kept on it (or, with the clear
  // off, whether the card can be removed). With two cards or more, a button for each is at the top.
  // The card and what was typed for it are its slot (card.svelte.ts); Home owns the events.
  // A day whose event
  // was shot with other cameras (someone else's card of that day) is a new day: a note names that
  // event and its cameras, and joining it is a choice in the select, never the default.
  // Under each new day, when it was shot and up to eight of its photos, read from the card as
  // they come into view.
  // A card's videos (video import) are counted beside its photos, copied after them and cleared with
  // them; a card without videos reads as before.
  // Over the buttons, the library's disk (lib/space.ts): what is free, what would be left
  // and the disk with this card on it, in its colour then. The disk is read as the drawer opens and
  // again when Import is pressed. A card that doesn't fit says by how much and offers "Import what
  // fits": the app copies the best photos first and leaves the rest on the card (room.rs).
  import { onMount, untrack } from "svelte";
  import type { DaySummary, EventCard, OtherCamera } from "../lib/api";
  import { cardThumbUrl } from "../lib/api";
  import { card, type Slot } from "../lib/card.svelte";
  import { carryOnJoin, choicesFor, groupDays, newDays } from "../lib/days";
  import { analysisOf } from "../lib/engine";
  import { engine } from "../lib/engine.svelte";
  import { alreadyThere, count, eventTitle, hours, longDay, media, plural, size } from "../lib/format";
  import { brings, bytesAhead, countOf, drive } from "../lib/importing";
  import { LEVEL_COLOR, roomFor } from "../lib/space";
  import { fill, run } from "../lib/app.svelte";
  import { storage } from "../lib/storage.svelte";
  import CopySpeed from "./CopySpeed.svelte";
  import CountMeter from "./CountMeter.svelte";
  import ImportTimeline from "./ImportTimeline.svelte";

  let {
    slot,
    events,
    auto = false,
    onclose,
    onhide,
    onopenevent,
  }: {
    /** The card it shows. */
    slot: Slot;
    events: EventCard[];
    /** Developer check: press Import once on open. */
    auto?: boolean;
    onclose: () => void;
    /** Hides the drawer while it copies; the import goes on. */
    onhide: () => void;
    onopenevent: (event: number) => void;
  } = $props();

  const scan = $derived(slot.scan);
  const done = $derived(slot.done);
  const progress = $derived(slot.progress);
  // What was typed for this card: Join links over the new days, and per group a name and an existing
  // event to join.
  const names = $derived(slot.draft.names);
  const joinOf = $derived(slot.draft.joinOf);
  const reveal = $derived(slot.draft.reveal);
  let drawer: HTMLElement | undefined = $state();

  const phase = $derived(card.phase(slot));
  const fresh = $derived(scan ? newDays(scan.days) : []);
  const known = $derived(scan ? scan.days.filter((d) => d.event !== null) : []);
  const groups = $derived(scan ? groupDays(scan.days, fresh.map((d) => slot.draft.joined[d.day] ?? false)) : []);
  /** The card on the library's disk; null while the folder is away or when the disk gives no size:
   * nothing is said then, and the import goes as far as it can. The cards ahead of it take their
   * room first. */
  const room = $derived(
    scan && storage.status?.state === "online" ? roomFor(scan, storage.status.disk, bytesAhead(card.slots, card.queue, slot.path)) : null,
  );
  /** Import was pressed and the disk is being read again. */
  let looking = $state(false);
  let closed = false;
  /** The cards with something for the drawer: a button each, when there are two or more. */
  const others = $derived(card.slots.filter((s) => card.phase(s) !== "choose" || (s.scan !== null && s.scan.newPhotos + s.scan.newVideos > 0)));
  const copied = $derived(countOf(slot));
  // The analysis runs while the card copies and after: its count under the copy's, the
  // same pair as the title bar's chip, until the last photo is analysed.
  const work = $derived(analysisOf(engine.status));
  onMount(() => engine.watch());
  const firstEvent = $derived.by(() => {
    const id = done?.events[0];
    return id === undefined ? undefined : events.find((e) => e.id === id);
  });

  /** A day of the group whose event was shot with other cameras (someone else's card, maybe). */
  const otherOf = (g: DaySummary[]): OtherCamera | null => g.find((d) => d.otherCamera)?.otherCamera ?? null;
  /** "Kingfisher", or the event's dates when it has no name. */
  const otherTitle = (o: OtherCamera) => {
    const e = events.find((x) => x.id === o.id);
    return e ? eventTitle(e) : o.name || "the day's event";
  };
  const cameraList = (c: string[]) => (c.length === 0 ? "an unknown camera" : c.join(", "));
  const joinFor = (g: DaySummary[]) => joinOf[g[0].day] ?? null;
  const indexOf = (day: string) => fresh.findIndex((d) => d.day === day);
  /** An event's title and day. */
  const optionLabel = (e: EventCard) => `${eventTitle(e)}${e.name ? ` · ${longDay(e.firstDay)}` : ""}`;
  /** The event a known day goes back to, for "… go back to {where}". */
  const whereOf = (day: string, id: number | null, name: string | null, n: number) => {
    const e = events.find((x) => x.id === id);
    if (e?.name || (!e && name)) return e?.name || name!;
    if (!e || (e.firstDay === day && e.lastDay === day)) return n === 1 ? "its event" : "their event";
    return `the ${eventTitle(e)} event`;
  };

  function setJoin(day: string, on: boolean) {
    const i = indexOf(day);
    if (i <= 0) return;
    if (on) {
      // The group starting at `day` joins the one above: keep what was typed in either.
      const above = groups.find((g) => g.some((d) => d.day === fresh[i - 1].day));
      if (above) {
        const into = above[0].day;
        carryOnJoin(names, day, into, (v) => v.trim() === "");
        carryOnJoin(joinOf, day, into, () => false);
        carryOnJoin(reveal, day, into, (v) => !v);
      }
    }
    slot.draft.joined[day] = on;
  }

  /** Null once it started, else why not. */
  async function importNow(): Promise<string | null> {
    const s = slot;
    if (phase !== "choose" || !s.scan || s.starting || looking) return "This card can't be imported now.";
    if (s.scan.newPhotos + s.scan.newVideos === 0) return "Nothing on this card is new.";
    s.refused = null;
    // The disk as it is now. If the card no longer fits, the drawer says so and waits for another
    // press, on "Import what fits".
    const fitted = !room?.short;
    looking = true;
    await storage.look();
    looking = false;
    // Closed meanwhile (Cancel, Esc), or on another card: nothing starts.
    if (closed || slot !== s || !s.scan) return "The card changed meanwhile.";
    if (room?.none || (fitted && room?.short)) return "The library's disk has no room for all of it.";
    const keys = groups.map((g) => g[0].day);
    await card.import(
      s,
      choicesFor(
        groups,
        keys.map((k) => names[k] ?? ""),
        groups.map((g) => joinFor(g)),
      ),
    );
    return s.refused;
  }

  /** Esc and a click beside the drawer: close it, or, while it copies or clears, hide it. */
  function away() {
    if (card.importing(slot)) onhide();
    else onclose();
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      away();
    }
  }

  // What the app's commands do here (appcommands.ts): on the card the drawer shows.
  const choosing = () => (phase === "choose" ? null : "The import has started.");
  const heads = (day: string) => (groups.some((g) => g[0].day === day) ? null : "That day is joined to the one before it.");
  onMount(() =>
    fill("drawer", {
      start: importNow,
      close: away,
      hide: () => (card.importing(slot) ? onhide() : "Nothing is importing.") ?? null,
      days: () => fresh.map((d) => d.day),
      join: (day, on) => choosing() ?? (indexOf(day) > 0 ? (setJoin(day, on), null) : "The first day has none before it."),
      name: (day, name) => choosing() ?? heads(day) ?? ((names[day] = name), null),
      into(day, event) {
        if (event !== null && !events.some((e) => e.id === event)) return "Photos can't be added to that event.";
        const why = choosing() ?? heads(day);
        if (why) return why;
        reveal[day] = true;
        joinOf[day] = event;
        return null;
      },
    }),
  );

  onMount(() => {
    drawer?.focus();
    if (auto && phase === "choose" && scan && scan.newPhotos + scan.newVideos > 0) importNow();
    return () => (closed = true);
  });

  // The disk is read as the drawer opens on a card to set up; Import reads it again.
  $effect(() => {
    if (slot.path && phase === "choose" && !untrack(() => auto)) untrack(() => storage.look());
  });

  /** How far round its button's ring a card is. */
  const ringOf = (s: Slot) => (s.done ? 100 : (s.time?.pct ?? 0));
  const tabSay = (s: Slot) =>
    s.done ? `${drive(s.path)}, imported` : s.time?.finish ? `${drive(s.path)}, done about ${s.time.finish}` : drive(s.path);
</script>

<svelte:window {onkeydown} />

<!-- How far the analysis is, while photos wait: the copy's twin. -->
{#snippet analysis()}
  {#if work}
    <section class="part">
      <CountMeter label="Analysed" text="{count(work.analysed)} of {plural(work.total, 'photo')}" pct={work.pct} />
    </section>
  {/if}
{/snippet}

<div class="backdrop" aria-hidden="true" onclick={away}></div>
<div class="drawer" role="dialog" aria-modal="true" aria-labelledby="import-title" tabindex="-1" bind:this={drawer}>
  {#if others.length > 1}
    <div class="cards" role="group" aria-label="Cards">
      {#each others as s (s.path)}
        <button class="card-btn" type="button" aria-pressed={s === slot} aria-label={tabSay(s)} onclick={() => run("card.open", { card: s.path })}>
          <span class="ring" style:--done="{ringOf(s)}%" aria-hidden="true"></span>
          <b>{drive(s.path)}</b>
          {#if s.done}<span>Done</span>{:else if s.time?.finish}<span>{s.time.finish}</span>{/if}
        </button>
      {/each}
    </div>
  {/if}
  {#if phase === "choose" && scan}
    <header class="head">
      <span class="eyebrow">{fresh.length === 0 ? "Import" : "Import as new event"}</span>
      <h2 id="import-title" class="title">Import from {scan.path}</h2>
      <span class="sub">{scan.camera ?? "Unknown camera"} · {media(scan.newPhotos, scan.newVideos, { adj: "new", sep: " · " })} · {size(scan.newBytes)}</span>
    </header>

    <div class="body">
      {#each known as d (d.day)}
        {@const n = d.newPhotos + d.newVideos}
        <div class="known">
          {longDay(d.day)}: {n === 0
            ? `already imported`
            : `${media(d.newPhotos, d.newVideos, { adj: "new" })} ${n === 1 ? "goes" : "go"} back to ${whereOf(d.day, d.event, d.eventName, n)}`}
        </div>
      {/each}

      {#each groups as g, gi (g[0].day)}
        {@const key = g[0].day}
        {@const target = joinFor(g)}
        {@const other = otherOf(g)}
        {#if gi > 0}
          <div class="link">
            <span class="rail"></span>
            <button
              class="join-btn"
              type="button"
              aria-pressed="false"
              aria-label="Join {longDay(groups[gi - 1][groups[gi - 1].length - 1].day)} and {longDay(key)} into one event"
              onclick={() => run("card.joinDay", { day: key, on: true })}>Join</button
            >
          </div>
        {/if}
        <section class="group" aria-label="New event from {g.map((d) => longDay(d.day)).join(', ')}">
          {#each g as d, di (d.day)}
            {#if di > 0}
              <div class="link on">
                <span class="rail"></span>
                <button
                  class="join-btn"
                  type="button"
                  aria-pressed="true"
                  aria-label="Joined: {longDay(g[di - 1].day)} and {longDay(d.day)} are one event. Press to split."
                  onclick={() => run("card.joinDay", { day: d.day, on: false })}>Joined</button
                >
              </div>
            {/if}
            <div class="day">
              <span class="dot"></span>
              <span class="day-name">{longDay(d.day)}</span>
              <span class="day-meta">{media(d.newPhotos, d.newVideos, { sep: " · " })} · {size(d.bytes)}</span>
            </div>
            {#if d.samples.length > 0}
              <div class="shot">
                <span class="shot-hours">{hours(d.first, d.last)}</span>
                <div class="strip">
                  {#each d.samples as s (s.index)}
                    {@const at = hours(s.captured, s.captured)}
                    <!-- One that has no picture leaves its plain tile. -->
                    <span class="shot-tile" title={at}
                      ><img
                        src={cardThumbUrl(scan.id, s.index)}
                        alt="Taken at {at}"
                        loading="lazy"
                        decoding="async"
                        onerror={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = "hidden")}
                      /></span
                    >
                  {/each}
                </div>
              </div>
            {/if}
          {/each}

          {#if other}
            <!-- The day has an event, shot with other cameras: a separate event unless joined. -->
            <p class="other-note">
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" aria-hidden="true"
                ><rect x="3" y="7" width="18" height="13" rx="2.5" stroke="currentColor" stroke-width="2"></rect><path
                  d="M8.5 7l1.5-2.5h4L15.5 7"
                  stroke="currentColor"
                  stroke-width="2"
                  stroke-linejoin="round"
                ></path><circle cx="12" cy="13.5" r="3.2" stroke="currentColor" stroke-width="2"></circle></svg
              >
              <span>
                {#if target === other.id}
                  Joined to {otherTitle(other)}: its {cameraList(other.cameras)} photos and these {cameraList(other.cardCameras)} ones in one event.
                {:else}
                  {otherTitle(other)} on this day was shot with {cameraList(other.cameras)}; this card with {cameraList(other.cardCameras)}. It
                  gets its own event unless you join them.
                {/if}
              </span>
            </p>
          {/if}

          <label class="field">
            <span class="field-label">Event name (optional)</span>
            <input
              class="input"
              type="text"
              placeholder={other ? `e.g. ${otherTitle(other)} (${cameraList(other.cardCameras)})` : "e.g. Mangrove egrets"}
              value={names[key] ?? ""}
              disabled={target !== null}
              oninput={(e) => (names[key] = e.currentTarget.value)}
            />
          </label>
          {#if reveal[key] || other}
            <label class="field">
              <span class="field-label">Or join to</span>
              <select
                class="input"
                value={target === null ? "" : String(target)}
                onchange={(e) => run("card.into", { day: key, ...(e.currentTarget.value === "" ? {} : { event: Number(e.currentTarget.value) }) })}
              >
                <option value="">{other ? "(none: a separate event)" : "(none)"}</option>
                {#each events as e (e.id)}
                  <option value={String(e.id)}>{optionLabel(e)}</option>
                {/each}
              </select>
            </label>
          {:else if events.length > 0}
            <button class="text-btn" type="button" onclick={() => (reveal[key] = true)}>Join to an existing event instead</button>
          {/if}
        </section>
      {/each}
    </div>

    <footer class="foot">
      {#if slot.refused}<p class="err">{slot.refused}</p>{/if}
      {#if room}
        <div class="room" role="group" aria-label="Library disk: {room.free}, {room.after}">
          <div class="room-text" aria-live="polite">
            <span>{room.free}</span>
            <span class="room-after" class:red={room.level === "full"}>{room.after}</span>
          </div>
          <div class="room-bar" aria-hidden="true">
            <span class="room-used" style:flex-basis="{room.used}%"></span>
            <span class="room-card" style:flex-basis="{room.card}%" style:background={LEVEL_COLOR[room.level]}></span>
          </div>
          {#if room.short && !room.none}<p class="room-note">The best photos first; the rest stays on the card.</p>{/if}
        </div>
      {/if}
      <div class="actions">
        <button class="btn btn-ghost" type="button" onclick={() => run("card.close")}>Cancel</button>
        <button
          class="btn btn-primary"
          type="button"
          disabled={scan.newPhotos + scan.newVideos === 0 || slot.starting || looking || room?.none}
          onclick={() => run("card.import")}
        >
          {room?.short ? "Import what fits" : `Import ${media(scan.newPhotos, scan.newVideos)}`}
        </button>
      </div>
    </footer>
  {:else if phase === "waiting"}
    <header class="head">
      <span class="eyebrow">Next</span>
      <h2 id="import-title" class="title">{brings(slot)}</h2>
      <span class="sub">From {slot.path}</span>
    </header>
    <div class="body">
      <ImportTimeline time={slot.time} />
      {#if scan}
        <section class="part days">
          {#each scan.days.filter((d) => d.newPhotos + d.newVideos > 0) as d (d.day)}
            <div class="day plain">
              <span class="day-name">{longDay(d.day)}</span>
              <span class="day-meta">{media(d.newPhotos, d.newVideos, { sep: " · " })} · {size(d.bytes)}</span>
            </div>
          {/each}
        </section>
      {/if}
    </div>
    <footer class="foot">
      <div class="actions">
        <button class="btn btn-ghost" type="button" onclick={() => run("card.stop", { card: slot.path })}>Don't import</button>
        <button class="btn btn-primary" type="button" onclick={() => run("card.hide")}>Keep culling</button>
      </div>
    </footer>
  {:else if phase === "copying"}
    <header class="head">
      <span class="eyebrow">Importing</span>
      <h2 id="import-title" class="title">{brings(slot)}</h2>
      <span class="sub">From {slot.path}</span>
    </header>
    <div class="body">
      <ImportTimeline time={slot.time} />
      <section class="part copy">
        <CountMeter label={copied.label} text={copied.text} pct={copied.pct} />
        <CopySpeed {progress} />
        <!-- When Slow, one line names the side that limits it, if it can be told. -->
        {#if progress?.speed === "slow" && progress.slowSide === "usb2"}
          <p class="why">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
              ><path d="M12 3v14"></path><path d="M9.5 5.5L12 3l2.5 2.5"></path><path d="M12 13l-4.5-3V7.5"></path><path d="M12 11.5l4.5-2.5V7"></path><circle cx="12" cy="19" r="2"
              ></circle><circle cx="7.5" cy="6.5" r="1"></circle><path d="M15.5 6h2v2h-2z"></path></svg
            >
            The reader is on a USB 2 port
          </p>
        {:else if progress?.speed === "slow" && progress.slowSide === "card"}
          <p class="why">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
              ><path d="M7 3.5h7.5L19 8v11.4c0 .6-.5 1.1-1.1 1.1H6.1c-.6 0-1.1-.5-1.1-1.1V5.6c0-1.1.9-2.1 2-2.1z"></path><path d="M9 7v3M12 7v3M15 7.5V10"></path></svg
            >
            The card is the slow side
          </p>
        {:else if progress?.speed === "slow" && progress.slowSide === "library"}
          <p class="why">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
              ><rect x="3.5" y="5" width="17" height="6" rx="1.5"></rect><rect x="3.5" y="13" width="17" height="6" rx="1.5"></rect><path d="M7 8h.01M7 16h.01"></path></svg
            >
            The library is the slow side
          </p>
        {/if}
        {#if progress}<div class="path mono">{progress.current}</div>{/if}
      </section>
      {@render analysis()}
      <p class="note">Each file is read back and checked before it counts. You can keep culling while this runs.</p>
    </div>
    <footer class="foot">
      <div class="actions">
        <button class="btn btn-ghost" type="button" disabled={slot.stopping} onclick={() => run("card.stop", { card: slot.path })}>
          {slot.stopping ? "Stopping after this file…" : "Stop"}
        </button>
        <button class="btn btn-primary" type="button" onclick={() => run("card.hide")}>Keep culling</button>
      </div>
    </footer>
  {:else if phase === "clearing" && slot.clearing}
    <header class="head">
      <span class="eyebrow">Clearing the card</span>
      <h2 id="import-title" class="title">{brings(slot)}</h2>
      <span class="sub">From {slot.path}</span>
    </header>
    <div class="body">
      <ImportTimeline time={slot.time} />
      <section class="part copy">
        <CountMeter label={copied.label} text={copied.text} pct={copied.pct} />
        <div class="path mono">{slot.clearing.current}</div>
      </section>
      {@render analysis()}
    </div>
    <footer class="foot">
      <div class="actions">
        <button class="btn btn-ghost" type="button" disabled={slot.stopping} onclick={() => run("card.stop", { card: slot.path })}>
          {slot.stopping ? "Stopping after this photo…" : "Stop"}
        </button>
        <button class="btn btn-primary" type="button" onclick={() => run("card.hide")}>Keep culling</button>
      </div>
    </footer>
  {:else if phase === "done" && done}
    <header class="head">
      <span class="eyebrow">Import finished</span>
      <h2 id="import-title" class="title">{media(done.imported, done.videosImported)} imported</h2>
      {#if alreadyThere(done.skipped, done.videosSkipped ?? 0)}<span class="sub">{alreadyThere(done.skipped, done.videosSkipped ?? 0)}</span>{/if}
    </header>
    <div class="body">
      {#if (done.cleared ?? 0) + (done.videosCleared ?? 0) > 0}
        <p class="eject"><span class="pulse"></span>{media(done.cleared ?? 0, done.videosCleared ?? 0)} cleared from the card</p>
      {:else if done.safeToEject}
        <p class="eject"><span class="pulse"></span>Safe to eject {done.card}</p>
      {/if}
      {#if (done.photosLeft ?? 0) + (done.videosLeft ?? 0) > 0}
        <p class="kept">{media(done.photosLeft, done.videosLeft)} stayed on the card: the library's disk has no more room</p>
      {/if}
      {@render analysis()}
      {#if done.stopped}
        <p class="err">{done.stopped}</p>
        <p class="note">Insert the card again to finish.</p>
      {/if}
      {#if done.failed.length > 0}
        <ul class="failed">
          {#each done.failed as f (f)}<li class="mono">{f}</li>{/each}
        </ul>
      {/if}
      {#if done.clearStopped}<p class="err">Clearing stopped: {done.clearStopped}</p>{/if}
      {#if done.keptOnCard.length > 0}
        <p class="kept">{count(done.keptOnCard.length)} kept on the card</p>
        <ul class="failed">
          {#each done.keptOnCard as k (k)}<li class="mono">{k}</li>{/each}
        </ul>
      {/if}
    </div>
    <footer class="foot">
      <div class="actions">
        <button class="btn btn-ghost" type="button" onclick={() => run("card.close")}>Close</button>
        {#if done.events.length > 0}
          <button class="btn btn-primary" type="button" onclick={() => onopenevent(done.events[0])}>
            Open {firstEvent ? eventTitle(firstEvent) : "the event"}
          </button>
        {/if}
      </div>
    </footer>
  {/if}
</div>

<style>
  /* Both start below Pickadee's title bar. */
  .backdrop {
    position: fixed;
    inset: var(--titlebar-h) 0 0 0;
    background: rgba(7, 6, 5, 0.62);
    z-index: 20;
  }
  .drawer {
    position: fixed;
    top: var(--titlebar-h);
    right: 0;
    bottom: 0;
    width: 480px;
    max-width: 100vw;
    box-sizing: border-box;
    padding: 24px;
    background: var(--panel);
    border-left: 1px solid var(--line);
    z-index: 21;
    display: flex;
    flex-direction: column;
    gap: 20px;
    outline: none;
    box-shadow: -24px 0 48px rgba(0, 0, 0, 0.35);
  }
  .head {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .title {
    margin: 0;
    font-family: var(--display);
    font-weight: 600;
    font-size: 24px;
    line-height: 1.15;
    letter-spacing: -0.01em;
    overflow-wrap: anywhere;
  }
  .sub {
    color: var(--muted);
    font-size: 13px;
  }
  .body {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    scrollbar-width: thin;
    scrollbar-color: #362f29 transparent;
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0 -6px;
    padding: 0 6px;
  }
  .known {
    font-size: 13px;
    color: var(--faint);
    padding: 10px 14px;
    border-radius: 10px;
    border: 1px dashed var(--line-2);
  }
  .group {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 10px 16px 16px;
    border-radius: 14px;
    background: var(--card);
    border: 1px solid var(--line-2);
  }
  .day {
    display: grid;
    grid-template-columns: 14px 1fr auto;
    align-items: center;
    gap: 12px;
    min-height: 40px;
  }
  .dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    border: 2px solid var(--line-3);
    box-sizing: border-box;
    justify-self: center;
  }
  .group:has(.link.on) .dot {
    border-color: var(--accent);
  }
  .day-name {
    font-family: var(--display);
    font-weight: 600;
    font-size: 15px;
  }
  .day-meta {
    font-size: 13px;
    color: var(--muted);
    white-space: nowrap;
  }
  .shot {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: -6px 0 6px;
  }
  .shot-hours {
    padding-left: 26px;
    font-size: 12px;
    font-variant-numeric: tabular-nums;
    color: var(--muted);
  }
  .strip {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 4px;
  }
  .shot-tile {
    aspect-ratio: 3 / 2;
    border-radius: 6px;
    overflow: hidden;
    background: var(--raise);
  }
  .shot-tile img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .link {
    display: grid;
    grid-template-columns: 14px 1fr;
    gap: 12px;
    align-items: center;
    min-height: 32px;
    padding: 0 16px;
  }
  .group .link {
    padding: 0;
    min-height: 36px;
  }
  .rail {
    justify-self: center;
    align-self: stretch;
    width: 2px;
    background: transparent;
  }
  .link.on .rail {
    background: var(--accent);
    margin: -6px 0;
  }
  .join-btn {
    justify-self: start;
    height: 32px;
    padding: 0 12px;
    border-radius: 8px;
    border: 1px solid var(--line-3);
    background: transparent;
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
  }
  .join-btn:hover {
    color: var(--text);
    background: #1c1815;
  }
  .link.on .join-btn {
    color: var(--accent);
    border-color: color-mix(in srgb, var(--accent) 40%, transparent);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 12px;
  }
  .field-label {
    font-size: 12px;
    color: var(--faint);
  }
  .input {
    box-sizing: border-box;
    width: 100%;
    min-height: 40px;
    padding: 0 12px;
    border-radius: 10px;
    border: 1px solid var(--line-3);
    background: var(--ground);
    color: var(--text);
    font: inherit;
  }
  .input::placeholder {
    color: var(--faint);
  }
  .input:disabled {
    opacity: 0.45;
  }
  .other-note {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    margin: 10px 0 0;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--raise);
    color: var(--muted);
    font-size: 12.5px;
    line-height: 1.45;
  }
  .other-note svg {
    flex: none;
    margin-top: 2px;
    color: var(--text);
  }
  .text-btn {
    align-self: flex-start;
    margin-top: 10px;
    padding: 6px 0;
    background: none;
    border: 0;
    color: var(--accent);
    font-size: 13px;
    font-weight: 500;
    cursor: pointer;
  }
  .foot {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding-top: 16px;
    border-top: 1px solid var(--line);
  }
  .room {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-bottom: 6px;
    font-size: 13px;
    color: var(--muted);
  }
  .room-text {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    font-variant-numeric: tabular-nums;
  }
  .room-after {
    color: var(--text);
    font-weight: 600;
  }
  .room-after.red {
    color: var(--reject);
  }
  .room-bar {
    display: flex;
    gap: 2px;
    height: 8px;
    border-radius: 999px;
    background: var(--line-2);
    overflow: hidden;
  }
  .room-used {
    flex: 0 1 0;
    background: #6c6259;
  }
  /* A card is a sliver of a big disk: never too thin to see. */
  .room-card {
    flex: 0 0 0;
    min-width: 5px;
  }
  .room-note {
    margin: 0;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
    flex-wrap: wrap;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  /* The copy (or the clear) and the analysis: two sections of one shape. */
  .part {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 12px;
    margin-top: 4px;
    padding: 14px 16px;
    border-radius: 14px;
    background: var(--card);
    border: 1px solid var(--line-2);
  }
  .part.copy,
  .part.days {
    margin-top: 16px;
  }
  .part.days {
    gap: 0;
    padding: 4px 16px;
  }
  .day.plain {
    grid-template-columns: 1fr auto;
  }
  /* The cards, with two or more: how far each is and the hour it is done. */
  .cards {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .card-btn {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 12px;
    border-radius: 8px;
    border: 1px solid var(--line-2);
    background: transparent;
    color: var(--muted);
    font-size: 13px;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
    cursor: pointer;
  }
  .card-btn:hover {
    border-color: var(--line-3);
    color: var(--text);
  }
  .card-btn[aria-pressed="true"] {
    background: var(--raise);
    border-color: #6c6259;
    color: var(--text);
  }
  .card-btn b {
    font-weight: 600;
  }
  .card-btn span:last-child:not(.ring) {
    color: var(--muted);
  }
  .ring {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: conic-gradient(var(--accent) var(--done), var(--line-3) 0);
    mask: radial-gradient(circle, transparent 3.5px, #000 4px);
  }
  /* What limits a slow import. */
  .why {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    font-size: 12.5px;
    color: var(--reject);
  }
  .why svg {
    flex: 0 0 auto;
  }
  .note {
    margin: 16px 0 0;
    font-size: 13px;
    color: var(--faint);
  }
  .err {
    margin: 0;
    color: var(--reject);
    font-size: 13px;
    overflow-wrap: anywhere;
  }
  .body .err {
    margin-top: 12px;
  }
  .eject {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 0;
    padding: 12px 14px;
    border-radius: 10px;
    background: rgba(243, 238, 230, 0.1);
    color: var(--info);
    font-weight: 600;
  }
  .failed {
    margin: 12px 0 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 6px;
    color: var(--reject);
    font-size: 12px;
  }
  /* "1 kept on the card", over the photos the clear left there and why. */
  .kept {
    margin: 12px 0 0;
    font-size: 13px;
    color: var(--muted);
    font-weight: 600;
  }
  .kept + .failed {
    margin-top: 6px;
  }
</style>
