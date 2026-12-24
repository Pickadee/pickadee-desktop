<script lang="ts">
  // The life list's packs: the animals of a scope as packs of cards to complete, and one pack
  // open: its regular species under their scientific families, then the rare ones, which never count
  // against it. A card is collected by any photo taken in the scope, and gold when one was kept.
  import { tick, untrack } from "svelte";
  import * as api from "../lib/api";
  import { portraitUrl, type DexGroup, type DexPack, type DexPackCards } from "../lib/api";
  import { packDone, packOrder, share } from "../lib/dex";
  import { matchPacks } from "../lib/match";
  import DexCard from "./DexCard.svelte";
  import GroupIcon from "./GroupIcon.svelte";
  import PackCount from "./PackCount.svelte";

  let {
    scope,
    scopeName,
    group,
    text,
    pack,
    size,
    here,
    selected,
    onpack,
    onselect,
  }: {
    scope: string;
    scopeName: string;
    group: DexGroup | null;
    /** The search, over the titles and the scientific families. */
    text: string;
    /** The open pack's id. */
    pack: string | null;
    /** As the species' cards take them (DexCard). */
    size: number;
    here: string;
    selected: string | null;
    onpack: (id: string | null) => void;
    onselect: (key: string) => void;
  } = $props();

  let list = $state.raw<DexPack[] | null>(null);
  let cards = $state.raw<DexPackCards | null>(null);
  let error = $state<string | null>(null);
  let root = $state<HTMLElement | null>(null);
  /** The pack just left: its tile takes the focus back. */
  let left: string | null = null;
  /** Counts the questions, so an older answer never replaces a newer one. */
  let seq = 0;

  const shown = $derived.by(() => {
    const of = (list ?? []).filter((p) => !group || p.group === group);
    return packOrder(text.trim() ? matchPacks(of, text) : of);
  });

  $effect(() => {
    const [inScope, id] = [scope, pack];
    const n = ++seq;
    untrack(() => {
      error = null;
      if (id === null || (cards && cards.pack.id !== id)) cards = null;
      if (list && list[0]?.scope !== inScope) list = null;
    });
    const done = (show: () => void) => n === seq && show();
    const failed = (e: unknown) => done(() => (error = e instanceof Error ? e.message : String(e)));
    if (id === null) {
      const back = left;
      left = null;
      const focus = () => back && tick().then(() => root?.querySelector<HTMLElement>(`[data-pack="${back}"]`)?.focus());
      focus();
      api.lifeListPacks(inScope).then((p) => done(() => ((list = p), focus())), failed);
      return;
    }
    left = id;
    api.lifeListPack(inScope, id).then(
      (c) =>
        done(() => {
          // The new scope hasn't got this pack: back to all of its packs.
          if (!c) return onpack(null);
          const fresh = cards === null;
          cards = c;
          if (fresh)
            tick().then(() => {
              root?.parentElement?.scrollTo({ top: 0 });
              root?.querySelector<HTMLElement>(".dp-back")?.focus({ preventScroll: true });
            });
        }),
      failed,
    );
  });
</script>

<div class="dps" bind:this={root}>
  {#if error}
    <p class="dps-none err" role="alert">{error}</p>
  {:else if pack !== null}
    {#if cards}
      <header class="dps-head">
        <button class="dp-back" type="button" aria-label="All packs" title="All packs (Esc)" onclick={() => onpack(null)}>
          <svg width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden="true"
            ><path d="M9 2.5 4.5 7 9 11.5" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"></path></svg
          >
        </button>
        <h2 class="dps-title">{cards.pack.title}</h2>
        <PackCount pack={cards.pack} />
      </header>
      {#each cards.families as f (f.family)}
        <section aria-label={f.family}>
          <h3 class="dps-family">{f.family}</h3>
          <div class="dps-cards">
            {#each f.rows as row (row.key)}
              <DexCard {row} {size} {here} gold={row.seen && row.kept} selected={row.key === selected} onselect={() => onselect(row.key)} />
            {/each}
          </div>
        </section>
      {/each}
      {#if cards.rare.length}
        <section aria-label="Rare">
          <h3 class="dps-family rare">Rare</h3>
          <div class="dps-cards">
            {#each cards.rare as row (row.key)}
              <DexCard {row} {size} {here} rare gold={row.seen && row.kept} selected={row.key === selected} onselect={() => onselect(row.key)} />
            {/each}
          </div>
        </section>
      {/if}
    {/if}
  {:else if list && shown.length === 0}
    <p class="dps-none">{text.trim() ? `Nothing matches “${text.trim()}”` : `No pack in ${scopeName}.`}</p>
  {:else}
    <div class="dps-packs">
      {#each shown as p (p.id)}
        <button class="dp" type="button" data-pack={p.id} onclick={() => onpack(p.id)}>
          <span class="dp-pic">
            {#each p.best as photo (photo)}
              <img src={portraitUrl(photo)} alt="" loading="lazy" decoding="async" />
            {:else}
              <GroupIcon group={p.group} size={72} stroke={1.05} />
            {/each}
          </span>
          <span class="dp-body">
            <span class="dp-title" title={p.title}>{p.title}</span>
            <span class="dp-bar"><span class="dp-fill" class:done={packDone(p)} style:width={share(p.collected, p.regular)}></span></span>
            <PackCount pack={p} />
          </span>
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .dps {
    display: flex;
    flex-direction: column;
    gap: 22px;
  }
  .dps-packs {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
    gap: 14px;
  }
  .dp {
    display: flex;
    flex-direction: column;
    min-width: 0;
    padding: 0;
    border-radius: 12px;
    border: 1px solid var(--line-2);
    background: var(--card);
    text-align: left;
    cursor: pointer;
    overflow: hidden;
    transition: border-color 0.12s;
  }
  .dp:hover {
    border-color: var(--line-3);
  }
  .dp-pic {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 2px;
    height: 104px;
    background: var(--ground);
    color: var(--line-3);
  }
  .dp-pic img {
    flex: 0 1 104px;
    min-width: 0;
    height: 100%;
    object-fit: cover;
  }
  .dp-body {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 11px 12px 12px;
    min-width: 0;
  }
  .dp-title {
    font: 600 15px/1.25 var(--display);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dp-bar {
    height: 3px;
    border-radius: 999px;
    background: var(--line-2);
    overflow: hidden;
  }
  .dp-fill {
    display: block;
    height: 100%;
    border-radius: 999px;
    background: var(--accent);
  }
  .dp-fill.done {
    background: var(--ok);
  }
  .dps-head {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .dp-back {
    flex: none;
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    padding: 0;
    border-radius: 8px;
    border: 1px solid var(--line-3);
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .dp-back:hover {
    background: var(--hover);
    color: var(--text);
  }
  .dps-title {
    margin: 0;
    font: 600 20px/1.2 var(--display);
    letter-spacing: -0.01em;
  }
  .dps-family {
    margin: 0 0 10px;
    font-size: 13px;
    font-weight: 500;
    font-style: italic;
    color: var(--muted);
  }
  .dps-family.rare {
    font-style: normal;
  }
  .dps-cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(176px, 1fr));
    gap: 14px;
  }
  /* The world's largest packs hold over a thousand cards: those out of view aren't laid out. */
  .dps-cards > :global(.dc) {
    content-visibility: auto;
    contain-intrinsic-size: auto 280px;
  }
  .dps-none {
    margin: 0;
    padding: 18px 20px;
    border-radius: 12px;
    border: 1px dashed var(--line-3);
    font-size: 14px;
    color: var(--muted);
  }
  .dps-none.err {
    color: var(--reject);
  }
</style>
