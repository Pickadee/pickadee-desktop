import assert from "node:assert/strict";
import { Latest } from "../src/lib/latest.ts";

const turn = () => new Promise((r) => setTimeout(r, 0));
const latest = new Latest();
const ran: string[] = [];
const ends: Record<string, () => void> = {};
const ask = (q: string) =>
  latest.ask(() => {
    ran.push(q);
    return new Promise<void>((done) => (ends[q] = done));
  });

// Typing "kingf" while "k" is being answered: only the last one follows it.
ask("k");
ask("ki");
ask("king");
ask("kingf");
assert.deepEqual(ran, ["k"], "one at a time");
ends["k"]();
await turn();
assert.deepEqual(ran, ["k", "kingf"], "those in between are never asked");

// The field cleared while one runs: nothing follows.
ask("kingfi");
latest.drop();
ends["kingf"]();
await turn();
assert.deepEqual(ran, ["k", "kingf"]);

// Free again, and a failure doesn't stop the next one.
latest.ask(() => Promise.reject(new Error("no model")));
ask("heron");
await turn();
assert.deepEqual(ran, ["k", "kingf", "heron"]);
ends["heron"]();
