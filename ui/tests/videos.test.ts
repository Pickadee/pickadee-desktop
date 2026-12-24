import assert from "node:assert/strict";
import { applyVideo, clipDays, mmss, nextUndecided, shownClips, videoCounts, type VideoFilter } from "../src/lib/videos.ts";

const clip = (id: number, verdict: string, stars = 0, captured = "2026-11-28T08:00:00") =>
  ({ id, verdict, stars, captured, original: `C${id}.MP4`, durationMs: 9120 }) as any;
const clips = [clip(1, "keep", 3, "2026-11-26T09:04:24"), clip(2, "undecided"), clip(3, "reject", 2), clip(4, "undecided"), clip(5, "keep", 0)];

assert.deepEqual(videoCounts(clips), { all: 5, undecided: 2, keep: 2, reject: 1 });
const ids = (f: VideoFilter, min = 0) => shownClips(clips, f, min).map((c) => c.id);
assert.deepEqual(ids("all"), [1, 2, 3, 4, 5]);
assert.deepEqual(ids("undecided"), [2, 4]);
assert.deepEqual(ids("keep"), [1, 5]);
assert.deepEqual(ids("all", 2), [1, 3], "a minimum rating: the starred clips, rejects keep theirs");

assert.equal(nextUndecided(clips, 2), 4, "the next undecided after");
assert.equal(nextUndecided(clips, 4), 2, "then from the start");
assert.equal(nextUndecided([clip(1, "keep")], 1), 1, "none: stays");

assert.deepEqual(applyVideo({ verdict: "undecided", stars: 0 }, { kind: "stars", stars: 3 }), { verdict: "keep", stars: 3 });
assert.deepEqual(applyVideo({ verdict: "keep", stars: 3 }, { kind: "verdict", verdict: "reject" }), { verdict: "reject", stars: 3 });
assert.deepEqual(applyVideo({ verdict: "reject", stars: 3 }, { kind: "clear" }), { verdict: "undecided", stars: 0 });

assert.equal(mmss(9120), "0:09");
assert.equal(mmss(63840), "1:03");
assert.equal(mmss(null), "–");

const days = clipDays(clips);
assert.deepEqual(days.map((d) => [d.day, d.clips.length]), [["2026-11-26", 1], ["2026-11-28", 4]]);
assert.deepEqual(clipDays([clip(9, "undecided", 0, null as any)]).map((d) => d.day), [null], "no start: a day of its own");
console.log("videos ok");
