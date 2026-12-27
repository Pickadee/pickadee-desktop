// Wording shared by the screens: days, day ranges, counts and sizes, in British English as in
// the mockup ("Sat 23 May 2026", "19 to 24 Feb 2026", "1,184", "42.6 GB").

/** A catalog day ("2026-05-23") as a local date. */
export function parseDay(day: string): Date {
  const [y, m, d] = day.split("-").map(Number);
  return new Date(y, m - 1, d);
}

const short = new Intl.DateTimeFormat("en-GB", { weekday: "short", day: "numeric", month: "short" });
const long = new Intl.DateTimeFormat("en-GB", { weekday: "short", day: "numeric", month: "short", year: "numeric" });
const dayMonth = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short" });
const dayMonthYear = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", year: "numeric" });

/** Newer ICU writes "Sept" for en-GB; the design uses three letters for every month. */
const tidy = (text: string) => text.replace(",", "").replace("Sept", "Sep");

/** "Sat 31 Oct". */
export const shortDay = (day: string) => tidy(short.format(parseDay(day)));

/** "Sat 23 May 2026". */
export const longDay = (day: string) => tidy(long.format(parseDay(day)));

/** "23 May". */
export const dayAndMonth = (day: string) => tidy(dayMonth.format(parseDay(day)));

/** "23 May 2026". */
export const dateOf = (day: string) => tidy(dayMonthYear.format(parseDay(day)));

/** "23 May · 09:43:05" from the camera's local time "2026-05-23T09:43:05". */
export const shotAt = (captured: string) => `${dayAndMonth(captured.slice(0, 10))} · ${captured.slice(11, 19)}`;

/** "Sat 23 May 2026", "19 to 24 Feb 2026", "30 Oct to 1 Nov 2026" or "30 Dec 2025 to 2 Jan 2026". */
export function dayRange(first: string, last: string): string {
  if (first === last) return longDay(first);
  const a = parseDay(first);
  const b = parseDay(last);
  let text: string;
  if (a.getFullYear() !== b.getFullYear()) text = `${dayMonthYear.format(a)} to ${dayMonthYear.format(b)}`;
  else if (a.getMonth() === b.getMonth()) text = `${a.getDate()} to ${dayMonthYear.format(b)}`;
  else text = `${dayMonth.format(a)} to ${dayMonthYear.format(b)}`;
  return text.replaceAll("Sept", "Sep");
}

/** "Sat 31 Oct", "Sat 31 Oct and Sun 1 Nov", "Fri 30 Oct, Sat 31 Oct and Sun 1 Nov". */
export function listDays(days: string[]): string {
  const names = days.map(shortDay);
  if (names.length <= 1) return names.join("");
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** "1,184". */
export const count = (n: number) => n.toLocaleString("en-GB");

/** A transfer speed in MB/s: "8.4" below 10, "86" from there (the import drawer). */
export function mbps(n: number): string {
  const tenths = Math.round(n * 10) / 10;
  return tenths < 10 ? tenths.toFixed(1) : count(Math.round(n));
}

/** "1/250 s" or "1.3 s" from the catalog's exposure: "1/250" from some cameras, seconds ("0.004")
 * from others; null when the file doesn't say. */
export function shutter(exposure: string | null): string | null {
  const [num, den = 1] = (exposure ?? "").split("/").map(Number);
  const s = num / den;
  if (!(s > 0 && s < Infinity)) return null;
  // Between 1/3 s and 0.4 s, the first step that no 1/n can say.
  return s < 0.35 ? `1/${Math.round(1 / s)} s` : `${Number(s.toFixed(1))} s`;
}

/** "1 photo", "1,184 photos". */
export const plural = (n: number, one: string, many = `${one}s`) => `${count(n)} ${n === 1 ? one : many}`;

/** "1,184 photos and 26 videos": the videos only when there are some, the photos only when there
 * are some or no videos (a card or day with only videos reads "3 videos"). `adj` qualifies the
 * first noun shown ("742 new photos and 9 videos", "3 new videos"); `sep` joins the two (" and ",
 * or " · " as in the import drawer's head). */
export function media(photos: number, videos: number, { adj = "", sep = " and " }: { adj?: string; sep?: string } = {}): string {
  const a = adj ? `${adj} ` : "";
  if (photos === 0 && videos > 0) return plural(videos, `${a}video`);
  const shown = plural(photos, `${a}photo`);
  return videos > 0 ? `${shown}${sep}${plural(videos, "video")}` : shown;
}

/** The import's ending: "12 were already there", photos and clips counted together; "" for none. */
export function alreadyThere(photos: number, videos: number): string {
  const n = photos + videos;
  return n > 0 ? `${count(n)} ${n === 1 ? "was" : "were"} already there` : "";
}

/** Decimal gigabytes with one decimal: "42.6 GB"; small sizes in MB, terabytes with two decimals:
 * "1.05 TB". */
export function size(bytes: number): string {
  if (bytes >= 999.95e9) return `${(bytes / 1e12).toFixed(2)} TB`;
  if (bytes < 1e9) return `${Math.max(1, Math.round(bytes / 1e6))} MB`;
  return `${(bytes / 1e9).toFixed(1)} GB`;
}

/** An event's name, or its dates when it has none. */
export const eventTitle = (e: { name: string; firstDay: string; lastDay: string }) => e.name || dayRange(e.firstDay, e.lastDay);

/** "just now", "10 min ago", "3 h ago", "2 days ago" from an RFC 3339 time. */
export function ago(at: string, now = Date.now()): string {
  const min = Math.max(0, Math.round((now - Date.parse(at)) / 60_000));
  if (min < 1) return "just now";
  if (min < 60) return `${min} min ago`;
  const h = Math.round(min / 60);
  if (h < 48) return `${h} h ago`;
  return `${Math.round(h / 24)} days ago`;
}

/** When a shoot day's photos were taken, from its first and last times: "06:12 – 17:48", one hour alone
 * when they are the same minute. A day runs past midnight: "22:40 – 02:10". */
export function hours(first: string | null, last: string | null): string {
  const [from, to] = [first, last].map((t) => t?.slice(11, 16) ?? "");
  return from === to ? from : `${from} – ${to}`;
}

/** What a tile or a rail row says of a file Pickadee can't read, from the host's reason
 * (unreadable.rs): the camera when that is what isn't supported. */
export function cantRead(reason: string): string {
  const model = unsupported(reason);
  return model ? `${model} not supported` : "can't read";
}

/** The camera of a raw Pickadee can't decode yet, from the host's reason; null for any other reason. */
export const unsupported = (reason: string) => /^unreadable: (.+?) isn't supported yet/.exec(reason)?.[1] ?? null;

/** A HEIF photo: it has no raw, its own picture is the photo. */
export const isHeif = (name: string) => /\.(hif|heic|heif)$/i.test(name);

/** The tag by the file name of a raw shown and judged on the camera's JPEG; null for any other photo. */
export function jpegTag(name: string, facts: { onJpeg: boolean; smallJpeg: boolean } | null): { text: string; title: string } | null {
  if (!facts?.onJpeg || isHeif(name)) return null;
  return facts.smallJpeg
    ? { text: "Small JPEG", title: "The camera's JPEG, too small to judge sharpness" }
    : { text: "JPEG", title: "Shown and judged on the camera's JPEG" };
}
