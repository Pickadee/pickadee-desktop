import assert from "node:assert/strict";
import { pickNote, pickTitle, refTitle } from "../src/lib/folders.ts";

const year = { id: 9, name: "", firstDay: "2019-01-01" };
const pick = { name: "Ecuador", day: "2019-04-01", dated: true, event: null, splits: null, refusal: null };

// A named folder, and one named by its date alone.
assert.equal(pickTitle(pick), "Ecuador · Mon 1 Apr 2019");
assert.equal(pickTitle({ ...pick, name: "" }), "Mon 1 Apr 2019");
assert.equal(pickTitle({ ...pick, name: "Atlas", dated: false }), "Atlas · dated by its photos", "not the folder's own day");
assert.equal(refTitle({ id: 1, name: "Kingfisher", firstDay: "2026-09-25" }), "“Kingfisher”");
assert.equal(refTitle(year), "Tue 1 Jan 2019", "an event without a name: its first day");

// What happens: nothing moved; inside a found event, its photos come over.
assert.match(pickNote(pick), /^Its photos stay where they are: nothing in it is moved or renamed\./);
assert.match(pickNote({ ...pick, splits: year }), /^Its photos in Tue 1 Jan 2019 become this event's, with their decisions\./);
// Or why it can't.
assert.equal(pickNote({ ...pick, refusal: "This is a rejects folder." }), "This is a rejects folder.");

console.log("folders ok");
