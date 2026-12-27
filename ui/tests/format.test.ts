import assert from "node:assert/strict";
import { ago, alreadyThere, cantRead, hours, jpegTag, media, shutter, unsupported } from "../src/lib/format.ts";

// A card's or a day's photos and videos in one phrase (video import): the videos only when there
// are some, so a card without videos reads as before. The qualifier ("new") goes on the first noun
// shown: the photos, or the videos when there are no photos.

// Photos and videos, joined by "and" (the default) or by " · " (the import drawer's head and rows).
assert.equal(media(1184, 26), "1,184 photos and 26 videos");
assert.equal(media(742, 9, { adj: "new" }), "742 new photos and 9 videos");
assert.equal(media(1184, 26, { adj: "new", sep: " · " }), "1,184 new photos · 26 videos");
assert.equal(media(442, 17, { sep: " · " }), "442 photos · 17 videos");
assert.equal(media(1, 1), "1 photo and 1 video");

// Only videos: the qualifier goes on them.
assert.equal(media(0, 3), "3 videos");
assert.equal(media(0, 3, { adj: "new" }), "3 new videos");
assert.equal(media(0, 1, { adj: "new", sep: " · " }), "1 new video");

// Only photos, or nothing: as before.
assert.equal(media(1184, 0), "1,184 photos");
assert.equal(media(1, 0, { adj: "new" }), "1 new photo");
assert.equal(media(512, 0, { adj: "new", sep: " · " }), "512 new photos");
assert.equal(media(0, 0), "0 photos");
assert.equal(media(0, 0, { adj: "new" }), "0 new photos");

// The import's ending counts the photos and the clips already there, in the same words.
assert.equal(alreadyThere(12, 0), "12 were already there");
assert.equal(alreadyThere(10, 2), "12 were already there");
assert.equal(alreadyThere(0, 1), "1 was already there");
assert.equal(alreadyThere(1200, 0), "1,200 were already there");
assert.equal(alreadyThere(0, 0), "");
console.log("format: media ok");

// When a shoot day was shot: past midnight is still that day, and one minute is one time.
assert.equal(hours("2026-05-23T06:12:40", "2026-05-23T17:48:05"), "06:12 – 17:48");
assert.equal(hours("2026-05-23T22:40:00", "2026-05-24T02:10:00"), "22:40 – 02:10");
assert.equal(hours("2026-05-23T15:00:00", "2026-05-23T15:00:59"), "15:00");

// How long ago.
const at = Date.parse("2026-11-09T12:00:00Z");
assert.equal(ago("2026-11-09T11:59:50Z", at), "just now");
assert.equal(ago("2026-11-09T11:50:00Z", at), "10 min ago");
assert.equal(ago("2026-11-09T09:00:00Z", at), "3 h ago");
assert.equal(ago("2026-11-07T12:00:00Z", at), "2 days ago");

// A file Pickadee can't read: the camera when that is what isn't supported.
assert.equal(cantRead("unreadable: ILCE-7RM6 isn't supported yet: Pickadee can't decode a.ARW"), "ILCE-7RM6 not supported");
assert.equal(cantRead("unreadable: a.jpg is a HEIC image saved as .jpg"), "can't read");
assert.equal(unsupported("unreadable: X-T5 isn't supported yet: Pickadee can't decode a.RAF"), "X-T5");
assert.equal(unsupported("unreadable: a.ARW (ILCE-1) can't be decoded: the file may be damaged"), null, "a damaged raw keeps its note on the photo");

// The tag of a raw judged on the camera's JPEG. A HEIF is judged on a picture too, but that is the photo itself.
const judged = (onJpeg: boolean, smallJpeg = false) => ({ onJpeg, smallJpeg });
assert.equal(jpegTag("a.RAF", judged(true))?.text, "JPEG");
assert.equal(jpegTag("a.RAF", judged(true, true))?.text, "Small JPEG");
assert.equal(jpegTag("a.ARW", judged(false)), null);
assert.equal(jpegTag("a.RAF", null), null, "not analysed yet");
assert.equal(jpegTag("a.HIF", judged(true)), null);

// The shutter: the catalog holds "1/250" from some cameras and seconds from others, and both read the same.
assert.equal(shutter("1/2000"), "1/2000 s");
assert.equal(shutter("0.0005"), "1/2000 s");
assert.equal(shutter("0.004"), "1/250 s");
assert.equal(shutter("0.016666666666666666"), "1/60 s");
assert.equal(shutter("1/3"), "1/3 s");
assert.equal(shutter("0.3333333333333333"), "1/3 s");
// Longer than a third of a second, 1/n would be wrong (0.4 s is 1/2.5).
assert.equal(shutter("0.397"), "0.4 s");
assert.equal(shutter("1/2"), "0.5 s");
assert.equal(shutter("1/1"), "1 s");
assert.equal(shutter("1.3"), "1.3 s");
assert.equal(shutter("30"), "30 s");
// The file doesn't say, or says nothing usable.
for (const none of [null, "", "0", "0/0", "1/0"]) assert.equal(shutter(none), null);
