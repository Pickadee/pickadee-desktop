// The screenshots of scripts/shoot_ui.ps1: node tools/ui-sweep/shoot.mjs <folder> <base address>
// Over the DevTools protocol: not every Chromium browser finishes a `--screenshot` command.
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { connect, defaultBrowser } from "./cdp.mjs";

const [out, base] = process.argv.slice(2);
const SHOTS = [
  ["home", "", 1440, 900],
  ["home-card", "?scenario=card", 1440, 900],
  ["home-importing", "?scenario=importing", 1440, 900],
  ["home-empty", "?scenario=empty", 1440, 900],
  ["home-narrow", "", 1024, 700],
  ["settings", "?screen=settings", 1440, 900],
  ["import-choose", "?screen=import", 1440, 900],
  ["import-done", "?scenario=done", 1440, 900],
  ["home-full", "?scenario=card", 1440, 1640],
  ["search-bar", "?bar=egret", 1440, 900],
  ["search-bar-narrow", "?bar=egret", 390, 844],
  ["search-page", "?screen=search&q=egret", 1440, 900],
];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

try { await fetch(base); } catch { console.error(`Nothing at ${base}: start the mock (npm run dev).`); process.exit(2); }
mkdirSync(out, { recursive: true });
const browser = defaultBrowser();
const port = 9850 + Math.floor(Math.random() * 90);
const proc = spawn(browser, ["--headless=new", "--no-first-run", `--remote-debugging-port=${port}`, "--hide-scrollbars",
  `--user-data-dir=${join(tmpdir(), "pickadee-shoot-" + port)}`, "about:blank"], { stdio: "ignore" });
let page;
for (let i = 0; i < 60 && !page; i++) {
  try { page = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === "page"); }
  catch { await sleep(200); }
}
if (!page) { proc.kill(); console.error(`${browser} did not start, or is not built on Chromium.`); process.exit(2); }
const { send, evaluate, close } = await connect(page.webSocketDebuggerUrl);
let missing = 0;
for (const [name, query, width, height] of SHOTS) {
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
  await send("Page.navigate", { url: `${base}/${query}` });
  let drawn = false;
  for (let i = 0; i < 100 && !drawn; i++) {
    await sleep(200);
    try { drawn = await evaluate("document.readyState === 'complete' && document.body.innerText.trim() !== '' && [...document.images].every((i) => i.complete || i.loading === 'lazy')"); } catch { /* navigating */ }
  }
  await sleep(700); // the screen's own first work
  const shot = drawn && (await send("Page.captureScreenshot", { format: "png" })).result?.data;
  if (shot) writeFileSync(join(out, `${name}.png`), Buffer.from(shot, "base64")); else missing++;
  console.log(`${name.padEnd(18)} ${shot ? "ok" : "MISSING"}`);
}
close();
proc.kill();
process.exit(missing ? 1 : 0);
