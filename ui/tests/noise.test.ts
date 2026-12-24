import assert from "node:assert/strict";
import { quantile, sigma } from "../src/lib/viewer/pipeline.ts";

// The probe's blocks as the shader makes them: the mean |Laplacian| over 4×4 neighbouring pixels,
// times 2, as 0–255; 255 for a block that is clipped.
let seed = 7;
function normal(): number {
  // Box–Muller on a small LCG, so the test is the same every run.
  const u = () => ((seed = (seed * 1103515245 + 12345) % 2 ** 31) + 1) / (2 ** 31 + 1);
  return Math.sqrt(-2 * Math.log(u())) * Math.cos(2 * Math.PI * u());
}
function block(s: number, texture: boolean): number {
  const y = Array.from({ length: 36 }, (_, i) => normal() * s + (texture ? 0.25 * Math.sin(i * 1.7) : 0));
  let sum = 0;
  for (let j = 1; j <= 4; j++) {
    for (let i = 1; i <= 4; i++) {
      const k = j * 6 + i;
      sum += Math.abs(4 * y[k] - 2 * (y[k - 1] + y[k + 1] + y[k - 6] + y[k + 6]) + y[k - 7] + y[k - 5] + y[k + 5] + y[k + 7]);
    }
  }
  return Math.min(255, Math.round((2 / 16) * sum * 255));
}
function probe(s: number, { texture = 0, clipped = 0, n = 192 * 128 } = {}): Uint8Array {
  const px = new Uint8Array(n * 4);
  for (let i = 0; i < n; i++) px[i * 4] = i < n * clipped ? 255 : block(s, i < n * (clipped + texture));
  return px;
}
const near = (got: number, want: number, tolerance: number, what: string) =>
  assert.ok(Math.abs(got / want - 1) < tolerance, `${what}: ${(got * 255).toFixed(2)} for ${(want * 255).toFixed(2)} /255`);

// ISO 8000 on the A6700 measured about 5/255 in brightness.
near(sigma(probe(5 / 255), 0), 5 / 255, 0.05, "pure noise");
near(sigma(probe(2 / 255), 0), 2 / 255, 0.1, "low noise");
// In-focus texture over much of the frame isn't taken for noise, nor are clipped blocks.
near(sigma(probe(5 / 255, { texture: 0.5 }), 0), 5 / 255, 0.15, "50% texture");
near(sigma(probe(5 / 255, { texture: 0.8 }), 0), 5 / 255, 0.35, "80% texture");
near(sigma(probe(5 / 255, { clipped: 0.5, texture: 0.3 }), 0), 5 / 255, 0.15, "half clipped, 30% texture");
near(sigma(probe(5 / 255, { clipped: 0.95 }), 0), 5 / 255, 0.15, "95% clipped");
// Nothing to measure, or a clean frame: the floor, never zero (the filters divide by it).
assert.equal(sigma(probe(5 / 255, { clipped: 1 }), 0), 0.25 / 255);
assert.equal(sigma(new Uint8Array(64 * 4), 0), 0.25 / 255);

// Quantiles, interpolated within a level, among the values under `below`.
const px = new Uint8Array([10, 0, 0, 0, 20, 0, 0, 0, 30, 0, 0, 0, 255, 0, 0, 0]);
// A level v holds its values evenly from v − 0.5 to v + 0.5.
assert.equal(quantile(px, 0, 0.25), 10.5);
assert.equal(quantile(px, 0, 0.5), 20.5);
assert.equal(quantile(px, 0, 0.5, 255), 20, "of 10, 20 and 30");
assert.equal(quantile(px, 1, 0.25), -0.25);
assert.equal(quantile(new Uint8Array([255, 0, 0, 0]), 0, 0.5, 255), null);

console.log("noise ok");
