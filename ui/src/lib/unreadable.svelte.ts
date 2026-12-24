// Photos Pickadee can't read: a `.jpg` that is really WebP or WeChat's format (src-tauri's
// unreadable.rs). Their thumbnail fails; the thumbnail route then answers 415 with UNREADABLE's
// text, which is kept here by photo so the rail, the piles and the viewer say what the file is
// instead of showing a broken image. A thumbnail that failed for another reason (the NAS away) is
// left alone: it loads again later.

import { inApp, thumbUrl } from "./api";
import { unreadable as mockUnreadable } from "./mock";

/** Starts an unreadable photo's error text, as `offline:` does for the NAS (protocol.rs). */
export const UNREADABLE = "unreadable:";

/** The reason each unreadable photo gives, by id. */
export const unreadable = $state<Record<number, string>>({});

const asking = new Set<number>();

/** A thumbnail failed: asks the route why, and keeps the reason when the file is unreadable. */
export function thumbFailed(id: number) {
  if (id in unreadable || asking.has(id)) return;
  if (!inApp) {
    const why = mockUnreadable(id);
    if (why) unreadable[id] = why;
    return;
  }
  asking.add(id);
  fetch(thumbUrl(id))
    .then(async (r) => {
      if (r.status === 415) unreadable[id] = await r.text();
    })
    .catch(() => {})
    .finally(() => asking.delete(id));
}
