<script lang="ts">
  // Settings (spec §5.2, §10.7; plan shell-a): a layer over the app, below the title bar, opened by
  // the gear or Ctrl+, over whichever screen shows; that screen stays as it was. A card, 1120 px at
  // most: the sections on the left, the section on the right.
  // - General: the accent, the species names' languages in their order (SettingsNames), the
  //   Keep cut-off and the stars' scores and the ISO cut-off for denoising, each applied and
  //   saved at once. One that can't be saved, and a number out of bounds, give way to the saved one again.
  // - Library: the library and data folders (with how many folders the library's reading found),
  //   the new folders' names, Look again with when it was last read, and Write sidecars (applied
  //   at once). A new library is looked at again at once, and its count shows once its reading
  //   reports. Another folder typed is checked before Save: where the events are in it.
  // - Engine and models: the engine's rows (SettingsEngine), then the models folder.
  // - Keyboard (SettingsKeys), Privacy (SettingsPrivacy: what is sent, and the report) and About.
  // Each form with folders has its Save; nothing else does. Saves run one at a time, each over
  // the settings as the one before it left them. Esc (unless a field holds an edit not saved yet),
  // the × and a click on the veil close it, and the focus goes back to the gear. While it shows,
  // Tab and Shift+Tab go round the card's stops.
  import { onMount, tick, untrack } from "svelte";
  import * as api from "../lib/api";
  import { inApp } from "../lib/api";
  import type { LibraryCheck, NasStatus, Settings, SuggestLines } from "../lib/api";
  import { engine } from "../lib/engine.svelte";
  import { update } from "../lib/update.svelte";
  import { updateView } from "../lib/update";
  import { nasLine, nasState } from "../lib/events";
  import { ago, count, plural } from "../lib/format";
  import { applyAccent, router, SETTINGS_SECTIONS, type SettingsSection } from "../lib/router.svelte";
  import { ISO_MAX, isoOf } from "../lib/iso";
  import { copiesLine, gbOf, GB_MAX, GB_MIN, type LocalCopiesUse } from "../lib/localcopies";
  import { percentOf, STARS_START, starsWith } from "../lib/suggest";
  import AccentSwatches from "../components/AccentSwatches.svelte";
  import SettingsEngine from "../components/SettingsEngine.svelte";
  import SettingsRemoved from "../components/SettingsRemoved.svelte";
  import SettingsKeys from "../components/SettingsKeys.svelte";
  import SettingsNames from "../components/SettingsNames.svelte";
  import SettingsPrivacy from "../components/SettingsPrivacy.svelte";
  import { applyNames } from "../lib/names.svelte";
  import { latest, noneFound, tallyRows } from "../lib/relink";
  import { relinking } from "../lib/relinking.svelte";
  import { orderOf, orderSaid, type Lang } from "../lib/names";

  const LABELS: Record<SettingsSection, string> = {
    general: "General",
    library: "Library",
    handoff: "Denoise and edit",
    engine: "Engine and models",
    keys: "Keyboard",
    privacy: "Privacy",
    about: "About",
  };

  const TALLY_ICONS = {
    same: "M5 12.5l4.5 4.5L19 7.5",
    elsewhere: "M5 12h14M13 6l6 6-6 6",
    missing: "M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17zM12 8v4.5M12 16h.01",
  };

  const open = $derived(router.settingsOpen);
  const section = $derived(router.settingsSection);

  // ----- The settings: as saved, and as the forms have them. Read again each time it opens. ----

  type Form = "general" | "library" | "handoff" | "models";
  type Folder = "library" | "data" | "models" | "lightroom_library" | "dxo_output";
  let saved = $state<Settings | null>(null);
  let draft = $state<Settings | null>(null);
  /** Why the settings couldn't be read. */
  let loadError = $state<string | null>(null);
  /** Each form's line under it: Saved, or why not. */
  let notes = $state<Record<Form, { ok: boolean; text: string } | null>>({ general: null, library: null, handoff: null, models: null });
  const timers: Partial<Record<Form, ReturnType<typeof setTimeout>>> = {};
  /** Reads and saves, one at a time and in order. */
  let queue: Promise<unknown> = Promise.resolve();

  /** Queues `changes` to be saved over the settings as saved when its turn comes, so a later save
   * never writes back what an earlier one changed. True once saved. */
  function save(form: Form, changes: Partial<Settings>): Promise<boolean> {
    const run = queue.then(() => write(form, changes));
    // A link that throws must not stop the ones after it.
    queue = run.catch(() => false);
    return run;
  }

  /** Sets a form's line. A "Saved" still waiting to fade can't wipe the line set after it. */
  function setNote(form: Form, note: { ok: boolean; text: string } | null) {
    clearTimeout(timers[form]);
    timers[form] = undefined;
    notes[form] = note;
  }

  /** One save; never throws. */
  async function write(form: Form, changes: Partial<Settings>): Promise<boolean> {
    if (!saved) return false;
    const next: Settings = { ...saved, ...changes };
    setNote(form, null);
    try {
      await api.saveSettings(next);
      saved = next;
      setNote(form, { ok: true, text: "Saved" });
      timers[form] = setTimeout(() => (notes[form] = null), 2000);
      return true;
    } catch (err) {
      setNote(form, { ok: false, text: String(err) });
      return false;
    }
  }

  /** A form's Save: its folders as typed. A new library is looked at again at once. */
  async function saveFolders(e: SubmitEvent, form: Form, fields: Folder[]) {
    e.preventDefault();
    if (!draft) return;
    const d = draft;
    const library = saved?.library;
    const changes: Partial<Settings> = {};
    for (const f of fields) changes[f] = d[f];
    const path = d.library;
    const moved = fields.includes("library") && path !== library;
    // Enter in the field before the check ran: it is checked first.
    if (moved && path.trim() && looked?.path !== path) return look(path);
    const elsewhere = moved ? (looked?.result?.elsewhere ?? 0) : 0;
    if ((await save(form, changes)) && fields.includes("library") && saved && saved.library !== library) {
      // Until the NAS reading reports on the new library, the old one's count stays hidden.
      countStale = true;
      if (elsewhere > 0) {
        try {
          await api.relinkLibrary(path);
          await relinking.changed();
        } catch (e) {
          setNote(form, { ok: false, text: String(e) });
        }
      }
      lookAgain();
    }
  }

  // ----- Another library folder: where the events are in it, before Save. ----------------------

  /** The folder checked: how far the check is, then its answer or why it couldn't look. */
  let looked = $state<{ path: string; at: { done: number; total: number } | null; result: LibraryCheck | null; error: string | null } | null>(null);
  const looking = $derived(!!looked && !looked.result && !looked.error);
  const rows = $derived(looked?.result ? tallyRows(looked.result) : []);
  const anyway = $derived(!!looked?.result && noneFound(looked.result));
  const asked = latest();
  /** The folder typed, when it isn't the saved one. */
  const other = $derived(open && section === "library" && saved && draft && draft.library !== saved.library && draft.library.trim() ? draft.library : null);

  function look(path: string) {
    const mine = asked();
    looked = { path, at: null, result: null, error: null };
    api.checkLibrary(path).then(
      (result) => {
        if (mine()) looked = { path, at: null, result, error: null };
      },
      (e) => {
        if (mine()) looked = { path, at: null, result: null, error: String(e) };
      },
    );
  }

  // Once typing stops for 600 ms (or the field is left). A change drops the last answer.
  $effect(() => {
    const path = other;
    if (path !== null && untrack(() => looked?.path) === path) return;
    untrack(() => {
      asked();
      looked = null;
    });
    if (path === null) return;
    const t = setTimeout(() => {
      if (looked?.path !== path) look(path);
    }, 600);
    return () => clearTimeout(t);
  });

  onMount(() => {
    const sub = api.on<{ done: number; total: number }>("library-check", (at) => {
      if (looked && !looked.result && !looked.error) looked = { ...looked, at };
    });
    return () => {
      sub.then((off) => off());
    };
  });

  /** The accent applies at once, and is saved. If it can't be saved, the saved one comes back
   * (with the error), so the screen keeps showing what Settings shows when it opens again. */
  async function pick(color: string) {
    if (!draft) return;
    const d = draft;
    d.accent = color;
    applyAccent(color);
    if (!(await save("general", { accent: color })) && saved && d.accent === color) {
      d.accent = saved.accent;
      applyAccent(saved.accent);
    }
  }

  /** The species names' languages: applied at once, and saved. If they can't be saved, the saved
   * ones come back (with the error), as the accent does. */
  async function namesChange(order: Lang[]) {
    if (!draft) return;
    const d = draft;
    d.species_names = order;
    applyNames(order);
    namesSaid = orderSaid(order);
    if (!(await save("general", { species_names: order })) && saved && d.species_names.join() === order.join()) {
      d.species_names = saved.species_names;
      applyNames(saved.species_names);
      namesSaid = "";
    }
  }
  /** The order after a change, for screen readers. */
  let namesSaid = $state("");

  /** Write sidecars: applied and saved at once; a save that fails puts it back. */
  async function sidecarsChange() {
    if (!draft || !saved) return;
    const d = draft;
    const on = !d.write_sidecars;
    d.write_sidecars = on;
    if (!(await save("library", { write_sidecars: on })) && saved && d.write_sidecars === on) d.write_sidecars = saved.write_sidecars;
  }

  /** Clear the card after import: applied and saved at once; a save that fails puts it back. */
  async function clearCardChange() {
    if (!draft || !saved) return;
    const d = draft;
    const on = !d.clear_card_after_import;
    d.clear_card_after_import = on;
    if (!(await save("library", { clear_card_after_import: on })) && saved && d.clear_card_after_import === on)
      d.clear_card_after_import = saved.clear_card_after_import;
  }

  /** Import videos: applied and saved at once; a save that fails puts it back. */
  async function importVideosChange() {
    if (!draft || !saved) return;
    const d = draft;
    const on = !d.import_videos;
    d.import_videos = on;
    if (!(await save("library", { import_videos: on })) && saved && d.import_videos === on) d.import_videos = saved.import_videos;
  }

  /** The ISO field's change: a whole number from 100 is saved (409,600 at most). Anything else
   * (an empty field too), or a save that fails, puts the saved value back. */
  /** Local copies' size: saved at once; anything but a whole number in bounds puts it back. */
  async function gbChange() {
    if (!draft || !saved) return;
    const d = draft;
    const v: unknown = d.local_copies_gb;
    if (v === saved.local_copies_gb) return;
    const gb = gbOf(v);
    if (gb === null) {
      d.local_copies_gb = saved.local_copies_gb;
      setNote("library", { ok: false, text: `Local copies take a whole number of GB from ${GB_MIN} to ${GB_MAX}.` });
      return;
    }
    d.local_copies_gb = gb;
    if (!(await save("library", { local_copies_gb: gb })) && saved && d.local_copies_gb === gb)
      d.local_copies_gb = saved.local_copies_gb;
    else readCopies();
  }

  /** The Keep cut-off and the stars' scores: Cull sorts its piles again at once. */
  async function linesChange(suggest: SuggestLines) {
    if (!draft || !saved) return;
    const d = draft;
    d.suggest = suggest;
    if (!(await save("general", { suggest })) && saved && d.suggest === suggest) d.suggest = saved.suggest;
  }

  /** A percent as typed: `put` in the lines when it is one, else the field shows the last one again. */
  function percentChange(e: Event & { currentTarget: HTMLInputElement }, now: number, put: (v: number) => SuggestLines) {
    const v = percentOf(e.currentTarget.value);
    if (v !== null && v !== now) return void linesChange(put(v));
    e.currentTarget.value = String(now);
    if (v === null) setNote("general", { ok: false, text: "A whole number from 0 to 100." });
  }

  async function isoChange() {
    if (!draft || !saved) return;
    const d = draft;
    const v: unknown = d.iso_cutoff;
    if (v === saved.iso_cutoff) return;
    const iso = isoOf(v);
    if (iso === null) {
      d.iso_cutoff = saved.iso_cutoff;
      setNote("general", { ok: false, text: "The ISO cut-off is a whole number from 100." });
      return;
    }
    d.iso_cutoff = iso;
    if (!(await save("general", { iso_cutoff: iso })) && saved && d.iso_cutoff === iso) d.iso_cutoff = saved.iso_cutoff;
  }

  /** A field whose value isn't saved yet (`data-field` names its setting). */
  function edited(t: EventTarget | null): boolean {
    if (!(t instanceof HTMLInputElement) || !saved || !draft) return false;
    if (t.dataset.saved !== undefined) return t.value !== t.dataset.saved;
    const f = t.dataset.field as keyof Settings | undefined;
    return f !== undefined && String(draft[f]) !== String(saved[f]);
  }

  // ----- Opening and closing: the focus goes to the heading, and back to the gear. ------------

  let card = $state<HTMLElement | null>(null);
  let heading = $state<HTMLElement | null>(null);
  let body = $state<HTMLElement | null>(null);
  let wasOpen = false;

  $effect(() => {
    const now = open;
    if (now === wasOpen) return;
    wasOpen = now;
    untrack(() => {
      if (now) {
        saved = draft = null;
        loadError = null;
        namesSaid = "";
        notes = { general: null, library: null, handoff: null, models: null };
        // After any save still running, so it reads what that one wrote.
        queue = queue.then(() =>
          api.settings().then(
            (s) => {
              saved = s;
              draft = { ...s };
            },
            (e) => (loadError = String(e)),
          ),
        );
        tick().then(() => heading?.focus());
      } else {
        for (const t of Object.values(timers)) clearTimeout(t);
        // The card took the focus with it: it goes back to the gear. A button that closed Settings
        // to do its own thing (the search, the +) keeps it, or hands it on.
        tick().then(() => {
          const at = document.activeElement;
          if (!at || at === document.body) document.getElementById("tb-gear")?.focus();
        });
      }
    });
  });

  // A section starts at its top.
  $effect(() => {
    void section;
    untrack(() => body?.scrollTo(0, 0));
  });

  function close() {
    router.closeSettings();
  }

  /** The card's Tab stops in document order: its controls, and the section's scroller when it
   * scrolls (so the keys can scroll it). */
  function stops(): HTMLElement[] {
    if (!card) return [];
    const all = [
      ...card.querySelectorAll<HTMLElement>(
        "a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1'])",
      ),
    ].filter((el) => el.getClientRects().length > 0);
    if (body && body.scrollHeight > body.clientHeight + 1) all.push(body);
    return all.sort((a, b) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1));
  }

  /** The stop after `at` in document order (before it, going back), round the card's ends. From
   * outside the card, the first stop (the last, going back). */
  function nextStop(list: HTMLElement[], at: Element | null, back: boolean): HTMLElement {
    if (at && card?.contains(at)) {
      if (back) {
        for (let i = list.length - 1; i >= 0; i--) {
          const p = at.compareDocumentPosition(list[i]);
          if (p & Node.DOCUMENT_POSITION_PRECEDING && !(p & Node.DOCUMENT_POSITION_CONTAINS)) return list[i];
        }
      } else {
        for (const s of list) if (at.compareDocumentPosition(s) & Node.DOCUMENT_POSITION_FOLLOWING) return s;
      }
    }
    return back ? list[list.length - 1] : list[0];
  }

  /** A key Settings acts on goes no further: no other window handler (Cull's, the life list's)
   * acts on it too, even one that would run after Settings has closed. */
  function consume(e: KeyboardEvent) {
    e.preventDefault();
    e.stopImmediatePropagation();
  }

  function key(e: KeyboardEvent) {
    if (!open) return;
    if (e.key === "Escape") {
      // Not while a field holds an edit not saved yet, nor while an input method composes.
      if (e.isComposing || edited(e.target)) return;
      consume(e);
      close();
    } else if (e.key === "Tab" && !e.ctrlKey && !e.metaKey && !e.altKey) {
      // Tab goes round the card's stops, and never out of it.
      const list = stops();
      if (list.length === 0) return;
      consume(e);
      nextStop(list, document.activeElement, e.shiftKey).focus();
    }
  }

  // ----- Library and NAS: what the NAS reading found, and when it last read. ------------------

  let nas = $state<NasStatus | null>(null);
  /** What the local copies take now (Library, Local copies). */
  let copies = $state<LocalCopiesUse | null>(null);
  const copiesNow = $derived(copies && draft ? copiesLine(copies, gbOf(draft.local_copies_gb) ?? draft.local_copies_gb) : null);

  function readCopies() {
    api
      .localCopies()
      .then((c) => (copies = c))
      .catch(() => {});
  }
  let lastRead = $state<string | null>(null);
  /** The library just changed: the count shown is the old library's until the NAS reports. */
  let countStale = $state(false);

  const busy = (x: NasStatus | null) => !!x && (x.looking || x.reading !== null || x.eventsLeft > 0);

  /** The newest time an event's photos were read: one question to the catalog (`nas_last_read`,
   * what events.ts's `lastRead` gives Home from its cards), not Home's whole list. */
  function readLast() {
    api
      .nasLastRead()
      .then((t) => (lastRead = t))
      .catch(() => {});
  }

  // The NAS reading reports for the app's life; the last read is read again when a round ends.
  onMount(() => {
    const sub = api.on<NasStatus>("nas-scan", (s) => {
      const was = nas;
      nas = s;
      // The first report after Look again can still carry the old library's count.
      if (!s.looking) countStale = false;
      if (router.settingsOpen && router.settingsSection === "library" && busy(was) && !busy(s)) readLast();
    });
    return () => {
      sub.then((off) => off());
    };
  });

  $effect(() => {
    if (!open || section !== "library") return;
    untrack(() => {
      api
        .nasStatus()
        .then((s) => (nas = s))
        .catch(() => {});
      readLast();
      readCopies();
    });
  });

  /** What the NAS reading does (Home's line), else when it last read. */
  const nasNote = $derived.by((): { warn: boolean; text: string } | null => {
    if (!nas) return null;
    return nasLine(nas) ?? { warn: false, text: lastRead ? `Last read ${ago(lastRead)}` : "Not read yet" };
  });
  /** The same, for screen readers: only what changes the state (events.ts's rules), not each event
   * read; else when it last read. */
  const nasSaid = $derived(nas ? nasState(nas) || (lastRead ? `Last read ${ago(lastRead)}` : "Not read yet") : "");

  async function lookAgain() {
    if (nas) nas = { ...nas, looking: true, offline: false };
    try {
      await api.lookAgain();
    } catch (e) {
      if (nas) nas = { ...nas, looking: false };
      setNote("library", { ok: false, text: `Pickadee couldn't look again: ${e}` });
    }
  }

  // ----- About: this build's version, and the engine's. --------------------------------------

  let version = $state<string | null>(null);

  $effect(() => {
    if (!open || section !== "about") return;
    return untrack(() => {
      if (inApp && version === null)
        import("@tauri-apps/api/app")
          .then((m) => m.getVersion())
          .then((v) => (version = v))
          .catch(() => {});
      return engine.watch();
    });
  });
  const engineVersion = $derived(engine.status?.engineVersion || null);

  // Updates: the title bar keeps the watch; this reads it, with a minute's tick.
  let aboutNow = $state(Date.now());
  $effect(() => {
    if (!open || section !== "about") return;
    aboutNow = Date.now();
    const t = setInterval(() => (aboutNow = Date.now()), 60_000);
    return () => clearInterval(t);
  });
  const upd = $derived(updateView(update.report, aboutNow));
</script>

<svelte:window onkeydown={key} />

<!-- One status line per form, always there; only its text changes. -->
{#snippet note(form: Form)}
  <span class="note" class:ok={notes[form]?.ok} role="status">{notes[form]?.text ?? ""}</span>
{/snippet}

{#snippet percent(id: string, now: number, label: string | undefined, put: (v: number) => SuggestLines)}
  <input
    class="s-input pc"
    {id}
    type="number"
    step="5"
    min="0"
    max="100"
    aria-label={label}
    data-saved={now}
    value={now}
    onchange={(e) => percentChange(e, now, put)}
  />
{/snippet}

{#snippet folder(id: string, field: Folder, name: string, help: string)}
  {#if draft}
    <div class="s-row">
      <label class="s-row-l" for={id}><b>{name}</b>{#if help}<span>{help}</span>{/if}</label>
      <input class="s-input" {id} type="text" spellcheck="false" data-field={field} bind:value={draft[field]} />
    </div>
  {/if}
{/snippet}

{#if open}
  <div class="veil">
    <div class="back" aria-hidden="true" onclick={close}></div>
    <div class="set" role="dialog" aria-modal="true" aria-labelledby="set-title" tabindex="-1" bind:this={card}>
      <nav class="set-nav" aria-label="Settings sections">
        <h2 class="set-title" id="set-title" tabindex="-1" bind:this={heading}>Settings</h2>
        {#each SETTINGS_SECTIONS as k (k)}
          <button class="set-tab" class:on={section === k} type="button" aria-current={section === k ? "page" : undefined} onclick={() => (router.settingsSection = k)}
            >{LABELS[k]}</button
          >
        {/each}
      </nav>

      <div class="set-main">
        <div class="set-close">
          <kbd class="kbd" aria-hidden="true">Esc</kbd>
          <button class="close-btn" type="button" aria-label="Close Settings" title="Close (Esc)" onclick={close}>
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"
              ><path d="M6 6l12 12M18 6 6 18"></path></svg
            >
          </button>
        </div>

        <div class="set-body" tabindex="-1" bind:this={body}>
          {#if loadError}
            <p class="load-err" role="alert">Pickadee couldn't read its settings: {loadError}</p>
          {/if}
          {#if section === "general"}
            <div class="s-head">
              <h3 class="s-h">General</h3>
              <p class="s-p">How Pickadee looks and names species, and which keepers are denoised.</p>
            </div>
            {#if draft}
              {@const d = draft}
              <div class="s-form">
                <div class="s-row">
                  <div class="s-row-l"><b id="set-accent">Accent</b><span>Current step, buttons and highlights</span></div>
                  <AccentSwatches value={d.accent} labelledby="set-accent" onpick={pick} />
                </div>
                <div class="s-row names-row">
                  <div class="s-row-l">
                    <b id="set-names">Species names</b><span>The first is the main name</span>
                    <span class="sr" role="status">{namesSaid}</span>
                  </div>
                  <SettingsNames order={orderOf(d.species_names)} labelledby="set-names" onchange={namesChange} />
                </div>
                <div class="s-row">
                  <label class="s-row-l" for="set-keep"><b>Keep cut-off</b><span>Eye sharpness in the burst</span></label>
                  <div class="s-line"><span class="gb-in">{@render percent("set-keep", d.suggest.keep_from, undefined, (v) => ({ ...d.suggest, keep_from: v }))} %</span></div>
                </div>
                <div class="s-row">
                  <div class="s-row-l"><b id="set-stars">Stars by sharpness</b></div>
                  <div class="s-line stars-line">
                    <button
                      class="s-switch"
                      class:on={d.suggest.stars_from !== null}
                      type="button"
                      role="switch"
                      aria-checked={d.suggest.stars_from !== null}
                      aria-labelledby="set-stars"
                      onclick={() => linesChange({ ...d.suggest, stars_from: d.suggest.stars_from ? null : [...STARS_START] })}><span class="s-knob"></span></button
                    >
                    {#if d.suggest.stars_from}
                      {@const from = d.suggest.stars_from}
                      {#each from as now, i (i)}
                        <span class="gb-in"
                          ><span class="star" aria-hidden="true">{i + 2}★</span>{@render percent(`set-star-${i + 2}`, now, `${i + 2} stars from, in percent`, (v) => ({
                            ...d.suggest,
                            stars_from: starsWith(from, i, v),
                          }))}{#if i === from.length - 1}%{/if}</span
                        >
                      {/each}
                    {/if}
                  </div>
                </div>
                <div class="s-row">
                  <label class="s-row-l" for="set-iso"><b>ISO cut-off for denoising</b><span>Keepers at or above it are denoised first</span></label>
                  <input
                    class="s-input iso"
                    id="set-iso"
                    type="number"
                    step="100"
                    min="100"
                    max={ISO_MAX}
                    data-field="iso_cutoff"
                    bind:value={d.iso_cutoff}
                    onchange={isoChange}
                  />
                </div>
              </div>
              <div class="s-actions">{@render note("general")}</div>
            {/if}
          {:else if section === "library"}
            <div class="s-head">
              <h3 class="s-h">Library</h3>
            </div>
            {#if draft && saved}
              {@const d = draft}
              <form class="s-fields" onsubmit={(e) => saveFolders(e, "library", ["library", "data"])}>
                <div class="s-form">
                  <div class="s-row lib-row">
                    <label class="s-row-l" for="set-library"><b>Library folder</b><span>The folder your events are in</span></label>
                    <div class="lib-field">
                    <div class="s-line">
                      <input
                        class="s-input"
                        id="set-library"
                        type="text"
                        spellcheck="false"
                        data-field="library"
                        bind:value={d.library}
                        onblur={() => other !== null && looked?.path !== other && look(other)}
                      />
                      {#if nas && !countStale && d.library === saved.library}
                        {#if nas.offline}
                          <span class="found warn">Not reachable</span>
                        {:else}
                          <span class="found"
                            ><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
                              ><path d="M5 12.5l4.5 4.5L19 7.5"></path></svg
                            >{plural(nas.found, "folder")}</span
                          >
                        {/if}
                      {/if}
                    </div>
                    {#if looked && (looking || looked.error || rows.length > 0)}
                      <ul class="s-check" role="status">
                        {#if looking}
                          <li>Looking for your events…{looked.at ? ` ${count(looked.at.done)} of ${count(looked.at.total)}` : ""}</li>
                        {:else if looked.error}
                          <li class="failed">{looked.error}</li>
                        {:else}
                          {#each rows as r (r.kind)}
                            <li>
                              <svg class={r.kind} width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
                                ><path d={TALLY_ICONS[r.kind]}></path></svg
                              >
                              <span><b>{r.strong}</b> {r.rest}{#if r.names}<small>{r.names}</small>{/if}</span>
                            </li>
                          {/each}
                        {/if}
                      </ul>
                    {/if}
                    </div>
                  </div>
                  <div class="s-row">
                    <div class="s-row-l"><b>New event folders</b><span>Named by day and event</span></div>
                    <div class="s-input s-show"><span>2026-10-28_Pyrenees</span></div>
                  </div>
                  {@render folder("set-data", "data", "Data folder", "Catalog, thumbnails and backups on this computer. Read when Pickadee starts")}
                  <!-- How much of this computer's disk the newest events' copies may take; saved at once. -->
                  <div class="s-row">
                    <label class="s-row-l" for="set-copies"><b>Local copies</b><span>The newest events, on this computer</span></label>
                    <div class="s-line">
                      <span class="gb-in">
                        <input
                          class="s-input gb"
                          id="set-copies"
                          type="number"
                          step="1"
                          min={GB_MIN}
                          max={GB_MAX}
                          data-field="local_copies_gb"
                          bind:value={d.local_copies_gb}
                          onchange={gbChange}
                        />
                        GB
                      </span>
                      {#if copiesNow}
                        <span class="in-use">
                          {#if copiesNow.warn}<span class="found low">{copiesNow.warn}</span>{/if}
                          <span class="bar" aria-hidden="true"><span style:width="{Math.round(copiesNow.share * 100)}%"></span></span>
                          <span class="used">{copiesNow.text}</span>
                        </span>
                      {/if}
                    </div>
                  </div>
                  <div class="s-row">
                    <div class="s-row-l">
                      <b>Look for new folders</b><span class:warn={nasNote?.warn}>{nasNote?.text ?? ""}</span>
                      <span class="sr" role="status">{nasSaid}</span>
                    </div>
                    <div class="s-line">
                      <span class="every">Every 10 minutes</span>
                      <button class="s-btn gho" type="button" disabled={nas?.looking} onclick={lookAgain}>{nas?.looking ? "Looking…" : "Look again"}</button>
                    </div>
                  </div>
                  <!-- Pickadee writes every event's sidecars; this turns it off for all. Applies at once. -->
                  <div class="s-row">
                    <div class="s-row-l"><b id="set-sidecars">Write sidecars</b><span>Stars, verdicts and species in XMP files beside the photos</span></div>
                    <div class="s-line">
                      <button
                        class="s-switch"
                        class:on={d.write_sidecars}
                        type="button"
                        role="switch"
                        aria-checked={d.write_sidecars}
                        aria-labelledby="set-sidecars"
                        onclick={sidecarsChange}><span class="s-knob"></span></button
                      >
                    </div>
                  </div>
                  <!-- A card's videos are imported with its photos, into a Video folder beside them; on by default. -->
                  <div class="s-row">
                    <div class="s-row-l"><b id="set-import-videos">Import videos</b><span>Into a Video folder beside the photos</span></div>
                    <div class="s-line">
                      <button
                        class="s-switch"
                        class:on={d.import_videos}
                        type="button"
                        role="switch"
                        aria-checked={d.import_videos}
                        aria-labelledby="set-import-videos"
                        onclick={importVideosChange}><span class="s-knob"></span></button
                      >
                    </div>
                  </div>
                  <!-- After an import, each photo and clip whose library copy reads back the same is removed from the card; on by default. -->
                  <div class="s-row">
                    <div class="s-row-l"><b id="set-clear-card">Clear the card after import</b><span>Photos and videos checked against the library are removed from the card</span></div>
                    <div class="s-line">
                      <button
                        class="s-switch"
                        class:on={d.clear_card_after_import}
                        type="button"
                        role="switch"
                        aria-checked={d.clear_card_after_import}
                        aria-labelledby="set-clear-card"
                        onclick={clearCardChange}><span class="s-knob"></span></button
                      >
                    </div>
                  </div>
                </div>
                <div class="s-actions">
                  <button class="s-btn {anyway ? 'gho' : 'pri'}" type="submit" disabled={looking}>{anyway ? "Use it anyway" : "Save"}</button>{@render note("library")}
                </div>
              </form>
            {/if}
            <SettingsRemoved />
          {:else if section === "handoff"}
            <div class="s-head">
              <h3 class="s-h">Denoise and edit</h3>
              <p class="s-p">Pickadee only reads the editor's library.</p>
            </div>
            {#if draft}
              <form class="s-fields" onsubmit={(e) => saveFolders(e, "handoff", ["dxo_output", "lightroom_library"])}>
                {@render folder("set-dxo-out", "dxo_output", "Denoiser output folder", "Empty: the event folders")}
                {@render folder("set-lrlib", "lightroom_library", "Editor library", "Empty: found by itself")}
                <div class="s-actions"><button class="s-btn pri" type="submit">Save</button>{@render note("handoff")}</div>
              </form>
            {/if}
          {:else if section === "engine"}
            <div class="s-head">
              <h3 class="s-h">Engine and models</h3>
              <p class="s-p">Everything runs on this computer. Nothing is sent anywhere.</p>
            </div>
            <SettingsEngine />
            {#if draft}
              <form class="s-fields" onsubmit={(e) => saveFolders(e, "models", ["models"])}>
                <div class="s-form">
                  {@render folder("set-models", "models", "Models folder", "Models and the species and place lists. Read when Pickadee starts")}
                </div>
                <div class="s-actions"><button class="s-btn pri" type="submit">Save</button>{@render note("models")}</div>
              </form>
            {/if}
          {:else if section === "keys"}
            <div class="s-head">
              <h3 class="s-h">Keyboard</h3>
              <p class="s-p">The keys that work everywhere, then the culling keys.</p>
            </div>
            <SettingsKeys />
          {:else if section === "privacy"}
            <SettingsPrivacy />
          {:else}
            <div class="s-head">
              <h3 class="s-h">About</h3>
              <p class="s-p">
                Pickadee{version ? ` ${version}` : inApp ? "" : " · developer server, mock data"}{engineVersion ? ` · engine ${engineVersion}` : ""}
              </p>
            </div>
            {#if upd.shown}
              <div class="s-form">
                <div class="s-row upd-row">
                  <div class="s-row-l"><b>Updates</b><span>{upd.looked}</span></div>
                  <div class="upd-what" aria-live="polite">
                    <b class:ready={upd.action === "restart"} class:warn={update.report?.state === "failed"} class:quiet={update.report?.state === "current"}>{upd.headline}</b>
                    {#if upd.progress !== null}
                      <span class="upd-bar"><span style="width: {Math.round(upd.progress * 100)}%"></span></span>
                    {:else if upd.detail}
                      <span>{upd.detail}</span>
                    {/if}
                  </div>
                  {#if upd.action === "restart"}
                    <button class="s-btn pri" type="button" disabled={update.restarting} onclick={() => update.restart()}>Restart to update</button>
                  {:else if upd.action === "check"}
                    <button class="s-btn sec" type="button" onclick={() => update.check()}>Check now</button>
                  {/if}
                </div>
              </div>
            {/if}
          {/if}
        </div>
      </div>
    </div>
  </div>
{/if}

<style>
  /* Below the title bar, over the sidebar and the screen. */
  .veil {
    position: absolute;
    inset: var(--titlebar-h) 0 0 0;
    z-index: 30;
    display: flex;
  }
  .back {
    position: absolute;
    inset: 0;
    background: rgba(7, 6, 5, 0.55);
    backdrop-filter: blur(2px);
  }
  .set {
    position: relative;
    margin: 18px auto;
    width: min(1120px, calc(100% - 36px));
    min-height: 0;
    display: grid;
    grid-template-columns: 236px minmax(0, 1fr);
    border-radius: 14px;
    overflow: hidden;
    border: 1px solid var(--line-3);
    background: var(--panel);
    box-shadow: 0 30px 80px rgba(0, 0, 0, 0.6);
  }
  .set:focus {
    outline: none;
  }

  /* The sections. */
  .set-nav {
    min-height: 0;
    overflow-y: auto;
    scrollbar-width: thin;
    scrollbar-color: var(--line-3) transparent;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 18px 10px;
    background: #14110f;
    border-right: 1px solid var(--line);
  }
  .set-title {
    margin: 0 10px 12px;
    font: 600 18px/1 var(--display);
  }
  /* It takes the focus when Settings opens, as the place Tab starts from; it is no control. */
  .set-title:focus {
    outline: none;
  }
  .set-tab {
    flex: none;
    display: flex;
    align-items: center;
    height: 34px;
    padding: 0 10px;
    border-radius: 8px;
    border: 0;
    background: none;
    color: var(--muted);
    font-size: 13px;
    text-align: left;
    cursor: pointer;
  }
  .set-tab:hover {
    background: var(--hover);
    color: var(--text);
  }
  .set-tab.on {
    background: var(--raise);
    color: var(--text);
  }
  .set-tab:focus-visible {
    outline-offset: -2px;
  }
  /* Write sidecars: a switch, applied at once. */
  .s-switch {
    position: relative;
    flex: none;
    width: 40px;
    height: 22px;
    padding: 0;
    border: 1px solid var(--line-3);
    border-radius: 999px;
    background: #241f1b;
    cursor: pointer;
  }
  .s-knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--faint);
    transition: left 0.2s ease;
  }
  .s-switch.on {
    border-color: var(--accent);
    background: var(--accent);
  }
  .s-switch.on .s-knob {
    left: 20px;
    background: var(--ground);
  }

  /* The section, scrolling under the × that stays put. */
  .set-main {
    position: relative;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .set-close {
    position: absolute;
    top: 18px;
    right: 18px;
    z-index: 1;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .kbd {
    font: 500 11px/1 var(--mono);
    color: var(--faint);
    padding: 3px 5px;
    border-radius: 4px;
    border: 1px solid var(--line-3);
    background: var(--card);
    white-space: nowrap;
  }
  .close-btn {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    padding: 0;
    border-radius: 8px;
    border: 0;
    background: none;
    color: var(--muted);
    cursor: pointer;
  }
  .close-btn:hover {
    background: var(--hover);
    color: var(--text);
  }
  .set-body {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    scrollbar-width: thin;
    scrollbar-color: var(--line-3) transparent;
    display: flex;
    flex-direction: column;
    gap: 22px;
    padding: 26px 32px 32px;
  }

  /* Focused from the keys only when it scrolls (see stops()). */
  .set-body:focus-visible {
    outline-offset: -2px;
  }
  .s-head {
    padding-right: 96px;
  }
  .s-h {
    margin: 0;
    font: 600 22px/1.1 var(--display);
  }
  .s-p {
    margin: 4px 0 0;
    color: var(--muted);
    font-size: 13px;
    max-width: 62ch;
  }
  .s-fields {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .s-form {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line-2);
    border-radius: 12px;
    background: var(--card);
  }
  .s-row {
    display: grid;
    grid-template-columns: 220px minmax(0, 1fr);
    gap: 16px;
    align-items: center;
    padding: 14px 16px;
    border-top: 1px solid var(--line);
  }
  .s-row:first-child {
    border-top: 0;
  }
  /* Species names: a list three rows tall, its label level with the first row. */
  .names-row {
    align-items: start;
  }
  .names-row .s-row-l {
    padding-top: 8px;
  }
  .s-row-l {
    line-height: 1.35;
  }
  .s-row-l b {
    display: block;
    font-weight: 600;
    font-size: 13px;
  }
  .s-row-l span {
    display: block;
    margin-top: 2px;
    font-size: 12px;
    color: var(--faint);
  }
  .s-row-l span.warn {
    color: var(--reject);
  }
  .s-line {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }
  .s-line .s-input {
    flex: 1 1 auto;
  }
  .s-input {
    box-sizing: border-box;
    width: 100%;
    min-width: 0;
    height: 34px;
    padding: 0 10px;
    border-radius: 8px;
    border: 1px solid var(--line-3);
    background: var(--ground);
    color: var(--text);
    font: 12.5px/1 var(--mono);
  }
  .s-input:focus {
    border-color: color-mix(in srgb, var(--accent) 60%, var(--line-3));
    outline: none;
  }
  .s-input.iso {
    width: 120px;
  }
  .s-input.gb {
    width: 76px;
  }
  .s-input.pc {
    width: 64px;
  }
  /* On one line at 1024 px. */
  .stars-line {
    flex-wrap: wrap;
    gap: 8px;
    min-height: 34px;
  }
  .stars-line .gb-in {
    gap: 5px;
  }
  .stars-line .pc {
    width: 52px;
  }
  .star {
    white-space: nowrap;
  }
  .gb-in {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    color: var(--muted);
    font-size: 13px;
  }
  .in-use {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    margin-left: auto;
    min-width: 0;
  }
  .bar {
    position: relative;
    display: block;
    flex: 0 1 120px;
    min-width: 40px;
    height: 6px;
    border-radius: 999px;
    background: var(--line-3);
    overflow: hidden;
  }
  .bar span {
    position: absolute;
    inset: 0 auto 0 0;
    border-radius: 999px;
    background: var(--accent);
  }
  .used {
    color: var(--text);
    font-size: 13px;
    white-space: nowrap;
  }
  .found.low {
    color: var(--low);
  }
  /* Another library folder typed: where the events are, under the field. */
  .lib-row {
    align-items: start;
  }
  .lib-field {
    min-width: 0;
  }
  .s-check {
    list-style: none;
    margin: 10px 0 0;
    padding: 5px 12px;
    border-radius: 8px;
    background: var(--ground);
    border: 1px solid var(--line);
  }
  .s-check li {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 7px 0;
    font-size: 13px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .s-check li.failed {
    color: var(--reject);
  }
  .s-check svg {
    flex: none;
    margin-top: 3px;
  }
  .s-check svg.same {
    color: var(--ok);
  }
  .s-check svg.elsewhere {
    color: var(--accent);
  }
  .s-check svg.missing {
    color: var(--reject);
  }
  .s-check b {
    font-weight: 600;
    color: var(--text);
  }
  .s-check small {
    display: block;
    margin-top: 1px;
    font-size: 12px;
    color: var(--faint);
  }
  /* "Use it anyway" stays where Save was. */
  .s-actions .s-btn.gho {
    margin-left: 0;
  }
  /* A value shown, not edited: the new folders' names. */
  .s-show {
    display: flex;
    align-items: center;
    color: var(--muted);
  }
  .s-show span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .found {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--ok);
    font: 500 12px/1 var(--font);
    white-space: nowrap;
  }
  .found.warn {
    color: var(--reject);
  }
  .every {
    color: var(--text);
    font-size: 13px;
  }
  .s-actions {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .load-err {
    margin: 0;
    padding-right: 96px;
    color: var(--reject);
  }
  .s-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    height: 34px;
    padding: 0 16px;
    border-radius: 9px;
    border: 1px solid transparent;
    font-weight: 600;
    font-size: 13px;
    white-space: nowrap;
    cursor: pointer;
  }
  .s-btn.pri {
    background: var(--accent);
    color: var(--ground);
  }
  /* About's Check now, as drawn: a quiet filled button. */
  .s-btn.sec {
    background: var(--hover);
    color: var(--text);
    border-color: var(--line-3);
  }
  .s-btn.sec:hover {
    filter: brightness(1.15);
  }
  /* About's Updates row: label, what Pickadee knows, its button. */
  .upd-row {
    grid-template-columns: 220px minmax(0, 1fr) auto;
  }
  .upd-what {
    min-width: 0;
    line-height: 1.35;
  }
  .upd-what b {
    display: block;
    font-weight: 600;
    font-size: 13px;
  }
  .upd-what b.ready {
    color: var(--accent);
  }
  /* Up to date: said quietly. */
  .upd-what b.quiet {
    font-weight: 400;
    color: var(--muted);
  }
  .upd-what b.warn {
    color: var(--reject);
  }
  .upd-what > span:not(.upd-bar) {
    display: block;
    margin-top: 2px;
    font-size: 12px;
    color: var(--muted);
  }
  .upd-bar {
    position: relative;
    display: block;
    margin-top: 8px;
    height: 4px;
    border-radius: 2px;
    background: var(--line-2);
    overflow: hidden;
  }
  .upd-bar > span {
    position: absolute;
    inset: 0 auto 0 0;
    background: var(--accent);
  }
  .s-btn.pri:hover {
    filter: brightness(1.07);
  }
  .s-btn.gho {
    margin-left: auto;
    background: transparent;
    color: var(--text);
    border-color: var(--line-3);
  }
  .s-btn.gho:hover:not(:disabled) {
    background: var(--hover);
  }
  .s-btn:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .note {
    font-size: 13px;
    color: var(--reject);
  }
  .note.ok {
    color: var(--ok);
    font-weight: 600;
  }
</style>
