<script lang="ts">
  // One photo: the camera's small JPEG and its raw requested together (the JPEG is drawn only if
  // the raw isn't there yet); fit or 100% at the eye (the user's mark, else the engine's eye, else
  // the AF point), or anywhere from the whole photo to 400% with Ctrl+wheel at the pointer (or a
  // pinch) and the zoom keys towards the eye (`zoomBy`); drag to pan whenever the photo is larger
  // than the view; clipping overlay; click to mark the eye when `marking` is
  // on. The raw is developed with noise reduction unless the user switched it off
  // (noise.svelte.ts), and again when they switch it. The eye box (Cull.dc.html, `.eyebox`) is a
  // quarter of the window the engine measured (the window is the head's scale), on the user's mark
  // when there is one, else on the engine's eye; with `eyeDrag` it can be dragged onto the real eye,
  // and it has no label until the engine has measured it there (`eyeState`). The animal (board CullFilters) is the engine's subject box
  // drawn as four rounded corners in lilac with its name above, while the mouse is over it or always
  // with `showSubjectBox` (B); it takes no pointer. While the photo is larger than the view, the navigator
  // (`navigator`; CullNavigator.dc.html, `.navig`) shows the whole photo in the bottom right corner
  // with a frame on the part on screen: a press in it centres the view there, a drag moves it. The lens (plan
  // cull-two-piles, Task 9; the approved mockup's `.mlens`) shows the raw at 100% around the eye in
  // the bottom corner away from the animal, drawn by the same pipeline pass as Z (sensor pixels,
  // not the JPEG), smaller on a small picture rather than over the eye box; dragging inside it pans
  // it, one device pixel of drag per image pixel. The
  // window is in sensor pixels and the lens is 1:1 of the raw, so in the app both wait for the raw
  // (the JPEG preview shows neither); in mock mode the picture stands in for one. At 100% the
  // whole view is 1:1 and the lens is left out.

  import { onDestroy, onMount, untrack, type Snippet } from "svelte";
  import { inApp, type PhotoSummary } from "../lib/api";
  import { cantRead, isHeif, unsupported } from "../lib/format";
  import { unreadable } from "../lib/unreadable.svelte";
  import { eyeState, insetLeft, sameEye } from "../lib/cull";
  import {
    actualView,
    clampView,
    displayedFromStored,
    displayedSize,
    displayedToScreen,
    eyeBoxSide,
    fitView,
    LENS,
    lensPlacement,
    navigatorFrame,
    navigatorPoint,
    navigatorRect,
    nudge,
    pan,
    pictureRect,
    screenToDisplayed,
    storedFromDisplayed,
    subjectRect,
    type View,
  } from "../lib/viewer/geometry";
  import { record } from "../lib/perf";
  import { noiseReduction } from "../lib/viewer/noise.svelte";
  import { DENOISE, Pipeline, type SensorFrame } from "../lib/viewer/pipeline";
  import { loadPreview, loadRaw, releaseFrame } from "../lib/viewer/source";
  import { settledRaw } from "../lib/viewer/settle";
  import { Ahead } from "../lib/viewer/ahead";

  interface Props {
    photo: PhotoSummary | null;
    zoomed: boolean;
    overlay: boolean;
    marking?: boolean;
    onmark?: (x: number, y: number) => void;
    onframe?: (frame: Omit<SensorFrame, "data">) => void;
    ontimings?: (t: Record<string, number | string>) => void;
    /** Show the RAW / JPEG preview chip (the Cull screen shows it in its toolbar instead). */
    chip?: boolean;
    /** The colour around the photo, as RGB from 0 to 1. */
    background?: [number, number, number];
    /** The engine's eye, as fractions of the stored image. */
    detected?: [number, number] | null;
    /** The engine's eye window: its side in sensor pixels, and whether the eye is soft. */
    eyeBox?: { size: number; soft: boolean } | null;
    showEyeBox?: boolean;
    /** The eye box can be dragged onto the real eye, and the lens panned (`oneyemove`). */
    eyeDrag?: boolean;
    /** The 1:1 lens on the eye (L). */
    lens?: boolean;
    /** The animal's box (x0, y0, x1, y1, fractions of the stored image): the lens keeps away from it. */
    subjectBox?: [number, number, number, number] | null;
    /** Draw the animal's corners on the photo even without the mouse over it. */
    showSubjectBox?: boolean;
    /** The animal's name, shown over its corners. */
    animalName?: string | null;
    /** The navigator while the photo is larger than the view: the whole photo, a frame on the part on screen. */
    navigator?: boolean;
    /** The navigator's distance from the view's right edge, in CSS pixels (Cull's buttons are in that corner); over 12, the lens keeps it too. */
    navRight?: number;
    /** A box centred on the view's foot, in CSS pixels (full screen's burst strip): the lens keeps clear of it. */
    clear?: { width: number; height: number; bottom: number } | null;
    /** The eye moved by a drag of the box or in the lens, as fractions of the stored image; `done` once let go. */
    oneyemove?: (x: number, y: number, done: boolean) => void;
    /** The photo's image size in sensor pixels, once its raw is shown (in mock mode, the picture's). */
    onimagesize?: (photo: number, w: number, h: number) => void;
    /**
     * The view's zoom as it changes: 100 is one sensor pixel per screen pixel; `fit` when the whole
     * photo shows; `free` when Ctrl+wheel or `zoomBy` set it (not Fit or 100% at the eye).
     */
    onscale?: (s: { percent: number; fit: boolean; free: boolean }) => void;
    /** Under the card of a photo Pickadee can't read (a .jpg that isn't a JPEG): what the user can do. */
    unreadableActions?: Snippet;
    /** The photo the user most likely goes to next: its raw is taken into the page ahead (lib/viewer/ahead.ts). */
    next?: number | null;
  }
  let {
    photo,
    zoomed,
    overlay,
    marking = false,
    onmark,
    onframe,
    ontimings,
    chip = true,
    background,
    detected = null,
    eyeBox = null,
    showEyeBox = false,
    eyeDrag = false,
    lens = false,
    subjectBox = null,
    showSubjectBox = false,
    animalName = null,
    navigator = false,
    navRight = 12,
    clear = null,
    oneyemove,
    onimagesize,
    onscale,
    unreadableActions,
    next = null,
  }: Props = $props();

  /** The next photo's sensor data, held in the page once the photo on screen shows its raw. */
  const ahead = new Ahead<SensorFrame>(
    async (id) => (await loadRaw(id, true))?.value ?? null,
    (frame) => releaseFrame(frame),
  );
  /** The photo whose raw is on screen: only then is the next one prepared. */
  let rawOn = $state<number | null>(null);
  $effect(() => {
    const id = rawOn !== null && rawOn === photo?.id && inApp ? next : null;
    untrack(() => ahead.want(id));
  });
  onDestroy(() => ahead.drop());

  /** The window, in sensor pixels, on a mark the engine hasn't measured yet (it has none): the eye box is a quarter of it. */
  const MARK_BOX = 96;
  /** The lens's border, in CSS pixels (its size and place: `lensPlacement`). */
  const LENS_BORDER = 2;
  /** How far the pointer goes, in CSS pixels, before a press on the box or the lens is a drag. */
  const DEAD_ZONE = 3;
  /** The most Ctrl+wheel and the zoom keys go to: 4 screen pixels per sensor pixel (400%). */
  const MAX_SCALE = 4;
  /** One press of a zoom key. */
  const ZOOM_STEP = Math.SQRT2;
  /** Ctrl+wheel: the zoom per pixel of wheel (a mouse notch is 100 px: about ×1.4). */
  const WHEEL_RATE = 0.0035;

  /** The view's element: it holds the pointer while the eye is dragged (the box and the lens come and go). */
  let wrap: HTMLDivElement | undefined = $state();
  let canvas: HTMLCanvasElement | undefined = $state();
  // State, so the effect that loads the first photo runs once the pipeline exists.
  let pipeline: Pipeline | null = $state(null);
  let view: View = { scale: 1, cx: 0, cy: 0 };
  let showing: "none" | "jpeg" | "raw" = $state("none");
  /** A HEIF photo's full-size picture is on screen: it has no raw, so that is its 1:1. */
  let whole = $state(false);
  let loaded = -1;
  /** The photo whose pixels the pipeline holds. */
  let drawn = -1;
  let dragging: { x: number; y: number } | null = null;
  /** The eye box on screen: its centre and side in CSS pixels, and how it is drawn. */
  let box = $state<{ x: number; y: number; side: number; state: "sharp" | "soft" | null } | null>(null);
  /** The lens on screen, in CSS pixels (its border included), and its border in CSS pixels. */
  let lensBox = $state<{ left: number; top: number; side: number; border: number } | null>(null);
  /** The eye while the box or the lens is dragged, and once let go until `photo.eye` follows. */
  let dragged: [number, number] | null = null;
  /**
   * A press on the eye box or in the lens: the pointer, where it and the eye started, on which
   * photo, and whether it has moved past the dead zone (a drag) yet.
   */
  let grab: { kind: "box" | "lens"; pointer: number; id: number; x: number; y: number; from: [number, number]; moved: boolean } | null = null;
  /** What is being pressed, for the cursor. */
  let grabbing = $state<"box" | "lens" | "nav" | null>(null);
  /** The animal's box on screen, in CSS pixels. */
  let animal = $state<{ left: number; top: number; width: number; height: number } | null>(null);
  /** The mouse is over the animal. */
  let overAnimal = $state(false);
  function hover(e: PointerEvent) {
    if (!animal || !wrap || grab) {
      overAnimal = false;
      return;
    }
    const r = wrap.getBoundingClientRect();
    const x = e.clientX - r.left;
    const y = e.clientY - r.top;
    overAnimal = x >= animal.left && x <= animal.left + animal.width && y >= animal.top && y <= animal.top + animal.height;
  }
  /** The navigator on screen, in CSS pixels, and its frame within it. */
  let nav = $state<{ left: number; top: number; width: number; height: number; frame: [number, number, number, number] } | null>(null);
  /** The navigator's element and its picture (always there, so the picture can be drawn as it shows). */
  let navEl: HTMLSpanElement | undefined = $state();
  let navCanvas: HTMLCanvasElement | undefined = $state();
  /** The navigator in device pixels on the view; null when it doesn't show. */
  let navRect: [number, number, number, number] | null = null;
  /** What the navigator's picture was drawn from, and a count of the images the pipeline was given. */
  let navDrawn = "";
  let imageVersion = 0;
  /** A press in the navigator: the pointer, and the view's centre from the point under it (displayed pixels). */
  let navGrab: { pointer: number; dx: number; dy: number } | null = null;

  function sizes() {
    const dpr = window.devicePixelRatio || 1;
    const [w, h] = pipeline?.imageSize() ?? [0, 0];
    const [dw, dh] = displayedSize(photo?.orientation ?? 1, w, h);
    return { vw: (canvas?.clientWidth ?? 0) * dpr, vh: (canvas?.clientHeight ?? 0) * dpr, w, h, dw, dh };
  }

  function target(): [number, number] {
    const { w, h, dw, dh } = sizes();
    const point = photo?.eye ?? detected ?? photo?.af;
    if (!point) return [dw / 2, dh / 2];
    return displayedFromStored(photo?.orientation ?? 1, w, h, point[0] * w, point[1] * h);
  }

  function reset() {
    const { vw, vh, dw, dh } = sizes();
    if (!dw) return;
    free = false;
    view = zoomed ? actualView(vw, vh, dw, dh, target()) : fitView(vw, vh, dw, dh);
  }

  // ----- Zoom: Ctrl+wheel at the pointer, the zoom keys towards the eye ---------------------------

  /** The view was zoomed with Ctrl+wheel or `zoomBy`, not set by Fit or 100% at the eye. */
  let free = false;

  /** The scale at which the whole photo shows. */
  function fitScale(): number {
    const { vw, vh, dw, dh } = sizes();
    return dw ? fitView(vw, vh, dw, dh).scale : 1;
  }

  /**
   * Zooms by `factor`, keeping the image point at (sx, sy) on the canvas (device pixels) where it
   * is; between the whole photo and MAX_SCALE. Crossing 100% stops there once: one sensor pixel per
   * screen pixel is the view that matters for focus.
   */
  function zoomAround(factor: number, sx: number, sy: number) {
    const { vw, vh, dw, dh } = sizes();
    if (!dw) return;
    const min = fitView(vw, vh, dw, dh).scale;
    let s = Math.min(Math.max(view.scale * factor, min), Math.max(MAX_SCALE, min));
    if ((view.scale - 1) * (s - 1) < 0) s = 1;
    if (Math.abs(s - view.scale) < 1e-9) return;
    const [dx, dy] = screenToDisplayed(view, vw, vh, sx, sy);
    view =
      s <= min + 1e-9 ? fitView(vw, vh, dw, dh) : clampView({ scale: s, cx: dx - (sx - vw / 2) / s, cy: dy - (sy - vh / 2) / s }, vw, vh, dw, dh);
    free = true;
    panned = true;
    draw();
  }

  /** The zoom keys: one step in (1) or out (-1), towards the eye (else the AF point) when it is in view. */
  export function zoomBy(dir: 1 | -1) {
    const { vw, vh, dw } = sizes();
    if (!dw) return;
    const [ex, ey] = displayedToScreen(view, vw, vh, ...target());
    const inView = ex >= 0 && ey >= 0 && ex <= vw && ey <= vh;
    zoomAround(dir > 0 ? ZOOM_STEP : 1 / ZOOM_STEP, inView ? ex : vw / 2, inView ? ey : vh / 2);
  }

  /** Back to Fit or 100% at the eye (whichever `zoomed` says), after a free zoom. */
  export function resetView() {
    panned = false;
    reset();
    draw();
  }

  function wheel(e: WheelEvent) {
    // A plain wheel is left alone (the column may scroll); Ctrl+wheel, and a pinch, zoom.
    if (!e.ctrlKey || !photo || !canvas) return;
    e.preventDefault();
    const px = e.deltaMode === 1 ? e.deltaY * 33 : e.deltaMode === 2 ? e.deltaY * 400 : e.deltaY;
    const rect = canvas.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    zoomAround(Math.exp(-Math.max(-200, Math.min(200, px)) * WHEEL_RATE), (e.clientX - rect.left) * dpr, (e.clientY - rect.top) * dpr);
  }

  /** The zoom last said through `onscale`. */
  let reported = "";
  function report() {
    if (!sizes().dw) return;
    const s = { percent: Math.round(view.scale * 100), fit: Math.abs(view.scale - fitScale()) < 1e-6, free };
    const key = `${s.percent}|${s.fit}|${s.free}`;
    if (key === reported) return;
    reported = key;
    onscale?.(s);
  }

  /** The eye the box and the lens are on: the one being dragged, else the user's mark, else the engine's. */
  const eyePoint = (): [number, number] | null => dragged ?? photo?.eye ?? detected;

  /** Whether the image under the view is this photo's raw (in mock mode, its picture). */
  function rawReady(): boolean {
    return photo !== null && drawn === photo.id && sizes().w > 0 && (showing === "raw" || whole || !inApp);
  }

  /**
   * Puts the eye box and the lens on the eye in the current view. Returns what the lens draws (the
   * eye in displayed pixels and the rectangle inside its border, in device pixels), or null.
   */
  function place(): { at: [number, number]; rect: [number, number, number, number] } | null {
    const { vw, vh, w, h, dw, dh } = sizes();
    const pt = eyePoint();
    if (!pt || marking || !rawReady()) {
      box = null;
      lensBox = null;
      return null;
    }
    const dpr = window.devicePixelRatio || 1;
    const o = photo!.orientation;
    const at = displayedFromStored(o, w, h, pt[0] * w, pt[1] * h);
    const [sx, sy] = displayedToScreen(view, vw, vh, at[0], at[1]);
    const side = eyeBoxSide(eyeBox?.size ?? MARK_BOX, view.scale, dpr);
    const here = { x: sx / dpr, y: sy / dpr, side };
    box = showEyeBox ? { ...here, state: eyeState(pt, detected, eyeBox?.soft ?? null) } : null;
    // In the picture's bottom corner away from the animal, else the other, else smaller (still
    // 1:1) rather than over the eye; none at 100%, where the whole view is 1:1. With the navigator
    // in the right corner (a zoom between Fit and 100%), the left one first.
    const keep: [number, number, number, number][] = [];
    if (clear)
      keep.push([Math.round((vw - clear.width * dpr) / 2), Math.round(vh - (clear.bottom + clear.height) * dpr), Math.round(clear.width * dpr), Math.round(clear.height * dpr)]);
    if (navRect) keep.push(navRect);
    const rect =
      lens && view.scale < 1 - 1e-6
        ? lensPlacement(Math.round(vw - (navRight > 12 ? navRight * dpr - LENS.gap * dpr : 0)), Math.round(vh), pictureRect(view, vw, vh, dw, dh), here, navRect ? true : insetLeft(subjectBox, o), dpr, keep)
        : null;
    if (!rect) {
      lensBox = null;
      return null;
    }
    const b = Math.max(1, Math.round(LENS_BORDER * dpr));
    lensBox = { left: rect[0] / dpr, top: rect[1] / dpr, side: rect[2] / dpr, border: b / dpr };
    // The raw is drawn inside the border, which hides its square corners under the rounded frame.
    return { at, rect: [rect[0] + b, rect[1] + b, rect[2] - 2 * b, rect[3] - 2 * b] };
  }

  /** Puts the animal's box on the photo in the current view. */
  function placeAnimal() {
    const { vw, vh, w, h } = sizes();
    if (!subjectBox || !photo || drawn !== photo.id || !w || failed !== null) {
      animal = null;
      return;
    }
    const dpr = window.devicePixelRatio || 1;
    const [x, y, bw, bh] = subjectRect(photo.orientation, w, h, subjectBox, view, vw, vh);
    animal = { left: x / dpr, top: y / dpr, width: bw / dpr, height: bh / dpr };
  }

  /**
   * Puts the navigator and its frame in the current view: there while the image on the canvas is
   * larger than the view. With `paint` (inside `draw`, before the view is drawn: the picture goes
   * through the photo's canvas), its picture is drawn again when the image or its size changed;
   * never on a pan.
   */
  function placeNav(o: number, paint: boolean) {
    const { vw, vh, dw, dh } = sizes();
    const dpr = window.devicePixelRatio || 1;
    const on = navigator && photo !== null && failed === null && dw > 0 && view.scale > fitScale() + 1e-6;
    navRect = on ? navigatorRect(Math.round(vw), Math.round(vh), dw, dh, dpr, navRight) : null;
    if (!navRect) {
      nav = null;
      if (navGrab) dropNav();
      return;
    }
    const [x, y, w, h] = navRect;
    const frame = navigatorFrame(view, vw, vh, dw, dh, navRect, dpr).map((v) => v / dpr) as [number, number, number, number];
    nav = { left: x / dpr, top: y / dpr, width: w / dpr, height: h / dpr, frame };
    const from = `${drawn}|${imageVersion}|${w}x${h}|${o}`;
    if (!paint || from === navDrawn || !navCanvas || !canvas || !pipeline?.drawWhole([0, 0, w, h], o)) return;
    navCanvas.width = w;
    navCanvas.height = h;
    navCanvas.getContext("2d")?.drawImage(canvas, 0, 0, w, h, 0, 0, w, h);
    navDrawn = from;
  }

  function draw() {
    if (!pipeline) return;
    const o = photo?.orientation ?? 1;
    placeNav(o, true);
    pipeline.draw(view, o, overlay);
    placeAnimal();
    let inset = place();
    // What was being dragged went (marking began, the lens was switched off or no longer fits):
    // the drag ends, unsaved.
    if (grab && (grab.kind === "box" ? !box : !lensBox)) {
      dropGrab();
      dragged = null;
      inset = place();
    }
    if (inset) pipeline.drawInset(inset.at, inset.rect, o);
    report();
  }

  let panned = false;

  /** Runs `fn` once the next frame is painted (or after 100 ms, when the page is hidden). */
  function afterPaint(fn: () => void) {
    let done = false;
    const run = () => {
      if (done) return;
      done = true;
      fn();
    };
    requestAnimationFrame(() => setTimeout(run));
    setTimeout(run, 100);
  }

  /** Keeps the same displayed point centred when the image under the view changes size. */
  function rescale(before: [number, number]) {
    const after = pipeline!.imageSize();
    if (!panned || !before[0]) {
      reset();
      return;
    }
    const ratio = after[0] / before[0];
    const { vw, vh, dw, dh } = sizes();
    // A free zoom keeps the photo the size it was on screen; Fit and 100% at the eye keep their scale.
    const scale = free ? view.scale / ratio : view.scale;
    view = clampView({ scale, cx: view.cx * ratio, cy: view.cy * ratio }, vw, vh, dw, dh);
  }

  /**
   * Why the photo on screen couldn't be shown (neither its JPEG nor its raw loaded): the last photo
   * is hidden rather than left under the new one's name, and this says why.
   */
  let failed = $state<string | null>(null);
  /** A damaged raw, while its JPEG is on screen. A camera not decoded yet is told by the tag in the details (`jpegTag`). */
  let note = $state<string | null>(null);

  /** A load's failure in words: the NAS away (protocol.rs's OFFLINE), or what went wrong. */
  function failureText(e: unknown): string {
    const message = String(e instanceof Error ? e.message : e);
    if (message.startsWith("offline:")) return "The library doesn't answer: this photo shows once it is back.";
    if (message.startsWith("unreadable:")) return message.split("\n")[0];
    return `Pickadee can't show this photo: ${message.split("\n")[0]}`;
  }

  async function show(p: PhotoSummary) {
    if (!pipeline) return;
    loaded = p.id;
    panned = false;
    failed = note = null;
    whole = false;
    let firstError: unknown = null;
    let rawWhy = "";
    const t: Record<string, number | string> = { id: p.id, name: p.name };
    const start = performance.now();
    let rawShown = false;
    rawOn = null;
    // Prepared ahead: the raw at once, no preview.
    const held = ahead.take(p.id);
    const jpeg = (held ? Promise.reject(new Error("held")) : loadPreview(p.id))
      .then((preview) => {
        if (loaded !== p.id || rawShown || !pipeline) {
          preview.value.close();
          return;
        }
        t.previewMs = Math.round(preview.ms);
        t.previewSource = preview.source;
        pipeline.showImage(preview.value);
        preview.value.close();
        imageVersion++;
        drawn = p.id;
        showing = "jpeg";
        reset();
        draw();
        // In mock mode the picture stands in for the raw.
        if (!inApp) onimagesize?.(p.id, ...pipeline.imageSize());
        t.firstPaintMs = Math.round(performance.now() - start);
        record({ what: "preview", ms: performance.now() - start, source: preview.source });
      })
      .catch((e) => {
        if (held) return;
        t.previewError = String(e);
        firstError ??= e;
      });
    const picture = async () => {
      const r = await settledRaw(p.id, () => loaded === p.id, async (id, onlyMemory) => (onlyMemory ? null : loadPreview(id, "jpeg")));
      if (r === null) return;
      if (loaded !== p.id || !pipeline) return r.value.close();
      const before = pipeline.imageSize();
      pipeline.showImage(r.value);
      r.value.close();
      imageVersion++;
      rawShown = whole = true;
      onimagesize?.(p.id, ...pipeline.imageSize());
      drawn = p.id;
      showing = "jpeg";
      rescale(before);
      draw();
    };
    const sensor = () => (
      held
        ? Promise.resolve({ value: held, ms: 0, source: "ahead", copyMs: 0, waitMs: 0 })
        : settledRaw(p.id, () => loaded === p.id, loadRaw)
    )
      .then((r) => {
        // Moved on before it settled, or the host stopped its read: the preview stays, no failure.
        if (r === null) return;
        if (loaded !== p.id || !pipeline) {
          releaseFrame(r.value);
          return;
        }
        const before = pipeline.imageSize();
        pipeline.denoise = noiseReduction.on ? DENOISE : null;
        const { upload, develop } = pipeline.developFrame(r.value);
        imageVersion++;
        const { data: _data, ...meta } = r.value;
        // Releasing the 50 MB buffer takes ~20 ms; the upload has copied it, so do it after paint.
        afterPaint(() => releaseFrame(r.value));
        rawShown = true;
        onframe?.(meta);
        onimagesize?.(p.id, ...pipeline.imageSize());
        drawn = p.id;
        showing = "raw";
        rawOn = p.id;
        rescale(before);
        draw();
        Object.assign(t, {
          rawSource: r.source,
          readMs: Math.round(meta.readMs),
          decodeMs: Math.round(meta.decodeMs),
          waitMs: Math.round(r.waitMs),
          copyMs: Math.round(r.copyMs),
          transferMs: Math.round(r.ms - r.waitMs - r.copyMs),
          uploadMs: Math.round(upload),
          developMs: Math.round(develop),
          noise: pipeline.noise ? (pipeline.noise.luma * 255).toFixed(1) : "off",
          rawOnScreenMs: Math.round(performance.now() - start),
        });
        t.firstPaintMs ??= t.rawOnScreenMs;
        record({ what: "raw", ms: performance.now() - start, source: r.source });
      });
    const raw = (inApp && isHeif(p.name) ? picture() : sensor())
      .catch((e) => {
        t.rawError = String(e);
        rawWhy = failureText(e);
        // Outside the app there is no raw: the picture alone stands for it.
        if (!inApp) return;
        firstError ??= e;
        // Not decoded: at 1:1 the camera's full-size JPEG stands in, not its small preview.
        if (rawWhy.startsWith("unreadable:")) return picture();
      });
    await Promise.allSettled([jpeg, raw]);
    if (loaded !== p.id) return;
    // Nothing of this photo reached the screen: say why, and don't leave the last one showing.
    if (drawn !== p.id && firstError !== null) {
      failed = failureText(firstError);
      if (failed.startsWith("unreadable:")) unreadable[p.id] = failed;
    } else if (rawWhy.startsWith("unreadable:") && !unsupported(rawWhy)) note = cantRead(rawWhy);
    ontimings?.(t);
  }

  /** Shows the photo again after it failed (the NAS is back, say). */
  export function retry() {
    if (photo && failed) {
      loaded = -1;
      show(photo);
    }
  }

  onMount(() => {
    pipeline = new Pipeline(canvas!);
    if (background) pipeline.background = background;
    const resize = new ResizeObserver(() => {
      reset();
      draw();
    });
    resize.observe(canvas!);
    // Not passive: Ctrl+wheel is the photo's zoom, never the page's.
    wrap!.addEventListener("wheel", wheel, { passive: false });
    return () => {
      resize.disconnect();
      wrap?.removeEventListener("wheel", wheel);
    };
  });

  $effect(() => {
    if (photo && pipeline && photo.id !== loaded) show(photo);
  });

  $effect(() => {
    // Zoom or overlay changed. A new decision on the same photo doesn't move the view. A drag of
    // the eye ends, unsaved: the view under it changed.
    void zoomed;
    void overlay;
    untrack(() => {
      if (grab) {
        dropGrab();
        dragged = null;
      }
      reset();
      draw();
    });
  });

  $effect(() => {
    // Noise reduction switched (N): the raw shown is developed again from what the GPU holds.
    const on = noiseReduction.on;
    untrack(() => {
      if (!pipeline) return;
      pipeline.denoise = on ? DENOISE : null;
      if (pipeline.redevelop() !== null) {
        imageVersion++;
        draw();
      }
    });
  });

  $effect(() => {
    // The engine's facts arrived or changed, the user's mark moved (or went), marking began or
    // ended, or the lens (L), the boxes (B) or the navigator was switched: the boxes move, and the
    // lens is drawn again.
    void detected;
    void eyeBox;
    void showEyeBox;
    void lens;
    void subjectBox;
    void showSubjectBox;
    void navigator;
    void navRight;
    void clear?.width;
    void clear?.height;
    void clear?.bottom;
    void marking;
    void photo?.id;
    void photo?.eye;
    untrack(() => {
      // Another photo: a drag on the last one ends (its mark was never let go). A drag let go is
      // shown until the photo's mark follows it (Cull sets it as it lets go).
      if (grab && grab.id !== photo?.id) dropGrab();
      if (!grab) dragged = null;
      if (photo && drawn === photo.id) draw();
      else {
        placeNav(photo?.orientation ?? 1, false);
        placeAnimal();
        place();
      }
    });
  });

  onDestroy(() => {
    pipeline = null;
  });

  /** A point on the canvas (client pixels) as fractions of the stored image; null off the image. */
  function storedAt(clientX: number, clientY: number): [number, number] | null {
    if (!photo) return null;
    const rect = canvas!.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    const { vw, vh, w, h, dw, dh } = sizes();
    const [dx, dy] = screenToDisplayed(view, vw, vh, (clientX - rect.left) * dpr, (clientY - rect.top) * dpr);
    if (!w || dx < 0 || dy < 0 || dx > dw || dy > dh) return null;
    const [x, y] = storedFromDisplayed(photo.orientation, w, h, dx, dy);
    return [x / w, y / h];
  }

  // ----- Moving the eye: drag the box onto it, or pan the lens ------------------------------------
  // The view's element holds the pointer, not the box or the lens: either can go mid-drag (a key
  // changes the photo, marking, the lens switched off), and the drag then ends, unsaved.

  /** Ends a press on the box or the lens, and lets the pointer go; the caller says what becomes of the dragged eye. */
  function dropGrab() {
    const g = grab;
    grab = null;
    grabbing = null;
    if (g && wrap?.hasPointerCapture(g.pointer)) wrap.releasePointerCapture(g.pointer);
  }

  function eyeDown(e: PointerEvent, kind: "box" | "lens") {
    const from = eyePoint();
    if (!eyeDrag || !photo || !from || e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    wrap?.setPointerCapture(e.pointerId);
    grab = { kind, pointer: e.pointerId, id: photo.id, x: e.clientX, y: e.clientY, from, moved: false };
    grabbing = kind;
  }

  function eyeMove(e: PointerEvent) {
    if (!grab || e.pointerId !== grab.pointer) return;
    // The button went up unseen (outside the window, a lost capture): the drag ends, unsaved.
    if (!(e.buttons & 1)) return eyeCancel();
    if (!photo || photo.id !== grab.id) return;
    // A press that hasn't moved past the dead zone is a click, not a drag.
    if (!grab.moved && Math.hypot(e.clientX - grab.x, e.clientY - grab.y) < DEAD_ZONE) return;
    const dpr = window.devicePixelRatio || 1;
    const { w, h } = sizes();
    if (!w) return;
    grab.moved = true;
    const [mx, my] = [(e.clientX - grab.x) * dpr, (e.clientY - grab.y) * dpr];
    // The box follows the pointer (device pixels over the view's scale); the lens is panned at 1:1,
    // one device pixel of drag per image pixel, the other way round. Both stay on the image.
    const [dx, dy] = grab.kind === "box" ? [mx / view.scale, my / view.scale] : [-mx, -my];
    const next = nudge(photo.orientation, w, h, grab.from, dx, dy);
    dragged = next;
    draw();
    oneyemove?.(next[0], next[1], false);
  }

  function eyeUp(e: PointerEvent) {
    const g = grab;
    if (!g || e.pointerId !== g.pointer) return;
    dropGrab();
    // A click (no drag), a drag let go where it began, or the photo changed under it: nothing is saved.
    if (!g.moved || !dragged || sameEye(dragged, g.from) || photo?.id !== g.id) {
      dragged = null;
      draw();
      return;
    }
    oneyemove?.(dragged[0], dragged[1], true);
  }

  /** The press ends without a mark: the eye goes back to where it was. */
  function eyeCancel() {
    if (!grab) return;
    dropGrab();
    dragged = null;
    draw();
  }

  // ----- The navigator: a press centres the view there, a drag moves it --------------------------

  /** The point of the photo (displayed pixels) under the pointer in the navigator. */
  function navAt(e: PointerEvent): [number, number] | null {
    if (!navRect || !navEl) return null;
    const dpr = window.devicePixelRatio || 1;
    const { dw, dh } = sizes();
    const r = navEl.getBoundingClientRect();
    return navigatorPoint(navRect, dw, dh, (e.clientX - r.left) * dpr, (e.clientY - r.top) * dpr);
  }

  /** The view with `at` (plus the press's offset) at its centre, kept on the photo. */
  function navTo(at: [number, number]) {
    if (!navGrab) return;
    const { vw, vh, dw, dh } = sizes();
    view = clampView({ scale: view.scale, cx: at[0] + navGrab.dx, cy: at[1] + navGrab.dy }, vw, vh, dw, dh);
    panned = true;
    draw();
  }

  function dropNav() {
    const g = navGrab;
    navGrab = null;
    if (grabbing === "nav") grabbing = null;
    if (g && navEl?.hasPointerCapture(g.pointer)) navEl.releasePointerCapture(g.pointer);
  }

  function navDown(e: PointerEvent) {
    // The press is the navigator's alone: it marks no eye, moves no eye box, pans nothing under it.
    e.stopPropagation();
    const at = navAt(e);
    if (e.button !== 0 || !at) return;
    e.preventDefault();
    const { vw, vh } = sizes();
    // Inside the frame, the frame is held where it was pressed; outside, the view centres there.
    const inside = Math.abs(at[0] - view.cx) <= vw / 2 / view.scale && Math.abs(at[1] - view.cy) <= vh / 2 / view.scale;
    navGrab = { pointer: e.pointerId, dx: inside ? view.cx - at[0] : 0, dy: inside ? view.cy - at[1] : 0 };
    grabbing = "nav";
    navEl?.setPointerCapture(e.pointerId);
    navTo(at);
  }

  function navMove(e: PointerEvent) {
    if (!navGrab || e.pointerId !== navGrab.pointer) return;
    e.stopPropagation();
    // The button went up unseen: the drag ends where it is.
    if (!(e.buttons & 1)) return dropNav();
    const at = navAt(e);
    if (at) navTo(at);
  }

  function navUp(e: PointerEvent) {
    if (navGrab && e.pointerId === navGrab.pointer) dropNav();
  }

  function down(e: PointerEvent) {
    if (marking && photo) {
      // A click off the image marks nothing; marking goes on.
      const at = storedAt(e.clientX, e.clientY);
      if (at) onmark?.(at[0], at[1]);
      return;
    }
    // Larger than the view (100% at the eye, or zoomed with Ctrl+wheel): a drag pans.
    if (view.scale > fitScale() + 1e-6) {
      dragging = { x: e.clientX, y: e.clientY };
      canvas!.setPointerCapture(e.pointerId);
    }
  }

  function move(e: PointerEvent) {
    if (!dragging) return;
    const dpr = window.devicePixelRatio || 1;
    const { vw, vh, dw, dh } = sizes();
    view = pan(view, vw, vh, dw, dh, (e.clientX - dragging.x) * dpr, (e.clientY - dragging.y) * dpr);
    if (e.clientX !== dragging.x || e.clientY !== dragging.y) panned = true;
    dragging = { x: e.clientX, y: e.clientY };
    draw();
  }
</script>

<!-- It holds the pointer while the eye is dragged (the box and the lens can go mid-drag). -->
<div
  bind:this={wrap}
  class="rawview"
  class:marking
  class:moving-box={grabbing === "box"}
  class:moving-lens={grabbing === "lens" || grabbing === "nav"}
  role="presentation"
  style:background={background ? `rgb(${background.map((c) => Math.round(c * 255)).join(",")})` : undefined}
  onpointermove={(e) => {
    eyeMove(e);
    hover(e);
  }}
  onpointerleave={() => (overAnimal = false)}
  onpointerup={eyeUp}
  onpointercancel={eyeCancel}
  onlostpointercapture={eyeCancel}
>
  <canvas bind:this={canvas} class:hidden={failed !== null} onpointerdown={down} onpointermove={move} onpointerup={() => (dragging = null)}
  ></canvas>
  {#if failed?.startsWith("unreadable:")}
    <!-- A .jpg that isn't a JPEG, or a raw not decoded (unreadable.rs): what it is, never a decoder's words. -->
    <div class="failed unread" role="status">
      <b><span aria-hidden="true">⚠</span>Pickadee can't read this file</b>
      <span>{failed.slice("unreadable:".length).trim().replace(/; Pickadee reads.*/, ".")}</span>
      {#if failed.includes("saved as .jpg")}
        <span class="why"
          >Phones and chat apps save WebP or their own formats under a .jpg name. Pickadee reads JPEGs, HEICs and camera raws, so it skips this
          file: no thumbnail, no engine. Nothing is moved or deleted.</span
        >
      {/if}
      {#if unreadableActions}<span class="acts">{@render unreadableActions()}</span>{/if}
    </div>
  {:else if failed}<p class="failed" role="status">{failed}</p>
  {:else if note}<p class="failed note" role="status">{note}</p>{/if}
  {#if animal && (showSubjectBox || overAnimal)}
    <span class="animal" aria-hidden="true" style:left="{animal.left}px" style:top="{animal.top}px" style:width="{animal.width}px" style:height="{animal.height}px"
      ><i class="tl"></i><i class="tr"></i><i class="bl"></i><i class="br"></i>{#if animalName}<span class="animal-name">{animalName}</span>{/if}</span
    >
  {/if}
  {#if box}
    <span
      class="eyebox"
      class:soft={box.state === "soft"}
      class:unmeasured={box.state === null}
      class:drag={eyeDrag}
      role="presentation"
      title={eyeDrag ? "Drag onto the real eye" : undefined}
      style:left="{box.x - box.side / 2}px"
      style:top="{box.y - box.side / 2}px"
      style:width="{box.side}px"
      style:height="{box.side}px"
      onpointerdown={(e) => eyeDown(e, "box")}
      >{#if box.state}<span class="eyetag">Eye · {box.state}</span>{/if}</span
    >
  {/if}
  {#if lensBox}
    <!-- The raw at 100% is drawn on the canvas under this frame (Pipeline.drawInset). -->
    <span
      class="eyelens"
      class:drag={eyeDrag}
      role="presentation"
      title={eyeDrag ? "Drag to move the eye" : undefined}
      style:left="{lensBox.left}px"
      style:top="{lensBox.top}px"
      style:width="{lensBox.side}px"
      style:height="{lensBox.side}px"
      style:border-width="{lensBox.border}px"
      onpointerdown={(e) => eyeDown(e, "lens")}><span class="lenstag">Eye 1:1{eyeDrag ? " · drag" : ""}</span></span
    >
  {/if}
  <!-- The navigator: its picture is copied from the photo's canvas (Pipeline.drawWhole), so it is always there to draw into. -->
  <span
    bind:this={navEl}
    class="navig"
    class:off={!nav}
    role="presentation"
    aria-hidden="true"
    style:left="{nav?.left ?? 0}px"
    style:top="{nav?.top ?? 0}px"
    style:width="{nav?.width ?? 0}px"
    style:height="{nav?.height ?? 0}px"
    onpointerdown={navDown}
    onpointermove={navMove}
    onpointerup={navUp}
    onpointercancel={navUp}
    onlostpointercapture={navUp}
    ondblclick={(e) => e.stopPropagation()}
  >
    <canvas bind:this={navCanvas}></canvas>
    {#if nav}
      <span
        class="navframe"
        style:left="{nav.frame[0]}px"
        style:top="{nav.frame[1]}px"
        style:width="{nav.frame[2]}px"
        style:height="{nav.frame[3]}px"
      ></span>
    {/if}
  </span>
  {#if chip}
    <span class="chip" class:raw={showing === "raw"}>{showing === "raw" ? "RAW" : showing === "jpeg" ? "JPEG preview" : "…"}</span>
  {/if}
</div>

<style>
  .rawview {
    position: relative;
    width: 100%;
    height: 100%;
    background: var(--ground);
    /* The animal's box goes past the view when the photo is zoomed in. */
    overflow: hidden;
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
    cursor: grab;
  }
  .marking canvas {
    cursor: crosshair;
  }
  /* The photo couldn't be shown: the last one isn't left under the new one's name. */
  canvas.hidden {
    visibility: hidden;
  }
  .failed {
    position: absolute;
    inset: 0;
    margin: auto;
    width: fit-content;
    max-width: min(80%, 440px);
    height: fit-content;
    padding: 10px 16px;
    border-radius: 10px;
    border: 1px solid color-mix(in srgb, var(--reject) 45%, var(--line-2));
    background: color-mix(in srgb, var(--ground) 90%, transparent);
    color: var(--text);
    font-size: 13px;
    line-height: 1.45;
    text-align: center;
  }
  .failed.note {
    inset: auto 0 12px;
    padding: 4px 10px;
    pointer-events: none;
  }
  .failed.unread {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-width: min(86%, 460px);
    padding: 18px 20px;
    text-align: left;
    border-color: var(--line-3);
    background: var(--card);
    color: var(--muted);
    font-size: 12.5px;
  }
  .failed.unread b {
    font-family: var(--display);
    font-size: 15px;
    font-weight: 600;
    color: var(--text);
  }
  .failed.unread b span {
    color: var(--reject);
    margin-right: 8px;
  }
  .failed.unread .why {
    color: var(--faint);
  }
  .failed.unread .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 8px;
  }
  /* While the eye is dragged the view holds the pointer: it shows the drag's cursor. */
  .moving-box,
  .moving-box * {
    cursor: move !important;
  }
  .moving-lens,
  .moving-lens * {
    cursor: grabbing !important;
  }
  .chip {
    position: absolute;
    top: 10px;
    right: 10px;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    padding: 3px 8px;
    border-radius: 999px;
    background: rgba(14, 12, 11, 0.7);
    color: var(--muted);
    border: 1px solid var(--line);
  }
  .chip.raw {
    color: var(--accent);
    border-color: var(--accent);
  }
  /* The animal (CullFilters.dc.html): its corners only, rounded, in the theme's accent, which no
     verdict uses (ui/AGENTS.md: colours come from the theme). */
  .animal {
    position: absolute;
    pointer-events: none;
    --c: var(--accent);
    --s: min(22px, 30%);
  }
  .animal i {
    position: absolute;
    width: var(--s);
    height: var(--s);
    border: 0 solid var(--c);
    filter: drop-shadow(0 0 1px rgba(0, 0, 0, 0.75));
  }
  .animal .tl {
    left: -1px;
    top: -1px;
    border-width: 2.5px 0 0 2.5px;
    border-top-left-radius: 10px;
  }
  .animal .tr {
    right: -1px;
    top: -1px;
    border-width: 2.5px 2.5px 0 0;
    border-top-right-radius: 10px;
  }
  .animal .bl {
    left: -1px;
    bottom: -1px;
    border-width: 0 0 2.5px 2.5px;
    border-bottom-left-radius: 10px;
  }
  .animal .br {
    right: -1px;
    bottom: -1px;
    border-width: 0 2.5px 2.5px 0;
    border-bottom-right-radius: 10px;
  }
  .animal-name {
    position: absolute;
    left: 0;
    bottom: calc(100% + 8px);
    padding: 3px 9px;
    border-radius: 6px;
    background: rgba(14, 12, 11, 0.82);
    color: var(--text);
    font-size: 12.5px;
    font-weight: 500;
    white-space: nowrap;
  }
  /* The engine's eye box (Cull.dc.html): accent when sharp, red when soft. */
  .eyebox {
    position: absolute;
    box-sizing: border-box;
    pointer-events: none;
    border: 1.5px solid var(--accent);
    border-radius: 4px;
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.45);
  }
  .eyebox.soft {
    border-color: var(--reject);
  }
  .eyetag {
    position: absolute;
    left: -1.5px;
    bottom: calc(100% + 6px);
    white-space: nowrap;
    font-size: 11px;
    font-weight: 600;
    padding: 3px 8px;
    border-radius: 6px;
    background: var(--accent);
    color: var(--ground);
  }
  .eyebox.soft .eyetag {
    background: var(--reject);
  }
  /* Draggable onto the real eye (the mockup's `.eyebox.drag`). */
  .eyebox.drag {
    pointer-events: auto;
    cursor: move;
    touch-action: none;
  }
  .eyebox.unmeasured {
    border-color: var(--text);
  }
  /* The lens's frame (the mockup's `.mlens`): the canvas shows the raw at 100% inside its border. */
  .eyelens {
    position: absolute;
    box-sizing: border-box;
    border: 2px solid rgba(255, 255, 255, 0.9);
    border-radius: 6px;
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.6);
    pointer-events: none;
  }
  .eyelens.drag {
    pointer-events: auto;
    cursor: grab;
    touch-action: none;
  }
  .eyelens.drag:active {
    cursor: grabbing;
  }
  /* The navigator (CullNavigator.dc.html, `.navig`): the whole photo, the part off screen dimmed. */
  .navig {
    position: absolute;
    z-index: 2;
    overflow: hidden;
    border-radius: 6px;
    background: #171412;
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.6);
    cursor: pointer;
    touch-action: none;
  }
  .navig.off {
    display: none;
  }
  .navig canvas {
    cursor: inherit;
  }
  .navig::after {
    content: "";
    position: absolute;
    inset: 0;
    border: 1px solid rgba(243, 238, 230, 0.34);
    border-radius: inherit;
    pointer-events: none;
  }
  .navframe {
    position: absolute;
    box-sizing: border-box;
    border: 1.5px solid #fff;
    border-radius: 2px;
    box-shadow:
      0 0 0 1px rgba(0, 0, 0, 0.6),
      0 0 0 400px rgba(7, 6, 5, 0.4);
    cursor: grab;
  }
  .lenstag {
    position: absolute;
    left: 4px;
    top: 4px;
    font-size: 10px;
    font-weight: 700;
    line-height: 14px;
    padding: 1px 6px;
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.72);
    color: #fff;
    white-space: nowrap;
    pointer-events: none;
  }
</style>
