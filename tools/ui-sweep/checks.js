// Runs inside the page (sweep.mjs evaluates it). Faults fail the sweep; notices are listed for a look.
// Each rule is one the maintainer has had to point out by hand (ui/AGENTS.md, Interface rules).
(() => {
  const vw = innerWidth, vh = innerHeight, faults = [], notices = [];
  const name = (el) => {
    const c = typeof el.className === "string" ? el.className.trim().split(/\s+/).filter((x) => x && !x.startsWith("svelte-")).slice(0, 2).join(".") : "";
    const t = (el.getAttribute("aria-label") || el.title || el.textContent || "").trim().replace(/\s+/g, " ").slice(0, 32);
    return el.tagName.toLowerCase() + (c ? "." + c : "") + (t ? ` "${t}"` : "");
  };
  const shown = (el) => {
    const r = el.getBoundingClientRect(), s = getComputedStyle(el);
    return r.width > 1 && r.height > 1 && s.visibility !== "hidden" && s.display !== "none" && +s.opacity > 0.05;
  };
  const layer = (el) => el?.closest?.('[role=dialog], [aria-modal=true], .backdrop, .drawer, .scrim, .overlay');
  // A dropdown or menu is meant to cover what is under it for a moment; what it covers need not be inert.
  const popup = (el) => el?.closest?.('[role=listbox], [role=menu], .menu, .popover, [class*="-drop"]');
  const live = (el) => !el.closest("[inert], [aria-hidden=true]");
  const controls = [...document.querySelectorAll("button, a[href], input, select, textarea, [role=button], [role=tab]")].filter((el) => shown(el) && live(el));

  // 1. A control whose middle is covered by something that is neither inside it nor holding it. A badge on
  // a tile's corner leaves the tile's middle free. Controls behind a drawer or dialog are counted once:
  // they should be inert, or Tab still reaches what the user can't see.
  let behind = 0;
  for (const c of controls) {
    const r = c.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2;
    if (x < 0 || y < 0 || x >= vw || y >= vh) continue;
    // Scrolled out of its own scrolling area: not covered, just out of view.
    let box = c.parentElement;
    while (box && !/(auto|scroll|hidden)/.test(getComputedStyle(box).overflowY + getComputedStyle(box).overflowX)) box = box.parentElement;
    if (box) { const b = box.getBoundingClientRect(); if (y < b.top || y > b.bottom || x < b.left || x > b.right) continue; }
    const top = document.elementFromPoint(x, y);
    if (!top || c.contains(top) || top.contains(c) || (popup(top) && !popup(c))) continue;
    if (layer(top) && !layer(c)) behind++;
    // In a row that scrolls on, it comes out from under what lies over the row's end.
    else if (box && !box.contains(top) && /(auto|scroll)/.test(getComputedStyle(box).overflowX)
      && box.scrollWidth - box.clientWidth - box.scrollLeft >= r.right - top.getBoundingClientRect().left
      && top.getBoundingClientRect().left - box.getBoundingClientRect().left >= r.width)
      notices.push(["scrolled under", `${name(c)} under ${name(top)}`]);
    else faults.push(["covered", `${name(c)} under ${name(top)}`]);
  }
  if (behind) faults.push(["not inert", `${behind} controls behind a drawer or dialog can still take focus`]);

  // 2. A control outside the window with no scrolling parent: the user can't reach it.
  for (const c of controls) {
    const r = c.getBoundingClientRect();
    if (r.right <= vw + 1 && r.bottom <= vh + 1 && r.left >= -1 && r.top >= -1) continue;
    let p = c.parentElement, scrolls = false;
    while (p) { const s = getComputedStyle(p); if (/(auto|scroll)/.test(s.overflow + s.overflowX + s.overflowY)) { scrolls = true; break; } p = p.parentElement; }
    if (!scrolls) faults.push(["off screen", name(c)]);
  }

  // 3. Text cut by its box without an ellipsis.
  const leaves = [...document.querySelectorAll("body *")].filter((el) => shown(el) && [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim()));
  for (const el of leaves) {
    const s = getComputedStyle(el);
    if (s.textOverflow === "ellipsis") continue;
    if ((s.overflowX === "hidden" || s.overflow === "hidden" || s.overflowX === "clip") && el.scrollWidth > el.clientWidth + 2) faults.push(["clipped", name(el)]);
  }

  // 4. A colour that is not a theme token (alpha ignored; black, white and transparent allowed; the logo and
  // the accent swatches are artwork). Keep green, reject red and warning amber are tokens too.
  const probe = document.createElement("div");
  document.body.append(probe);
  const rgb = (v) => { probe.style.color = ""; probe.style.color = v; const m = getComputedStyle(probe).color.match(/[\d.]+/g); return m ? m.slice(0, 3).map((n) => Math.round(+n)).join(",") : null; };
  const tokens = new Set(["0,0,0", "255,255,255"]);
  const rootStyle = getComputedStyle(document.documentElement);
  for (const sheet of document.styleSheets) {
    let rules; try { rules = sheet.cssRules; } catch { continue; }
    for (const r of rules) if (r.selectorText && /^:root|^html/.test(r.selectorText)) for (const p of r.style) if (p.startsWith("--")) { const v = rgb(rootStyle.getPropertyValue(p).trim()); if (v) tokens.add(v); }
  }
  probe.remove();
  const off = new Map();
  for (const el of document.querySelectorAll("body *")) {
    if (!shown(el) || el.closest("svg.mark, .swatch, [data-art], img, video, canvas")) continue;
    const s = getComputedStyle(el);
    const pairs = [["text", s.color], ["background", s.backgroundColor], ["border", parseFloat(s.borderTopWidth) ? s.borderTopColor : ""], ["outline", parseFloat(s.outlineWidth) ? s.outlineColor : ""]];
    if (el instanceof SVGElement) pairs.push(["stroke", s.stroke], ["fill", s.fill]);
    for (const [prop, v] of pairs) {
      const m = v && v.match(/rgba?\(([^)]+)\)/); if (!m) continue;
      const n = m[1].split(/[\s,/]+/).filter(Boolean).map(Number);
      if (n.length > 3 && n[3] === 0) continue;
      const k = n.slice(0, 3).map(Math.round).join(",");
      if (!tokens.has(k) && !off.has(k)) off.set(k, `${prop} of ${name(el)}`);
    }
  }
  for (const [k, where] of off) faults.push(["colour", `rgb(${k}), ${where}`]);

  // Notices. 5. The same count in two places on one screen ("49" in the sidebar, the header and a chip).
  const seen = new Map();
  for (const el of leaves) {
    if (el.closest("input, textarea, code, kbd")) continue;
    // Days in dates and times ago are not counts.
    const text = el.textContent.replace(/\b\d{1,2}(\s+to\s+\d{1,2})?\s+(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)\w*/g, "").replace(/\d+\s*(min|h|s|days?|hours?)\b/g, "");
    for (const m of text.matchAll(/(?<![\w:.,#/-])(\d{1,3}(?:,\d{3})+|\d{2,})(?![\w:.%/-])/g)) {
      const n = m[1]; if (/^(19|20)\d\d$/.test(n)) continue;
      seen.set(n, [...(seen.get(n) ?? []), name(el)]);
    }
  }
  for (const [n, where] of seen) if (where.length > 1) notices.push(`"${n}" shown ${where.length} times: ${where.slice(0, 3).join(", ")}`);
  // 6. Explaining sentences: quiet screens have short labels, not prose.
  for (const el of leaves) {
    const t = el.textContent.trim();
    if (t.split(/\s+/).length >= 8 && /[.!?]$/.test(t) && !el.closest("input, textarea, [role=alert]")) notices.push(`sentence: "${t.slice(0, 90)}"`);
  }
  const words = (document.body.innerText.match(/[A-Za-z\u00C0-\u024F]{2,}/g) || []).length;
  return { faults, notices, words };
})()
