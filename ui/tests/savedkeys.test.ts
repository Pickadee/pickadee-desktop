import assert from "node:assert/strict";
import { test } from "node:test";
import { adoptSavedChoices } from "../src/lib/savedkeys.ts";

function store(from: Record<string, string>) {
  const map = new Map(Object.entries(from));
  return {
    map,
    get length() {
      return map.size;
    },
    key: (i: number) => [...map.keys()][i] ?? null,
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => void map.set(k, v),
    removeItem: (k: string) => void map.delete(k),
  };
}

test("an earlier build's choices are taken over once", () => {
  const s = store({ "before.sidebar": "folded", "before.cull.layout": "{}", "pickadee.videoSource": "proxy", "before.videoSource": "original", "other.thing": "1", plain: "2" });
  adoptSavedChoices(s);
  assert.deepEqual(Object.fromEntries(s.map), {
    "pickadee.sidebar": "folded",
    "pickadee.cull.layout": "{}",
    "pickadee.videoSource": "proxy",
    "other.thing": "1",
    plain: "2",
  });
});
