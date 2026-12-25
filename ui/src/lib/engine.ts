// The engine in words (plan shell-a), shared by the title bar's chip and Settings' Engine and
// models: the device the engine runs on, with its detector, eye models and species model, and
// where raw viewing renders. Any graphics card will do; it warns when the engine or raw viewing
// runs on the processor, the engine has no detector, no species model or no scene search
// model, or an eye model didn't load.
import type { EngineStatus } from "./api";

/** The WebView's WebGL renderer, for raw viewing. */
export interface Webgl {
  name: string;
  nvidia: boolean;
  renderer: string;
}

/** "GTX 1050 Ti" from "ANGLE (NVIDIA, NVIDIA GeForce GTX 1050 Ti (0x00001C8C) Direct3D11 …)". */
export function shortName(renderer: string): { name: string; nvidia: boolean } {
  const geforce = renderer.match(/NVIDIA GeForce (.+?)(?:\s+with|\s*\(|$)/);
  if (geforce) return { name: geforce[1].trim(), nvidia: true };
  const nvidia = /nvidia/i.test(renderer);
  // ANGLE (Vendor, Device (0x…) Direct3D11 …, D3D11): keep the device.
  const angle = renderer.match(/^ANGLE \([^,]+,\s*(.+?)(?:\s*\(0x|\s+Direct3D|,|\)$)/);
  const name = (angle ? angle[1] : renderer).replace(/\(R\)|\(TM\)/g, "").trim();
  return { name: name || "Unknown GPU", nvidia };
}

/** Windows' own renderer, or none: raw viewing runs on the processor. */
export const drawnByCpu = (gl: Webgl) => /Basic Render|SwiftShader|No WebGL/i.test(`${gl.name} ${gl.renderer}`);

let probed: Webgl | null = null;

/** The WebView's WebGL renderer, probed once (a context is made and lost again). */
export function webgl(): Webgl {
  if (probed) return probed;
  try {
    const canvas = document.createElement("canvas");
    const gl = canvas.getContext("webgl2", { powerPreference: "high-performance" });
    const info = gl?.getExtension("WEBGL_debug_renderer_info");
    const renderer = gl && info ? String(gl.getParameter(info.UNMASKED_RENDERER_WEBGL)) : "";
    gl?.getExtension("WEBGL_lose_context")?.loseContext();
    probed = { ...shortName(renderer || "No WebGL"), renderer };
  } catch (e) {
    probed = { name: "No WebGL", nvidia: false, renderer: String(e) };
  }
  return probed;
}

/** The worker is on its way: started, restarting, or running before it said where. */
export const starting = (engine: EngineStatus | null) =>
  engine?.state === "starting" || engine?.state === "restarting" || engine?.state === "running";

/** One line of the chip's title. */
export interface EngineLine {
  /** What it is about; "idle" is the line that says why no device shows yet. */
  about: "device" | "detector" | "eyes" | "species" | "scene" | "idle" | "raw";
  /** The line as the chip's title has it: "Detector: yolo11s-640". */
  text: string;
  /** What Settings shows under the row's name: "yolo11s-640"; a warning keeps its whole text. */
  detail: string;
  warn: boolean;
}

/** The chip title's lines, in its order. */
export function engineLines(engine: EngineStatus | null, gl: Webgl | null): EngineLine[] {
  const device = engine?.device ?? null;
  const lines: EngineLine[] = [];
  const line = (about: EngineLine["about"], text: string, detail = text, warn = false) => lines.push({ about, text, detail, warn });
  if (device?.provider === "cpu" && device.reason) line("device", device.reason, device.reason, true);
  // Which detector finds the animal (plan 2c); without one, photos get no subject facts.
  if (engine?.detector) line("detector", `Detector: ${engine.detector}`, engine.detector);
  else if (device !== null) line("detector", `No detector: ${engine?.detectorError ?? "unknown reason"}`, undefined, true);
  // Which models find the head and eye (plan 2d); without one, those animals get no eye facts.
  const eyeModels = engine?.eyeModels ?? [];
  if (eyeModels.length) line("eyes", `Eyes: ${eyeModels.join(", ")}`, eyeModels.join(", "));
  for (const e of device !== null ? (engine?.eyeErrors ?? []) : []) line("eyes", `An eye model didn't load: ${e}`, undefined, true);
  // Which model names the species (plan 2f); without one, no species keyword is offered.
  if (engine?.speciesModel) line("species", `Species: ${engine.speciesModel}`, engine.speciesModel);
  else if (device !== null) line("species", `No species model: ${engine?.speciesError ?? "unknown reason"}`, undefined, true);
  // Which model lets a sentence find photos (scene search); without one, Search finds nothing new.
  if (engine?.sceneModel) line("scene", `Search: ${engine.sceneModel}`, engine.sceneModel);
  else if (device !== null) line("scene", `No search model: ${engine?.sceneError ?? "unknown reason"}`, undefined, true);
  // The worker starts only when a photo is waiting, so with everything analysed there is no
  // device to show yet: that is idle, not starting.
  if (!device && !starting(engine)) line("idle", "Every photo is analysed. The engine starts when new photos arrive.");
  if (gl) {
    const where = gl.renderer || gl.name;
    // Settings names the card ("Intel UHD Graphics 630"); the chip's title keeps the driver's string.
    if (drawnByCpu(gl)) line("raw", `Raw viewing: ${where}, on the processor: slower`, "On the processor, more slowly", true);
    else line("raw", `Raw viewing: ${where}`, gl.name);
  }
  return lines;
}

/** The analysis under way, for the title bar's chip and the import drawer's second meter. */
export interface Analysis {
  analysed: number;
  total: number;
  /** Whole percent, rounded down: 100 only when every photo is analysed. */
  pct: number;
  /** "Analysing: 412 of 1,184 photos". */
  title: string;
}

/** How far the analysis is: the photos analysed in this stretch of work, of those it has (the
 * engine counts them, engine.rs). Null when nothing waits, and when the stretch has fewer than
 * `least` photos: the title bar asks for 5, so that one photo measured again after an eye mark
 * shows no chip. */
export function analysisOf(engine: Pick<EngineStatus, "analysed" | "total"> | null, least = 1): Analysis | null {
  const total = engine?.total ?? 0;
  if (!engine || total <= 0 || total < least) return null;
  const analysed = Math.max(0, Math.min(engine.analysed, total));
  const n = (x: number) => x.toLocaleString("en-GB");
  return {
    analysed,
    total,
    pct: Math.floor((analysed / total) * 100),
    title: `Analysing: ${n(analysed)} of ${n(total)} ${total === 1 ? "photo" : "photos"}`,
  };
}

/** The title bar's chip: "Engine on GTX 1050 Ti", whether it warns, and its title (the lines). */
export function chipOf(engine: EngineStatus | null, gl: Webgl | null): { text: string; warn: boolean; title: string | undefined } {
  const device = engine?.device ?? null;
  const text = device
    ? device.provider === "cpu"
      ? "Engine on CPU"
      : `Engine on ${shortName(device.name).name}`
    : starting(engine)
      ? "Engine starting…"
      : "Engine idle";
  const lines = engineLines(engine, gl);
  const warn = device?.provider === "cpu" || lines.some((l) => l.warn);
  return { text, warn, title: lines.length ? lines.map((l) => l.text).join("\n") : undefined };
}
