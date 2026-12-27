// Saved scenarios: drives the app built from this tree, on a made-up card and its own data
// and library folders, over WebView2's debugging port, and screenshots each `shot` at both window
// sizes. Scenarios are the .txt files beside this one; see README.md.
//
//   node tools/scenarios/run.mjs [name ...] [--no-build]
//   node tools/scenarios/run.mjs --accept [name ...]     # after looking: the new reference shots
import { spawn, spawnSync, execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync, readFileSync, existsSync, readdirSync, copyFileSync, rmSync, globSync, statSync, unlinkSync } from "node:fs";
import { join, resolve, basename, relative } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { connect, openBrowser } from "../ui-sweep/cdp.mjs";

const repo = resolve(import.meta.dirname, "..", "..");
const out = join(repo, "data", "dev", "scenarios");
const SIZES = [[1440, 900], [1024, 700]];
const PATIENCE = 20_000;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// What differs from run to run by itself, hidden before a screenshot: this computer's free disk space, the caret.
const MASK = ".store .disk, .store .disk-free, .room { visibility: hidden !important } * { caret-color: transparent !important }";
const args = process.argv.slice(2);
const flags = new Set(args.filter((a) => a.startsWith("--")));
const names = args.filter((a) => !a.startsWith("--"));
const all = readdirSync(import.meta.dirname).filter((f) => f.endsWith(".txt")).map((f) => f.slice(0, -4));
const unknown = names.filter((n) => !all.includes(n));
if (unknown.length) fail(`no scenario ${unknown.join(", ")}; there are: ${all.join(", ")}`);
const chosen = names.length ? names : all;

function fail(message) {
  console.error(message);
  process.exit(2);
}

if (flags.has("--accept")) {
  const accepted = join(out, "accepted");
  mkdirSync(accepted, { recursive: true });
  for (const name of chosen) {
    const from = join(out, "latest", name);
    const shots = existsSync(from) ? readdirSync(from).filter((f) => /^\d+-.*-\d+\.png$/.test(f)) : [];
    if (!shots.length) continue;
    for (const f of readdirSync(accepted)) if (f.startsWith(`${name}--`)) rmSync(join(accepted, f));
    for (const f of shots) copyFileSync(join(from, f), join(accepted, `${name}--${f}`));
    console.log(`${name}: ${shots.length} screenshots accepted`);
  }
  process.exit(0);
}

// ---- A scenario file: `runs:`, `fixture:` and `query:` lines, then one step per line ----
function parse(name) {
  const scenario = { name, runs: "app", fixture: "none", query: "", steps: [] };
  readFileSync(join(import.meta.dirname, `${name}.txt`), "utf8").split(/\r?\n/).forEach((line, i) => {
    const text = line.trim();
    if (!text || text.startsWith("#")) return;
    const head = /^(runs|fixture|query):\s*(.*)$/.exec(text);
    if (head) return void (scenario[head[1]] = head[2]);
    const [verb, ...rest] = text.split(" ");
    if (!STEPS[verb]) fail(`${name}.txt line ${i + 1}: unknown step "${verb}"`);
    scenario.steps.push({ line: i + 1, text, verb, arg: rest.join(" ").trim() });
  });
  return scenario;
}

// Retries until `look` gives { ok: true } or patience runs out; then says what was seen.
async function until(expected, look) {
  const end = Date.now() + PATIENCE;
  let r;
  do {
    try { r = await look(); } catch (e) { r = { ok: false, seen: e.message }; }
    if (r.ok) return;
    await sleep(200);
  } while (Date.now() < end);
  throw Object.assign(new Error("not as expected"), { expected, seen: r.seen });
}

const files = (dir) => (existsSync(dir) ? readdirSync(dir, { recursive: true }).map((f) => join(dir, f)).filter((f) => statSync(f).isFile()) : []);
const hash = (f) => createHash("sha256").update(readFileSync(f)).digest("hex");
const split = (arg) => {
  const at = arg.lastIndexOf(" = ");
  return at < 0 ? [arg, undefined] : [arg.slice(0, at), arg.slice(at + 3)];
};
const says = (run, text, wanted) => until(`the screen ${wanted ? "" : "not "}to say "${text}"`, async () => {
  const seen = await run.page.evaluate("document.body.innerText");
  return { ok: seen.toLowerCase().includes(text.toLowerCase()) === wanted, seen: seen.replace(/\s+/g, " ").slice(0, 600) };
});

const STEPS = {
  click: (run, label) => until(`a control "${label}" to click`, async () => {
    const why = await run.page.click(label);
    return { ok: !why, seen: why };
  }),
  // hover <css selector>: the mouse over the first match.
  hover: (run, selector) => until(`"${selector}" to point at`, async () => {
    const at = await run.page.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return null; el.scrollIntoView({ block: 'center' }); const r = el.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
    if (at) await run.page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at[0], y: at[1] });
    return { ok: !!at, seen: "no such element" };
  }),
  key: async (run, spec) => { await run.page.key(spec); await sleep(250); },
  sleep: (_, ms) => sleep(Number(ms)),
  // fill <aria-label, placeholder or label> = <text>
  fill: (run, arg) => {
    const [label, value] = split(arg);
    return until(`a field "${label}"`, async () => {
      const ok = await run.page.evaluate(`(() => { const l = ${JSON.stringify(label)};
        const el = [...document.querySelectorAll('input, textarea')].find((e) => e.getAttribute('aria-label') === l || e.placeholder === l || [...(e.labels ?? [])].some((x) => x.textContent.trim() === l));
        if (!el) return false; el.focus(); el.select(); return true; })()`);
      if (ok) await run.page.send("Input.insertText", { text: value });
      return { ok, seen: "no such field" };
    });
  },
  expect: (run, text) => says(run, text, true),
  "expect-not": (run, text) => says(run, text, false),
  "expect-js": (run, js) => until(`true from: ${js}`, async () => {
    const seen = await run.page.evaluate(js);
    return { ok: !!seen, seen: JSON.stringify(seen) };
  }),
  // delete-files <glob in the run's own library>: gone from the disk, as if deleted in Explorer.
  "delete-files": (run, glob) => {
    const found = globSync(glob, { cwd: run.library });
    if (!found.length) throw new Error(`no file matches ${glob}`);
    for (const f of found) unlinkSync(join(run.library, f));
  },
  // The app's own window minimised, then brought back to the front, as on return from Explorer.
  "leave-and-return": (run) => {
    const script = `Add-Type -Namespace W -Name U -MemberDefinition '[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);';
      $h = (Get-Process -Id ${run.proc.pid}).MainWindowHandle; if ($h -eq 0) { exit 1 }
      [void][W.U]::ShowWindow($h, 6); Start-Sleep -Milliseconds 700; [void][W.U]::ShowWindow($h, 9)`;
    if (spawnSync("powershell.exe", ["-NoProfile", "-Command", script], { stdio: "ignore" }).status !== 0) throw new Error("no window to leave and return to");
  },
  // expect-files <glob under the run's folder> = <how many>
  "expect-files": (run, arg) => {
    const [glob, count] = split(arg);
    return until(`${count} files matching ${glob}`, async () => {
      const found = globSync(glob, { cwd: run.dir }).filter((f) => statSync(join(run.dir, f)).isFile());
      const all = files(run.library).map((f) => relative(run.library, f)).join(", ");
      return { ok: found.length === Number(count), seen: `${found.length}: ${found.join(", ") || "none"}; the library holds ${all || "nothing"}` };
    });
  },
  // expect-sql <a select giving one value> = <value>
  "expect-sql": (run, arg) => {
    const [sql, value] = split(arg);
    return until(`${sql} = ${value}`, async () => {
      const db = new DatabaseSync(join(run.data, "catalog.sqlite"), { readOnly: true });
      try {
        const seen = String(Object.values(db.prepare(sql).get() ?? {})[0]);
        return { ok: seen === value, seen };
      } finally {
        db.close();
      }
    });
  },
  // Every file in the library and on the card, sidecars aside, to be found again by `expect-kept`.
  remember: (run) => { run.kept = [run.library, run.card].flatMap(files).filter((f) => !f.endsWith(".xmp")).map((f) => [f, hash(f)]); },
  // None of them was deleted or written over, wherever it is now.
  "expect-kept": (run) => until("every remembered file still there, byte for byte", async () => {
    const now = new Map();
    for (const f of [run.library, run.card].flatMap(files)) {
      const h = hash(f);
      now.set(h, (now.get(h) ?? 0) + 1);
    }
    const gone = run.kept.filter(([, h]) => {
      const left = now.get(h) ?? 0;
      now.set(h, left - 1);
      return left < 1;
    });
    return { ok: run.kept.length > 0 && !gone.length, seen: run.kept.length ? `gone or changed: ${gone.map(([f]) => relative(run.dir, f)).join(", ")}` : "nothing was remembered" };
  }),
  // The checkpoint, at both sizes.
  shot: async (run, label) => {
    const id = `${String(++run.shots).padStart(2, "0")}-${label.replace(/\W+/g, "-")}`;
    for (const [w, h] of SIZES) {
      await size(run.page, w, h);
      await settled(run.page);
      const png = Buffer.from((await run.page.send("Page.captureScreenshot", { format: "png" })).result.data, "base64");
      writeFileSync(join(run.latest, `${id}-${w}.png`), png);
      const old = join(out, "accepted", `${run.name}--${id}-${w}.png`);
      if (!existsSync(old)) { run.fresh.push(`${id}-${w}`); continue; }
      const res = await run.page.diff(readFileSync(old), png);
      if (res.share <= 0.002) continue;
      writeFileSync(join(run.latest, `${id}-${w}.diff.png`), Buffer.from(res.png, "base64"));
      run.changed.push({ id: `${id}-${w}`, share: res.share, old });
    }
    await size(run.page, ...SIZES[0]);
  },
};

const size = (page, width, height) => page.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });

// Pictures on screen drawn, then a beat for what follows them.
async function settled(page) {
  await sleep(400);
  await page.evaluate(`document.head.append(Object.assign(document.createElement("style"), { textContent: ${JSON.stringify(MASK)} }))`);
  await page.evaluate(`Promise.race([Promise.all([...document.images].filter((i) => i.getBoundingClientRect().width > 0).map((i) => i.decode().catch(() => {}))), new Promise((r) => setTimeout(r, 3000))])`);
  await sleep(600);
}

async function attach(port, proc, match) {
  let found;
  for (let i = 0; i < 150 && !found; i++) {
    if (proc.exitCode !== null) throw new Error(`it exited with ${proc.exitCode}`);
    try { found = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === "page" && t.url.includes(match)); }
    catch { /* not up yet */ }
    if (!found) await sleep(200);
  }
  if (!found) throw new Error("no page to drive after 30 s");
  return ready(await connect(found.webSocketDebuggerUrl));
}

async function ready(page) {
  await page.send("Page.enable");
  await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  await size(page, ...SIZES[0]);
  return page;
}

// Only what this run started is stopped, with what it started in turn.
const stop = (proc) => proc && proc.exitCode === null && spawnSync("taskkill", ["/PID", String(proc.pid), "/T", "/F"], { stdio: "ignore" });

// ---- Build ----
const target = resolve(repo, process.env.CARGO_TARGET_DIR ?? "target");
const scenarios = chosen.map(parse);
const vite = join(repo, "node_modules", "vite", "bin", "vite.js");
if (!flags.has("--no-build") && scenarios.some((s) => s.runs === "app")) {
  const build = (command, a) => {
    if (spawnSync(command, a, { cwd: repo, stdio: "inherit" }).status !== 0) fail(`${command} ${a.join(" ")} failed`);
  };
  build(process.execPath, [vite, "build"]);
  // `custom-protocol`: the app shows the UI just built, without a dev server.
  build("cargo", ["build", "-p", "pickadee-app", "-p", "pickadee-cli", "--features", "tauri/custom-protocol"]);
}

// ---- Fixtures, then the app or the mock ----
function prepare(scenario) {
  // Always a folder of the run's own under data\dev: never a setting, never the installed app's.
  const dir = join(out, "runs", scenario.name);
  rmSync(dir, { recursive: true, force: true });
  const run = { name: scenario.name, dir, data: join(dir, "data"), library: join(dir, "library"), card: join(dir, "card"), latest: join(out, "latest", scenario.name), shots: 0, fresh: [], changed: [], kept: [] };
  rmSync(run.latest, { recursive: true, force: true });
  for (const d of [run.data, run.library, join(dir, "no-models"), run.latest]) mkdirSync(d, { recursive: true });
  if (scenario.fixture !== "none") execFileSync("python", [join(import.meta.dirname, "fixture_card.py"), run.card], { stdio: "pipe" });
  if (scenario.fixture === "library") {
    execFileSync(join(target, "debug", "pickadee-cli.exe"), ["import", run.card, "--library", run.library, "--catalog", join(run.data, "catalog.sqlite"), "--event", "2026-03-14=Fixture birds"], { stdio: "pipe" });
  }
  return run;
}

async function startApp(scenario, run) {
  // Nothing of the caller's PICKADEE_ settings reaches the app.
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^(PICKADEE_|WEBVIEW2_)/i.test(k)));
  const port = 9800 + Math.floor(Math.random() * 150);
  Object.assign(env, {
    PICKADEE_DATA: run.data,
    PICKADEE_LIBRARY: run.library,
    PICKADEE_ENGINE_CPU: "1",
    PICKADEE_DEV_OFFLINE: "1",
    // No models: no suggestion or species guess whose timing would change the screenshots.
    PICKADEE_MODELS: join(run.dir, "no-models"),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
  });
  if (scenario.fixture === "card") env.PICKADEE_DEV_CARD = run.card;
  run.proc = spawn(join(target, "debug", "pickadee.exe"), [], { env, stdio: "ignore" });
  run.page = await attach(port, run.proc, "tauri.localhost");
  // Before anything is touched: the app says it is on the run's folders.
  await until("the app on the run's own folders", async () => {
    const s = await run.page.evaluate(`window.__TAURI_INTERNALS__.invoke("settings")`);
    const same = (a, b) => resolve(a).toLowerCase() === resolve(b).toLowerCase();
    return { ok: same(s.data, run.data) && same(s.library, run.library), seen: `data ${s.data}, library ${s.library}` };
  });
}

let mock, browser, address;
async function startMock(scenario, run) {
  if (!browser) {
    // Vite takes a free port (0) and says which: on a fixed one, another checkout's server could answer.
    mock = spawn(process.execPath, [vite, "--host", "127.0.0.1", "--port", "0", "--bypass-lock"], { cwd: repo, stdio: ["ignore", "pipe", "inherit"] });
    let said = "";
    mock.stdout.on("data", (d) => (said += d));
    for (let i = 0; i < 150 && !address && mock.exitCode === null; i++) {
      await sleep(200);
      address = /(http:\/\/127\.0\.0\.1:\d+)\//.exec(said.replace(/\x1b\[\d+m/g, ""))?.[1];
    }
    if (!address) { stop(mock); throw new Error("the mock's server did not start"); }
    const opened = await openBrowser(join(out, "browser"));
    browser = opened.proc;
    browser.url = opened.url;
  }
  run.page = await ready(await connect(browser.url));
  // Panels are remembered: each scenario starts without the last one's.
  await run.page.send("Storage.clearDataForOrigin", { origin: address, storageTypes: "local_storage" });
  await run.page.send("Page.navigate", { url: `${address}/${scenario.query}` });
  // A server just started took up to 39 s to give its first page while another checkout was compiling.
  for (let i = 0; i < 300; i++) {
    try { if (await run.page.evaluate("document.body.innerText.trim() !== ''")) break; } catch { /* navigating */ }
    await sleep(200);
  }
  await settled(run.page);
}

// ---- Run ----
const results = [];
for (const scenario of scenarios) {
  const started = Date.now();
  let run, failure;
  try {
    run = prepare(scenario);
    await (scenario.runs === "mock" ? startMock(scenario, run) : startApp(scenario, run));
    for (const step of scenario.steps) {
      try {
        await STEPS[step.verb](run, step.arg);
      } catch (e) {
        failure = { step: `line ${step.line}: ${step.text}`, expected: e.expected ?? "the step to work", seen: e.seen ?? e.message };
        break;
      }
    }
  } catch (e) {
    failure = { step: "start", expected: "the app, or the mock, ready to drive", seen: e.seen ?? `${e.message} ${e.stderr ?? ""}` };
  }
  if (failure && run?.page) {
    const png = (await run.page.send("Page.captureScreenshot", { format: "png" })).result?.data;
    if (png) writeFileSync((failure.shot = join(run.latest, "failed.png")), Buffer.from(png, "base64"));
  }
  run?.page?.close();
  stop(run?.proc);
  const seconds = Math.round((Date.now() - started) / 100) / 10;
  results.push({ name: scenario.name, failure, fresh: run?.fresh ?? [], changed: run?.changed ?? [], seconds });
  console.log(`${failure ? "FAIL" : run.changed.length ? "DIFF" : "ok  "} ${scenario.name} (${seconds} s)`);
  if (failure) console.log(`  step:     ${failure.step}\n  expected: ${failure.expected}\n  seen:     ${failure.seen}\n  shot:     ${failure.shot ?? "none"}`);
  for (const c of run?.changed ?? []) console.log(`  changed: ${c.id} (${(c.share * 100).toFixed(1)}%)`);
  if (run?.fresh.length) console.log(`  no accepted screenshot yet: ${run.fresh.length}`);
}
stop(browser);
stop(mock);

// ---- The page a person looks at before accepting ----
const latest = join(out, "latest");
mkdirSync(latest, { recursive: true });
const img = (file, caption) => {
  const src = encodeURI(relative(latest, file).replaceAll("\\", "/"));
  return `<figure><a href="${src}"><img src="${src}"></a><figcaption>${caption}</figcaption></figure>`;
};
const section = (r) => {
  const dir = join(latest, r.name);
  const shots = existsSync(dir) ? readdirSync(dir).filter((f) => f.endsWith(".png") && !f.endsWith(".diff.png")) : [];
  const changed = r.changed.map((c) => `<h3>${c.id}</h3><div>${img(c.old, "accepted")}${img(join(dir, `${c.id}.png`), "now")}${img(join(dir, `${c.id}.diff.png`), "difference")}</div>`).join("");
  return `<h2>${r.name}: ${r.failure ? "failed" : r.changed.length ? "differs" : "passed"}</h2>${changed}<div>${shots.map((f) => img(join(dir, f), basename(f, ".png"))).join("")}</div>`;
};
writeFileSync(join(latest, "report.html"), `<!DOCTYPE html><meta charset="utf-8"><title>Scenarios</title>
<style>body{background:#111;color:#ddd;font:14px system-ui;margin:24px}img{max-width:100%}div{display:grid;grid-template-columns:1fr 1fr 1fr;gap:10px}figure{margin:0}</style>
${results.map(section).join("\n")}`);
console.log(`report: ${join(latest, "report.html")}`);
process.exit(results.some((r) => r.failure) ? 1 : results.some((r) => r.changed.length) ? 3 : 0);
