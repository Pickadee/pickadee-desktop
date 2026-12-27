// One page over the DevTools protocol: the default browser showing the mock (sweep.mjs) or the app's own web view
// (tools/scenarios). No packages: Node's own WebSocket.
import { execFileSync, spawn } from "node:child_process";
import { readFileSync, rmSync } from "node:fs";
import { join } from "node:path";

const KEYS = { ArrowRight: 39, ArrowLeft: 37, ArrowUp: 38, ArrowDown: 40, Enter: 13, Escape: 27, " ": 32, Tab: 9, Backspace: 8, F11: 122 };

/** The user's default browser, never another one that happens to be installed. It must be built on Chromium:
 * the others don't answer the DevTools protocol. */
export function defaultBrowser() {
  const value = (...query) => /REG_(?:EXPAND_)?SZ\s+(.+)/.exec(execFileSync("reg", ["query", ...query], { encoding: "utf8" }))?.[1].trim();
  const id = value("HKCU\\Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\http\\UserChoice", "/v", "ProgId");
  const command = id && value(`HKCR\\${id}\\shell\\open\\command`, "/ve");
  const exe = /^"([^"]+)"|^(\S+)/.exec(command ?? "");
  if (!exe) throw new Error("No default browser found in Windows' settings.");
  return exe[1] ?? exe[2];
}

/** The default browser, headless, on an empty profile in the folder given, and the address of its page. Windows gives
 * the port: two programs that pick one themselves can meet on it, and drive each other's page. */
export async function openBrowser(profile) {
  rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  const exe = defaultBrowser();
  const proc = spawn(exe, ["--headless=new", "--no-first-run", "--remote-debugging-port=0", "--hide-scrollbars", "--mute-audio",
    `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });
  for (let i = 0; i < 150; i++) {
    try {
      const port = readFileSync(join(profile, "DevToolsActivePort"), "utf8").split("\n")[0].trim();
      const page = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === "page");
      if (page) return { proc, url: page.webSocketDebuggerUrl };
    } catch { /* not up yet */ }
    await new Promise((r) => setTimeout(r, 200));
  }
  proc.kill();
  throw new Error(`${exe} did not start, or is not built on Chromium.`);
}

export async function connect(url) {
  const ws = new WebSocket(url);
  await new Promise((r) => (ws.onopen = r));
  let nextId = 0;
  const pending = new Map(), listeners = new Map();
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); }
    else if (m.method) for (const f of listeners.get(m.method) ?? []) f(m.params);
  };
  const send = (method, params = {}) => new Promise((r) => { const i = ++nextId; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
  const on = (method, f) => listeners.set(method, [...(listeners.get(method) ?? []), f]);
  const evaluate = async (expression) => {
    const r = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
    if (r.result?.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description ?? "script error");
    return r.result?.result?.value;
  };

  // A real mouse click on the control with that accessible name, text or title (or `.class`, when two share a
  // name); says why when it can't.
  async function click(label) {
    const at = await evaluate(`(() => { const l = ${JSON.stringify(label)};
      const all = [...document.querySelectorAll('button, a, [role=button], [role=tab], [role=menuitem]')].filter(e => e.getBoundingClientRect().width > 0);
      const el = l.startsWith('.') ? all.find(e => e.matches(l)) : all.find(e => e.getAttribute('aria-label') === l) ?? all.find(e => e.textContent.trim() === l) ?? all.find(e => e.title === l);
      if (!el) return null; el.scrollIntoView({ block: 'nearest', inline: 'nearest' }); const r = el.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2, el.disabled === true]; })()`);
    if (!at) return `no control "${label}"`;
    if (at[2]) return `the control "${label}" is disabled`;
    for (const type of ["mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, x: at[0], y: at[1], button: "left", clickCount: 1 });
  }

  // "x", "shift+X", "ctrl+z", "ArrowRight", "Space".
  async function key(spec) {
    const parts = spec.split("+"), k = parts.pop().replace("Space", " ");
    const mods = (parts.includes("alt") ? 1 : 0) | (parts.includes("ctrl") ? 2 : 0) | (parts.includes("shift") ? 8 : 0);
    const char = k.length === 1;
    const code = char ? (/[a-z]/i.test(k) ? `Key${k.toUpperCase()}` : /\d/.test(k) ? `Digit${k}` : k === " " ? "Space" : "") : k;
    const vk = char ? k.toUpperCase().charCodeAt(0) : KEYS[k] ?? 0;
    const text = char && !(mods & 2) ? (mods & 8 ? k.toUpperCase() : k) : undefined;
    await send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key: text ?? k, code, windowsVirtualKeyCode: vk, modifiers: mods, text });
    await send("Input.dispatchKeyEvent", { type: "keyUp", key: text ?? k, code, windowsVirtualKeyCode: vk, modifiers: mods });
  }

  // Two PNGs compared pixel by pixel: the share that differs, and the new one with that in pink.
  async function diff(before, now) {
    const a = "data:image/png;base64," + before.toString("base64");
    const b = "data:image/png;base64," + now.toString("base64");
    return evaluate(`(async () => {
      const load = (s) => new Promise((ok) => { const i = new Image(); i.onload = () => ok(i); i.src = s; });
      const [a, b] = await Promise.all([load(${JSON.stringify(a)}), load(${JSON.stringify(b)})]);
      const w = Math.max(a.width, b.width), h = Math.max(a.height, b.height);
      const px = (img) => { const c = new OffscreenCanvas(w, h), x = c.getContext('2d'); x.drawImage(img, 0, 0); return x.getImageData(0, 0, w, h); };
      const A = px(a), B = px(b), out = new OffscreenCanvas(w, h), o = out.getContext('2d'); o.drawImage(b, 0, 0);
      o.fillStyle = 'rgba(0,0,0,0.55)'; o.fillRect(0, 0, w, h);
      const D = o.getImageData(0, 0, w, h); let n = 0;
      for (let i = 0; i < A.data.length; i += 4) {
        if (Math.abs(A.data[i] - B.data[i]) + Math.abs(A.data[i+1] - B.data[i+1]) + Math.abs(A.data[i+2] - B.data[i+2]) > 48) {
          n++; D.data[i] = 255; D.data[i+1] = 64; D.data[i+2] = 160; D.data[i+3] = 255; }
      }
      o.putImageData(D, 0, 0);
      const blob = await out.convertToBlob({ type: 'image/png' });
      const buf = new Uint8Array(await blob.arrayBuffer()); let s = ''; for (let i = 0; i < buf.length; i += 32768) s += String.fromCharCode(...buf.subarray(i, i + 32768));
      return { share: n / (w * h), png: btoa(s) };
    })()`);
  }

  return { send, on, evaluate, click, key, diff, listeners, close: () => ws.close() };
}
