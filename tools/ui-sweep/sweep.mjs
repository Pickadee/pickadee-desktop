// The screen sweep (spec 2026-12-18-verification-workflow): opens every screen of the mock UI in the
// default browser, headless, at each size, with real photos when data\dev\ui-photos has them, and writes a proof page:
// the request's parts beside the screens that show them, what changed since the approved set, the
// layout faults, the screens' checklists (screens.json) and recordings of keyboard flows. No packages:
// the DevTools protocol over Node's own WebSocket. See README.md.
//
//   node tools/ui-sweep/sweep.mjs [--base http://127.0.0.1:1421] [--only cull-photo,lifelist]
//                                [--request data/dev/ui-sweep/request.json] [--approve]
//
// Exit code 1 when a new fault, a checklist item or a request part fails.
import { execSync } from "node:child_process";
import { mkdirSync, writeFileSync, readFileSync, existsSync, readdirSync, copyFileSync, cpSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { connect, openBrowser } from "./cdp.mjs";

const repo = resolve(import.meta.dirname, "..", "..");
const arg = (n, d) => { const i = process.argv.indexOf(`--${n}`); return i < 0 ? d : process.argv[i + 1]; };
const flag = (n) => process.argv.includes(`--${n}`);
const base = arg("base", "http://127.0.0.1:1421");
const only = arg("only", "")?.split(",").filter(Boolean) ?? [];
const root = join(repo, "data", "dev", "ui-sweep");
const latest = join(root, "latest"), approved = join(root, "approved");

// The approved screens and the photos are in no commit, so a worktree uses the main checkout's.
const main = (() => { try { return resolve(repo, execSync("git rev-parse --git-common-dir", { cwd: repo }).toString().trim(), ".."); } catch { return repo; } })();
const shared = join(main, "data", "dev", "ui-sweep", "approved");

// --approve: the latest run becomes the set later runs are compared with.
if (flag("approve")) {
  if (!existsSync(latest)) { console.error("No run to approve yet."); process.exit(2); }
  for (const set of new Set([approved, shared])) {
    rmSync(set, { recursive: true, force: true });
    mkdirSync(set, { recursive: true });
    for (const f of readdirSync(latest)) if (f.endsWith(".png") && !f.endsWith(".diff.png")) copyFileSync(join(latest, f), join(set, f));
    copyFileSync(join(latest, "report.json"), join(set, "report.json"));
  }
  console.log(`Approved ${readdirSync(approved).length - 1} screenshots.`);
  process.exit(0);
}

if (main !== repo && existsSync(shared)) {
  rmSync(approved, { recursive: true, force: true });
  cpSync(shared, approved, { recursive: true });
}
const birds = (at) => join(at, "data", "dev", "ui-photos");
if (!existsSync(birds(repo)) && existsSync(birds(main))) cpSync(birds(main), birds(repo), { recursive: true });

const config = JSON.parse(readFileSync(join(import.meta.dirname, "screens.json"), "utf8"));
const screens = config.screens.filter((s) => !only.length || only.includes(s.name));
const requestFile = arg("request", existsSync(join(root, "request.json")) ? join(root, "request.json") : null);
const request = requestFile ? JSON.parse(readFileSync(requestFile, "utf8")) : null;
const photos = existsSync(join(repo, "data", "dev", "ui-photos"))
  ? readdirSync(join(repo, "data", "dev", "ui-photos")).filter((f) => f.endsWith(".jpg")).length : 0;
const withPhotos = (q) => (photos ? q + (q.includes("?") ? "&" : "?") + `photos=${photos}` : q);
// A live link replays the screen's clicks and keys through the app's own `?keys=` switch (devkeys.ts).
const liveUrl = (s) => {
  const keys = (s.steps ?? []).filter((x) => !x.startsWith("wait:")).map((x) => (x.startsWith("key:") ? x.slice(4) : x));
  const q = withPhotos(s.query);
  return base + "/" + q + (keys.length ? (q.includes("?") ? "&" : "?") + "keys=" + encodeURIComponent(keys.join(",")) : "");
};

rmSync(latest, { recursive: true, force: true });
mkdirSync(join(latest, "frames"), { recursive: true });

// ---- The browser and the DevTools protocol ----
try { await fetch(base); } catch { console.error(`Nothing at ${base}: start the mock (npm run dev, or preview pickadee-ui-mock).`); process.exit(2); }
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const procs = [];
const quit = () => procs.forEach((p) => p.kill());
// Each has a profile of its own: the page remembers its panels there, so two screens can't share one.
async function openPage(n) {
  const { proc, url } = await openBrowser(join(root, `browser-${n}`)).catch((e) => { quit(); console.error(e.message); process.exit(2); });
  procs.push(proc);
  const b = { ...await connect(url), consoleErrors: [] };
  b.on("Runtime.exceptionThrown", (p) => b.consoleErrors.push(p.exceptionDetails?.exception?.description?.split("\n")[0] ?? "exception"));
  b.on("Log.entryAdded", (p) => {
    if (p.entry.level !== "error" || /favicon/.test(p.entry.url ?? "")) return;
    b.consoleErrors.push((p.entry.text.slice(0, 160) + (p.entry.url ? ` (${p.entry.url.replace(base, "")})` : "")).trim());
  });
  await b.send("Page.enable"); await b.send("Runtime.enable"); await b.send("Log.enable");
  return b;
}

// The page has loaded with its pictures, then a beat for the screen's own first work.
async function settled({ evaluate }, max = 4000) {
  // A server just started takes longer than `max` to give its first page, which was then shot blank: up to
  // 39 s while another checkout was compiling.
  for (let i = 0; i < 300; i++) {
    try { if (await evaluate("document.body.innerText.trim() !== ''")) break; } catch { /* navigating */ }
    await sleep(200);
  }
  const start = Date.now();
  await sleep(250);
  while (Date.now() - start < max) {
    try {
      if (await evaluate(`document.readyState === 'complete' && [...document.images].filter(i => { const r = i.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight && r.width > 0; }).every(i => i.complete) && !!document.querySelector('#app *, body > div *')`)) break;
    } catch { /* navigating */ }
    await sleep(120);
  }
  // Pictures on screen fully drawn, or two runs differ by a half-painted photo.
  try {
    await evaluate(`Promise.race([Promise.all([...document.images].filter(i => { const r = i.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight && r.width > 0; })
      .map(i => i.decode().catch(() => {}))), new Promise(r => setTimeout(r, 2000))])`);
  } catch { /* navigating */ }
  await sleep(450);
}

// ---- Steps: real mouse clicks and key presses, as a person would (cdp.mjs) ----
async function runSteps({ click, key }, steps = []) {
  const problems = [];
  for (const s of steps) {
    const [kind, ...rest] = s.split(":"), v = rest.join(":");
    if (kind === "click") { const p = await click(v); if (p) problems.push(p); await sleep(250); }
    else if (kind === "key") { await key(v); await sleep(150); }
    else if (kind === "wait") await sleep(Number(v));
  }
  return problems;
}

// ---- The page checks: faults the maintainer has had to point out by hand ----
const CHECK = readFileSync(join(import.meta.dirname, "checks.js"), "utf8");

// ---- Run every screen at every size ----
// A panel one screen folds is remembered: each starts from the default layout.
const FRESH = ["Page.addScriptToEvaluateOnNewDocument", { source: 'try { for (const k of ["pickadee.cull.layout", "pickadee.sidebar.cull", "pickadee.sideEventsCollapsed", "pickadee.photoBoxes"]) localStorage.removeItem(k); } catch {}' }];
const views = config.sizes.flatMap(([w, h]) => screens.map((s) => ({ s, w, h })));
const report = new Array(views.length), recorded = new Array(views.length);
async function drawViews(b) {
  const { send, evaluate, listeners, consoleErrors } = b;
  await send(...FRESH);
  for (let n; (n = next++) < views.length;) {
    const { s, w, h } = views[n];
    const id = `${s.name}-${w}`;
    consoleErrors.length = 0;
    await send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 1, mobile: false });
    await send("Page.navigate", { url: base + "/" + withPhotos(s.query) });
    await settled(b);
    let frames = [];
    const record = s.record && w === config.sizes[0][0];
    const grab = (p) => { frames.push({ data: p.data, t: p.metadata.timestamp }); send("Page.screencastFrameAck", { sessionId: p.sessionId }); };
    if (record) { listeners.set("Page.screencastFrame", [grab]); await send("Page.startScreencast", { format: "jpeg", quality: 70, maxWidth: w, maxHeight: h, everyNthFrame: 2 }); }
    const stepProblems = await runSteps(b, s.steps);
    await sleep(record ? 1500 : 600); // a recording runs on until the next picture has loaded
    if (record) {
      await send("Page.stopScreencast"); listeners.delete("Page.screencastFrame");
      // Keep at most 10 frames a second, so a recording stays small.
      const kept = []; for (const f of frames) if (!kept.length || f.t - kept.at(-1).t >= 0.1) kept.push(f);
      const t0 = kept[0]?.t ?? 0;
      recorded[n] = { id, steps: s.steps, frames: kept.map((f, i) => {
        const file = `frames/${id}-${String(i).padStart(3, "0")}.jpg`;
        writeFileSync(join(latest, file), Buffer.from(f.data, "base64"));
        return { file, ms: Math.round((f.t - t0) * 1000) };
      }) };
    }
    // A headless browser draws a frame only for a screenshot, so a transition would be measured at its start.
    await evaluate("document.getAnimations().forEach((a) => a instanceof CSSTransition && a.finish())");
    let found;
    try { found = await evaluate(CHECK); } catch (e) { found = { faults: [["error", "the page checks failed: " + e.message]], words: 0, numbers: [] }; }
    if (found.words === 0 && !found.faults.length) found.faults.push(["blank", "nothing on the page"]);
    const expects = [];
    for (const x of [...(config.everywhere ?? []), ...(s.expect ?? [])]) {
      let ok; try { ok = !!(await evaluate(x.js)); } catch (e) { ok = false; }
      expects.push({ name: x.name, ok, see: x.see });
    }
    const shot = await send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(latest, `${id}.png`), Buffer.from(shot.result.data, "base64"));
    // A small copy for the page that travels on its own (proof-standalone.html).
    const small = await send("Page.captureScreenshot", { format: "jpeg", quality: 72 });
    writeFileSync(join(latest, `${id}.jpg`), Buffer.from(small.result.data, "base64"));
    report[n] = {
      id, screen: s.name, size: `${w}x${h}`, url: base + "/" + withPhotos(s.query), live: liveUrl(s), steps: s.steps ?? [],
      words: found.words, faults: [...found.faults, ...stepProblems.map((p) => ["step", p]), ...consoleErrors.map((c) => ["console", c])],
      notices: found.notices ?? [], expects,
    };
    process.stdout.write(".");
  }
}
// Four at once: a view is mostly waiting for the page, not work for the processor.
let next = 0;
const browsers = await Promise.all([0, 1, 2, 3].map(openPage));
await Promise.all(browsers.map(drawViews));
const recordings = recorded.filter(Boolean);
process.stdout.write("\n");

// ---- Compare with the approved set, in the browser (canvas pixels, no packages) ----
const first = browsers[0], { send, evaluate, diff } = first;
await send("Emulation.clearDeviceMetricsOverride");
await send("Page.navigate", { url: "about:blank" }); await sleep(300);
const before = existsSync(join(approved, "report.json")) ? JSON.parse(readFileSync(join(approved, "report.json"), "utf8")) : [];
// A fault the approved run already had is known; only new ones fail the run. A colour accepted on one screen
// is known on all of them, or each new screen would report the old ones again.
const rgb = (text) => text.match(/rgb\([^)]*\)/)?.[0];
const colours = new Set(before.flatMap((x) => x.faults).filter(([k]) => k === "colour").map(([, t]) => rgb(t)));
for (const r of report) {
  const known = new Set((before.find((x) => x.id === r.id)?.faults ?? []).map((f) => `${f[0]}|${f[1]}`));
  r.faults = r.faults.map(([k, t]) => [k, t, known.has(`${k}|${t}`) || (k === "colour" && colours.has(rgb(t)))]);
  const old = join(approved, `${r.id}.png`);
  if (!existsSync(old)) { r.change = null; continue; }
  const res = await diff(readFileSync(old), readFileSync(join(latest, `${r.id}.png`)));
  r.change = res.share;
  if (res.share > 0.005) writeFileSync(join(latest, `${r.id}.diff.png`), Buffer.from(res.png, "base64"));
}

// ---- The request's parts ----
const parts = [];
if (request) {
  for (const p of request.parts ?? request) {
    if (only.length && !only.includes(p.screen)) continue; // its screen wasn't part of this run
    const r = report.find((x) => x.screen === p.screen && (!p.size || x.size.startsWith(String(p.size)))) ?? report.find((x) => x.screen === p.screen);
    let ok = null;
    if (p.js && r) {
      await send("Emulation.setDeviceMetricsOverride", { width: Number(r.size.split("x")[0]), height: Number(r.size.split("x")[1]), deviceScaleFactor: 1, mobile: false });
      await send("Page.navigate", { url: r.url }); await settled(first);
      await runSteps(first, r.steps); await sleep(500);
      try { ok = !!(await evaluate(p.js)); } catch { ok = false; }
    }
    parts.push({ ...p, id: r?.id ?? null, url: r?.live ?? null, ok });
  }
}
browsers.forEach((b) => b.close()); quit();

writeFileSync(join(latest, "report.json"), JSON.stringify(report, null, 1));
const git = (() => { try { return execSync("git rev-parse --abbrev-ref HEAD", { cwd: repo }).toString().trim(); } catch { return "?"; } })();
const pageData = { report, parts, recordings, request, photos, git, hasApproved: before.length > 0 };
writeFileSync(join(latest, "proof.html"), proofPage(pageData, (f) => f));
// One file with its pictures inside, to send to a phone: JPEG screenshots, the diff overlays and frames as they are.
const inline = (f) => {
  const shotFile = /^[^/]+\.png$/.test(f) && !f.includes(".diff") ? f.replace(/\.png$/, ".jpg") : f;
  const file = join(latest, shotFile);
  if (!existsSync(file)) return f;
  return `data:image/${file.endsWith(".png") ? "png" : "jpeg"};base64,${readFileSync(file).toString("base64")}`;
};
writeFileSync(join(latest, "proof-standalone.html"), proofPage(pageData, inline));

// ---- Summary ----
const newFails = report.flatMap((r) => r.faults.filter((f) => !f[2]).map((f) => `${r.id}: ${f[0]} ${f[1]}`));
const failedExpects = [...new Set(report.flatMap((r) => r.expects.filter((x) => !x.ok).map((x) => `${r.screen}: ${x.name}`)))];
const failedParts = parts.filter((p) => p.ok === false).map((p) => p.part);
const changed = report.filter((r) => r.change > 0.005).map((r) => `${r.id} ${(r.change * 100).toFixed(1)}%`);
console.log(`${report.length} screenshots, ${photos} real photos${before.length ? "" : ", no approved set yet"}`);
console.log(`changed since approved: ${changed.length ? changed.join(", ") : "none"}`);
console.log(`new faults: ${newFails.length}${newFails.length ? "\n  " + newFails.slice(0, 25).join("\n  ") : ""}`);
console.log(`checklist items failing: ${failedExpects.length}${failedExpects.length ? "\n  " + failedExpects.join("\n  ") : ""}`);
if (request) console.log(`request parts failing: ${failedParts.length}${failedParts.length ? "\n  " + failedParts.join("\n  ") : ""}`);
console.log(`proof page: ${join(latest, "proof.html")} (to send: proof-standalone.html)`);
process.exit(newFails.length || failedExpects.length || failedParts.length ? 1 : 0);

// ---- The proof page ----
function proofPage({ report, parts, recordings, request, photos, git, hasApproved }, src) {
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const shot = (id, cls = "") => `<a href="${id}.png" target="_blank"><img class="${cls}" src="${src(id + ".png")}" loading="lazy" alt="${id}"></a>`;
  const mark = (ok) => (ok === true ? `<b class="ok">✓</b>` : ok === false ? `<b class="bad">✗</b>` : `<b class="see">look</b>`);
  const changed = report.filter((r) => r.change > 0.005);
  const faulty = report.filter((r) => r.faults.length);
  const failing = report.flatMap((r) => r.expects.filter((x) => !x.ok).map((x) => ({ ...x, r })));
  return `<!DOCTYPE html><html><head><meta charset="utf-8"><title>Pickadee proof</title><style>
  :root { color-scheme: dark; --bg:#0e0c0b; --panel:#171412; --line:#2a2522; --text:#ece6dd; --dim:#9b9188; --ok:#5fbf6f; --bad:#e5544b; --accent:#d9a86c; }
  body { margin:0; background:var(--bg); color:var(--text); font:14px/1.45 system-ui, sans-serif; }
  main { max-width:1500px; margin:auto; padding:28px 32px 80px; }
  h1 { font-size:22px; margin:0 0 4px; } h2 { font-size:16px; margin:36px 0 12px; border-bottom:1px solid var(--line); padding-bottom:6px; }
  .meta { color:var(--dim); } a { color:var(--accent); }
  .part, .card { background:var(--panel); border:1px solid var(--line); border-radius:10px; padding:12px 14px; margin:0 0 12px; }
  .part { display:grid; grid-template-columns: minmax(0,1fr) minmax(0,520px); gap:16px; align-items:start; } figure { margin:0; min-width:0; }
  img { max-width:100%; border-radius:6px; border:1px solid var(--line); display:block; }
  .trio { display:grid; grid-template-columns:minmax(0,2fr) minmax(0,1fr) minmax(0,1fr); gap:10px; align-items:start; } .trio figcaption { color:var(--dim); font-size:12px; margin-top:4px; }
  .grid { display:grid; grid-template-columns:repeat(auto-fill,minmax(min(300px,100%),1fr)); gap:12px; }
  .ok { color:var(--ok); } .bad { color:var(--bad); } .see { color:var(--accent); font-weight:600; }
  table { border-collapse:collapse; width:100%; } td { border-bottom:1px solid var(--line); padding:4px 8px; vertical-align:top; } td:first-child { white-space:nowrap; color:var(--dim); }
  .known { color:var(--dim); } .player img { cursor:pointer; } input[type=range] { width:100%; }
  details summary { cursor:pointer; color:var(--dim); }
  </style></head><body><main>
  <h1>Pickadee: what was built, before any build</h1>
  <div class="meta">${new Date().toLocaleString()} · branch ${esc(git)} · ${report.length} screenshots on the mock${photos ? ` with ${photos} real photos` : ""} · live at <a href="${esc(base)}">${esc(base)}</a></div>
  ${request ? `<h2>Your request</h2>${request.text ? `<p class="meta">${esc(request.text)}</p>` : ""}
  ${parts.map((p) => `<div class="part"><div>${mark(p.ok)} ${esc(p.part)}${p.note ? `<div class="meta">${esc(p.note)}</div>` : ""}${p.url ? `<div><a href="${esc(p.url)}" target="_blank">open it live</a></div>` : ""}</div><div>${p.id ? shot(p.id) : `<span class="bad">no screen shows this</span>`}</div></div>`).join("")}` : ""}
  ${recordings.length ? `<h2>Keyboard flows</h2>${recordings.map((rec, n) => `<div class="card player"><div class="meta">${esc(rec.steps.join(" → "))} · ${rec.frames.length} frames, click to play</div>
    <img id="p${n}" src="${rec.frames[0] ? src(rec.frames[0].file) : ""}"><input type="range" min="0" max="${rec.frames.length - 1}" value="0" id="r${n}"></div>`).join("")}` : ""}
  <h2>Changed since the approved set</h2>
  ${!hasApproved ? `<p class="meta">No approved set yet: this run becomes the first one when approved (node tools/ui-sweep/sweep.mjs --approve).</p>` :
    changed.length ? changed.map((r) => `<div class="card"><div>${esc(r.id)} · ${(r.change * 100).toFixed(1)}% of the screen changed · <a href="${esc(r.live)}" target="_blank">live</a></div>
    <div class="trio"><figure>${shot(r.id + ".diff")}<figcaption>what changed, in pink</figcaption></figure>
    <figure>${`<a href="../approved/${r.id}.png" target="_blank"><img src="${src("../approved/" + r.id + ".png")}"></a>`}<figcaption>approved</figcaption></figure><figure>${shot(r.id)}<figcaption>now</figcaption></figure></div></div>`).join("")
    : `<p class="ok">Nothing changed on any screen.</p>`}
  <h2>Checklists</h2>
  ${failing.length ? `<table>${failing.map((x) => `<tr><td>${esc(x.r.id)}</td><td>${mark(false)} ${esc(x.name)}</td></tr>`).join("")}</table>` : `<p class="ok">Every checklist item holds.</p>`}
  <details><summary>All items</summary><table>${report.flatMap((r) => r.expects.map((x) => `<tr><td>${esc(r.id)}</td><td>${mark(x.see ? null : x.ok)} ${esc(x.name)}</td></tr>`)).join("")}</table></details>
  <h2>Layout faults</h2>
  ${faulty.length ? `<table>${faulty.flatMap((r) => r.faults.map((f) => `<tr class="${f[2] ? "known" : ""}"><td>${esc(r.id)}</td><td>${f[2] ? "known · " : "<b class=bad>new</b> · "}${esc(f[0])}: ${esc(f[1])}</td></tr>`)).join("")}</table>` : `<p class="ok">None found.</p>`}
  ${report.some((r) => r.notices.length) ? `<details><summary>Notices (repeated counts and the like)</summary><table>${report.flatMap((r) => r.notices.map((n) => `<tr><td>${esc(r.id)}</td><td>${esc(n)}</td></tr>`)).join("")}</table></details>` : ""}
  <h2>Every screen</h2><div class="grid">${report.map((r) => `<figure>${shot(r.id)}<figcaption class="meta">${esc(r.id)} · ${r.words} words · <a href="${esc(r.live)}" target="_blank">live</a></figcaption></figure>`).join("")}</div>
  <script>const recs = ${JSON.stringify(recordings.map((r) => r.frames.map((f) => ({ ...f, file: src(f.file) }))))};
  recs.forEach((frames, n) => { const img = document.getElementById('p' + n), range = document.getElementById('r' + n); let timer;
    const show = (i) => { img.src = frames[i].file; range.value = i; };
    range.oninput = () => { clearTimeout(timer); show(+range.value); };
    img.onclick = () => { clearTimeout(timer); let i = 0; const step = () => { show(i); if (++i < frames.length) timer = setTimeout(step, frames[i].ms - frames[i - 1].ms); }; step(); }; });
  </script></main></body></html>`;
}
