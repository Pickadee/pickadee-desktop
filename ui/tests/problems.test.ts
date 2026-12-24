import assert from "node:assert/strict";
import { commandProblem, pagePlace, pageProblem } from "../src/lib/problems.ts";

// A place is a script of the page with its line and column, without the address before it.
const stack = "TypeError: can't read Heron lake\n    at open (http://tauri.localhost/assets/index-Bx3_k.js:12:340)";
assert.equal(pagePlace(stack), "index-Bx3_k.js:12:340");
assert.equal(pagePlace("Error\n    at x (http://127.0.0.1:1421/src/views/Cull.svelte?t=17:5:9)"), "Cull.svelte:5:9");
assert.equal(pagePlace(undefined, "http://tauri.localhost/assets/index-a.js", 3, 4), "index-a.js:3:4");
assert.equal(pagePlace(undefined, "D:\\Photos\\Heron lake\\DSC01234.ARW", 1, 1), "unknown");
assert.equal(pagePlace(undefined), "unknown");

// Nothing of a message is posted: the error's type, or Windows' error number.
const error = new TypeError("can't open D:\\Photos\\Heron lake\\DSC01234.ARW");
error.stack = stack;
assert.deepEqual(pageProblem(error), { kind: "page", place: "index-Bx3_k.js:12:340", what: "TypeError" });
assert.deepEqual(pageProblem("Heron lake"), { kind: "page", place: "unknown", what: "Error" });
assert.deepEqual(commandProblem("open_event", "Heron lake: Access is denied. (os error 5)"), {
  kind: "command",
  place: "open_event",
  code: 5,
});
assert.deepEqual(commandProblem("open_event", "Heron lake is gone"), { kind: "command", place: "open_event" });
console.log("problems: ok");
