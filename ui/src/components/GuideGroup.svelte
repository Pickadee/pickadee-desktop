<script lang="ts">
  // A look-alike group of the species guide (plan species-guide), as a field guide's box: its
  // title (and, in the world scope, the countries it applies in), its members with how each one
  // differs, the order to look at things in as numbered steps, the common mistake in a soft
  // warning box, and the memory hook.
  import type { GroupView, MemberView } from "../lib/api";
  import { whereLine } from "../lib/dex";
  import GuideMember from "./GuideMember.svelte";
  import GuideRemember from "./GuideRemember.svelte";

  let {
    group,
    inCountry = false,
    showWhere = false,
    hideRemember = false,
    onopen,
  }: {
    group: GroupView;
    /** The detail's scope is a country: members it doesn't list say "Not here". */
    inCountry?: boolean;
    /** The world scope: the group's countries under its title. */
    showWhere?: boolean;
    /** The detail already shows this hook under the species' own marks. */
    hideRemember?: boolean;
    onopen?: (m: MemberView) => void;
  } = $props();
</script>

<section class="gg" aria-label={group.title}>
  <header class="gg-head">
    <h4 class="gg-title">{group.title}</h4>
    {#if showWhere}<span class="gg-where" title={group.where.map((c) => c.name).join(", ") || undefined}>{whereLine(group.where)}</span>{/if}
  </header>

  <div class="gg-members">
    {#each group.members as m (m.scientific)}
      <GuideMember {m} {inCountry} {onopen} />
    {/each}
  </div>

  {#if group.tell.length}
    <div class="gg-tell">
      <h5 class="gg-label">How to tell them apart</h5>
      <ol class="gg-steps">
        {#each group.tell as step, i (i)}
          <li><span class="gg-n" aria-hidden="true">{i + 1}</span><span class="gg-step">{step}</span></li>
        {/each}
      </ol>
    </div>
  {/if}

  {#if group.mistake}
    <div class="gg-mistake" role="note">
      <span class="gg-mhead">
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" aria-hidden="true"
          ><path d="M12 3.8 2.6 20h18.8L12 3.8Z" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"></path><path
            d="M12 10v4.6"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
          ></path><circle cx="12" cy="17.3" r="1.05" fill="currentColor"></circle></svg
        >
        Common mistake
      </span>
      <p class="gg-mtext">{group.mistake}</p>
    </div>
  {/if}

  {#if group.remember && !hideRemember}
    <GuideRemember text={group.remember} />
  {/if}
</section>

<style>
  .gg {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 12px 12px 14px;
    border-radius: 12px;
    background: var(--card);
    border: 1px solid var(--line-2);
  }
  .gg-head {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 0 4px;
  }
  .gg-title {
    margin: 0;
    font-family: var(--display);
    font-weight: 600;
    font-size: 15px;
    line-height: 1.25;
    letter-spacing: -0.005em;
    color: var(--text);
  }
  .gg-where {
    font-size: 12px;
    color: var(--faint);
  }
  .gg-members {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 0 -4px;
  }
  .gg-tell {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px 4px 0;
    border-top: 1px solid var(--line);
  }
  .gg-label {
    margin: 0;
    font-size: 10.5px;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--faint);
    font-weight: 600;
  }
  .gg-steps {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .gg-steps li {
    display: flex;
    align-items: flex-start;
    gap: 10px;
  }
  .gg-n {
    flex: none;
    display: inline-grid;
    place-items: center;
    width: 20px;
    height: 20px;
    margin-top: 0;
    border-radius: 50%;
    border: 1px solid color-mix(in srgb, var(--accent) 45%, var(--line-3));
    font-family: var(--display);
    font-size: 11px;
    font-weight: 600;
    color: var(--accent);
    box-sizing: border-box;
  }
  .gg-step {
    font-size: 13px;
    line-height: 1.5;
    color: #e1dad1;
  }
  .gg-mistake {
    display: flex;
    flex-direction: column;
    gap: 5px;
    margin: 0 4px;
    padding: 10px 12px 11px;
    border-radius: 10px;
    background: color-mix(in srgb, var(--reject) 8%, var(--card));
    border: 1px solid color-mix(in srgb, var(--reject) 26%, transparent);
  }
  .gg-mhead {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 10.5px;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    font-weight: 600;
    color: #f38a74;
  }
  .gg-mtext {
    margin: 0;
    font-size: 13px;
    line-height: 1.5;
    color: #e8e2da;
  }
  .gg :global(.gr) {
    padding: 0 4px;
  }
</style>
