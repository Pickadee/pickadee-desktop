// Runs one expression in Pickadee's page over WebView2's debugging port and prints its value: for
// driving the developer Pickadee during the checks (opening an event, clicking, reading the page).
// Usage: node tools/video-check/page.mjs "<expression>" [port]
const [expression, port = "9223"] = process.argv.slice(2);
const page = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === "page");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r, { once: true }));
ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression, awaitPromise: true, returnByValue: true } }));
ws.addEventListener("message", (m) => {
  const r = JSON.parse(m.data).result;
  console.log(JSON.stringify(r?.exceptionDetails ? r.exceptionDetails.exception?.description : r?.result?.value, null, 1));
  ws.close();
});
