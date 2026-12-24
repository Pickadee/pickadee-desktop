// Screens that open at once (fast-events stage A, spec §5.4): the page keeps what Cull last showed
// of the last three events it opened, so a tab switch draws its screen from that copy at once and
// reads the catalog in the background. A decision made meanwhile is never lost or turned back by
// that read: `Changes` notes which photos changed on screen and when, and `freshPhotos` keeps
// those as the screen has them. No imports, so the tests run it under node.

/** Events whose data the page keeps. */
export const KEPT = 3;

/** The last `size` values put, by key; the one got or put last is the newest. */
export class Recent<K, V> {
  private items = new Map<K, V>();
  private size: number;

  constructor(size = KEPT) {
    this.size = size;
  }

  get(key: K): V | undefined {
    const v = this.items.get(key);
    if (v !== undefined) {
      this.items.delete(key);
      this.items.set(key, v);
    }
    return v;
  }

  put(key: K, value: V) {
    this.items.delete(key);
    this.items.set(key, value);
    while (this.items.size > this.size) this.items.delete(this.items.keys().next().value as K);
  }

  /** The keys, newest first. */
  keys(): K[] {
    return [...this.items.keys()].reverse();
  }
}

/** Which photos changed on screen, counted in changes: a read begun at `now()` knew none after. */
export class Changes {
  private count = 0;
  private at = new Map<number, number>();

  /** Photo `id` changed on screen (a decision's answer, an undo, a keyword). */
  mark(id: number) {
    this.at.set(id, ++this.count);
  }

  /** The count now: a read begun now is stamped with it. */
  now(): number {
    return this.count;
  }

  /** Whether `id` changed on screen after a read stamped `since` began. */
  since(since: number, id: number): boolean {
    return (this.at.get(id) ?? 0) > since;
  }
}

/**
 * The photos after a background read: the catalog's list (`fresh`: its order, its photos), but a
 * photo that changed on screen since the read began (`changed`) stays as the screen has it, since
 * the read may have run before its decision was written. Null when nothing differs from `shown`.
 */
export function freshPhotos<P extends { id: number }>(shown: P[], fresh: P[], changed: (id: number) => boolean): P[] | null {
  const mine = new Map(shown.map((p) => [p.id, p]));
  const out = fresh.map((p) => (changed(p.id) && mine.has(p.id) ? mine.get(p.id)! : p));
  const same = out.length === shown.length && out.every((p, i) => p === shown[i] || JSON.stringify(p) === JSON.stringify(shown[i]));
  return same ? null : out;
}
