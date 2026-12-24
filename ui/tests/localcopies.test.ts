import assert from "node:assert/strict";
import { test } from "node:test";
import { copiesLine, gbOf } from "../src/lib/localcopies.ts";

test("what the row says beside the size", () => {
  assert.deepEqual(copiesLine({ bytes: 0, lowDisk: false }, 20), { share: 0, text: "0 GB in use", warn: null });
  assert.deepEqual(copiesLine({ bytes: 6.2e9, lowDisk: false }, 20), { share: 0.31, text: "6.2 GB in use", warn: null });
  assert.deepEqual(copiesLine({ bytes: 3.4e9, lowDisk: true }, 20).warn, "Disk almost full");
  assert.equal(copiesLine({ bytes: 14.6e9, lowDisk: false }, 20).text, "15 GB in use");
  assert.equal(copiesLine({ bytes: 30e9, lowDisk: false }, 20).share, 1, "never past the end");
});

test("the size is a whole number of GB from 1 to 999", () => {
  assert.equal(gbOf(20), 20);
  assert.equal(gbOf("35"), 35);
  for (const bad of [0, 1000, 2.5, "", "ten", null, -3]) assert.equal(gbOf(bad), null, String(bad));
});
