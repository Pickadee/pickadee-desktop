import assert from "node:assert/strict";
import { choicesFor, groupDays } from "../src/lib/days.ts";

const d = (day: string, event: number | null = null) => ({ day, photos: 10, newPhotos: 10, bytes: 1, event, eventName: event ? "Old" : null });

// Days that already have an event go back to it; only new days are grouped.
const days = [d("2026-10-30", 7), d("2026-10-31"), d("2026-11-01"), d("2026-11-03")];
assert.deepEqual(groupDays(days, [false, true, false]).map((g) => g.map((x) => x.day)), [["2026-10-31", "2026-11-01"], ["2026-11-03"]]);
assert.deepEqual(groupDays(days, [false, false, false]).map((g) => g.length), [1, 1, 1]);

// Choices: one per group, with its name and optional join target.
const groups = groupDays(days, [false, true, false]);
assert.deepEqual(choicesFor(groups, ["Pyrenees", ""], [null, 4]), [
  { days: ["2026-10-31", "2026-11-01"], name: "Pyrenees", join: null },
  { days: ["2026-11-03"], name: "", join: 4 },
]);

// A day whose event was shot with another camera (a friend's card of that day) has no event: it is
// a new day, sent as a new event unless the user picks that event to join.
const other = { ...d("2026-09-25"), otherCamera: { id: 2, name: "Kingfisher", cameras: ["ILCE-6700"], cardCameras: ["ILCE-7RM5"] } };
const friend = groupDays([other, d("2026-09-26")], [false, false]);
assert.deepEqual(friend.map((g) => g.map((x) => x.day)), [["2026-09-25"], ["2026-09-26"]]);
assert.deepEqual(choicesFor(friend, ["", ""], [null, null])[0], { days: ["2026-09-25"], name: "", join: null });
assert.deepEqual(choicesFor(friend, ["", ""], [2, null])[0].join, 2, "joining is the user's pick");

console.log("days ok");
