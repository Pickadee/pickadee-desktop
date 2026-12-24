import assert from "node:assert/strict";
import {
  actualView,
  displayedFromStored,
  displayedSize,
  eyeBoxSide,
  fitView,
  insetView,
  lensPlacement,
  lensRect,
  navigatorFrame,
  navigatorPoint,
  navigatorRect,
  nudge,
  pan,
  pictureRect,
  screenToDisplayed,
  storedFromDisplayed,
  subjectRect,
  wholeView,
} from "../src/lib/viewer/geometry.ts";

const [w, h] = [6192, 4128];

// Orientation round trips.
for (const o of [1, 3, 6, 8]) {
  for (const [x, y] of [[0, 0], [100, 50], [w, h], [3000, 4000]]) {
    const [dx, dy] = displayedFromStored(o, w, h, x, y);
    assert.deepEqual(storedFromDisplayed(o, w, h, dx, dy), [x, y], `orientation ${o}`);
  }
}
assert.deepEqual(displayedSize(6, w, h), [h, w]);
assert.deepEqual(displayedSize(3, w, h), [w, h]);
// Orientation 6: the stored bottom-left corner is shown top-left.
assert.deepEqual(storedFromDisplayed(6, w, h, 0, 0), [0, h]);
// Orientation 8: the stored top-right corner is shown top-left.
assert.deepEqual(storedFromDisplayed(8, w, h, 0, 0), [w, 0]);
// Unknown orientations are shown as stored.
assert.deepEqual(storedFromDisplayed(5, w, h, 10, 20), [10, 20]);

// Fit: the whole image, centred (here the height limits it).
const fit = fitView(1600, 1000, w, h);
assert.equal(fit.scale, 1000 / h);
assert.deepEqual([fit.cx, fit.cy], [w / 2, h / 2]);

// 100% at a point, kept inside the image.
assert.deepEqual(actualView(1500, 1000, w, h, [3000, 2000]), { scale: 1, cx: 3000, cy: 2000 });
assert.deepEqual(actualView(1500, 1000, w, h, [10, 10]), { scale: 1, cx: 750, cy: 500 });
assert.deepEqual(actualView(1500, 1000, w, h, [w, h]), { scale: 1, cx: w - 750, cy: h - 500 });

// Panning moves the image with the pointer, and stays inside it.
assert.deepEqual(pan({ scale: 1, cx: 3000, cy: 2000 }, 1500, 1000, w, h, 100, -50), { scale: 1, cx: 2900, cy: 2050 });
assert.deepEqual(screenToDisplayed({ scale: 2, cx: 100, cy: 100 }, 1000, 800, 500, 400), [100, 100]);
assert.deepEqual(screenToDisplayed({ scale: 2, cx: 100, cy: 100 }, 1000, 800, 700, 400), [200, 100]);

// The lens: `size` CSS px square, 10 CSS px from the bottom corner, in device pixels.
assert.deepEqual(lensRect(1000, 600, 140, false), [850, 450, 140, 140]);
assert.deepEqual(lensRect(1000, 600, 140, true), [10, 450, 140, 140]);
assert.deepEqual(lensRect(2000, 1200, 140, false, 2), [1700, 900, 280, 280]);
assert.deepEqual(lensRect(2000, 1200, 140, true, 2), [20, 900, 280, 280]);
// A fractional scale stays on whole device pixels.
assert.deepEqual(lensRect(1250, 750, 140, false, 1.25), [1062, 562, 175, 175]);

// The inset's view: 100%, with the lens's centre on `at`, on whole pixels (the canvas's size is
// the view's, so the display shader reads the window's pixel positions as they are).
{
  const v = insetView(1000, 600, [850, 450, 140, 140], [3000, 2000]);
  assert.equal(v.scale, 1);
  assert.deepEqual(screenToDisplayed(v, 1000, 600, 850 + 70, 450 + 70), [3000, 2000]);
  // A pixel's centre lands on an image pixel's centre, whatever the eye's fraction.
  const odd = insetView(1001, 601, [851, 451, 140, 140], [3000.3, 1999.6]);
  const [x, y] = screenToDisplayed(odd, 1001, 601, 851.5, 451.5);
  assert.equal(x % 1, 0.5);
  assert.equal(y % 1, 0.5);
}

// The picture as shown, within the canvas: letterboxed at fit, the whole canvas when zoomed in.
assert.deepEqual(pictureRect(fitView(1000, 600, 3000, 2000), 1000, 600, 3000, 2000), [50, 0, 900, 600]);
assert.deepEqual(pictureRect({ scale: 1, cx: 1500, cy: 1000 }, 1000, 600, 3000, 2000), [0, 0, 1000, 600]);

// The lens's place: the picture's bottom corner away from the animal; the other one, then smaller,
// rather than over the eye box (and its tag); none when nothing fits.
{
  const pic: [number, number, number, number] = [50, 0, 900, 600];
  const eye = (x: number, y: number, side = 28) => ({ x, y, side });
  assert.deepEqual(lensPlacement(1000, 600, pic, eye(800, 150), true), [60, 450, 140, 140], "away from the animal: left");
  assert.deepEqual(lensPlacement(1000, 600, pic, eye(800, 150), false), [800, 450, 140, 140]);
  assert.deepEqual(lensPlacement(1000, 600, pic, eye(120, 520), true), [800, 450, 140, 140], "the eye in that corner: the other");
  // A small picture: at most 60% of its shorter side.
  assert.deepEqual(lensPlacement(318, 154, [43, 0, 231, 154], eye(186, 55), true), [53, 52, 92, 92]);
  // Both corners near the eye: smaller (85% a step) until one is clear.
  assert.deepEqual(lensPlacement(300, 300, [0, 0, 300, 300], eye(150, 230), true), [10, 189, 101, 101], "140, then 119 cover it");
  assert.equal(lensPlacement(1000, 600, pic, eye(500, 300, 1000), true), null, "nothing clear of a huge box");
  // Device pixels at DPR 2, the box in CSS pixels.
  assert.deepEqual(lensPlacement(2000, 1200, [100, 0, 1800, 1200], eye(800, 150), true, 2), [120, 900, 280, 280]);
  // Something on the view's foot (full screen's burst strip): a lens it would touch goes above it,
  // a gap away; one beside it stays in its corner.
  const strip: [number, number, number, number] = [300, 520, 400, 70];
  assert.deepEqual(lensPlacement(1000, 600, pic, eye(800, 150), true, 1, strip), [60, 450, 140, 140], "beside the strip");
  assert.deepEqual(lensPlacement(1000, 600, [300, 0, 400, 600], eye(500, 150), true, 1, strip), [310, 372, 140, 140], "a portrait frame: above it");
  assert.deepEqual(lensPlacement(2000, 1200, [600, 0, 800, 1200], eye(500, 150), true, 2, [600, 1040, 800, 140]), [620, 744, 280, 280]);
  // Several things to keep clear of (the strip and the navigator): above each one it would touch.
  const whole: [number, number, number, number] = [0, 0, 1000, 600];
  const nav: [number, number, number, number] = [808, 508, 180, 80];
  assert.deepEqual(lensPlacement(1000, 600, whole, eye(500, 150), false, 1, [nav]), [850, 360, 140, 140], "above the navigator");
  assert.deepEqual(lensPlacement(1000, 600, whole, eye(500, 150), true, 1, [nav]), [10, 450, 140, 140], "the other corner is free");
  assert.deepEqual(lensPlacement(1000, 600, [300, 0, 400, 600], eye(500, 150), true, 1, [strip, nav]), [310, 372, 140, 140]);
  assert.deepEqual(lensPlacement(1000, 600, whole, eye(500, 150), false, 1, [[700, 520, 200, 70], [808, 400, 180, 100]]), [850, 252, 140, 140], "above both");
}

// The navigator: the whole photo in the view's bottom right corner, in the photo's shape; its long
// side an eighth of the view's width, between 120 and 180 CSS px; 12 CSS px from the foot and
// `right` from the right edge; on whole device pixels.
{
  assert.deepEqual(navigatorRect(960, 640, 6192, 4128), [828, 548, 120, 80]);
  assert.deepEqual(navigatorRect(1440, 900, 6192, 4128, 1, 59), [1201, 768, 180, 120], "full screen: left of the button");
  assert.deepEqual(navigatorRect(1200, 800, 6192, 4128), [1038, 688, 150, 100], "an eighth of the width");
  assert.deepEqual(navigatorRect(960, 640, 4128, 6192), [868, 508, 80, 120], "a portrait photo");
  assert.deepEqual(navigatorRect(1920, 1280, 6192, 4128, 2), [1656, 1096, 240, 160], "device pixels at DPR 2");
  // A small view (the compare view's halves): at most four tenths of the room each way; none under 48 px.
  assert.deepEqual(navigatorRect(243, 298, 6192, 4128), [143, 228, 88, 58]);
  assert.deepEqual(navigatorRect(200, 120, 6192, 4128), [130, 70, 58, 38]);
  assert.equal(navigatorRect(120, 80, 6192, 4128), null);
  assert.equal(navigatorRect(960, 640, 0, 0), null, "no image");
}

// The navigator's frame: the part of the photo on screen, within the navigator; cut to the photo,
// and 8 CSS px at least each way (kept inside).
{
  const rect: [number, number, number, number] = [1068, 708, 120, 80];
  const frame = (scale: number, cx: number, cy: number, dpr = 1) => navigatorFrame({ scale, cx, cy }, 1200, 800, 6000, 4000, rect, dpr);
  assert.deepEqual(frame(1, 3000, 2000), [48, 32, 24, 16]);
  assert.deepEqual(frame(1, 600, 400), [0, 0, 24, 16], "the top left corner");
  assert.deepEqual(frame(1, 5400, 3600), [96, 64, 24, 16], "the bottom right corner");
  assert.deepEqual(frame(4, 3000, 2000), [56, 36, 8, 8], "400%: 6 × 4, shown 8 × 8");
  assert.deepEqual(frame(4, 150, 100), [0, 0, 8, 8], "kept inside");
  assert.deepEqual(frame(4, 3000, 2000, 0.5), [57, 38, 6, 4], "4 px at half a device pixel per CSS pixel");
  // Wider than the view but not taller (a free zoom in a tall view): the frame takes the whole height.
  assert.deepEqual(navigatorFrame({ scale: 0.4, cx: 3000, cy: 2000 }, 1200, 2000, 6000, 4000, rect), [30, 0, 60, 80]);
  // A point of the navigator, as a point of the photo.
  assert.deepEqual(navigatorPoint(rect, 6000, 4000, 60, 40), [3000, 2000]);
  assert.deepEqual(navigatorPoint(rect, 6000, 4000, 0, 80), [0, 4000]);
}

// The view that draws the whole photo into a rectangle of the canvas (the navigator's picture).
{
  const close = (a: number[], b: number[]) => a.forEach((v, i) => assert.ok(Math.abs(v - b[i]) < 1e-6, `${a} vs ${b}`));
  const v = wholeView(1200, 800, [0, 0, 120, 80], 6000, 4000);
  assert.equal(v.scale, 0.02);
  close(screenToDisplayed(v, 1200, 800, 0, 0), [0, 0]);
  close(screenToDisplayed(v, 1200, 800, 120, 80), [6000, 4000]);
  // A rectangle a rounding away from the photo's shape is covered, never letterboxed.
  const odd = wholeView(1200, 800, [10, 20, 121, 80], 6000, 4000);
  assert.equal(odd.scale, 121 / 6000);
  close(screenToDisplayed(odd, 1200, 800, 10 + 60.5, 20 + 40), [3000, 2000]);
}

// The eye box: a quarter of the window the engine measured, at the view's scale, in CSS pixels;
// 16 px at least.
assert.equal(eyeBoxSide(328, 1), 82);
assert.equal(eyeBoxSide(328, 2, 2), 82);
assert.equal(eyeBoxSide(328, 0.15), 16);
assert.equal(eyeBoxSide(96, 1), 24);

// The animal's box on screen (device pixels), from fractions of the stored image, through the orientation.
{
  const box: [number, number, number, number] = [0.2, 0.2, 0.6, 0.8];
  assert.deepEqual(subjectRect(1, 1000, 500, box, { scale: 1, cx: 500, cy: 250 }, 1000, 500), [200, 100, 400, 300]);
  assert.deepEqual(subjectRect(3, 1000, 500, box, { scale: 1, cx: 500, cy: 250 }, 1000, 500), [400, 100, 400, 300]);
  assert.deepEqual(subjectRect(6, 1000, 500, box, { scale: 1, cx: 250, cy: 500 }, 500, 1000), [100, 200, 300, 400]);
  assert.deepEqual(subjectRect(8, 1000, 500, box, { scale: 1, cx: 250, cy: 500 }, 500, 1000), [100, 400, 300, 400]);
  // Zoomed in, it goes past the view.
  assert.deepEqual(subjectRect(1, 1000, 500, box, { scale: 2, cx: 500, cy: 250 }, 1000, 500), [-100, -50, 800, 600]);
}

// Nudging the eye: displayed sensor pixels, through the orientation, in stored fractions, kept on the image.
{
  const close = (a: number[], b: number[]) => a.forEach((v, i) => assert.ok(Math.abs(v - b[i]) < 1e-9, `${a} vs ${b}`));
  close(nudge(1, 1000, 500, [0.5, 0.5], 4, 0), [0.504, 0.5]);
  close(nudge(3, 1000, 500, [0.5, 0.5], 4, 0), [0.496, 0.5]);
  // Orientation 6 shows the stored bottom on the left: right on screen is up in the stored image.
  close(nudge(6, 1000, 500, [0.5, 0.5], 4, 0), [0.5, 0.492]);
  close(nudge(6, 1000, 500, [0.5, 0.5], 0, 4), [0.504, 0.5]);
  close(nudge(8, 1000, 500, [0.5, 0.5], 4, 0), [0.5, 0.508]);
  close(nudge(1, 1000, 500, [0.999, 0], 4, -4), [1, 0]);
}

console.log("geometry ok");
