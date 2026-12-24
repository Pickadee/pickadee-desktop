// The display's scale (device pixels per CSS pixel), following a window moved to another screen.
// Call it while a component initialises; read `.value` where it is drawn.
export function useDppx(): { readonly value: number } {
  let v = $state(typeof window === "undefined" ? 1 : window.devicePixelRatio || 1);
  $effect(() => {
    const m = matchMedia(`(resolution: ${v}dppx)`);
    const changed = () => (v = window.devicePixelRatio || 1);
    m.addEventListener("change", changed);
    return () => m.removeEventListener("change", changed);
  });
  return {
    get value() {
      return v;
    },
  };
}
