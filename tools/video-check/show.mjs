// Shows one clip playing over Pickadee's page, with sound and controls, for the colour and sound check
// (video review design, §9.3–9.4). `close` takes it away again.
// Usage: node tools/video-check/show.mjs <clip id> [proxy|original|close] [port]
const [id, which = "proxy", port = "9223"] = process.argv.slice(2);
const page = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === "page");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r, { once: true }));
const route = which === "original" ? "video" : "vproxy";
const expression =
  which === "close"
    ? `document.getElementById("pickadee-video-check")?.remove(); "closed"`
    : `(() => {
        document.getElementById("pickadee-video-check")?.remove();
        const v = document.createElement("video");
        v.id = "pickadee-video-check"; v.controls = true; v.autoplay = true;
        v.src = "http://pickadee.localhost/${route}/${id}";
        v.style.cssText = "position:fixed;inset:60px 40px;width:calc(100% - 80px);height:calc(100% - 120px);background:#000;z-index:99999";
        document.body.append(v);
        return "showing ${which} of clip ${id}";
      })()`;
ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression, returnByValue: true } }));
ws.addEventListener("message", (m) => {
  console.log(JSON.parse(m.data).result?.result?.value);
  ws.close();
});
