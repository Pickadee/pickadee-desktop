import assert from "node:assert/strict";
import { cardNames, langRows, moveLang, nameParts, orderOf, orderSaid, partLine, toggleLang, type Lang } from "../src/lib/names.ts";

const kite = { fr: "Milan noir", zh: "黑鸢", pinyin: "hēi yuān" };
const dimorphic = { fr: "Aigrette dimorphe", zh: null, pinyin: null };
const ALL: Lang[] = ["en", "fr", "zh"];

// ----- The saved order: the languages the app knows, each once; never none. --------------------

assert.deepEqual(orderOf(["zh", "en"]), ["zh", "en"]);
assert.deepEqual(orderOf(["fr"]), ["fr"]);
assert.deepEqual(orderOf(["zh", "de", "zh", "EN", "fr"]), ["zh", "fr"], "unknown and doubled ones go");
assert.deepEqual(orderOf([]), ALL);
assert.deepEqual(orderOf(undefined), ALL, "settings saved before the setting existed");
assert.deepEqual(orderOf("zh"), ALL);

// ----- A species' names, in the order set. -----------------------------------------------------

const texts = (name: string, names: typeof kite | typeof dimorphic | null, order: Lang[]) => nameParts(name, names, order).map(partLine);
assert.deepEqual(texts("Black kite", kite, ALL), ["Black kite", "Milan noir", "黑鸢 · hēi yuān"], "as before the setting");
assert.deepEqual(texts("Black kite", kite, ["zh", "en"]), ["黑鸢 · hēi yuān", "Black kite"], "French off shows nowhere");
assert.deepEqual(texts("Black kite", kite, ["fr", "zh", "en"]), ["Milan noir", "黑鸢 · hēi yuān", "Black kite"]);
assert.deepEqual(texts("Black kite", kite, ["fr"]), ["Milan noir"]);
// No name in the first language: the next one on heads it.
assert.deepEqual(texts("Dimorphic Egret", dimorphic, ["zh", "fr", "en"]), ["Aigrette dimorphe", "Dimorphic Egret"]);
assert.deepEqual(texts("Dimorphic Egret", dimorphic, ["zh", "en"]), ["Dimorphic Egret"]);
// A name in none of the languages on: English, so no species is without a name.
assert.deepEqual(nameParts("Dimorphic Egret", dimorphic, ["zh"]), [{ lang: "en", text: "Dimorphic Egret", pinyin: null }]);
assert.deepEqual(nameParts("Greater Spotted Eagle", null, ["fr", "zh"]), [{ lang: "en", text: "Greater Spotted Eagle", pinyin: null }]);
assert.deepEqual(nameParts("Greater Spotted Eagle", undefined, ALL), [{ lang: "en", text: "Greater Spotted Eagle", pinyin: null }]);
// The characters keep their pinyin as a part of their own, for the places that style it.
assert.deepEqual(nameParts("Black kite", kite, ["zh"]), [{ lang: "zh", text: "黑鸢", pinyin: "hēi yuān" }]);
assert.equal(partLine({ lang: "zh", text: "黑鸢", pinyin: null }), "黑鸢");

// ----- A life-list card: the main name, then a line for each other language on. ----------------

const card = (name: string, sci: string | null, names: typeof kite | typeof dimorphic | null, order: Lang[]) => {
  const c = cardNames(name, sci, names, order);
  return [partLine(c.head), ...c.lines.map((l) => (l.lang === null && l.text ? `(${l.text})` : l.text))];
};
// The default order shows what the cards always showed: French, then Chinese; the scientific name
// where there is no French one.
assert.deepEqual(card("Black kite", "Milvus migrans", kite, ALL), ["Black kite", "Milan noir", "黑鸢 · hēi yuān"]);
assert.deepEqual(card("Greater Spotted Eagle", "Aquila clanga", null, ALL), ["Greater Spotted Eagle", "(Aquila clanga)", ""]);
assert.deepEqual(card("Dimorphic Egret", "Egretta dimorpha", dimorphic, ALL), ["Dimorphic Egret", "Aigrette dimorphe", "(Egretta dimorpha)"]);
// The model's keyword is the scientific name when it has no English one: not said twice.
assert.deepEqual(card("Aquila clanga", "Aquila clanga", null, ALL), ["Aquila clanga", "", ""]);
// Chinese first, English second, French off (the approved board): one line under the main name.
assert.deepEqual(card("Black kite", "Milvus migrans", kite, ["zh", "en"]), ["黑鸢 · hēi yuān", "Black kite"]);
assert.deepEqual(card("Greater Spotted Eagle", "Aquila clanga", null, ["zh", "en"]), ["Greater Spotted Eagle", "(Aquila clanga)"], "no Chinese name: English heads it");
// One language: the name alone, on every card (the same height), English when it has no other.
assert.deepEqual(card("Black kite", "Milvus migrans", kite, ["fr"]), ["Milan noir"]);
assert.deepEqual(card("Greater Spotted Eagle", "Aquila clanga", null, ["fr"]), ["Greater Spotted Eagle"]);
assert.deepEqual(card("Black kite", "Milvus migrans", kite, ["en"]), ["Black kite"]);

// ----- Settings: the rows, the switches and the arrows. ----------------------------------------

const rows = (order: Lang[]) => langRows(order).map((r) => `${r.rank || "-"}${r.lang}${r.canUp ? "^" : ""}${r.canDown ? "v" : ""}${r.last ? "!" : ""}`);
assert.deepEqual(rows(ALL), ["1env", "2fr^v", "3zh^"]);
assert.deepEqual(rows(["zh", "en"]), ["1zhv", "2en^", "-fr"], "the ones off follow, with no number and no arrow");
assert.deepEqual(rows(["fr"]), ["1fr!", "-en", "-zh"], "the last one on can't be turned off; the ones off in the default order");

assert.deepEqual(toggleLang(["zh", "en"], "fr"), ["zh", "en", "fr"], "turned on: the end of the ones on");
assert.deepEqual(toggleLang(["zh", "en", "fr"], "en"), ["zh", "fr"]);
assert.deepEqual(toggleLang(["fr"], "fr"), ["fr"], "the last one on stays");

assert.deepEqual(moveLang(["zh", "en", "fr"], "fr", -1), ["zh", "fr", "en"]);
assert.deepEqual(moveLang(["zh", "en", "fr"], "zh", 1), ["en", "zh", "fr"]);
assert.deepEqual(moveLang(["zh", "en", "fr"], "zh", -1), ["zh", "en", "fr"], "already first");
assert.deepEqual(moveLang(["zh", "en", "fr"], "fr", 1), ["zh", "en", "fr"], "already last");
assert.deepEqual(moveLang(["zh", "en"], "fr", -1), ["zh", "en"], "one that is off doesn't move");

assert.equal(orderSaid(["zh", "en"]), "Chinese first, then English");
assert.equal(orderSaid(["fr", "en", "zh"]), "French first, then English, then Chinese");
assert.equal(orderSaid(["en"]), "English only");

console.log("names: ok");
