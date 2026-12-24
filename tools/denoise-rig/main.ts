// The denoise rig (see README.md): develops a dumped frame with the app's own Pipeline under
// several noise reduction settings and draws the same crop of each side by side, with the GPU time
// of each develop (waited for) and the noise it measured.
// ?f=<stem>&x=<0..1>&y=<0..1>&s=<device px per image px>&w=<px>&h=<px>&v=<variants>[&save]
import { DENOISE, Pipeline, type Denoise, type SensorFrame } from "../../ui/src/lib/viewer/pipeline.ts";

const q = new URLSearchParams(location.search);
const stem = q.get("f") ?? "2026-11-07_073107_DSC09521";
const fx = Number(q.get("x") ?? 0.5);
const fy = Number(q.get("y") ?? 0.5);
const scale = Number(q.get("s") ?? 1);
const cw = Number(q.get("w") ?? 640);
const ch = Number(q.get("h") ?? 440);

/** Settings to compare; `default` is what the app ships. */
const VARIANTS: Record<string, Denoise | null> = {
  off: null,
  default: DENOISE,
  chroma: { ...DENOISE, luma: 0 },
  luma: { ...DENOISE, chroma: 0 },
  bil1: { ...DENOISE, luma: 1 },
  bil15: { ...DENOISE, luma: 1.5 },
  bil2: { ...DENOISE, luma: 2 },
  bil3: { ...DENOISE, luma: 3 },
  bil4: { ...DENOISE, luma: 4 },
  c2: { ...DENOISE, luma: 0, chroma: 2 },
  c4: { ...DENOISE, luma: 0, chroma: 4 },
  c6r5: { ...DENOISE, luma: 0, chroma: 6, chromaRadius: 5 },
};
const names = (q.get("v") ?? "off,chroma,default").split(",");
const log = document.getElementById("log")!;
const lines: string[] = [];
const say = (s: string) => {
  lines.push(s);
  log.textContent = lines.join("\n");
};

/** The camera JPEG's mean green in linear light, without letterbox bars (as src-tauri/src/tone.rs). */
async function jpegGreenMean(url: string): Promise<number> {
  const bmp = await createImageBitmap(await (await fetch(url)).blob());
  const c = new OffscreenCanvas(bmp.width, bmp.height);
  const g = c.getContext("2d")!;
  g.drawImage(bmp, 0, 0);
  const { data, width: w, height: h } = g.getImageData(0, 0, bmp.width, bmp.height);
  const lin = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  const bar = (y: number) => {
    for (let x = 0; x < w; x++) for (let k = 0; k < 3; k++) if (data[(y * w + x) * 4 + k] >= 16) return false;
    return true;
  };
  const limit = Math.floor(h / 8);
  let top = 0;
  while (top < limit && bar(top)) top++;
  let bottom = h;
  while (bottom > h - limit && bar(bottom - 1)) bottom--;
  let sum = 0;
  for (let y = top; y < bottom; y++) for (let x = 0; x < w; x++) sum += lin(data[(y * w + x) * 4 + 1] / 255);
  return sum / ((bottom - top) * w);
}

async function main() {
  const meta = await (await fetch(`/${stem}.json`)).json();
  const buf = await (await fetch(`/${stem}.bin`)).arrayBuffer();
  const target = await jpegGreenMean(`/${stem}.small.jpg`);
  const exposure = Math.min(8, Math.max(0.5, target / meta.rawMeanGreen));
  const frame: SensorFrame = {
    id: 1,
    width: meta.width,
    height: meta.height,
    cfa: meta.cfa,
    black: meta.black,
    white: meta.white,
    wb: meta.wb,
    cam: meta.cam,
    exposure,
    orientation: 1,
    histogram: { bins: [], highlights: [], shadows: [] },
    readMs: 0,
    decodeMs: 0,
    data: new Uint16Array(buf),
  };
  const gl = document.getElementById("gl") as HTMLCanvasElement;
  // Device pixels = w × h, so a saved PNG is s device pixels per image pixel.
  gl.style.width = `${cw / devicePixelRatio}px`;
  gl.style.height = `${ch / devicePixelRatio}px`;
  const p = new Pipeline(gl);
  const ctx = gl.getContext("webgl2")!;
  // Reading a pixel back waits for the GPU: without it a develop looks free.
  const sync = () => ctx.readPixels(0, 0, 1, 1, ctx.RGBA, ctx.UNSIGNED_BYTE, new Uint8Array(4));
  say(`${stem} · exposure ${exposure.toFixed(2)} · dpr ${devicePixelRatio} · ${p.gpuName()}`);
  p.denoise = null;
  const up = p.developFrame(frame);
  say(`upload ${up.upload.toFixed(0)} ms`);
  const view = { scale, cx: fx * meta.width, cy: fy * meta.height };
  const grid = document.getElementById("grid")!;
  const save = q.get("save") !== null;
  for (const name of names) {
    p.denoise = VARIANTS[name] ?? null;
    p.redevelop(); // the first develop of a setting compiles its shaders; time the next ones
    sync();
    let ms = Infinity;
    for (let i = 0; i < 3; i++) {
      const t0 = performance.now();
      p.redevelop();
      sync();
      ms = Math.min(ms, performance.now() - t0);
    }
    p.draw(view, 1, false);
    const fig = document.createElement("figure");
    const out = document.createElement("canvas");
    out.width = gl.width;
    out.height = gl.height;
    out.style.width = `${cw}px`;
    out.style.height = `${ch}px`;
    out.getContext("2d")!.drawImage(gl, 0, 0);
    if (save) {
      const blob = await new Promise<Blob>((r) => out.toBlob((b) => r(b!), "image/png"));
      await fetch(`/save?name=${stem}_${name}_s${scale}.png`, { method: "POST", body: blob });
    }
    const cap = document.createElement("figcaption");
    const n = p.noise;
    cap.textContent =
      `${name} · ${ms.toFixed(0)} ms` +
      (n ? ` · σY ${(n.luma * 255).toFixed(1)} σYs ${(n.smallLuma * 255).toFixed(2)} σC ${(n.chroma * 255).toFixed(2)} /255` : "");
    fig.append(out, cap);
    grid.append(fig);
  }
  say("done");
}

main().catch((e) => say(`ERROR ${e?.stack ?? e}`));
