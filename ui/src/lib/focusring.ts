// The focus ring is the keyboard's. WebView2 also draws it on a button clicked with the
// mouse as soon as any key is pressed: a burst clicked, then the arrows, looked like two selected.
// While the focus is where a click put it, the page has the class `clicked`, and app.css draws no ring.

export function watchFocus(): void {
  let pressing = false;
  let clicked: EventTarget | null = null;
  window.addEventListener("mousedown", () => (pressing = true), true);
  for (const end of ["mouseup", "keydown"]) window.addEventListener(end, () => (pressing = false), true);
  window.addEventListener(
    "focusin",
    (e) => {
      // Back from another window, the same control takes the focus again: still the click's.
      if (pressing) clicked = e.target;
      else if (e.target !== clicked) clicked = null;
      document.documentElement.classList.toggle("clicked", clicked !== null);
    },
    true,
  );
}
