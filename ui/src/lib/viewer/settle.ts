// Moving through photos (fast-events stage A, spec §5.3): a raw already decoded in the host's
// memory shows at once; any other is asked of the library only once the photo has stayed
// SETTLE_MS on screen, so a held arrow key starts no raw read and the previews keep up. No
// imports, so the tests run it under node.

/** How long a photo stays on screen before its raw is read from the library. */
export const SETTLE_MS = 120;

export const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/**
 * The raw of photo `id`: from memory at once if it is there; else, after `SETTLE_MS`, from the
 * library if the photo is still on screen (`here`). Null when the photo went first, or when the
 * host stopped the read because the user moved on: neither is a failure. A read stopped while the
 * photo is still on screen (the host thought it unwanted a moment too early) is asked once more,
 * after `SETTLE_MS`, and no more.
 */
export async function settledRaw<T>(
  id: number,
  here: () => boolean,
  load: (id: number, onlyMemory: boolean) => Promise<T | null>,
  wait: (ms: number) => Promise<void> = sleep,
): Promise<T | null> {
  const fast = await load(id, true);
  if (fast !== null) return fast;
  await wait(SETTLE_MS);
  if (!here()) return null;
  const read = await load(id, false);
  if (read !== null || !here()) return read;
  await wait(SETTLE_MS);
  if (!here()) return null;
  return load(id, false);
}
