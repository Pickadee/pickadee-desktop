// Shared by Piles and the Rejects cards: the 1:1 eye crop's CSS and loading near view.

/**
 * The 320 px crop at 1:1, centred in a `side` px box (its border included). The crop's pixels are
 * device pixels, and the position is rounded to a whole device pixel so it is never resampled.
 */
export function oneToOne(url: string, side: number, dpr: number): string {
  const at = Math.round((side * dpr - 320) / 2) / dpr;
  return `background-image:url("${url}");background-size:${320 / dpr}px ${320 / dpr}px;background-position:${at}px ${at}px`;
}

const MARGIN = "300px 0px";
/** One observer per scroller, and the nodes it watches; both go when the scroller's last node does. */
const observers = new WeakMap<Element, { o: IntersectionObserver; nodes: Set<Element> }>();
const callbacks = new WeakMap<Element, () => void>();

/**
 * A Svelte action: calls `near` once, the first time the node comes within 300 px of its
 * scrolling ancestor `.rj-body` (or the page). Crops are costly on the server, so only cards
 * near view load theirs, and they stay loaded.
 */
export function nearView(node: HTMLElement, near: () => void) {
  if (typeof IntersectionObserver === "undefined") {
    near();
    return;
  }
  const root = node.closest(".rj-body");
  const key: Element = root ?? document.documentElement;
  let entry = observers.get(key);
  if (!entry) {
    const nodes = new Set<Element>();
    const o = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (e.isIntersecting) callbacks.get(e.target)?.();
          if (e.isIntersecting) release(key, e.target);
        }
      },
      { root, rootMargin: MARGIN },
    );
    entry = { o, nodes };
    observers.set(key, entry);
  }
  callbacks.set(node, near);
  entry.nodes.add(node);
  entry.o.observe(node);
  return { destroy: () => release(key, node) };
}

/** Stops watching a node and forgets its callback; the scroller's observer goes with its last node. */
function release(key: Element, node: Element) {
  callbacks.delete(node);
  const entry = observers.get(key);
  if (!entry) return;
  entry.o.unobserve(node);
  entry.nodes.delete(node);
  if (entry.nodes.size === 0) {
    entry.o.disconnect();
    observers.delete(key);
  }
}
