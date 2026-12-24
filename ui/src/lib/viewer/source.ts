// Where the viewer's pixels come from: thumbnails and previews over pickadee://, sensor data through
// WebView2 shared buffers (taken inside the event handler, released after upload). Outside the
// app (mock mode) the preview is the mock's generated picture and there is no raw.

import { CACHED, inApp } from "../api";
import { imageUrl, unreadable } from "../mock";
import { Frames } from "./frames";
import type { SensorFrame } from "./pipeline";

const BASE = "http://pickadee.localhost";

interface SharedEvent {
  getBuffer(): ArrayBuffer;
  additionalData: Omit<SensorFrame, "data">;
}
interface HostChannel {
  addEventListener(type: "sharedbufferreceived", listener: (e: SharedEvent) => void): void;
  releaseBuffer(buffer: ArrayBuffer): void;
}

const host = (window as unknown as { chrome?: { webview?: HostChannel } }).chrome?.webview;
/** Each frame to a request of its photo answered 200; one no request can take is released (frames.ts). */
const frames = new Frames<SensorFrame>((frame) => releaseFrame(frame));
let listening = false;

function listen() {
  if (listening || !host) return;
  listening = true;
  host.addEventListener("sharedbufferreceived", (e) => {
    const meta = e.additionalData;
    frames.arrive(meta.id, { ...meta, data: new Uint16Array(e.getBuffer()) });
  });
}

export const thumbUrl = (id: number) => `${BASE}/thumb/${id}?${CACHED}`;

export interface Timed<T> {
  value: T;
  ms: number;
  /** Where the host took it from (`X-Source`): `memory` or `library`. */
  source: string;
}

/**
 * The camera's JPEG, decoded without applying its EXIF orientation (the viewer applies it): its
 * preview, or with `jpeg` the full-size one.
 */
export async function loadPreview(id: number, route: "preview" | "jpeg" = "preview"): Promise<Timed<ImageBitmap>> {
  const start = performance.now();
  if (!inApp) {
    const why = unreadable(id);
    if (why) throw new Error(why);
    const img = new Image();
    img.src = imageUrl(id);
    await img.decode();
    return { value: await createImageBitmap(img), ms: performance.now() - start, source: "memory" };
  }
  const res = await fetch(`${BASE}/${route}/${id}`);
  if (!res.ok) throw new Error(await res.text());
  const bitmap = await createImageBitmap(await res.blob(), { imageOrientation: "none" });
  return { value: bitmap, ms: performance.now() - start, source: res.headers.get("x-source") ?? "library" };
}

/**
 * The photo's sensor data. Call `releaseFrame` once it is uploaded. With `onlyMemory`, only a raw
 * already decoded in the host's memory comes, and null at once otherwise (fast-events stage A
 * §5.3). Null too when the host stopped the read because the photo is no longer wanted (409).
 */
export async function loadRaw(id: number, onlyMemory = false): Promise<(Timed<SensorFrame> & { copyMs: number; waitMs: number }) | null> {
  if (!host) throw new Error("no WebView2 host channel: run inside the app");
  listen();
  const start = performance.now();
  frames.ask(id);
  let res: Response;
  try {
    res = await fetch(`${BASE}/shared/${id}${onlyMemory ? "?only=memory" : ""}`);
  } catch (e) {
    frames.drop(id);
    throw e;
  }
  if (res.status === 204 || res.status === 409) {
    frames.drop(id);
    return null;
  }
  if (!res.ok) {
    frames.drop(id);
    throw new Error(await res.text());
  }
  const frame = await frames.take(id);
  return {
    value: frame,
    ms: performance.now() - start,
    source: res.headers.get("x-source") ?? "library",
    copyMs: Number(res.headers.get("x-copy-ms")),
    waitMs: Number(res.headers.get("x-wait-ms")),
  };
}

export function releaseFrame(frame: SensorFrame) {
  host?.releaseBuffer(frame.data.buffer as ArrayBuffer);
}

export async function log(line: string) {
  try {
    await fetch(`${BASE}/log`, { method: "POST", body: line });
  } catch {
    // outside the app there is no log route
  }
}
