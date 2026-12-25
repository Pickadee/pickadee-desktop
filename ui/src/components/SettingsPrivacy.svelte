<script lang="ts">
  // Settings › Privacy: what the app sends and to which sites, as the host lists
  // them (connections.rs), and the report of the last 30 days' delays and errors. The report opens
  // in place of the list, whole, before it is copied or saved; "Save as a file" writes what is
  // shown here (report.rs). The app sends it nowhere.
  import { onDestroy, onMount, tick } from "svelte";
  import * as api from "../lib/api";
  import type { Connection } from "../lib/api";
  import { fill, run } from "../lib/app.svelte";

  let sites = $state<Connection[]>([]);
  /** The report's text while it is open; null while the list shows. */
  let report = $state<string | null>(null);
  let opening = $state(false);
  let saving = $state(false);
  let error = $state<string | null>(null);
  /** The button that just did its work says so for a moment. */
  let done = $state<"copied" | "saved" | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let textEl = $state<HTMLElement | null>(null);
  let openBtn = $state<HTMLButtonElement | null>(null);

  api.connections().then(
    (c) => (sites = c),
    (e) => (error = String(e)),
  );
  onDestroy(() => clearTimeout(timer));
  // What the app's commands do here (appcommands.ts). Each says why it failed, as the page does.
  onMount(() =>
    fill("report", {
      get shown() {
        return report !== null;
      },
      open,
      back,
      copy,
      save,
    }),
  );

  function say(what: "copied" | "saved") {
    clearTimeout(timer);
    done = what;
    timer = setTimeout(() => (done = null), 2000);
  }

  async function open(): Promise<string | null> {
    opening = true;
    error = null;
    try {
      report = await api.problemReport();
      await tick();
      textEl?.focus();
    } catch (e) {
      error = String(e);
    } finally {
      opening = false;
    }
    return error;
  }

  async function back() {
    report = null;
    error = null;
    done = null;
    await tick();
    openBtn?.focus();
  }

  async function copy(): Promise<string | null> {
    error = null;
    try {
      await navigator.clipboard.writeText(report ?? "");
      say("copied");
    } catch (e) {
      error = String(e);
    }
    return error;
  }

  async function save(): Promise<string | null> {
    saving = true;
    error = null;
    try {
      await api.saveProblemReport();
      say("saved");
    } catch (e) {
      error = String(e);
    } finally {
      saving = false;
    }
    return error;
  }
</script>

{#if report === null}
  <div class="head">
    <h3 class="h">Privacy</h3>
    <p class="p">Photos and usage data are never sent.</p>
  </div>
  <section class="sites" aria-labelledby="set-sites">
    <h4 class="sub" id="set-sites">What is sent, and where</h4>
    <div class="form">
      {#each sites as c (c.what)}
        <div class="row site">
          <b>{c.what}</b>
          <div class="sent"><span>{c.sent}</span><span class="hosts">{c.sites.join(" · ")}</span></div>
        </div>
      {/each}
    </div>
  </section>
  <div class="form">
    <div class="row report">
      <b>Report</b>
      <span class="what">Delays and errors of the last 30 days, without names</span>
      <button class="p-btn sec" type="button" aria-label="Open the report" disabled={opening} bind:this={openBtn} onclick={() => run("report.open")}>Open</button>
    </div>
  </div>
  {#if error}<p class="err" role="alert">{error}</p>{/if}
{:else}
  <div class="head back">
    <button class="back-btn" type="button" aria-label="Back to Privacy" title="Back" onclick={() => run("report.back")}>
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
        ><path d="M15 5l-7 7 7 7"></path></svg
      >
    </button>
    <h3 class="h">Report</h3>
  </div>
  <!-- It scrolls, so the keys must reach it. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <pre class="text" tabindex="0" aria-label="The report" bind:this={textEl}>{report}</pre>
  <div class="acts">
    {#if error}<p class="err" role="alert">{error}</p>{/if}
    <button class="p-btn sec" type="button" onclick={() => run("report.copy")}>{done === "copied" ? "Copied" : "Copy"}</button>
    <button class="p-btn pri" type="button" disabled={saving} onclick={() => run("report.save")}>{done === "saved" ? "Saved" : "Save as a file"}</button>
    <span class="sr" role="status">{done === "copied" ? "Copied" : done === "saved" ? "Saved" : ""}</span>
  </div>
{/if}

<style>
  .head {
    flex: none;
    padding-right: 96px;
  }
  .head.back {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .h {
    margin: 0;
    font: 600 22px/1.1 var(--display);
  }
  .p {
    margin: 4px 0 0;
    color: var(--muted);
    font-size: 13px;
  }
  .sites {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .sub {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
  }
  .form {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line-2);
    border-radius: 12px;
    background: var(--card);
  }
  .row {
    display: grid;
    gap: 16px;
    padding: 10px 16px;
    font-size: 13px;
  }
  .row b {
    font-weight: 600;
  }
  .site {
    grid-template-columns: 220px minmax(0, 1fr);
    align-items: baseline;
  }
  .site + .site {
    border-top: 1px solid var(--line);
  }
  .sent {
    min-width: 0;
    line-height: 1.4;
  }
  .sent span {
    display: block;
  }
  .sent .hosts {
    margin-top: 2px;
    font: 400 11.5px/1.45 var(--mono);
    color: var(--faint);
    overflow-wrap: anywhere;
  }
  .report {
    grid-template-columns: 220px minmax(0, 1fr) auto;
    align-items: center;
    padding: 14px 16px;
  }
  .what {
    color: var(--muted);
  }
  .back-btn {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    margin: -5px 0 -5px -8px;
    padding: 0;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--muted);
    cursor: pointer;
  }
  .back-btn:hover {
    background: var(--hover);
    color: var(--text);
  }
  .text {
    flex: 1 1 0;
    min-height: 160px;
    margin: 0;
    padding: 16px 18px;
    overflow: auto;
    scrollbar-width: thin;
    scrollbar-color: var(--line-3) transparent;
    border: 1px solid var(--line-2);
    border-radius: 12px;
    background: var(--card);
    color: var(--text);
    font: 400 12px/1.55 var(--mono);
    white-space: pre;
    user-select: text;
  }
  .text:focus-visible {
    outline-offset: -2px;
  }
  .acts {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
  }
  .p-btn {
    box-sizing: border-box;
    height: 32px;
    padding: 0 14px;
    border: 1px solid transparent;
    border-radius: 8px;
    font-size: 13px;
    font-weight: 600;
    white-space: nowrap;
    cursor: pointer;
  }
  .sec {
    border-color: var(--line-3);
    background: var(--hover);
    color: var(--text);
  }
  .sec:hover:not(:disabled) {
    filter: brightness(1.15);
  }
  .pri {
    background: var(--accent);
    color: var(--ground);
  }
  .pri:hover:not(:disabled) {
    filter: brightness(1.07);
  }
  .p-btn:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .err {
    margin: 0;
    color: var(--reject);
    font-size: 13px;
  }
  .acts .err {
    flex: 1 1 auto;
    min-width: 0;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
