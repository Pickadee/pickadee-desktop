// WebGL2 viewer. Each photo is developed once into a full-size RGBA8 texture with mipmaps:
// Malvar-He-Cutler demosaic, white balance, the camera matrix, exposure matched to the camera's
// JPEG with a soft highlight shoulder, sRGB, and clipping flags in alpha
// (0 = highlight clipped, 0.5 = shadow crushed, 1 = fine). Drawing (zoom, pan, orientation,
// overlay) only samples that texture. The camera's JPEG goes into the same texture first.
//
// Noise reduction (on unless `denoise` is null), after the develop and before the mipmaps, all
// on the GPU: the photo's own noise is measured (the Laplacian of its flattest blocks, read
// back), the colour is smoothed at a quarter of the size guided by brightness and brought back
// with it, and the brightness gets an edge-preserving filter; both strengths are multiples of the
// noise measured, so a clean photo is left nearly as it was.

import { insetView, wholeView, type View } from "./geometry.ts";

export interface SensorFrame {
  id: number;
  width: number;
  height: number;
  /** Pattern at the top-left of the cropped data, e.g. "RGGB". */
  cfa: string;
  black: number[];
  white: number[];
  /** As-shot multipliers R, G, B, G2 (null when the camera recorded none). */
  wb: (number | null)[];
  /** Row-major 3×3: white-balanced camera RGB → linear sRGB. */
  cam: number[];
  /** Gain that brings the raw to the camera JPEG's brightness. */
  exposure: number;
  orientation: number;
  histogram: { bins: number[][]; highlights: number[]; shadows: number[] };
  readMs: number;
  decodeMs: number;
  data: Uint16Array;
}

const FULLSCREEN = `#version 300 es
const vec2 P[3] = vec2[3](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
void main() { gl_Position = vec4(P[gl_VertexID], 0.0, 1.0); }`;

const DEVELOP = `#version 300 es
precision highp float;
precision highp int;
precision highp usampler2D;
uniform usampler2D raw;
uniform ivec2 size;
uniform float black[4];
uniform float white[4];
uniform int colors[4];
uniform vec3 wb;
uniform mat3 cam;
uniform float exposure;
out vec4 color;

float at(ivec2 p) {
  p = clamp(p, ivec2(0), size - 1);
  ivec2 q = p & ivec2(1);
  int i = q.y * 2 + q.x;
  return (float(texelFetch(raw, p, 0).r) - black[i]) / (white[i] - black[i]);
}

vec3 encode(vec3 c) {
  c = clamp(c, 0.0, 1.0);
  return mix(12.92 * c, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c));
}

// Soft roll-off above 80% so bright feathers don't clip hard after the exposure gain.
vec3 shoulder(vec3 x) {
  const float k = 0.8;
  vec3 over = k + (1.0 - k) * (1.0 - exp(-(x - k) / (1.0 - k)));
  return mix(x, over, step(k, x));
}

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  ivec2 q = p & ivec2(1);
  int here = colors[q.y * 2 + q.x];
  float C = at(p);
  float N = at(p + ivec2(0, -1)), S = at(p + ivec2(0, 1)), E = at(p + ivec2(1, 0)), W = at(p + ivec2(-1, 0));
  float NN = at(p + ivec2(0, -2)), SS = at(p + ivec2(0, 2)), EE = at(p + ivec2(2, 0)), WW = at(p + ivec2(-2, 0));
  float D = at(p + ivec2(1, 1)) + at(p + ivec2(-1, 1)) + at(p + ivec2(1, -1)) + at(p + ivec2(-1, -1));
  vec3 rgb;
  if (here == 1) {
    float h = (5.0 * C + 4.0 * (E + W) - D - (EE + WW) + 0.5 * (NN + SS)) / 8.0;
    float v = (5.0 * C + 4.0 * (N + S) - D + 0.5 * (EE + WW) - (NN + SS)) / 8.0;
    int side = colors[q.y * 2 + (q.x ^ 1)];
    rgb = side == 0 ? vec3(h, C, v) : vec3(v, C, h);
  } else {
    float g = (4.0 * C + 2.0 * (N + S + E + W) - (NN + SS + EE + WW)) / 8.0;
    float o = (6.0 * C + 2.0 * D - 1.5 * (NN + SS + EE + WW)) / 8.0;
    rgb = here == 0 ? vec3(C, g, o) : vec3(o, g, C);
  }
  rgb = clamp(rgb * wb, 0.0, 1.0);
  float flag = C >= 0.98 ? 0.0 : (C <= 0.002 ? 0.5 : 1.0);
  color = vec4(encode(shoulder(max(cam * rgb, 0.0) * exposure)), flag);
}`;

const DISPLAY = `#version 300 es
precision highp float;
uniform sampler2D img;
uniform vec2 imgSize;
uniform vec2 viewSize;
uniform vec3 view;
uniform int orientation;
uniform bool overlay;
uniform vec3 background;
out vec4 color;

vec2 storedFromDisplayed(vec2 d) {
  if (orientation == 3) return imgSize - d;
  if (orientation == 6) return vec2(d.y, imgSize.y - d.x);
  if (orientation == 8) return vec2(imgSize.x - d.y, d.x);
  return d;
}

void main() {
  vec2 screen = vec2(gl_FragCoord.x, viewSize.y - gl_FragCoord.y);
  vec2 s = storedFromDisplayed(view.yz + (screen - viewSize * 0.5) / view.x);
  if (any(lessThan(s, vec2(0.0))) || any(greaterThanEqual(s, imgSize))) {
    color = vec4(background, 1.0);
    return;
  }
  vec4 t = texture(img, s / imgSize);
  vec3 rgb = t.rgb;
  if (overlay) {
    if (t.a < 0.25) rgb = vec3(1.0, 0.25, 0.2);
    else if (t.a < 0.75) rgb = vec3(0.2, 0.45, 1.0);
  }
  color = vec4(rgb, 1.0);
}`;

// ----- Noise reduction ---------------------------------------------------------------------------
// The developed photo is read as brightness Y and colour (B − Y, R − Y), stored at a quarter of
// the size as 0.5 + half of it.

const YCC = `
const vec3 LUMA = vec3(0.299, 0.587, 0.114);
vec3 ycc(vec3 c) { float y = dot(c, LUMA); return vec3(y, c.b - y, c.r - y); }
vec3 rgb(float y, vec2 c) {
  float b = y + c.x, r = y + c.y;
  return clamp(vec3(r, (y - 0.299 * r - 0.114 * b) / 0.587, b), 0.0, 1.0);
}`;

/** A quarter of the size: the mean Y and colour of each 4×4 block. */
const DOWN = `#version 300 es
precision highp float;
uniform sampler2D img;
uniform ivec2 size;
out vec4 color;
${YCC}
void main() {
  ivec2 o = ivec2(gl_FragCoord.xy) * 4;
  vec3 sum = vec3(0.0);
  float n = 0.0;
  for (int y = 0; y < 4; y++) {
    for (int x = 0; x < 4; x++) {
      ivec2 p = o + ivec2(x, y);
      if (p.x < size.x && p.y < size.y) {
        sum += ycc(texelFetch(img, p, 0).rgb);
        n += 1.0;
      }
    }
  }
  sum /= max(n, 1.0);
  color = vec4(sum.x, sum.yz * 0.5 + 0.5, 1.0);
}`;

/**
 * The noise probe, one block per texel: the mean |Laplacian| (times 2) over 4×4 neighbouring
 * pixels of the full-size Y (red) and of the quarter-size Y, B − Y and R − Y (alpha, green, blue).
 * A block with a clipped or crushed pixel, or nearly black or white, doesn't show the noise as it
 * is: it is 1 in every channel. The flattest blocks give the noise (see `sigma`).
 */
const PROBE = `#version 300 es
precision highp float;
uniform sampler2D img;
uniform sampler2D small;
uniform ivec2 size;
uniform ivec2 smallSize;
uniform ivec2 probeSize;
out vec4 color;
${YCC}
void main() {
  vec2 t = gl_FragCoord.xy / vec2(probeSize);
  ivec2 p = clamp(ivec2(t * vec2(size)), ivec2(1), size - 5);
  ivec2 q = clamp(ivec2(t * vec2(smallSize)), ivec2(1), smallSize - 5);
  float y[36];
  vec3 s[36];
  bool off = false;
  float mean = 0.0, smallMean = 0.0;
  for (int i = 0; i < 36; i++) {
    ivec2 d = ivec2(i % 6 - 1, i / 6 - 1);
    vec4 c = texelFetch(img, p + d, 0);
    off = off || c.a < 0.75;
    y[i] = dot(c.rgb, LUMA);
    s[i] = texelFetch(small, q + d, 0).xyz * vec3(1.0, 2.0, 2.0);
    mean += y[i];
    smallMean += s[i].x;
  }
  mean /= 36.0;
  smallMean /= 36.0;
  // Above 0.9 the highlight shoulder squeezes the noise: such blocks would look cleaner than the photo.
  if (off || min(mean, smallMean) < 0.04 || max(mean, smallMean) > 0.9) {
    color = vec4(1.0);
    return;
  }
  float l = 0.0;
  vec3 m = vec3(0.0);
  for (int j = 1; j <= 4; j++) {
    for (int i = 1; i <= 4; i++) {
      int k = j * 6 + i;
      l += abs(4.0 * y[k] - 2.0 * (y[k - 1] + y[k + 1] + y[k - 6] + y[k + 6]) + y[k - 7] + y[k - 5] + y[k + 5] + y[k + 7]);
      m += abs(4.0 * s[k] - 2.0 * (s[k - 1] + s[k + 1] + s[k - 6] + s[k + 6]) + s[k - 7] + s[k - 5] + s[k + 5] + s[k + 7]);
    }
  }
  color = clamp(2.0 / 16.0 * vec4(l, m.y, m.z, m.x), 0.0, 1.0);
}`;

/** The colour at a quarter of the size, smoothed where Y and the colour are alike (cross-bilateral). */
const SMOOTH = `#version 300 es
precision highp float;
uniform sampler2D small;
uniform ivec2 smallSize;
uniform int radius;
uniform float yRange;
uniform float cRange;
out vec4 color;
void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec3 c0 = texelFetch(small, p, 0).xyz;
  float sd = max(float(radius) * 0.6, 0.5);
  float ks = -0.5 / (sd * sd), ky = -0.5 / (yRange * yRange), kc = -2.0 / (cRange * cRange);
  vec3 sum = vec3(0.0);
  float ws = 0.0;
  for (int dy = -radius; dy <= radius; dy++) {
    for (int dx = -radius; dx <= radius; dx++) {
      vec3 c = texelFetch(small, clamp(p + ivec2(dx, dy), ivec2(0), smallSize - 1), 0).xyz;
      vec3 d = c - c0;
      float w = exp(float(dx * dx + dy * dy) * ks + d.x * d.x * ky + dot(d.yz, d.yz) * kc);
      sum += w * c;
      ws += w;
    }
  }
  color = vec4(sum / ws, 1.0);
}`;

/**
 * The full size again: the brightness through an edge-preserving filter (0 range: left as it is),
 * the smoothed colour brought up from a quarter of the size where its brightness matches, and the
 * clipping flags as they were.
 */
const FINISH = `#version 300 es
precision highp float;
uniform sampler2D img;
uniform sampler2D small;
uniform sampler2D soft;
uniform ivec2 size;
uniform ivec2 smallSize;
uniform float lumaRange;
uniform bool chroma;
uniform float upRange;
out vec4 color;
${YCC}
float y(ivec2 p) { return dot(texelFetch(img, clamp(p, ivec2(0), size - 1), 0).rgb, LUMA); }
#define SORT(a, b) { float t = min(a, b); b = max(a, b); a = t; }
/** The median of nine (Devillard's network), on plain values: arrays would be slow under D3D. */
float median9(float p0, float p1, float p2, float p3, float p4, float p5, float p6, float p7, float p8) {
  SORT(p1, p2) SORT(p4, p5) SORT(p7, p8) SORT(p0, p1) SORT(p3, p4) SORT(p6, p7) SORT(p1, p2)
  SORT(p4, p5) SORT(p7, p8) SORT(p0, p3) SORT(p5, p8) SORT(p4, p7) SORT(p3, p6) SORT(p1, p4)
  SORT(p2, p5) SORT(p4, p7) SORT(p4, p2) SORT(p6, p4) SORT(p4, p2)
  return p4;
}
void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec4 here = texelFetch(img, p, 0);
  vec3 c0 = ycc(here.rgb);
  float l = c0.x;
  if (lumaRange > 0.0) {
    // Bilateral 5×5 whose range is measured from the 3×3 median, not from the pixel itself: an
    // outlier (the dark specks of high ISO) has no neighbour like it and would otherwise stay.
    float ref = median9(
      y(p + ivec2(-1, -1)), y(p + ivec2(0, -1)), y(p + ivec2(1, -1)),
      y(p + ivec2(-1, 0)), c0.x, y(p + ivec2(1, 0)),
      y(p + ivec2(-1, 1)), y(p + ivec2(0, 1)), y(p + ivec2(1, 1)));
    // exp(-r²/4.5 − d²/2σ²) as exp2, the spatial part folded into the range part's scale.
    float k = -0.5 / (lumaRange * lumaRange) * 1.442695, sum = 0.0, ws = 0.0;
    for (int dy = -2; dy <= 2; dy++) {
      for (int dx = -2; dx <= 2; dx++) {
        float v = y(p + ivec2(dx, dy)), d = v - ref;
        float w = exp2(float(dx * dx + dy * dy) * -0.320599 + d * d * k);
        sum += w * v;
        ws += w;
      }
    }
    l = sum / ws;
  }
  vec2 c = c0.yz;
  if (chroma) {
    vec2 s = (vec2(p) + 0.5) / 4.0 - 0.5;
    ivec2 s0 = ivec2(floor(s));
    vec2 f = s - vec2(s0);
    float k = -0.5 / (upRange * upRange), ws = 0.0;
    vec2 sum = vec2(0.0);
    for (int j = 0; j <= 1; j++) {
      for (int i = 0; i <= 1; i++) {
        ivec2 q = clamp(s0 + ivec2(i, j), ivec2(0), smallSize - 1);
        float d = texelFetch(small, q, 0).x - l;
        float w = (i == 0 ? 1.0 - f.x : f.x) * (j == 0 ? 1.0 - f.y : f.y) * exp(d * d * k) + 1e-6;
        sum += w * (texelFetch(soft, q, 0).yz * 2.0 - 1.0);
        ws += w;
      }
    }
    c = sum / ws;
  }
  color = vec4(rgb(l, c), here.a);
}`;

/**
 * Noise reduction's strengths, as multiples of the noise measured in the photo. Chosen on the
 * user's ISO 640–10000 A6700 frames (2026-11-11): stronger brightness smoothing (3σ) began to look
 * waxy on white feathers; non-local means did no better on the specks and was three times slower.
 */
export interface Denoise {
  /** Brightness: the edge-preserving filter's range, in noise sigmas (0: left as it is). */
  luma: number;
  /** Colour: the smoothing's colour range, in sigmas of the colour noise (0: left as it is). */
  chroma: number;
  /** The colour smoothing's radius at a quarter of the size (3: 7×7, ±12 sensor pixels). */
  chromaRadius: number;
}

export const DENOISE: Denoise = { luma: 2, chroma: 3, chromaRadius: 3 };

/** The noise measured in a developed photo, as standard deviations on the display's 0–1 scale. */
export interface Noise {
  /** Brightness at full size. */
  luma: number;
  /** Brightness and colour at a quarter of the size. */
  smallLuma: number;
  chroma: number;
}

/** Blocks in the probe: about every 32nd pixel of a 26 Mpx frame, each way. */
const PROBE_W = 192;
const PROBE_H = 128;

/**
 * The `p` quantile (0–1) of one channel of RGBA8 pixels, among the values under `below`, 0 to
 * 255, interpolated within a level; null when there is none.
 */
export function quantile(px: Uint8Array, channel: number, p: number, below = 256): number | null {
  const bins = new Uint32Array(256);
  for (let i = channel; i < px.length; i += 4) bins[px[i]]++;
  let total = 0;
  for (let v = 0; v < below; v++) total += bins[v];
  if (total === 0) return null;
  const at = total * p;
  let n = 0;
  for (let v = 0; v < below; v++) {
    if (bins[v] > 0 && n + bins[v] >= at) return v + (at - n) / bins[v] - 0.5;
    n += bins[v];
  }
  return below - 1;
}

/**
 * The noise sigma from the probe's blocks: the flattest 2% of them, so a frame textured almost
 * everywhere (a bird in reeds, all in focus) isn't taken for a much noisier one (a third too
 * noisy with texture on 80% of the frame, against nearly three times with a plain median). For
 * white noise σ, that 2% is at 2.341σ (4×4 blocks of overlapping Laplacians, measured). Clipped
 * blocks (255) aren't counted; with every block clipped there is nothing to measure: the floor, no
 * noise reduction to speak of.
 */
export function sigma(px: Uint8Array, channel: number): number {
  const q = quantile(px, channel, 0.02, 255);
  const floor = 0.25 / 255;
  return q === null ? floor : Math.max(Math.max(q, 0) / 255 / 2 / 2.341, floor);
}

function program(gl: WebGL2RenderingContext, fragment: string): WebGLProgram {
  const compile = (type: number, source: string) => {
    const s = gl.createShader(type)!;
    gl.shaderSource(s, source);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s) ?? "shader error");
    return s;
  };
  const p = gl.createProgram()!;
  gl.attachShader(p, compile(gl.VERTEX_SHADER, FULLSCREEN));
  gl.attachShader(p, compile(gl.FRAGMENT_SHADER, fragment));
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p) ?? "link error");
  return p;
}

/** Colour index (0 red, 1 green, 2 blue) at each 2×2 position of a pattern such as "RGGB". */
export function patternColors(cfa: string): number[] {
  return [...cfa.toUpperCase()].slice(0, 4).map((c) => (c === "R" ? 0 : c === "B" ? 2 : 1));
}

/** White balance relative to green; neutral when the camera recorded none. */
export function whiteBalance(wb: (number | null)[]): [number, number, number] {
  const [r, g, b] = wb;
  if (![r, g, b].every((v) => typeof v === "number" && Number.isFinite(v) && v > 0)) return [1, 1, 1];
  return [(r as number) / (g as number), 1, (b as number) / (g as number)];
}

/** A texture the passes write and read with texelFetch, and its size. */
interface Target {
  tex: WebGLTexture;
  w: number;
  h: number;
}

export class Pipeline {
  private canvas: HTMLCanvasElement;
  private gl: WebGL2RenderingContext;
  private develop: WebGLProgram;
  private display: WebGLProgram;
  private down: WebGLProgram;
  private probe: WebGLProgram;
  private smooth: WebGLProgram;
  private finish: WebGLProgram;
  private cfa: WebGLTexture;
  private image: WebGLTexture | null = null;
  private fbo: WebGLFramebuffer;
  private size: [number, number] = [0, 0];
  /** The developed photo before noise reduction, its quarter size, the smoothed colour, the probe. */
  private stage: Target | null = null;
  private small: Target | null = null;
  private soft: Target | null = null;
  private probed: Target | null = null;
  /** The raw whose sensor data is in `cfa`, while it is what is shown (for `redevelop`). */
  private frame: Omit<SensorFrame, "data"> | null = null;
  /** What the canvas shows around the photo, as RGB from 0 to 1 (the ground colour by default). */
  background: [number, number, number] = [0.039, 0.043, 0.051];
  /** Noise reduction for the next develop; null develops without it. */
  denoise: Denoise | null = DENOISE;
  /** The noise measured in the raw shown, when it was developed with noise reduction. */
  noise: Noise | null = null;

  constructor(canvas: HTMLCanvasElement) {
    const gl = canvas.getContext("webgl2", { antialias: false, powerPreference: "high-performance" });
    if (!gl) throw new Error("WebGL2 is not available");
    this.canvas = canvas;
    this.gl = gl;
    this.develop = program(gl, DEVELOP);
    this.display = program(gl, DISPLAY);
    this.down = program(gl, DOWN);
    this.probe = program(gl, PROBE);
    this.smooth = program(gl, SMOOTH);
    this.finish = program(gl, FINISH);
    this.cfa = gl.createTexture()!;
    this.fbo = gl.createFramebuffer()!;
  }

  /** `t` at w × h (reallocated only when the size changes), read with texelFetch. */
  private target(t: Target | null, w: number, h: number): Target {
    const gl = this.gl;
    if (t && t.w === w && t.h === h) return t;
    if (t) gl.deleteTexture(t.tex);
    const tex = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    return { tex, w, h };
  }

  /** Runs `prog` over the whole of `out`, with `inputs` bound to its samplers in order. */
  private pass(
    prog: WebGLProgram,
    out: WebGLTexture,
    w: number,
    h: number,
    inputs: [string, WebGLTexture][],
    set: (u: (n: string) => WebGLUniformLocation | null) => void,
  ) {
    const gl = this.gl;
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.fbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, out, 0);
    gl.viewport(0, 0, w, h);
    gl.useProgram(prog);
    const u = (n: string) => gl.getUniformLocation(prog, n);
    inputs.forEach(([name, tex], i) => {
      gl.activeTexture(gl.TEXTURE0 + i);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.uniform1i(u(name), i);
    });
    set(u);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  gpuName(): string {
    const info = this.gl.getExtension("WEBGL_debug_renderer_info");
    return String(this.gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : this.gl.RENDERER));
  }

  /** Stored size of what is shown, or [0, 0] before anything is. */
  imageSize(): [number, number] {
    return this.size;
  }

  private freshImage(): WebGLTexture {
    const gl = this.gl;
    if (this.image) gl.deleteTexture(this.image);
    this.image = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, this.image);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return this.image;
  }

  /** Shows a decoded JPEG (the camera's preview) until the raw is developed. Returns ms. */
  showImage(img: ImageBitmap): number {
    const gl = this.gl;
    const start = performance.now();
    this.freshImage();
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, img);
    gl.generateMipmap(gl.TEXTURE_2D);
    this.size = [img.width, img.height];
    this.frame = null;
    this.noise = null;
    return performance.now() - start;
  }

  /** Uploads sensor data and develops it. Returns { upload, develop } in ms. */
  developFrame(f: SensorFrame): { upload: number; develop: number } {
    const gl = this.gl;
    const start = performance.now();
    gl.bindTexture(gl.TEXTURE_2D, this.cfa);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 2);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.R16UI, f.width, f.height, 0, gl.RED_INTEGER, gl.UNSIGNED_SHORT, f.data);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.finish();
    const upload = performance.now() - start;
    const { data: _data, ...meta } = f;
    this.frame = meta;
    return { upload, develop: this.redevelop() ?? 0 };
  }

  /**
   * Develops the raw shown again from the sensor data still on the GPU (after `denoise` changed).
   * Returns ms, or null when what is shown isn't a raw.
   */
  redevelop(): number | null {
    const f = this.frame;
    if (!f) return null;
    const gl = this.gl;
    const start = performance.now();
    const [w, h] = [f.width, f.height];
    const image = this.freshImage();
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
    const d = this.denoise;
    let developed = image;
    if (d) {
      this.stage = this.target(this.stage, w, h);
      developed = this.stage.tex;
    }
    this.pass(this.develop, developed, w, h, [["raw", this.cfa]], (u) => {
      gl.uniform2i(u("size"), w, h);
      gl.uniform1fv(u("black"), f.black.slice(0, 4));
      gl.uniform1fv(u("white"), f.white.slice(0, 4));
      gl.uniform1iv(u("colors"), patternColors(f.cfa));
      gl.uniform3fv(u("wb"), whiteBalance(f.wb));
      gl.uniformMatrix3fv(u("cam"), true, f.cam);
      gl.uniform1f(u("exposure"), f.exposure ?? 1);
    });
    this.noise = d ? this.reduceNoise(d, w, h, image) : null;
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.bindTexture(gl.TEXTURE_2D, image);
    gl.generateMipmap(gl.TEXTURE_2D);
    gl.finish();
    this.size = [w, h];
    return performance.now() - start;
  }

  /** From `stage` into `out`: measures the noise, then reduces it by `d`. */
  private reduceNoise(d: Denoise, w: number, h: number, out: WebGLTexture): Noise {
    const gl = this.gl;
    const stage = this.stage!;
    const [sw, sh] = [Math.ceil(w / 4), Math.ceil(h / 4)];
    const small = (this.small = this.target(this.small, sw, sh));
    this.pass(this.down, small.tex, sw, sh, [["img", stage.tex]], (u) => gl.uniform2i(u("size"), w, h));

    const probed = (this.probed = this.target(this.probed, PROBE_W, PROBE_H));
    this.pass(
      this.probe,
      probed.tex,
      PROBE_W,
      PROBE_H,
      [
        ["img", stage.tex],
        ["small", small.tex],
      ],
      (u) => {
        gl.uniform2i(u("size"), w, h);
        gl.uniform2i(u("smallSize"), sw, sh);
        gl.uniform2i(u("probeSize"), PROBE_W, PROBE_H);
      },
    );
    const px = new Uint8Array(PROBE_W * PROBE_H * 4);
    gl.readPixels(0, 0, PROBE_W, PROBE_H, gl.RGBA, gl.UNSIGNED_BYTE, px);
    const noise: Noise = { luma: sigma(px, 0), smallLuma: sigma(px, 3), chroma: Math.max(sigma(px, 1), sigma(px, 2)) };

    const soft = (this.soft = this.target(this.soft, sw, sh));
    if (d.chroma > 0) {
      this.pass(this.smooth, soft.tex, sw, sh, [["small", small.tex]], (u) => {
        gl.uniform2i(u("smallSize"), sw, sh);
        gl.uniform1i(u("radius"), d.chromaRadius);
        gl.uniform1f(u("yRange"), 3 * noise.smallLuma);
        gl.uniform1f(u("cRange"), d.chroma * noise.chroma);
      });
    }
    this.pass(
      this.finish,
      out,
      w,
      h,
      [
        ["img", stage.tex],
        ["small", small.tex],
        ["soft", soft.tex],
      ],
      (u) => {
        gl.uniform2i(u("size"), w, h);
        gl.uniform2i(u("smallSize"), sw, sh);
        gl.uniform1f(u("lumaRange"), d.luma * noise.luma);
        gl.uniform1i(u("chroma"), d.chroma > 0 ? 1 : 0);
        gl.uniform1f(u("upRange"), Math.max(3 * noise.smallLuma, 4 / 255));
      },
    );
    return noise;
  }

  /** Sizes the canvas to its layout size; returns that size, in device pixels. */
  private resize(): [number, number] {
    const dpr = window.devicePixelRatio || 1;
    const w = Math.round(this.canvas.clientWidth * dpr);
    const h = Math.round(this.canvas.clientHeight * dpr);
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }
    return [w, h];
  }

  /** Draws what is shown with the view; the canvas is resized to its layout size first. */
  draw(view: View, orientation: number, overlay: boolean): void {
    const gl = this.gl;
    const [w, h] = this.resize();
    gl.viewport(0, 0, w, h);
    gl.clearColor(...this.background, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    if (!this.image) return;
    gl.useProgram(this.display);
    const u = (n: string) => gl.getUniformLocation(this.display, n);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.image);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, view.scale >= 1 ? gl.NEAREST : gl.LINEAR);
    gl.uniform1i(u("img"), 0);
    gl.uniform2f(u("imgSize"), this.size[0], this.size[1]);
    gl.uniform2f(u("viewSize"), w, h);
    gl.uniform3f(u("view"), view.scale, view.cx, view.cy);
    gl.uniform1i(u("orientation"), orientation);
    gl.uniform1i(u("overlay"), overlay ? 1 : 0);
    gl.uniform3f(u("background"), ...this.background);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  /**
   * Draws the image at 100% around `at` (displayed pixels) into `rect` (device pixels, top-left
   * origin), over what `draw` just drew (call it right after, in the same frame: the canvas keeps
   * nothing between frames). It is the same display pass as the photo, on the developed image with
   * its noise reduction, so the lens shows the pixels Z shows; never the clipping overlay. Past the
   * image's edge it shows the background.
   */
  drawInset(at: [number, number], rect: [number, number, number, number], orientation: number): void {
    if (!this.image) return;
    // The shader reads gl_FragCoord, which counts from the canvas's corner, not the viewport's: it
    // keeps the canvas's size, and the view puts `at` under the rectangle's centre.
    this.inset(insetView(this.canvas.width, this.canvas.height, rect, at), rect, orientation);
  }

  /**
   * Draws the whole image into `rect` (device pixels, top-left origin) of the canvas, sized to its
   * layout first, for the caller to copy out at once (the navigator's picture: `drawImage` from
   * this canvas, in the same task); `draw` then draws the view over it. The same display pass on
   * the developed image, through its mipmaps; never the clipping overlay. False when there is no
   * image.
   */
  drawWhole(rect: [number, number, number, number], orientation: number): boolean {
    if (!this.image) return false;
    const [vw, vh] = this.resize();
    const [dw, dh] = orientation === 6 || orientation === 8 ? [this.size[1], this.size[0]] : this.size;
    this.inset(wholeView(vw, vh, rect, dw, dh), rect, orientation);
    return true;
  }

  /** The display pass with `v`, in `rect` of the canvas only (device pixels, top-left origin). */
  private inset(v: View, rect: [number, number, number, number], orientation: number): void {
    const gl = this.gl;
    const [vw, vh] = [this.canvas.width, this.canvas.height];
    const [x, y, w, h] = rect;
    const glY = vh - y - h; // GL counts from the bottom
    gl.enable(gl.SCISSOR_TEST);
    gl.scissor(x, glY, w, h);
    gl.viewport(x, glY, w, h);
    gl.useProgram(this.display);
    const u = (n: string) => gl.getUniformLocation(this.display, n);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.image);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, v.scale >= 1 ? gl.NEAREST : gl.LINEAR);
    gl.uniform1i(u("img"), 0);
    gl.uniform2f(u("imgSize"), this.size[0], this.size[1]);
    gl.uniform2f(u("viewSize"), vw, vh);
    gl.uniform3f(u("view"), v.scale, v.cx, v.cy);
    gl.uniform1i(u("orientation"), orientation);
    gl.uniform1i(u("overlay"), 0);
    gl.uniform3f(u("background"), ...this.background);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.disable(gl.SCISSOR_TEST);
    gl.viewport(0, 0, vw, vh);
  }
}
