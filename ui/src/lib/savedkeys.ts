// The page's saved choices are `pickadee.<name>` in localStorage. Earlier builds saved the same names
// under another prefix: those are taken over once, so an update keeps the sidebar, the panel sizes
// and the sound as they were. A choice already saved under our prefix wins.
const NAMES = ["videoSource", "videoSound", "gettingStarted", "cull.layout", "sidebar", "photoBoxes", "noiseReduction", "sideEventsCollapsed"];

export function adoptSavedChoices(store: Pick<Storage, "getItem" | "setItem" | "removeItem" | "key" | "length">) {
  const keys = Array.from({ length: store.length }, (_, i) => store.key(i)).filter((k) => k !== null);
  for (const key of keys) {
    const dot = key.indexOf(".");
    const name = key.slice(dot + 1);
    if (dot < 1 || key.startsWith("pickadee.") || !NAMES.includes(name)) continue;
    if (store.getItem(`pickadee.${name}`) === null) store.setItem(`pickadee.${name}`, store.getItem(key)!);
    store.removeItem(key);
  }
}

try {
  if (typeof localStorage !== "undefined") adoptSavedChoices(localStorage);
} catch {
  // No storage: the choices start from their defaults.
}
