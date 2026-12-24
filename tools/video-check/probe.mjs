// Plays real clips in Pickadee's own web view through the pickadee protocol (video review design, §9):
// whether the original and the camera proxy decode, how long a seek takes in the biggest clip,
// and where a one-frame step lands. The app runs with WebView2's debugging port on
// (WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223); see README.md.
// Usage: node tools/video-check/probe.mjs [port] [event name part]
const port = process.argv[2] ?? "9223";
const want = process.argv[3] ?? "CormorantSolo";
const page = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === "page");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r, { once: true }));
let n = 0;
const run = (expression) =>
  new Promise((resolve) => {
    const id = ++n;
    const on = (m) => {
      const msg = JSON.parse(m.data);
      if (msg.id !== id) return;
      ws.removeEventListener("message", on);
      resolve(msg.result?.exceptionDetails ? { thrown: msg.result.exceptionDetails.exception?.description } : msg.result?.result?.value);
    };
    ws.addEventListener("message", on);
    ws.send(JSON.stringify({ id, method: "Runtime.evaluate", params: { expression, awaitPromise: true, returnByValue: true } }));
  });

const invoke = (cmd, args) => `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)})`;
const events = await run(`${invoke("home", {})}.then((h) => h.events.map((e) => [e.id, e.name]))`);
const hit = events.find((e) => String(e[1]).includes(want));
if (!hit) throw new Error(`no event named like ${want}: ${JSON.stringify(events)}`);
const event = hit[0];
if (process.argv.includes("--rescan")) console.log("rescan:", await run(invoke("rescan_event", { event })));
const clips = await run(invoke("event_videos", { event }));
if (!Array.isArray(clips) || clips.length === 0) throw new Error(`no clips: ${JSON.stringify(clips)}`);
const big = clips.filter((c) => c.hasProxy).sort((a, b) => b.size - a.size)[0];
console.log(`${clips.length} clips; the biggest with a proxy: ${big.original}, ${(big.size / 2 ** 30).toFixed(2)} GB`);

for (const [label, url] of [
  ["proxy", `http://pickadee.localhost/vproxy/${big.id}`],
  ["original", `http://pickadee.localhost/video/${big.id}`],
]) {
  const r = await run(`(async () => {
    const v = document.createElement("video");
    v.muted = true; v.preload = "auto"; v.src = ${JSON.stringify(url)};
    v.style.cssText = "position:fixed;right:8px;bottom:8px;width:320px;z-index:9999";
    document.body.append(v);
    const once = (e) => new Promise((ok, no) => {
      v.addEventListener(e, ok, { once: true });
      v.addEventListener("error", () => no(v.error?.code), { once: true });
    });
    const t0 = performance.now();
    try { await once("loadeddata"); } catch (code) { v.remove(); return { decodes: false, error: code }; }
    const loaded = performance.now() - t0;
    const t1 = performance.now(); v.currentTime = v.duration * 0.8; await once("seeked");
    const seek = performance.now() - t1;
    const before = v.currentTime; v.currentTime = before + 1 / 50; await once("seeked");
    const step = v.currentTime - before;
    const out = { decodes: true, width: v.videoWidth, height: v.videoHeight, duration: +v.duration.toFixed(2),
                  loadedMs: Math.round(loaded), seekMs: Math.round(seek), stepS: +step.toFixed(4) };
    const from = v.currentTime; await v.play(); await new Promise((r) => setTimeout(r, 2000));
    out.playedS = +(v.currentTime - from).toFixed(2);
    const q = v.getVideoPlaybackQuality?.(); if (q) out.dropped = q.droppedVideoFrames + "/" + q.totalVideoFrames;
    v.pause(); v.remove(); return out;
  })()`);
  console.log(label, r);
}
ws.close();
