import assert from "node:assert/strict";
import { Frames } from "../src/lib/viewer/frames.ts";

const released: string[] = [];
const frames = new Frames<string>((f) => released.push(f));
const settled = async <T>(p: Promise<T>) => {
  let v: T | undefined;
  void p.then((x) => (v = x));
  await new Promise((r) => setTimeout(r));
  return v;
};

// One request: the frame comes before its 200 (the host posts it first) and is held until then.
frames.ask(1);
frames.arrive(1, "f1");
assert.equal(await frames.take(1), "f1");
// Or after it: the request waits for it.
frames.ask(1);
const late = frames.take(1);
frames.arrive(1, "f1b");
assert.equal(await late, "f1b");
assert.deepEqual([frames.pending, released], [{ held: 0, waiting: 0 }, []]);

// A, B, back to A while A's library read is on its way: the second A is answered 204 (not in
// memory yet). It takes nothing from the first, which still gets its frame.
frames.ask(2); // A, from the library
frames.ask(2); // A again, memory only
frames.drop(2); // 204
frames.arrive(2, "f2");
assert.equal(await frames.take(2), "f2");
assert.deepEqual([frames.pending, released], [{ held: 0, waiting: 0 }, []]);

// Both answered 200: each gets a frame, whichever came first (they are the same raw).
frames.ask(3);
frames.ask(3);
frames.arrive(3, "f3a");
const first = frames.take(3);
const second = frames.take(3);
assert.equal(await first, "f3a");
assert.equal(await settled(second), undefined, "the second waits for its own frame");
frames.arrive(3, "f3b");
assert.equal(await second, "f3b");

// A frame no request of its photo can take any more is released, never kept.
frames.arrive(4, "stray");
assert.deepEqual(released, ["stray"]);
// One held while two asked: the other's 409 keeps it for the one still asking...
frames.ask(5);
frames.ask(5);
frames.arrive(5, "f5");
frames.drop(5);
assert.deepEqual(released, ["stray"]);
// ...and that one's error, after all, releases it.
frames.drop(5);
assert.deepEqual(released, ["stray", "f5"]);
assert.deepEqual(frames.pending, { held: 0, waiting: 0 });
console.log("frames: ok");
