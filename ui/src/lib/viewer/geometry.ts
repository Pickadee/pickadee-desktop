// Where things are on screen. "Stored" coordinates are the sensor image's pixels as decoded;
// "displayed" coordinates are the same image turned upright by its EXIF orientation. Cameras
// write orientations 1, 3, 6 and 8; others are shown as stored.

export interface View {
  /** Device pixels per image pixel: 1 is 100%. */
  scale: number;
  /** The displayed-image point at the centre of the view. */
  cx: number;
  cy: number;
}

export function displayedSize(o: number, w: number, h: number): [number, number] {
  return o === 6 || o === 8 ? [h, w] : [w, h];
}

export function storedFromDisplayed(o: number, w: number, h: number, dx: number, dy: number): [number, number] {
  switch (o) {
    case 3:
      return [w - dx, h - dy];
    case 6:
      return [dy, h - dx];
    case 8:
      return [w - dy, dx];
    default:
      return [dx, dy];
  }
}

export function displayedFromStored(o: number, w: number, h: number, x: number, y: number): [number, number] {
  switch (o) {
    case 3:
      return [w - x, h - y];
    case 6:
      return [h - y, x];
    case 8:
      return [y, w - x];
    default:
      return [x, y];
  }
}

/** The whole image, centred. */
export function fitView(viewW: number, viewH: number, dw: number, dh: number): View {
  return { scale: Math.min(viewW / dw, viewH / dh), cx: dw / 2, cy: dh / 2 };
}

/** Keeps the view inside the image (or centred where the image is smaller than the view). */
export function clampView(v: View, viewW: number, viewH: number, dw: number, dh: number): View {
  const halfW = viewW / 2 / v.scale;
  const halfH = viewH / 2 / v.scale;
  const cx = dw <= 2 * halfW ? dw / 2 : Math.min(Math.max(v.cx, halfW), dw - halfW);
  const cy = dh <= 2 * halfH ? dh / 2 : Math.min(Math.max(v.cy, halfH), dh - halfH);
  return { scale: v.scale, cx, cy };
}

/** 100%: one image pixel per device pixel, centred on `at` (displayed coordinates). */
export function actualView(viewW: number, viewH: number, dw: number, dh: number, at: [number, number]): View {
  return clampView({ scale: 1, cx: at[0], cy: at[1] }, viewW, viewH, dw, dh);
}

/** Drags the image by (dx, dy) device pixels. */
export function pan(v: View, viewW: number, viewH: number, dw: number, dh: number, dx: number, dy: number): View {
  return clampView({ scale: v.scale, cx: v.cx - dx / v.scale, cy: v.cy - dy / v.scale }, viewW, viewH, dw, dh);
}

export function screenToDisplayed(v: View, viewW: number, viewH: number, sx: number, sy: number): [number, number] {
  return [v.cx + (sx - viewW / 2) / v.scale, v.cy + (sy - viewH / 2) / v.scale];
}

export function displayedToScreen(v: View, viewW: number, viewH: number, dx: number, dy: number): [number, number] {
  return [(dx - v.cx) * v.scale + viewW / 2, (dy - v.cy) * v.scale + viewH / 2];
}

/** The lens's distance from the view's edges, in CSS pixels. */
const LENS_MARGIN = 10;

/**
 * The eye lens on the big photo: a `size` CSS px square `LENS_MARGIN` CSS px from the view's bottom
 * corner (left or right), as [x, y, w, h] in device pixels from the top-left, on whole pixels.
 */
export function lensRect(viewW: number, viewH: number, size: number, left: boolean, dpr = 1): [number, number, number, number] {
  const s = Math.round(size * dpr);
  const m = Math.round(LENS_MARGIN * dpr);
  return [left ? m : viewW - m - s, viewH - m - s, s, s];
}

type Rect = [number, number, number, number];

/** The image as shown in a `viewW` × `viewH` view, within it, as [x, y, w, h] on whole device pixels. */
export function pictureRect(v: View, viewW: number, viewH: number, dw: number, dh: number): Rect {
  const [x0, y0] = displayedToScreen(v, viewW, viewH, 0, 0).map((p) => Math.max(0, Math.round(p)));
  const [x1, y1] = displayedToScreen(v, viewW, viewH, dw, dh);
  return [x0, y0, Math.min(Math.round(viewW), Math.round(x1)) - x0, Math.min(Math.round(viewH), Math.round(y1)) - y0];
}

/**
 * The lens's sizes and the room it keeps, in CSS pixels: 140 px (spec §2.4), none under 64, at most
 * 60% of the picture's shorter side; `gap` from the eye box, whose tag (`tagW` × `tagH`, its gap
 * under it included) sits over the box's top-left corner.
 */
export const LENS = { size: 140, min: 64, share: 0.6, gap: 8, tagW: 90, tagH: 26 };

/** Whether `rect` (device pixels) comes within `LENS.gap` of the eye box (CSS pixels: centre and side) or its tag. */
function coversEye(rect: Rect, eye: { x: number; y: number; side: number }, dpr: number): boolean {
  const [x, y, w, h] = rect.map((v) => v / dpr);
  const half = eye.side / 2;
  const left = eye.x - half - LENS.gap;
  const right = Math.max(eye.x + half, eye.x - half + LENS.tagW) + LENS.gap;
  const top = eye.y - half - LENS.tagH - LENS.gap;
  const bottom = eye.y + half + LENS.gap;
  return right > x && left < x + w && bottom > y && top < y + h;
}

/**
 * Where the lens goes, as [x, y, w, h] in device pixels, or null: in the bottom corner of
 * `picture` (the image as shown, device pixels; `pictureRect`) away from the animal (`left`),
 * `LENS_MARGIN` from its edges and kept inside the `viewW` × `viewH` canvas; in the other corner
 * when that would cover the eye box (`eye`, CSS pixels); then smaller, 85% a step, still 1:1, until
 * a corner is clear; null under `LENS.min`. A lens that would come within `LENS.gap` of `clear`
 * (device pixels: what sits on the view's foot, full screen's burst strip, the navigator; one
 * rectangle or several) goes above it instead.
 */
export function lensPlacement(
  viewW: number,
  viewH: number,
  picture: Rect,
  eye: { x: number; y: number; side: number },
  left: boolean,
  dpr = 1,
  clear: Rect | Rect[] | null = null,
): Rect | null {
  const [px, py, pw, ph] = picture;
  const gap = Math.round(LENS.gap * dpr);
  const keep: Rect[] = clear === null ? [] : typeof clear[0] === "number" ? [clear as Rect] : (clear as Rect[]);
  const corner = (l: boolean, size: number): Rect => {
    const [x, y, s] = lensRect(pw, ph, size, l, dpr);
    const r: Rect = [Math.min(Math.max(0, px + x), viewW - s), Math.min(Math.max(0, py + y), viewH - s), s, s];
    // Above each one it touches; going up can meet another, so once more per rectangle.
    for (let pass = 0; pass < keep.length; pass++) {
      for (const c of keep) {
        if (r[0] < c[0] + c[2] + gap && r[0] + s > c[0] - gap && r[1] < c[1] + c[3] + gap && r[1] + s > c[1] - gap) r[1] = Math.max(0, c[1] - gap - s);
      }
    }
    return r;
  };
  const cap = Math.min(LENS.size, Math.floor((LENS.share * Math.min(pw, ph)) / dpr));
  for (let size = cap; size >= LENS.min; size = Math.floor(size * 0.85)) {
    for (const l of [left, !left]) {
      const r = corner(l, size);
      if (!coversEye(r, eye, dpr)) return r;
    }
  }
  return null;
}

/**
 * The view at 100% that puts `at` (displayed pixels) at the centre of `rect` (device pixels) in a
 * `viewW` × `viewH` view, its centre moved by under a pixel so that every screen pixel's centre
 * falls on an image pixel's centre (no half-pixel resampling at 1:1).
 */
export function insetView(viewW: number, viewH: number, rect: [number, number, number, number], at: [number, number]): View {
  const [x, y, w, h] = rect;
  const cx = at[0] - (x + w / 2 - viewW / 2);
  const cy = at[1] - (y + h / 2 - viewH / 2);
  return { scale: 1, cx: Math.round(cx - viewW / 2) + viewW / 2, cy: Math.round(cy - viewH / 2) + viewH / 2 };
}

/**
 * The navigator's sizes, in CSS pixels: its long side is `share` of the view's width, between `min`
 * and `max`; `margin` from the view's foot (and from its right edge, unless told otherwise); at
 * most `room` of the space the view has each way, and none under `least`. Its frame is `frame` at
 * least each way, so it can be seen and caught at 400%.
 */
export const NAVIGATOR = { min: 120, max: 180, share: 1 / 8, margin: 12, room: 0.4, least: 48, frame: 8 };

/**
 * The navigator on a zoomed photo: the whole photo (`dw` × `dh` displayed pixels) in the view's
 * bottom right corner, `right` CSS px from its right edge, as [x, y, w, h] in device pixels from the
 * top-left, on whole pixels; null when there is no image or no room for it.
 */
export function navigatorRect(viewW: number, viewH: number, dw: number, dh: number, dpr = 1, right = NAVIGATOR.margin): Rect | null {
  if (!(dw > 0 && dh > 0)) return null;
  const m = NAVIGATOR.margin * dpr;
  const long = Math.min(Math.max(viewW * NAVIGATOR.share, NAVIGATOR.min * dpr), NAVIGATOR.max * dpr);
  const k = Math.min(long / Math.max(dw, dh), (NAVIGATOR.room * (viewW - right * dpr - m)) / dw, (NAVIGATOR.room * (viewH - 2 * m)) / dh);
  const [w, h] = [Math.round(dw * k), Math.round(dh * k)];
  if (Math.max(w, h) < NAVIGATOR.least * dpr) return null;
  return [Math.round(viewW - right * dpr) - w, Math.round(viewH - m) - h, w, h];
}

/**
 * The navigator's frame: the part of the photo the view shows, as [x, y, w, h] in device pixels
 * from the top-left of the navigator (`rect`, from `navigatorRect`); cut to the photo, and
 * `NAVIGATOR.frame` at least each way, kept inside.
 */
export function navigatorFrame(v: View, viewW: number, viewH: number, dw: number, dh: number, rect: Rect, dpr = 1): Rect {
  const [x0, y0] = screenToDisplayed(v, viewW, viewH, 0, 0);
  const [x1, y1] = screenToDisplayed(v, viewW, viewH, viewW, viewH);
  const span = (from: number, to: number, full: number, size: number): [number, number] => {
    const lo = (Math.max(0, from) * size) / full;
    const hi = (Math.min(full, to) * size) / full;
    const least = Math.min(NAVIGATOR.frame * dpr, size);
    if (hi - lo >= least) return [lo, hi - lo];
    return [Math.min(Math.max((lo + hi) / 2 - least / 2, 0), size - least), least];
  };
  const [x, w] = span(x0, x1, dw, rect[2]);
  const [y, h] = span(y0, y1, dh, rect[3]);
  return [x, y, w, h];
}

/** A point of the navigator (device pixels from its top-left) as a point of the photo (displayed pixels). */
export function navigatorPoint(rect: Rect, dw: number, dh: number, x: number, y: number): [number, number] {
  return [(x * dw) / rect[2], (y * dh) / rect[3]];
}

/**
 * The view that draws the whole photo into `rect` (device pixels) of a `viewW` × `viewH` canvas:
 * the photo's centre on the rectangle's, at the scale that covers it (a rectangle a rounding away
 * from the photo's shape is filled, never letterboxed).
 */
export function wholeView(viewW: number, viewH: number, rect: Rect, dw: number, dh: number): View {
  const [x, y, w, h] = rect;
  const scale = Math.max(w / dw, h / dh);
  return { scale, cx: dw / 2 - (x + w / 2 - viewW / 2) / scale, cy: dh / 2 - (y + h / 2 - viewH / 2) / scale };
}

/**
 * The eye box: `share` of the window the engine measured around the eye (the window is the head's
 * scale, several times the eye), and `min` CSS px on screen at least.
 */
export const EYE_BOX = { share: 0.25, min: 16 };

/** The eye box's side on screen, in CSS pixels, for a window of `windowPx` sensor pixels. */
export function eyeBoxSide(windowPx: number, scale: number, dpr = 1): number {
  return Math.max(EYE_BOX.min, (windowPx * EYE_BOX.share * scale) / dpr);
}

/**
 * The animal's box on screen, as [x, y, w, h] in device pixels: `box` is (x0, y0, x1, y1) in
 * fractions of the stored image (`w` × `h`), turned upright by orientation `o`.
 */
export function subjectRect(o: number, w: number, h: number, box: Rect, v: View, viewW: number, viewH: number): Rect {
  const [ax, ay] = displayedToScreen(v, viewW, viewH, ...displayedFromStored(o, w, h, box[0] * w, box[1] * h));
  const [bx, by] = displayedToScreen(v, viewW, viewH, ...displayedFromStored(o, w, h, box[2] * w, box[3] * h));
  return [Math.min(ax, bx), Math.min(ay, by), Math.abs(bx - ax), Math.abs(by - ay)];
}

/**
 * A point (fractions of the stored image) moved by (dx, dy) pixels as displayed, i.e. turned
 * upright by orientation `o`, and kept on the image; the result is fractions of the stored image.
 */
export function nudge(o: number, w: number, h: number, at: [number, number], dx: number, dy: number): [number, number] {
  const [x, y] = displayedFromStored(o, w, h, at[0] * w, at[1] * h);
  const [dw, dh] = displayedSize(o, w, h);
  const [sx, sy] = storedFromDisplayed(o, w, h, Math.min(dw, Math.max(0, x + dx)), Math.min(dh, Math.max(0, y + dy)));
  return [sx / w, sy / h];
}
