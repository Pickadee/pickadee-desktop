// The languages a species is named in and their order (Settings, General). English is the
// species model's keyword (the scientific name when it has no English one); French and Chinese,
// with pinyin, come from the names table (plan 2h). The first language switched on that has a name
// is the species' main name everywhere; the others follow in the order set. A language switched
// off shows nowhere. No DOM here: Settings and every place that names a species use these.
import type { SpeciesNames } from "./api";

export type Lang = "en" | "fr" | "zh";

/** Every language, in the default order. */
export const LANGS: readonly Lang[] = ["en", "fr", "zh"];

/** Each language's name, in itself. */
export const LANG_LABELS: Record<Lang, string> = { en: "English", fr: "Français", zh: "中文" };

/** Each language's `lang` attribute. */
export const LANG_TAGS: Record<Lang, string> = { en: "en", fr: "fr", zh: "zh-Hans" };

/** Black kite in each language: Settings' example. */
export const LANG_EXAMPLES: Record<Lang, { text: string; pinyin: string | null }> = {
  en: { text: "Black kite", pinyin: null },
  fr: { text: "Milan noir", pinyin: null },
  zh: { text: "黑鸢", pinyin: "hēi yuān" },
};

/** A saved order as the app uses it (config.rs's `name_languages`): the languages it knows, each
 * once, in the saved order; all of them, in the default order, when none is left. */
export function orderOf(saved: unknown): Lang[] {
  const out: Lang[] = [];
  if (Array.isArray(saved)) for (const l of saved) if (LANGS.includes(l) && !out.includes(l)) out.push(l);
  return out.length > 0 ? out : [...LANGS];
}

/** A species' name in one language; `pinyin` goes with the characters, null for the others. */
export interface NamePart {
  lang: Lang;
  text: string;
  pinyin: string | null;
}

/** A species' names in the languages switched on that have one, in the order set: the first is
 * its main name. Never empty: with a name in none of them, English alone (`name`, the keyword). */
export function nameParts(name: string, names: SpeciesNames | null | undefined, order: readonly Lang[]): NamePart[] {
  const parts: NamePart[] = [];
  for (const lang of order) {
    if (lang === "en") {
      if (name) parts.push({ lang, text: name, pinyin: null });
    } else if (lang === "fr") {
      if (names?.fr) parts.push({ lang, text: names.fr, pinyin: null });
    } else if (names?.zh) {
      parts.push({ lang, text: names.zh, pinyin: names.pinyin ?? null });
    }
  }
  return parts.length > 0 ? parts : [{ lang: "en", text: name, pinyin: null }];
}

/** A name on one line: "Milan noir", or "黑鸢 · hēi yuān" (the characters alone without pinyin). */
export function partLine(p: NamePart): string {
  return p.pinyin ? `${p.text} · ${p.pinyin}` : p.text;
}

/** A line under a card's main name; `lang` null for the scientific name, shown in italics. */
export interface CardLine {
  lang: Lang | null;
  text: string;
}

/** A life-list card's names: the main one, then one line for each other language switched on, in
 * the order set. A language with no name for the species leaves its line to the scientific name
 * (once, and only when it says something the main name doesn't), else empty: the cards of a list
 * keep the same height. */
export function cardNames(name: string, scientific: string | null | undefined, names: SpeciesNames | null | undefined, order: readonly Lang[]): { head: NamePart; lines: CardLine[] } {
  const parts = nameParts(name, names, order);
  const head = parts[0];
  let sci = scientific && scientific !== name ? scientific : "";
  const lines = order
    .filter((l) => l !== head.lang)
    .slice(0, Math.max(0, order.length - 1))
    .map((lang): CardLine => {
      const part = parts.find((p) => p.lang === lang);
      if (part) return { lang, text: partLine(part) };
      const text = sci;
      sci = "";
      return { lang: null, text };
    });
  return { head, lines };
}

// ----- Settings: the list of languages, its switches and its arrows. ---------------------------

/** A language's row in Settings: the ones on first, in the order set, numbered from 1; then the
 * ones off, in the default order, with no number. */
export interface LangRow {
  lang: Lang;
  on: boolean;
  /** Its place among the ones on, from 1; 0 when off. */
  rank: number;
  canUp: boolean;
  canDown: boolean;
  /** The only one on: its switch stays on. */
  last: boolean;
}

export function langRows(order: readonly Lang[]): LangRow[] {
  const on = order.map(
    (lang, i): LangRow => ({ lang, on: true, rank: i + 1, canUp: i > 0, canDown: i < order.length - 1, last: order.length === 1 }),
  );
  const off = LANGS.filter((l) => !order.includes(l)).map((lang): LangRow => ({ lang, on: false, rank: 0, canUp: false, canDown: false, last: false }));
  return [...on, ...off];
}

/** A switch: a language turned on joins the end of the ones on; turned off, it leaves them. The
 * last one on stays. */
export function toggleLang(order: readonly Lang[], lang: Lang): Lang[] {
  if (!order.includes(lang)) return [...order, lang];
  return order.length > 1 ? order.filter((l) => l !== lang) : [...order];
}

/** An arrow: a language one place up (-1) or down (1) among the ones on; unchanged at an end. */
export function moveLang(order: readonly Lang[], lang: Lang, by: -1 | 1): Lang[] {
  const i = order.indexOf(lang);
  const j = i + by;
  const next = [...order];
  if (i < 0 || j < 0 || j >= order.length) return next;
  [next[i], next[j]] = [next[j], next[i]];
  return next;
}

/** What a screen reader hears after a change: "Chinese first, then English". */
export function orderSaid(order: readonly Lang[]): string {
  const names: Record<Lang, string> = { en: "English", fr: "French", zh: "Chinese" };
  const [first, ...rest] = order.map((l) => names[l]);
  return rest.length > 0 ? `${first} first, then ${rest.join(", then ")}` : `${first} only`;
}
