<script lang="ts">
  // The first run (plan shell-a): a fresh install (no config file, no event in its catalog) opens
  // here, below the bare title bar, instead of the sidebar and the screen. A photo on the left
  // (`ui/public/firstrun/`; without the file, a plain panel with the eye mark, the same size), the
  // step on the right under a four-segment bar:
  // 0 Welcome: three promises. "Set up Pickadee".
  // 1 Library: the library folder Pickadee would use (the settings, developer folders applied), checked
  //   with probe_library: only the folder shown, when the step shows and after each change (Change
  //   opens it for editing; Enter or leaving the field checks it). An unreachable folder doesn't
  //   stop Continue: the library's drive may be asleep. Then the data folder.
  // 2 This computer: the engine's rows, as in Settings → Engine and models.
  // 3 Culling: the ISO cut-off and the accent, which applies at once. Continue saves it all (finish_first_run), which starts finding the events.
  // 4 Ready: the NAS reading, then three things to do next. "Go to Events" shows the shell.
  // Back goes one step back on steps 1 to 3. Rules and words are in lib/firstrun.ts. On the dev
  // server `?firstrun=<step>` opens on a step.
  import { onMount, tick, untrack } from "svelte";
  import * as api from "../lib/api";
  import { inApp } from "../lib/api";
  import type { LibraryProbe, NasStatus, Settings } from "../lib/api";
  import { chipOf, webgl } from "../lib/engine";
  import { engine } from "../lib/engine.svelte";
  import { foundLine, photoOf, PHOTOS, problem, readyOf, segments, STEPS } from "../lib/firstrun";
  import { ISO_MAX, isoOf } from "../lib/iso";
  import { applyAccent } from "../lib/router.svelte";
  import AccentSwatches from "../components/AccentSwatches.svelte";
  import BulbulMark from "../components/BulbulMark.svelte";
  import SettingsEngine from "../components/SettingsEngine.svelte";

  let { ondone }: { ondone: () => void } = $props();

  const asked = inApp ? 0 : Number(new URLSearchParams(location.search).get("firstrun"));
  let step = $state(Number.isInteger(asked) ? Math.max(0, Math.min(STEPS.length, asked)) : 0);

  // ----- The settings: as Pickadee would use them, then as chosen. -------------------------------

  let draft = $state<Settings | null>(null);
  let loadError = $state<string | null>(null);
  /** Why Continue didn't go on. */
  let error = $state<string | null>(null);
  let saving = $state(false);

  // ----- The photos: each asked for once; a missing one leaves the plain panel. ---------------

  let photos = $state<Record<string, "loaded" | "missing">>({});
  const photo = $derived(photoOf(step));
  const shown = $derived(photos[photo.file] === "loaded");

  // ----- The NAS reading, for the Ready step: every report from the first run's end. ----------

  let nas = $state<NasStatus | null>(null);
  let listening: Promise<unknown> = Promise.resolve();

  /** The status now, once listening (so no report is missed), when it says the reading has
   * begun: before that it is the defaults, which would read as an empty library. */
  function readStatus() {
    listening
      .then(() => api.nasStatus())
      .then((s) => {
        if (!nas && (s.looking || s.offline || s.reading !== null || s.eventsTotal > 0 || s.found > 0)) nas = s;
      })
      .catch(() => {});
  }

  onMount(() => {
    const preloads = PHOTOS.map((p) => {
      const img = new Image();
      img.onload = () => (photos[p.file] = "loaded");
      img.onerror = () => (photos[p.file] = "missing");
      img.src = `/firstrun/${p.file}`;
      return img;
    });
    api.settings().then(
      (s) => {
        draft = { ...s };
        applyAccent(s.accent);
      },
      (e) => (loadError = String(e)),
    );
    const sub = api.on<NasStatus>("nas-scan", (s) => (nas = s));
    listening = sub.catch(() => {});
    if (step === STEPS.length) readStatus();
    return () => {
      for (const img of preloads) img.onload = img.onerror = null;
      sub.then((off) => off()).catch(() => {});
    };
  });

  // ----- Moving through the steps. ------------------------------------------------------------

  let heading = $state<HTMLElement | null>(null);
  let form = $state<HTMLFormElement | null>(null);

  /** Enter on the heading of a step with nothing to fill in (the welcome, This computer, Ready), where
   * each step puts the focus, continues. */
  function headingKey(e: KeyboardEvent) {
    if (e.key !== "Enter" || e.target !== heading || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
    if (step !== 0 && step !== 2 && step !== STEPS.length) return;
    e.preventDefault();
    form?.requestSubmit();
  }

  // Each step starts with the focus on its heading, for the keys and screen readers.
  $effect(() => {
    void step;
    untrack(() => tick().then(() => heading?.focus()));
  });

  async function next(e: SubmitEvent) {
    e.preventDefault();
    if (saving) return;
    error = null;
    if (step === 0) {
      step = 1;
      return;
    }
    if (step === STEPS.length) {
      ondone();
      return;
    }
    if (!draft) return;
    const why = problem(step, draft);
    if (why) {
      error = why;
      return;
    }
    if (step < 3) step++;
    else await finish(draft);
  }

  function back() {
    error = null;
    if (step > 0 && step < STEPS.length) step--;
  }

  /** Saves and applies the settings; the NAS reading starts. */
  async function finish(d: Settings) {
    const settings: Settings = {
      ...d,
      library: d.library.trim(),
      data: d.data.trim(),
      iso_cutoff: isoOf(d.iso_cutoff) ?? d.iso_cutoff,
    };
    saving = true;
    try {
      await api.finishFirstRun(settings);
      draft = settings;
      step = STEPS.length;
      readStatus();
    } catch (err) {
      // Whole sentences from the app ("Pickadee can't use …", "Pickadee couldn't save its settings: …").
      error = String(err);
    } finally {
      saving = false;
    }
  }

  // ----- Library: the folder shown, checked. --------------------------------------------------

  let editing = $state(false);
  let libraryField = $state<HTMLInputElement | null>(null);
  /** The folder last checked, and what the check found. */
  let probed = $state<{ path: string; result: LibraryProbe | "checking" } | null>(null);
  /** Counts the checks: only the latest one's answer lands. */
  let checks = 0;

  /** Checks `path`, once (`again` checks it anew, but not while a check of it is still running),
   * so a gesture that both leaves the field and presses Check asks once. */
  async function check(path: string, again = false) {
    const p = path.trim();
    if (!p) {
      checks++;
      probed = null;
      return;
    }
    if (probed?.path === p && (!again || probed.result === "checking")) return;
    const mine = ++checks;
    probed = { path: p, result: "checking" };
    let result: LibraryProbe;
    try {
      result = await api.probeLibrary(p);
    } catch {
      result = { reachable: false, folders: 0 };
    }
    if (mine === checks) probed = { path: p, result };
  }

  // The folder Pickadee would use is checked when the step shows. Its field is read untracked: a
  // folder being typed is checked on Enter, on leaving the field or with Check, never a keystroke
  // at a time (a half-typed network path would be asked for).
  $effect(() => {
    if (step !== 1 || !draft) return;
    untrack(() => draft && check(draft.library));
  });

  /** The line about the folder shown; one typed and not checked yet says so. Before the first
   * check (the step's effect starts it) it reads as being checked. */
  const found = $derived.by(() => {
    const path = draft?.library.trim() ?? "";
    return foundLine(!path ? null : !probed ? "checking" : probed.path === path ? probed.result : "unchecked");
  });

  async function change() {
    if (!editing) {
      editing = true;
      await tick();
      libraryField?.focus();
      libraryField?.select();
    } else if (draft) check(draft.library, true);
  }

  function libraryKey(e: KeyboardEvent) {
    // Enter checks the folder typed; it doesn't leave the step.
    if (e.key === "Enter" && draft) {
      e.preventDefault();
      check(draft.library);
    }
  }

  // ----- This computer and Ready. -------------------------------------------------------------------

  const gl = webgl();
  const pc = $derived(chipOf(engine.status, gl));
  const started = $derived(engine.status?.device != null);
  const ready = $derived(readyOf(nas));
  const bar = $derived(segments(step));
</script>

<svelte:window onkeydown={headingKey} />

<div class="ob">
  <figure class="ob-img" class:photo={shown}>
    <span class="ob-mark"><BulbulMark size={88} /></span>
    {#if shown}
      <img src={`/firstrun/${photo.file}`} alt="" style:object-position={photo.focus} />
      <figcaption>{photo.caption}</figcaption>
    {/if}
  </figure>

  <form class="ob-main" onsubmit={next} novalidate bind:this={form}>
    <ol class="ob-steps" aria-label="Setup">
      {#each STEPS as label, i (label)}
        <li class={bar[i]} aria-current={bar[i] === "cur" ? "step" : undefined}><i></i>{label}</li>
      {/each}
    </ol>

    <div class="ob-body">
      <div class="ob-inner">
        {#if loadError}
          <p class="ob-err" role="alert">Pickadee couldn't read its settings: {loadError}</p>
        {/if}

        {#if step === 0}
          <span class="ob-eye">Welcome to Pickadee</span>
          <h1 class="ob-h" tabindex="-1" bind:this={heading}>Your wildlife frames, sorted on this computer.</h1>
          <p class="ob-p">
            Pickadee finds the animal and its eye in every frame, suggests keepers and rejects, and moves nothing until you confirm. Setup takes about two minutes.
          </p>
          <ul class="prom">
            <li>
              {@render okMark("accent")}
              <div class="prom-t">Never deletes a photo<span>Confirmed rejects go to a _Rejects folder inside their event.</span></div>
            </li>
            <li>
              {@render okMark("accent")}
              <div class="prom-t">Reads your photos without changing them</div>
            </li>
            <li>
              {@render okMark("accent")}
              <div class="prom-t">Runs on this computer<span>The detector, eye and species models need no internet.</span></div>
            </li>
          </ul>
        {:else if step === 1}
          <span class="ob-eye">Step 1 of 3</span>
          <h1 class="ob-h" tabindex="-1" bind:this={heading}>Where are your events?</h1>
          <p class="ob-p">Pickadee reads the event folders in your library, names and photo headers, in the background and newest first. It changes nothing there.</p>
          {#if draft}
            {@const d = draft}
            <div class="form">
              <div class="frow">
                <label class="frow-l" for="ob-library"><b>Library</b><span>The folder that holds your events</span></label>
                <div class="line">
                  <input
                    class="input"
                    id="ob-library"
                    type="text"
                    spellcheck="false"
                    readonly={!editing && d.library.trim() !== ""}
                    oninput={() => (editing = true)}
                    title={d.library}
                    bind:this={libraryField}
                    bind:value={d.library}
                    onchange={() => check(d.library)}
                    onkeydown={libraryKey}
                  />
                  <button class="btn-s" type="button" onmousedown={(e) => e.preventDefault()} onclick={change}>{editing ? "Check" : "Change"}</button>
                </div>
              </div>
              <div class="frow">
                <div class="frow-l"><b>Found</b><span>At the top of the library</span></div>
                <div class="found {found?.tone ?? ''}" role="status">
                  {#if found?.tone === "ok"}{@render okMark("plain")}{/if}{found?.text ?? ""}
                </div>
              </div>
              <div class="frow">
                <label class="frow-l" for="ob-data"
                  ><b>Data folder</b><span>The catalog, on this computer</span></label
                >
                <input class="input" id="ob-data" type="text" spellcheck="false" bind:value={d.data} />
              </div>
            </div>
          {/if}
        {:else if step === 2}
          <span class="ob-eye">Step 2 of 3</span>
          <h1 class="ob-h" tabindex="-1" bind:this={heading}>
            {!engine.loaded ? "Checking this computer…" : pc.warn ? "This computer needs a look." : "This computer is ready."}
          </h1>
          <p class="ob-p">
            {started
              ? "Pickadee checked the graphics card and the models it needs."
              : "Pickadee checked the graphics card for raw viewing. The engine loads its models when your first photos arrive."}
            Settings shows this again, under Engine and models.
          </p>
          <SettingsEngine idle="Nothing to analyse yet. It starts with your first photos." />
        {:else if step === 3}
          <span class="ob-eye">Step 3 of 3</span>
          <h1 class="ob-h" tabindex="-1" bind:this={heading}>How you cull.</h1>
          <p class="ob-p">Two choices now. Everything else is in Settings.</p>
          {#if draft}
            {@const d = draft}
            <div class="form">
              <div class="frow">
                <label class="frow-l" for="ob-iso"><b>ISO cut-off for denoising</b><span>Keepers at or above it are denoised first</span></label>
                <input class="input iso" id="ob-iso" type="number" step="100" min="100" max={ISO_MAX} bind:value={d.iso_cutoff} />
              </div>
              <div class="frow">
                <div class="frow-l"><b id="ob-accent">Accent</b><span>Current step, buttons and highlights</span></div>
                <AccentSwatches
                  value={d.accent}
                  labelledby="ob-accent"
                  onpick={(color) => {
                    d.accent = color;
                    applyAccent(color);
                  }}
                />
              </div>
            </div>
          {/if}
        {:else}
          <span class="ob-eye">All set</span>
          <h1 class="ob-h" tabindex="-1" bind:this={heading}>{ready.title}</h1>
          <span class="sr" role="status">{ready.title}</span>
          <p class="ob-p" class:warn={ready.warn}>{ready.text}</p>
          {#if ready.done !== null}
            <div class="prog" aria-hidden="true"><i style:width={`${Math.round(ready.done * 1000) / 10}%`}></i></div>
          {/if}
          <div class="next">
            <div>
              <b>Open an event</b><span>Your events are listed by year. Opening one starts its analysis.</span><kbd class="kbd">Ctrl K</kbd>
            </div>
            <div>
              <b>Insert a card</b><span>Pickadee offers to import it into a new event or join one.</span><kbd class="kbd">E:</kbd>
            </div>
          </div>
        {/if}
      </div>
    </div>

    <div class="ob-foot">
      {#if step > 0 && step < STEPS.length}
        <button class="skip" type="button" onclick={back} disabled={saving}>Back</button>
      {/if}
      <span class="ob-err" role="alert">{error ?? ""}</span>
      <button class="btn btn-primary go" type="submit" disabled={saving || (step > 0 && step < STEPS.length && !draft)}>
        {step === 0 ? "Set up Pickadee" : step === STEPS.length ? "Go to Events" : saving ? "Saving…" : "Continue"}
      </button>
    </div>
  </form>
</div>

{#snippet okMark(kind: "accent" | "plain")}
  <span class="tick {kind}" aria-hidden="true"
    ><svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"
      ><path d="M5 12.5l4.5 4.5L19 7.5"></path></svg
    ></span
  >
{/snippet}

<style>
  /* The photo, then the step: the mockup's 560 px panel, narrower in a smaller window. */
  .ob {
    flex: 1 1 0;
    min-height: 0;
    display: grid;
    grid-template-columns: clamp(320px, 39vw, 560px) minmax(0, 1fr);
  }
  .ob-img {
    position: relative;
    margin: 0;
    overflow: hidden;
    display: grid;
    place-items: center;
    background: var(--card);
    border-right: 1px solid var(--line);
  }
  .ob-img.photo {
    background: #070605;
    border-right-color: transparent;
  }
  .ob-img img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .ob-img figcaption {
    position: absolute;
    left: 20px;
    bottom: 20px;
    padding: 7px 12px;
    border-radius: 999px;
    background: rgba(14, 12, 11, 0.8);
    backdrop-filter: blur(6px);
    font-size: 12px;
    color: var(--muted);
  }

  .ob-main {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding: 40px clamp(32px, 4.5vw, 64px) 32px;
  }
  .ob-steps {
    flex: none;
    display: flex;
    gap: 8px;
    list-style: none;
    margin: 0 0 40px;
    padding: 0;
    max-width: 600px;
  }
  .ob-steps li {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 8px;
    font-size: 12px;
    font-weight: 600;
    color: var(--faint);
  }
  .ob-steps li i {
    display: block;
    height: 4px;
    border-radius: 9px;
    background: var(--line-2);
  }
  .ob-steps li.done i {
    background: color-mix(in srgb, var(--accent) 50%, var(--ground));
  }
  .ob-steps li.cur i {
    background: var(--accent);
    box-shadow: 0 0 12px color-mix(in srgb, var(--accent) 45%, transparent);
  }
  .ob-steps li.cur,
  .ob-steps li.done {
    color: var(--text);
  }
  /* The step scrolls between the bar and the buttons when the window is short. */
  .ob-body {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    scrollbar-width: thin;
    scrollbar-color: var(--line-3) transparent;
    margin: 0 -12px;
    padding: 0 12px 16px;
  }
  .ob-inner {
    display: flex;
    flex-direction: column;
    gap: 20px;
    max-width: 600px;
  }
  .ob-eye {
    font: 600 11px/1 var(--font);
    letter-spacing: 0.1em;
    text-transform: uppercase;
    color: var(--accent);
  }
  .ob-h {
    margin: 0;
    font: 600 40px/1.05 var(--display);
    letter-spacing: -0.025em;
    text-wrap: balance;
  }
  .ob-h:focus {
    outline: none;
  }
  .ob-p {
    margin: 0;
    color: var(--muted);
    font-size: 15px;
    line-height: 1.55;
    max-width: 54ch;
  }
  .ob-p.warn {
    color: var(--reject);
  }
  .ob-foot {
    flex: none;
    display: flex;
    align-items: center;
    gap: 12px;
    padding-top: 24px;
    border-top: 1px solid var(--line);
    max-width: 600px;
  }
  .skip {
    padding: 8px 0;
    border: 0;
    background: none;
    color: var(--faint);
    font-size: 13px;
    cursor: pointer;
  }
  .skip:hover:not(:disabled) {
    color: var(--text);
  }
  .ob-err {
    flex: 1;
    min-width: 0;
    margin: 0;
    color: var(--reject);
    font-size: 13px;
  }
  .go {
    padding: 0 22px;
    font-size: 14px;
  }
  .go:disabled {
    opacity: 0.6;
    cursor: default;
  }

  /* Welcome: the promises. */
  .prom {
    list-style: none;
    margin: 4px 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .prom li {
    display: flex;
    gap: 12px;
    align-items: flex-start;
    font-size: 14px;
  }
  .prom-t span {
    display: block;
    color: var(--muted);
    font-size: 13px;
  }
  .tick {
    flex: none;
    display: grid;
    place-items: center;
    border-radius: 50%;
  }
  .tick.accent {
    width: 22px;
    height: 22px;
    margin-top: 1px;
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    color: var(--accent);
  }
  .tick.plain {
    color: var(--ok);
  }

  /* Library and Culling: Settings' rows. */
  .form {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line-2);
    border-radius: 12px;
    background: var(--card);
  }
  .frow {
    display: grid;
    grid-template-columns: 190px minmax(0, 1fr);
    gap: 16px;
    align-items: center;
    padding: 14px 16px;
    border-top: 1px solid var(--line);
  }
  .frow:first-child {
    border-top: 0;
  }
  .frow-l {
    line-height: 1.35;
  }
  .frow-l b {
    display: block;
    font-weight: 600;
    font-size: 13px;
  }
  .frow-l span {
    display: block;
    margin-top: 2px;
    font-size: 12px;
    color: var(--faint);
  }
  .line {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .input {
    box-sizing: border-box;
    flex: 1 1 auto;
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
  .input:focus {
    border-color: color-mix(in srgb, var(--accent) 60%, var(--line-3));
    outline: none;
  }
  .input[readonly] {
    color: var(--muted);
  }
  .input.iso {
    width: 120px;
  }
  .btn-s {
    flex: none;
    height: 34px;
    padding: 0 14px;
    border-radius: 8px;
    border: 1px solid var(--line-3);
    background: transparent;
    color: var(--text);
    font-weight: 600;
    font-size: 13px;
    cursor: pointer;
  }
  .btn-s:hover {
    background: var(--hover);
  }
  .found {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 18px;
    color: var(--ok);
    font: 500 12.5px/1.3 var(--font);
  }
  .found.warn {
    color: var(--reject);
  }
  .found.wait {
    color: var(--faint);
  }
  .choice {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  /* Real radios, drawn as the mockup's: the circle is the span beside the hidden input. */
  .opt {
    position: relative;
    display: flex;
    gap: 12px;
    align-items: flex-start;
    padding: 12px 14px;
    border-radius: 10px;
    border: 1px solid var(--line-2);
    background: var(--card);
  }
  .radio {
    flex: none;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    margin-top: 1px;
    box-sizing: border-box;
    border-radius: 50%;
    border: 1.5px solid var(--line-3);
  }
  .opt-t span {
    font-size: 12.5px;
    color: var(--muted);
  }

  /* Ready: the reading, then what to do next. */
  .prog {
    height: 6px;
    border-radius: 9px;
    background: var(--line-2);
    overflow: hidden;
  }
  .prog i {
    display: block;
    height: 100%;
    border-radius: 9px;
    background: var(--accent);
    transition: width 0.4s ease;
  }
  .next {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }
  .next div {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 14px;
    border: 1px solid var(--line-2);
    border-radius: 12px;
    background: var(--card);
  }
  .next b {
    font: 600 14px/1.2 var(--display);
  }
  .next span {
    font-size: 12.5px;
    color: var(--muted);
  }
  .kbd {
    align-self: flex-start;
    margin-top: auto;
    font: 500 11px/1 var(--mono);
    color: var(--faint);
    padding: 3px 5px;
    border-radius: 4px;
    border: 1px solid var(--line-3);
    background: var(--ground);
    white-space: nowrap;
  }

  /* A short window (700 px is the smallest): the step keeps its parts closer, so each fits
     without scrolling. */
  @media (max-height: 760px) {
    .ob-main {
      padding-top: 24px;
      padding-bottom: 20px;
    }
    .ob-steps {
      margin-bottom: 22px;
    }
    .ob-h {
      font-size: 32px;
    }
    .ob-inner {
      gap: 14px;
    }
    .ob-body {
      padding-bottom: 8px;
    }
    .ob-foot {
      padding-top: 16px;
    }
    .frow {
      padding-top: 11px;
      padding-bottom: 11px;
    }
    .opt {
      padding-top: 10px;
      padding-bottom: 10px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .prog i {
      transition: none;
    }
  }
</style>
