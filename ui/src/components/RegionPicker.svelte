<script lang="ts">
  // The event's region (plan 2g): a chip in the event header naming the countries its species are
  // named in (guessed from the event's name, or set here), and a popover to pick them. Each pick
  // applies at once; the engine's keywords follow.
  import { onMount } from "svelte";
  import * as api from "../lib/api";
  import type { Country, EventRegion } from "../lib/api";
  import { run } from "../lib/app.svelte";
  import { cullBar } from "../lib/cullbar.svelte";
  import { plural } from "../lib/format";

  let { event, region }: { event: number; region: EventRegion } = $props();

  let open = $state(false);
  let list = $state<Country[] | null>(null);
  let error = $state<string | null>(null);
  let query = $state("");
  /** The countries chosen in the popover, applied as they change. */
  let chosen = $state<string[]>([]);
  let changed = $state(0);
  let root: HTMLElement | undefined = $state();
  let chip: HTMLButtonElement | undefined = $state();
  let search: HTMLInputElement | undefined = $state();

  const byCode = $derived(new Map((list ?? []).map((c) => [c.code, c])));
  /** Names once the list has come; codes until then. */
  const names = (codes: string[]) => codes.map((c) => byCode.get(c)?.name ?? c).join(", ");
  const recent = $derived(
    (list ?? [])
      .filter((c) => c.used)
      .sort((a, b) => b.used!.localeCompare(a.used!))
      .slice(0, 4),
  );
  const shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    if (!q) return list ?? [];
    return (list ?? []).filter((c) => c.name.toLowerCase().includes(q) || c.code.toLowerCase() === q);
  });

  function fetchCountries() {
    api
      .countries()
      .then((l) => {
        list = l;
        error = null;
      })
      .catch((e) => (error = String(e)));
  }

  onMount(fetchCountries);

  function show() {
    chosen = [...region.codes];
    query = "";
    changed = 0;
    open = true;
    if (!list) fetchCountries();
  }

  function close() {
    if (!open) return;
    open = false;
    chip?.focus();
  }

  $effect(() => {
    if (open && search) search.focus();
  });

  /** Applies `codes` (null: back to the guess from the name, []: no region). */
  async function apply(codes: string[] | null) {
    const why = await (codes ? run("event.setRegion", { event, countries: codes }) : run("event.regionFromName", { event }));
    const r = cullBar.region;
    if (why || !r) {
      error = why;
      return;
    }
    chosen = [...r.card.region.codes];
    changed += r.changed;
    fetchCountries();
  }

  function toggle(code: string) {
    const next = chosen.includes(code) ? chosen.filter((c) => c !== code) : [...chosen, code];
    chosen = next;
    apply(next);
  }

  function key(e: KeyboardEvent) {
    // Keys typed here never reach Cull's shortcuts.
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    }
  }

  function outside(e: PointerEvent) {
    if (open && root && !root.contains(e.target as Node)) close();
  }
</script>

<svelte:window onpointerdown={outside} />

<div class="rp" bind:this={root}>
  <button
    class="rp-chip"
    class:none={region.source === "none"}
    class:off={region.source === "you" && region.codes.length === 0}
    type="button"
    title={region.why ?? (region.source === "none" ? "Where was this shot? Species are named for its countries." : "Species are named for these countries")}
    aria-haspopup="dialog"
    aria-expanded={open}
    bind:this={chip}
    onclick={() => (open ? close() : show())}
  >
    <svg width="13" height="13" viewBox="0 0 24 24" fill="none" aria-hidden="true"
      ><path
        d="M12 21s-6.5-5.6-6.5-11a6.5 6.5 0 0 1 13 0c0 5.4-6.5 11-6.5 11z"
        stroke="currentColor"
        stroke-width="2"
        stroke-linejoin="round"
      ></path><circle cx="12" cy="10" r="2.3" fill="currentColor"></circle></svg
    >
    {#if region.source === "none"}
      Set region
    {:else if region.codes.length === 0}
      No region
    {:else}
      <span class="rp-names">{names(region.codes)}</span>
      {#if region.source === "name"}<span class="rp-from">· from the name</span>{/if}
    {/if}
  </button>

  {#if open}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div class="rp-pop" role="dialog" aria-label="Where was this shot?" tabindex="-1" onkeydown={key}>
      <div class="rp-head">
        <span class="rp-title">Where was this shot?</span>
        <span class="rp-sub">Species seen there come first when naming; others still win when the photo leaves no doubt.</span>
      </div>

      {#if region.source === "name" && region.why}
        <p class="rp-guess">Guessed from the name: {region.why}</p>
      {/if}
      {#if region.source === "you"}
        <button class="rp-link" type="button" onclick={() => apply(null)}>Use the name</button>
      {/if}

      {#if error}
        <p class="rp-error" role="alert">{error}</p>
      {:else}
        {#if recent.length > 0}
          <div class="rp-recent">
            <span class="rp-label">Recent</span>
            <div class="rp-chips">
              {#each recent as c (c.code)}
                <button class="rp-rc" class:on={chosen.includes(c.code)} type="button" aria-pressed={chosen.includes(c.code)} onclick={() => toggle(c.code)}
                  >{c.name}</button
                >
              {/each}
            </div>
          </div>
        {/if}

        <input class="rp-search" type="search" placeholder="Search countries" aria-label="Search countries" bind:this={search} bind:value={query} />
        <div class="rp-list" role="listbox" aria-label="Countries" aria-multiselectable="true">
          {#if list === null}
            <p class="rp-empty">Loading countries…</p>
          {:else if shown.length === 0}
            <p class="rp-empty">No country matches “{query}”.</p>
          {/if}
          {#each shown as c (c.code)}
            <button
              class="rp-row"
              class:on={chosen.includes(c.code)}
              type="button"
              role="option"
              aria-selected={chosen.includes(c.code)}
              aria-label={c.name}
              onclick={() => toggle(c.code)}
            >
              <span class="rp-check" aria-hidden="true">
                {#if chosen.includes(c.code)}
                  <svg width="14" height="14" viewBox="0 0 24 24" fill="none"
                    ><path d="M5 12.5l4.5 4.5L19 7.5" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"></path></svg
                  >
                {/if}
              </span>
              <span class="rp-name">{c.name}</span>
              <span class="rp-taxa">{plural(c.taxa, "species", "species")}</span>
            </button>
          {/each}
        </div>
      {/if}

      <div class="rp-foot">
        {#if changed > 0}<span class="rp-changed" role="status">{plural(changed, "keyword")} updated</span>{/if}
        <span class="rp-gap"></span>
        <button class="rp-btn" type="button" onclick={() => apply([])}>No region</button>
        <button class="rp-btn rp-done" type="button" onclick={close}>Done</button>
      </div>
    </div>
  {/if}
</div>

<style>
  /* Squeezed (the header's name block is 220 px at most), the chip gives way down to its icon and
     never spills: its names end in an ellipsis. */
  .rp {
    position: relative;
    display: inline-flex;
    min-width: 35px;
  }
  .rp-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    overflow: hidden;
    min-height: 24px;
    max-width: 260px;
    padding: 0 10px;
    border-radius: 999px;
    border: 1px solid var(--line-2);
    background: var(--ground);
    color: var(--text);
    font-size: 12px;
    cursor: pointer;
    white-space: nowrap;
  }
  .rp-chip:hover {
    border-color: var(--line-3);
    background: #1c1815;
  }
  .rp-chip svg {
    flex: none;
    color: var(--muted);
  }
  .rp-names {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .rp-from {
    color: var(--faint);
  }
  .rp-chip.off {
    color: var(--muted);
  }
  .rp-chip.none {
    border-style: dashed;
    border-color: var(--accent);
    color: var(--accent);
    background: transparent;
  }
  .rp-chip.none svg {
    color: var(--accent);
  }

  .rp-pop {
    position: absolute;
    top: calc(100% + 8px);
    left: 0;
    z-index: 50;
    width: 340px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 14px;
    border-radius: 14px;
    background: var(--card);
    border: 1px solid var(--line-3);
    box-shadow: 0 18px 40px rgba(0, 0, 0, 0.55);
    font-size: 13px;
    color: var(--text);
  }
  .rp-pop:focus {
    outline: none;
  }
  .rp-head {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .rp-title {
    font-family: var(--display);
    font-weight: 600;
    font-size: 15px;
  }
  .rp-sub,
  .rp-guess,
  .rp-empty,
  .rp-taxa,
  .rp-changed {
    font-size: 12px;
    color: var(--faint);
  }
  .rp-guess,
  .rp-empty,
  .rp-error {
    margin: 0;
  }
  .rp-error {
    font-size: 12px;
    color: var(--reject);
  }
  .rp-link {
    align-self: flex-start;
    min-height: 32px;
    padding: 0 12px;
    border-radius: 999px;
    border: 1px solid var(--line-3);
    background: transparent;
    font-size: 12px;
    color: var(--text);
    cursor: pointer;
  }
  .rp-link:hover {
    background: #1c1815;
  }
  .rp-recent {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .rp-label {
    font-size: 11px;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--faint);
    font-weight: 600;
  }
  .rp-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .rp-rc {
    min-height: 30px;
    padding: 0 12px;
    border-radius: 999px;
    border: 1px solid #362f29;
    background: transparent;
    font-size: 12px;
    color: var(--muted);
    cursor: pointer;
  }
  .rp-rc.on {
    border-color: var(--accent);
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 10%, transparent);
  }
  .rp-search {
    min-height: 38px;
    padding: 0 12px;
    border-radius: 10px;
    border: 1px solid var(--line-3);
    background: var(--ground);
    color: var(--text);
    font: inherit;
    font-size: 13px;
  }
  .rp-search:focus {
    outline: none;
    border-color: var(--accent);
  }
  .rp-list {
    display: flex;
    flex-direction: column;
    /* At most eight rows; the rest scroll. */
    max-height: calc(8 * 36px);
    overflow-y: auto;
    margin: -4px -6px 0;
    padding: 0 2px;
    scrollbar-width: thin;
    scrollbar-color: #362f29 transparent;
  }
  .rp-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: none;
    min-height: 36px;
    padding: 0 8px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    text-align: left;
    cursor: pointer;
  }
  .rp-row:hover {
    background: #1c1815;
  }
  .rp-row.on .rp-name {
    color: var(--accent);
  }
  .rp-check {
    display: grid;
    place-items: center;
    width: 16px;
    flex: none;
    color: var(--accent);
  }
  .rp-name {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .rp-taxa {
    flex: none;
  }
  .rp-foot {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-top: 10px;
    border-top: 1px solid var(--line);
  }
  .rp-gap {
    flex: 1 1 auto;
  }
  .rp-btn {
    min-height: 34px;
    padding: 0 14px;
    border-radius: 10px;
    border: 1px solid var(--line-3);
    background: transparent;
    font-weight: 600;
    font-size: 13px;
    cursor: pointer;
  }
  .rp-btn:hover {
    background: #1c1815;
  }
  .rp-done {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--ground);
  }
  .rp-done:hover {
    background: var(--accent);
    filter: brightness(1.08);
  }
</style>
