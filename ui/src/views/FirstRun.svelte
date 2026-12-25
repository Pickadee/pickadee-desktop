<script lang="ts">
  // The first run (plan shell-a): a fresh install (no config file, no event in its catalog) opens
  // here, below the bare title bar, instead of the sidebar and the screen. A photo on the left, the
  // step on the right under a three-segment bar:
  // 0 Welcome: three promises, and the models' download, ticked. "Set up Pickadee" starts it.
  // 1 Library: the library folder Pickadee would use (the settings, developer folders applied), checked
  //   with probe_library when the step shows, when one is picked, and on Enter or leaving the field.
  //   An unreachable folder doesn't stop Continue: the library's drive may be asleep. Then the data folder.
  // 2 Culling: the ISO cut-off and the accent, which applies at once. Continue saves it all
  //   (finish_first_run), which starts finding the events.
  // 3 Ready: the NAS reading, then two things to do next. "Go to Events" shows the shell.
  // The download runs meanwhile, above the buttons (ModelsProgress), and the photo shows what each part
  // of the models finds as it lands (SetupPhoto). Nothing waits for it.
  // Back goes one step back on steps 1 and 2. Rules and words are in lib/firstrun.ts. On the dev
  // server `?firstrun=<step>` opens on a step.
  import { onMount, tick, untrack } from "svelte";
  import * as api from "../lib/api";
  import { inApp } from "../lib/api";
  import type { LibraryProbe, NasStatus, Settings } from "../lib/api";
  import { foundLine, problem, readyOf, segments, STEPS } from "../lib/firstrun";
  import { ISO_MAX, isoOf } from "../lib/iso";
  import { shows, sizeOf, waiting } from "../lib/models";
  import { models } from "../lib/models.svelte";
  import { fill, run } from "../lib/app.svelte";
  import { applyAccent } from "../lib/router.svelte";
  import AccentSwatches from "../components/AccentSwatches.svelte";
  import ModelsProgress from "../components/ModelsProgress.svelte";
  import SetupPhoto from "../components/SetupPhoto.svelte";

  let { ondone }: { ondone: () => void } = $props();

  const asked = inApp ? 0 : Number(new URLSearchParams(location.search).get("firstrun"));
  let step = $state(Number.isInteger(asked) ? Math.max(0, Math.min(STEPS.length, asked)) : 0);

  // ----- The settings: as Pickadee would use them, then as chosen. -------------------------------

  let draft = $state<Settings | null>(null);
  let loadError = $state<string | null>(null);
  /** Why Continue didn't go on. */
  let error = $state<string | null>(null);
  let saving = $state(false);

  // ----- The models: offered on the welcome, unless they are here already. ----------------------

  let want = $state(true);
  const offered = $derived(!!models.report?.enabled && models.report.state !== "ready");
  /** Shown from the first step on, when the user wants them. */
  const downloading = $derived(waiting(models.report));
  /** The download began in this setup: its end shows too. */
  let began = $state(false);
  $effect(() => {
    if (downloading) began = true;
  });
  const seen = $derived(step > 0 ? shows(models.report) : { animal: false, species: false, search: false });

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
    api.settings().then(
      (s) => {
        draft = { ...s };
        applyAccent(s.accent);
      },
      (e) => (loadError = String(e)),
    );
    const sub = api.on<NasStatus>("nas-scan", (s) => (nas = s));
    listening = sub.catch(() => {});
    const unwatch = models.watch();
    if (step === STEPS.length) readStatus();
    return () => {
      unwatch();
      sub.then((off) => off()).catch(() => {});
    };
  });

  // ----- Moving through the steps. ------------------------------------------------------------

  let heading = $state<HTMLElement | null>(null);
  let form = $state<HTMLFormElement | null>(null);

  /** Enter on the heading of a step with nothing to fill in (the welcome, Ready), where
   * each step puts the focus, continues. */
  function headingKey(e: KeyboardEvent) {
    if (e.key !== "Enter" || e.target !== heading || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
    if (step !== 0 && step !== STEPS.length) return;
    e.preventDefault();
    form?.requestSubmit();
  }

  // Each step starts with the focus on its heading, for the keys and screen readers.
  $effect(() => {
    void step;
    untrack(() => tick().then(() => heading?.focus()));
  });

  // What the app's commands do here (appcommands.ts). Each says why it did nothing.
  async function next(): Promise<string | null> {
    if (saving) return "Pickadee is saving its settings.";
    error = null;
    if (step === 0) {
      if (offered && want) run("models.download");
      step = 1;
      return null;
    }
    if (step === STEPS.length) {
      ondone();
      return null;
    }
    if (!draft) return "Pickadee is still reading its settings.";
    const why = problem(step, draft);
    if (why) return (error = why);
    if (step < 2) step++;
    else await finish(draft);
    return error;
  }

  function back(): string | null {
    if (saving || step === 0 || step === STEPS.length) return "There is no step to go back to.";
    error = null;
    step--;
    return null;
  }

  /** On the settings, once they are read. */
  async function withDraft(job: (d: Settings) => unknown): Promise<string | null> {
    if (!draft) return "Pickadee is still reading its settings.";
    await job(draft);
    return null;
  }

  onMount(() =>
    fill("setup", {
      next,
      back,
      models: (on) => (want = on),
      folder: (which, path) =>
        withDraft((d) => {
          d[which] = path;
          if (which === "library") return check(path, true);
        }),
      browse,
      iso: (iso) => withDraft((d) => (d.iso_cutoff = iso)),
      accent: (color) =>
        withDraft((d) => {
          d.accent = color;
          applyAccent(color);
        }),
    }),
  );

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

  /** The folder last checked, and what the check found. */
  let probed = $state<{ path: string; result: LibraryProbe | "checking" } | null>(null);
  /** Counts the checks: only the latest one's answer lands. */
  let checks = 0;

  /** Checks `path`, once (`again` checks it anew, but not while a check of it is still running),
   * so Enter after leaving the field asks once. */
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
  // folder being typed is checked on Enter, on leaving the field or when picked, never a keystroke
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

  /** The system's folder dialog, for the library or the data folder. */
  async function browse(field: "library" | "data"): Promise<string | null> {
    error = null;
    try {
      const picked = await api.exportFolder();
      if (!picked || !draft) return "No folder was chosen.";
      draft[field] = picked;
      if (field === "library") check(picked, true);
      return null;
    } catch (e) {
      return (error = String(e));
    }
  }

  function libraryKey(e: KeyboardEvent) {
    // Enter checks the folder typed; it doesn't leave the step.
    if (e.key === "Enter" && draft) {
      e.preventDefault();
      check(draft.library, true);
    }
  }

  // ----- Ready. ----------------------------------------------------------------------------------

  const ready = $derived(readyOf(nas));
  const bar = $derived(segments(step));
</script>

<svelte:window onkeydown={headingKey} />

<div class="ob">
  <SetupPhoto {...seen} />

  <form class="ob-main" onsubmit={(e) => (e.preventDefault(), run("setup.next"))} novalidate bind:this={form}>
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
            Pickadee finds the animal and its eye in every frame, suggests keepers and rejects, and moves nothing until you confirm.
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
              <div class="prom-t">Your photos stay on this computer</div>
            </li>
          </ul>
          {#if offered && models.report}
            <label class="get">
              <input class="sr" type="checkbox" checked={want} onchange={(e) => run("setup.models", { on: e.currentTarget.checked })} />
              <span class="get-box" aria-hidden="true"
                ><svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"
                  ><path d="M5 12.5l4.5 4.5L19 7.5"></path></svg
                ></span
              >
              <b>Download the models while I set up</b>
              <span class="get-size">{sizeOf(models.report.total - models.report.done)}</span>
            </label>
          {/if}
        {:else if step === 1}
          <span class="ob-eye">Step 1 of 2</span>
          <h1 class="ob-h" tabindex="-1" bind:this={heading}>Where are your events?</h1>
          {#if draft}
            {@const d = draft}
            <div class="form">
              <div class="frow">
                <label class="frow-l" for="ob-library"><b>Library</b><span>Your events' folder</span></label>
                <div class="line">
                  <input
                    class="input"
                    id="ob-library"
                    type="text"
                    spellcheck="false"
                    title={d.library}
                    bind:value={d.library}
                    onchange={() => check(d.library)}
                    onkeydown={libraryKey}
                  />
                  <button class="btn-s" type="button" aria-label="Browse for the library" onclick={() => run("setup.folder", { which: "library" })}>Browse…</button>
                </div>
              </div>
              <div class="frow">
                <div class="frow-l"><b>Found</b><span>In the library</span></div>
                <div class="found {found?.tone ?? ''}" role="status">
                  {#if found?.tone === "ok"}{@render okMark("plain")}{/if}{found?.text ?? ""}
                </div>
              </div>
              <div class="frow">
                <label class="frow-l" for="ob-data"><b>Data folder</b><span>On this computer</span></label>
                <div class="line">
                  <input class="input" id="ob-data" type="text" spellcheck="false" title={d.data} bind:value={d.data} />
                  <button class="btn-s" type="button" aria-label="Browse for the data folder" onclick={() => run("setup.folder", { which: "data" })}>Browse…</button>
                </div>
              </div>
            </div>
          {/if}
        {:else if step === 2}
          <span class="ob-eye">Step 2 of 2</span>
          <h1 class="ob-h" tabindex="-1" bind:this={heading}>How you cull.</h1>
          {#if draft}
            {@const d = draft}
            <div class="form">
              <div class="frow">
                <label class="frow-l" for="ob-iso"><b>ISO cut-off</b><span>To denoise first</span></label>
                <input class="input iso" id="ob-iso" type="number" step="100" min="100" max={ISO_MAX} bind:value={d.iso_cutoff} />
              </div>
              <div class="frow">
                <div class="frow-l"><b id="ob-accent">Accent</b><span>Buttons and highlights</span></div>
                <AccentSwatches
                  value={d.accent}
                  labelledby="ob-accent"
                  onpick={(color) => run("setup.accent", { color })}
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
          {#if downloading}<p class="ob-p">Suggestions start when the models are in.</p>{/if}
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

    {#if step > 0 && began}<ModelsProgress />{/if}
    <div class="ob-foot" class:under={step > 0 && began}>
      {#if step > 0 && step < STEPS.length}
        <button class="skip" type="button" onclick={() => run("setup.back")} disabled={saving}>Back</button>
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
  /* The download's bar is the line. */
  .ob-foot.under {
    padding-top: 20px;
    border-top: 0;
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

  .get {
    position: relative;
    display: flex;
    align-items: center;
    gap: 14px;
    min-height: 58px;
    box-sizing: border-box;
    padding: 0 16px;
    border: 1px solid var(--line-2);
    border-radius: 12px;
    background: var(--card);
    font-size: 14px;
    cursor: pointer;
  }
  .get:hover {
    border-color: var(--line-3);
  }
  .get b {
    flex: 1;
    font-weight: 600;
  }
  .get-box {
    flex: none;
    display: grid;
    place-items: center;
    box-sizing: border-box;
    width: 20px;
    height: 20px;
    border-radius: 6px;
    border: 1.5px solid var(--faint);
    color: transparent;
  }
  .get input:checked + .get-box {
    border-color: var(--accent);
    background: var(--accent);
    color: var(--ground);
  }
  .get:has(input:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .get-size {
    color: var(--muted);
    font-variant-numeric: tabular-nums;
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
    grid-template-columns: 150px minmax(0, 1fr);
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
  }
  @media (prefers-reduced-motion: reduce) {
    .prog i {
      transition: none;
    }
  }
</style>
