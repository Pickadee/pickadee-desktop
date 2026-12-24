import assert from "node:assert/strict";
import { test } from "node:test";
import { Ahead, TRIES } from "../src/lib/viewer/ahead.ts";

const tick = () => new Promise<void>((r) => setImmediate(r));

/** A host whose memory holds `ready`; the frames it gave, and those given back. */
function host(ready: Set<number>) {
  const given: string[] = [];
  const released: string[] = [];
  let n = 0;
  const load = async (id: number) => {
    await tick();
    if (!ready.has(id)) return null;
    const f = `${id}#${n++}`;
    given.push(f);
    return f;
  };
  return { given, released, load, release: (f: string) => released.push(f) };
}

test("the next photo's frame is held, and taken once", async () => {
  const h = host(new Set([2]));
  const ahead = new Ahead(h.load, h.release, async () => {});
  ahead.want(2);
  await tick();
  await tick();
  assert.equal(ahead.held, 2);
  assert.equal(ahead.take(3), null, "another photo");
  assert.equal(ahead.take(2), "2#0");
  assert.equal(ahead.take(2), null, "once");
  assert.deepEqual(h.released, [], "the taker releases it");
});

test("asked again until the host has decoded it", async () => {
  const ready = new Set<number>();
  const h = host(ready);
  const ahead = new Ahead(h.load, h.release, async () => {
    await tick();
  });
  ahead.want(5);
  for (let i = 0; i < 6; i++) await tick();
  assert.equal(ahead.held, null);
  ready.add(5);
  for (let i = 0; i < 6; i++) await tick();
  assert.equal(ahead.held, 5);
});

test("moving on gives the held frame back, and one still coming too", async () => {
  const h = host(new Set([1, 2, 3]));
  const ahead = new Ahead(h.load, h.release, async () => {});
  ahead.want(1);
  await tick();
  await tick();
  ahead.want(2); // 1 was held: given back.
  assert.deepEqual(h.released, ["1#0"]);
  ahead.want(3); // 2 is on its way: given back when it comes.
  for (let i = 0; i < 4; i++) await tick();
  assert.deepEqual(h.released, ["1#0", "2#1"]);
  assert.equal(ahead.held, 3);
  ahead.drop();
  assert.deepEqual(h.released, ["1#0", "2#1", "3#2"]);
  assert.equal(ahead.held, null);
});

test("it gives up after a while", async () => {
  let asked = 0;
  const ahead = new Ahead(
    async () => (asked++, null),
    () => {},
    async () => {},
  );
  ahead.want(9);
  for (let i = 0; i < TRIES * 3; i++) await tick();
  assert.equal(asked, TRIES);
});
