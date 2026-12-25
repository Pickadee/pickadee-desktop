<script lang="ts">
  // Settings' Engine and models (plan shell-a): the title bar chip's lines as rows, each with a
  // green tick or an orange warning: the device the engine runs on, raw viewing, and the models
  // that find the animal, find the eye and name the species. Raw viewing has a row of its own only on
  // another card than the engine's. Before the engine has started (every
  // photo analysed), the models show as waiting. Read every 2 s while it shows (the title bar's
  // poll, shared). The Models row is above it (SettingsModels).
  import { onMount } from "svelte";
  import { drawnByCpu, engineLines, shortName, starting, webgl, type EngineLine } from "../lib/engine";
  import { engine as watch } from "../lib/engine.svelte";

  /** What the idle engine's row says, instead of the chip's "Every photo is analysed…". */
  let { idle }: { idle?: string } = $props();

  type Row = { name: string; detail: string; state: "ok" | "warn" | "wait" };

  const gl = webgl();

  const rows = $derived.by((): Row[] => {
    const engine = watch.status;
    const device = engine?.device ?? null;
    const lines = engineLines(engine, gl);
    const of = (about: EngineLine["about"]) => lines.filter((l) => l.about === about);
    const on = starting(engine);
    const deviceLine = of("device")[0] ?? of("idle")[0];
    const same = device !== null && !drawnByCpu(gl) && shortName(device.name).name === gl.name;
    const out: Row[] = [
      device
        ? {
            name: device.provider === "cpu" ? "Engine on the processor" : device.name,
            detail:
              device.provider === "cpu"
                ? ["Suggestions run more slowly", deviceLine?.detail].filter(Boolean).join(" · ")
                : same
                  ? "Suggestions and raw viewing"
                  : "Suggestions",
            state: device.provider === "cpu" ? "warn" : "ok",
          }
        : {
            name: on ? "Engine starting…" : "Engine idle",
            detail: (idle && deviceLine?.about === "idle" ? idle : deviceLine?.detail) ?? "",
            state: on || idle ? "wait" : "ok",
          },
    ];
    if (!same) for (const l of of("raw")) out.push({ name: "Raw viewing", detail: l.detail, state: l.warn ? "warn" : "ok" });
    const models: [EngineLine["about"], string][] = [
      ["detector", "Finding the animal"],
      ["eyes", "Finding the eye"],
      ["species", "Naming the species"],
      ["scene", "Searching photos by what they show"],
    ];
    for (const [about, name] of models) {
      const ls = of(about);
      if (ls.length === 0) out.push({ name, detail: on ? "Loading…" : "Loads when the engine starts", state: "wait" });
      for (const l of ls) out.push({ name, detail: l.detail, state: l.warn ? "warn" : "ok" });
    }
    return out;
  });

  onMount(() => watch.watch());
</script>

{#if watch.loaded}
  <ul class="check" aria-label="The engine on this computer">
    {#each rows as r, i (i)}
      <li class="check-row">
        <span class="tick {r.state}" aria-hidden="true">
          {#if r.state === "ok"}
            <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"
              ><path d="M5 12.5l4.5 4.5L19 7.5"></path></svg
            >
          {:else if r.state === "warn"}
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"
              ><path d="M12 6v7.5M12 18.5v.01"></path></svg
            >
          {/if}
        </span>
        <span class="check-t">
          <b>{r.name}</b>
          <span class="detail" class:warn={r.state === "warn"}
            ><span class="sr">{r.state === "ok" ? "Working: " : r.state === "warn" ? "Warning: " : "Waiting: "}</span>{r.detail}</span
          >
        </span>
      </li>
    {/each}
  </ul>
{/if}

<style>
  .check {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line-2);
    border-radius: 12px;
    background: var(--card);
  }
  .check-row {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 13px 16px;
    border-top: 1px solid var(--line);
  }
  .check-row:first-child {
    border-top: 0;
  }
  .tick {
    flex: none;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 50%;
    box-sizing: border-box;
  }
  .tick.ok {
    background: color-mix(in srgb, var(--ok) 18%, transparent);
    color: var(--ok);
  }
  .tick.warn {
    background: color-mix(in srgb, var(--reject) 22%, transparent);
    color: var(--reject);
  }
  .tick.wait {
    border: 1px solid var(--line-3);
  }
  .check-t {
    flex: 1;
    min-width: 0;
    line-height: 1.4;
  }
  .check-t b {
    display: block;
    font-weight: 600;
    font-size: 13.5px;
  }
  .detail {
    display: block;
    font-size: 12.5px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .detail.warn {
    color: var(--reject);
  }
</style>
