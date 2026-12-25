// A first run of the real app that downloads the real models from a server on this computer, which is slow,
// drops the connection and sends one damaged file. It checks each state on screen, the files' hashes, that
// a restart goes on with the download, and that the engine then finds what is in the photos of a small
// library. Needs models/ (its files are what is served), 3 GB free, and the app built with:
//   npm run build; cargo build -p pickadee-app --features tauri/custom-protocol
//
//   node tools/models-rig/run.mjs [--library <a folder with event folders>]
//
// Without --library, copies of three raws from samples/. Everything is in data/dev/models-rig: screenshots in shots/. The copy of the models is removed at the end.
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, createReadStream, existsSync, mkdirSync, openSync, readdirSync, readFileSync, readSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { basename, join, resolve } from "node:path";
import { connect } from "../ui-sweep/cdp.mjs";

const repo = resolve(import.meta.dirname, "../..");
const dir = join(repo, "data/dev/models-rig");
const arg = (n) => (process.argv.includes(n) ? process.argv[process.argv.indexOf(n) + 1] : null);
const library = arg("--library") ? resolve(arg("--library")) : join(dir, "library");
const files = JSON.parse(readFileSync(join(repo, "src-tauri/models.json"), "utf8"));
const models = join(dir, "models");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

for (const d of ["data", "models", "shots", "library", "config"]) rmSync(join(dir, d), { recursive: true, force: true });
for (const d of ["data", "shots", "library", "config"]) mkdirSync(join(dir, d), { recursive: true });

if (!arg("--library")) {
  const event = join(library, "2026-05-23_Egrets");
  mkdirSync(event);
  for (const f of readdirSync(join(repo, "samples")).filter((n) => /^best__.*\.ARW$/.test(n)).slice(0, 3)) copyFileSync(join(repo, "samples", f), join(event, f.replace("best__", "")));
}

// ---- The server: 90 MB/s; `up` false drops every connection, as with no network ----
let up = true;
let damaged = 0;
const requests = [];
const sockets = new Set();
const PIECE = 4 << 20;
const server = createServer(async (req, res) => {
  if (!up) return req.socket.destroy();
  const f = files.find((x) => basename(x.file) === basename(req.url));
  if (!f) return res.writeHead(404).end();
  const from = Number(/bytes=(\d+)-/.exec(req.headers.range ?? "")?.[1] ?? 0);
  requests.push({ file: basename(f.file), from });
  // The first whole answer for the detector has one wrong byte.
  const spoil = f.file.endsWith("yolo11s-640.onnx") && damaged++ === 0;
  const fd = openSync(join(repo, "models", f.file), "r");
  res.writeHead(from ? 206 : 200, { "content-length": f.bytes - from });
  for (let at = from; at < f.bytes && !res.destroyed; at += PIECE) {
    const piece = Buffer.alloc(Math.min(PIECE, f.bytes - at));
    readSync(fd, piece, 0, piece.length, at);
    if (spoil && at === from) piece[1000] ^= 1;
    res.write(piece);
    while (res.writableNeedDrain && !res.destroyed) await sleep(5);
    await sleep(45);
  }
  res.end();
});
server.on("connection", (s) => (sockets.add(s), s.once("close", () => sockets.delete(s))));
await new Promise((r) => server.listen(0, "127.0.0.1", r));

// ---- The app, on folders of its own ----
const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^(PICKADEE_|WEBVIEW2_)/i.test(k)));
const port = 9700 + Math.floor(Math.random() * 90);
Object.assign(env, {
  PICKADEE_CONFIG: join(dir, "config/config.toml"),
  PICKADEE_DATA: join(dir, "data"),
  PICKADEE_LIBRARY: library,
  PICKADEE_MODELS: models,
  PICKADEE_MODELS_URL: `http://127.0.0.1:${server.address().port}`,
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
});
const target = resolve(repo, process.env.CARGO_TARGET_DIR ?? "target");
let app, page;
async function start() {
  app = spawn(join(target, "debug/pickadee.exe"), [], { env, stdio: "ignore" });
  let found;
  for (let i = 0; i < 150 && !found; i++) {
    if (app.exitCode !== null) throw new Error(`the app exited with ${app.exitCode}`);
    found = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json()).then((l) => l.find((t) => t.type === "page" && t.url.includes("tauri.localhost")), () => null);
    if (!found) await sleep(200);
  }
  page = await connect(found.webSocketDebuggerUrl);
  await page.send("Page.enable");
  for (let i = 0; i < 100 && !(await page.evaluate("!!window.__TAURI_INTERNALS__")); i++) await sleep(100);
  await page.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
}
const stop = () => app && app.exitCode === null && spawnSync("taskkill", ["/PID", String(app.pid), "/T", "/F"], { stdio: "ignore" });
const invoke = (cmd, a = {}) => page.evaluate(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(a)})`);
const click = async (words) => {
  const button = `[...document.querySelectorAll("button")].find((b) => b.textContent.trim() === ${JSON.stringify(words)})`;
  for (let i = 0; i < 50 && !(await page.evaluate(`!!${button}`)); i++) await sleep(100);
  await page.evaluate(`${button}.click()`);
};
const has = (words) => page.evaluate(`document.body.innerText.includes(${JSON.stringify(words)})`);
async function shot(name) {
  const { data } = (await page.send("Page.captureScreenshot", { format: "jpeg", quality: 85 })).result;
  writeFileSync(join(dir, "shots", `${name}.jpg`), Buffer.from(data, "base64"));
}
async function until(what, ok, ms = 30_000) {
  const since = Date.now();
  while (!(await ok())) {
    if (Date.now() - since > ms) throw new Error(`not in ${ms / 1000} s: ${what}`);
    await sleep(150);
  }
  console.log(`ok  ${what} (${((Date.now() - since) / 1000).toFixed(1)} s)`);
}
const status = () => invoke("models_status");
const state = async (s) => (await status()).state === s;

try {
  await start();
  await until("the welcome offers the models", () => has("Download the models while I set up"));
  await shot("1-welcome");
  await click("Set up Pickadee");
  await until("the damaged file is refused", () => has("A file arrived damaged"));
  if (existsSync(join(models, "detect/yolo11s-640.onnx"))) throw new Error("the damaged file took its place");
  await shot("2-damaged");
  await click("Try again");
  await until("the animal and its eye are in: the photo shows them", async () => (await page.evaluate("document.querySelectorAll('.ob-img .mark').length")) === 2);
  await shot("3-library");

  await click("Pause");
  await until("paused", () => state("paused"));
  const { done } = await status();
  await sleep(1500);
  if ((await status()).done !== done) throw new Error("it went on while paused");
  await click("Resume");
  await until("it goes on", async () => (await status()).done > done);

  up = false;
  sockets.forEach((s) => s.destroy());
  await until("no connection is said", () => has("No internet connection"));
  await shot("4-offline");
  up = true;
  await until("it goes on by itself", () => state("downloading"));

  // Closed in the middle, as by a crash.
  await until("some more is in", async () => (await status()).done > 400e6);
  stop();
  await sleep(1000);
  await start();
  await until("started again, it goes on by itself", () => state("downloading"));
  const engine = await invoke("engine_status");
  if (engine.device) throw new Error("the engine started before its models");

  await click("Set up Pickadee");
  await until("the library is checked", () => has("event folder"));
  await click("Continue");
  await until("the culling step", () => has("How you cull."));
  await click("Continue");
  await until("the last step", () => has("Suggestions start when the models are in."));
  await shot("5-ready");
  await until("every model is in", () => state("ready"), 90_000);
  await until("the setup says so", () => has("Models downloaded"));
  await shot("6-done");
  for (const f of files) {
    const h = createHash("sha256");
    for await (const c of createReadStream(join(models, f.file))) h.update(c);
    if (h.digest("hex") !== f.sha256 || statSync(join(models, f.file)).size !== f.bytes) throw new Error(`${f.file} differs`);
    if (existsSync(join(models, `${f.file}.part`))) throw new Error(`${f.file}.part is left`);
  }
  console.log(`ok  ${files.length} files, every hash right`);

  // The engine, without a restart.
  await click("Go to Events");
  let events = [];
  await until("the library's event is listed", async () => (events = (await invoke("home")).events ?? (await invoke("events"))).length > 0);
  for (const e of events) await invoke("open_event", { event: e.id });
  await until("the engine loads every model", async () => {
    const s = await invoke("engine_status");
    return s.detector && s.speciesModel && s.sceneModel;
  }, 90_000);
  await until("its photos are analysed", async () => (await invoke("engine_status")).total === 0, 180_000);
  for (const e of events) {
    const got = await invoke("assessments", { event: e.id }).catch(() => []);
    if (!got.some((a) => a.assessment)) throw new Error("no animal found in the photos");
    console.log(`    ${got.length} photos, ${got.filter((a) => a.assessment).length} with a suggestion`);
  }
  await until("the search finds them", async () => (await invoke("scene_search", { query: "a bird flying", event: null }).catch(() => null))?.hits.length > 0, 60_000);
  await shot("7-events");
  const again = requests.filter((r) => r.from > 0);
  console.log(`ok  ${requests.length} requests, ${again.length} went on from where they stopped: ${again.map((r) => `${r.file} at ${Math.round(r.from / 1e6)} MB`).join(", ")}`);
} catch (e) {
  console.error(`FAILED ${e.message}`);
  await shot("failed").catch(() => {});
  console.error(JSON.stringify(await status().catch(() => null)));
  process.exitCode = 1;
} finally {
  stop();
  server.close();
  server.closeAllConnections();
  rmSync(models, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
}
process.exit();
