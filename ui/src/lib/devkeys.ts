// Developer switch: `?keys=a,b,c` presses those keys one by one (700 ms apart, starting after
// `delayMs`), as if typed, and logs "keys done" to %TEMP%\pickadee-viewer.log. Ctrl combinations are
// written `ctrl+z`, `ctrl+shift+z` (Alt ones `alt+ArrowRight`); other keys by their
// `KeyboardEvent.key` (`ArrowRight`).
// `click:<text>` clicks the button whose text or aria-label is exactly <text> (`click:Soft`,
// `click:Add this burst`). A `+` in a URL query reads as a space, so `ctrl z` works too. The
// script runs once per page load, even when the screen it started on hands over to another.
// Only for checks of the running app.

import { log } from "./viewer/source";

let started = false;

function click(label: string): boolean {
  const buttons = [...document.querySelectorAll<HTMLButtonElement>("button")];
  const b = buttons.find((x) => x.getAttribute("aria-label") === label) ?? buttons.find((x) => x.textContent?.trim() === label);
  b?.click();
  return !!b;
}

export async function runDevKeys(delayMs = 3000) {
  const keys = new URLSearchParams(location.search).get("keys");
  if (!keys || started) return;
  started = true;
  await new Promise((r) => setTimeout(r, delayMs));
  for (const k of keys.split(",")) {
    if (k.startsWith("click:")) {
      if (!click(k.slice(6))) await log(`keys: no button "${k.slice(6)}"`);
    } else {
      const parts = k.split(/[+ ]/);
      const key = parts.pop()!;
      const init: KeyboardEventInit = {
        key,
        ctrlKey: parts.includes("ctrl"),
        shiftKey: parts.includes("shift"),
        altKey: parts.includes("alt"),
        bubbles: true,
      };
      window.dispatchEvent(new KeyboardEvent("keydown", init));
    }
    await new Promise((r) => setTimeout(r, 700));
  }
  await log("keys done");
}
