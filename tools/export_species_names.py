"""French and Chinese names, with pinyin, for the species names Pickadee shows (plan 2h).

Writes ``models/species/names.json`` (git-ignored): for each name the species model can give (the
English keyword, lower case; the scientific name when a taxon has no English name), its French
name, its Chinese name (simplified characters) and the pinyin of those characters, with tone marks
("黑鸢" -> "hēi yuān", from pypinyin).

Sources, for each BioCLIP 2 taxon ("Genus species"):
    birds   the IOC World Bird List, multilingual version 15.2 (worldbirdnames.org, CC BY 4.0),
            matched on the scientific name; Wikidata when IOC has no match;
    others  Wikidata (CC0), by the scientific name: an item's label, else one of its common names.
            A Chinese name in traditional characters only is put into simplified ones by Windows.

A keyword shared by several taxa ("Black Kite" is Milvus migrans and M. aegyptius) takes its names
from the taxon whose own English name, in that source, is the keyword; otherwise from the first
taxon that has names. So the French and Chinese always say the same bird as the English.

Downloads are cached under toolchains\\pickadee-tools-cache\\names\\ (the IOC file and one file per
Wikidata request), so a rerun asks for nothing new. The first run takes about 10 minutes.

    toolchains\\pickadee-tools-venv\\Scripts\\python -I tools\\export_species_names.py [--out FILE]
"""

from __future__ import annotations

import argparse
import ctypes
import hashlib
import json
import sys
import time
from datetime import date
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
SPECIES_DIR = REPO / "models" / "species"
CACHE = REPO / "toolchains" / "pickadee-tools-cache" / "names"
IOC_URL = "https://worldbirdnames.org/Multiling%20IOC%2015.2.xlsx"
IOC_FILE = "Multiling IOC 15.2.xlsx"
WIKIDATA = "https://query.wikidata.org/sparql"
BATCH = 250
PAUSE = 1.0
HEADERS = {"User-Agent": "species-names-tool/1.0"}
# The languages asked for, the best first.
CHINESE = ("zh-hans", "zh-cn", "zh")


def ioc_names(cache: Path) -> dict[str, dict]:
    """IOC: "genus species" (lower case) -> {ens, fr, zh}."""
    import openpyxl
    import requests

    path = cache / IOC_FILE
    if not path.exists():
        r = requests.get(IOC_URL, headers=HEADERS, timeout=300)
        r.raise_for_status()
        path.write_bytes(r.content)
    ws = openpyxl.load_workbook(path, read_only=True)["List"]
    rows = ws.iter_rows(values_only=True)
    head = list(next(rows))
    col = {name: head.index(name) for name in ("English", "French", "Chinese")}
    sci = next(i for i, h in enumerate(head) if isinstance(h, str) and h.startswith("IOC_"))
    out = {}
    for row in rows:
        name = row[sci]
        if isinstance(name, str) and len(name.split()) == 2:
            out[name.strip().lower()] = {
                "ens": {(row[col["English"]] or "").strip().lower()},
                "fr": (row[col["French"]] or "").strip(),
                "zh": (row[col["Chinese"]] or "").strip(),
            }
    return out


def simplified(zh: str) -> str:
    """`zh` in simplified characters, by Windows' own table."""
    out = ctypes.create_unicode_buffer(len(zh) + 1)
    lcmap_simplified = 0x02000000
    n = ctypes.windll.kernel32.LCMapStringEx("zh-CN", lcmap_simplified, zh, len(zh), out, len(zh) + 1, None, None, 0)
    return out[:n]


def chosen(found: list[dict], latin: set[str]) -> dict:
    """One taxon's names, from Wikidata's rows {"lang", "label" or "common"}: {ens, fr, zh}. `latin`: every taxon's
    scientific name, which many labels are."""

    def names(lang: str) -> list[str]:
        """The label first, then the common names, those With Every Word In Capitals last."""
        rows = {(0, r["label"].strip()) if "label" in r else (1, r["common"].strip()) for r in found if r["lang"] == lang}
        ordered = sorted(rows, key=lambda r: (r[0], sum(c.isupper() for c in r[1]), r[1]))
        return [n for _, n in ordered if n and n.lower() not in latin]

    ens = {n.lower() for n in names("en")}
    # Two words or more that are also the English label are another scientific name ("Felis leo").
    fr = next((n for n in names("fr") if " " not in n or n.lower() not in ens), "")
    zh = next((n for lang in CHINESE for n in names(lang) if all("\u3400" <= c <= "\u9fff" for c in n)), "")
    return {"ens": ens, "fr": fr[:1].upper() + fr[1:], "zh": simplified(zh) if zh else ""}


def wikidata_names(wanted: list[str], latin: set[str], cache: Path) -> dict[str, dict]:
    """Wikidata: "genus species" (lower case) -> {ens, fr, zh}, BATCH taxa a request, each answer cached."""
    import requests

    folder = cache / "wikidata"
    folder.mkdir(parents=True, exist_ok=True)
    http = requests.Session()
    http.headers.update({**HEADERS, "Accept": "application/sparql-results+json"})
    langs = ", ".join(f'"{lang}"' for lang in ("en", "fr", *CHINESE))
    out: dict[str, dict] = {}
    wanted = sorted({w for w in wanted if all(c.isalpha() or c in " -" for c in w)})
    for start in range(0, len(wanted), BATCH):
        chunk = wanted[start : start + BATCH]
        values = " ".join(f'"{w}"' for w in chunk)
        query = f"""SELECT ?sci ?lang ?label ?common WHERE {{ VALUES ?sci {{ {values} }} ?t wdt:P225 ?sci .
            {{ ?t rdfs:label ?label . BIND(LANG(?label) AS ?lang) FILTER(?lang IN ({langs})) }} UNION
            {{ ?t wdt:P1843 ?common . BIND(LANG(?common) AS ?lang) FILTER(?lang IN ({langs})) }} }}"""
        file = folder / f"{hashlib.sha256(query.encode()).hexdigest()[:16]}.json"
        if not file.exists():
            for attempt in range(5):
                try:
                    r = http.post(WIKIDATA, data={"query": query}, timeout=120)
                except (requests.ConnectionError, requests.Timeout):
                    time.sleep(30 * (attempt + 1))
                    continue
                time.sleep(PAUSE)
                if r.status_code == 200:
                    rows = [{k: v["value"] for k, v in b.items()} for b in r.json()["results"]["bindings"]]
                    file.write_text(json.dumps(rows, ensure_ascii=False), encoding="utf-8")
                    break
                if r.status_code in (429, 500, 502, 503, 504):
                    time.sleep(int(r.headers.get("Retry-After") or 30 * (attempt + 1)))
                    continue
                r.raise_for_status()
            else:
                raise RuntimeError(f"taxa from {chunk[0]}: no answer after 5 tries")
            print(f"  {start + len(chunk)} of {len(wanted)} taxa", flush=True)
        found: dict[str, list[dict]] = {}
        for row in json.loads(file.read_text(encoding="utf-8")):
            found.setdefault(row["sci"].lower(), []).append(row)
        out.update({sci: chosen(rows, latin) for sci, rows in found.items()})
    return out


# Readings that animal names always take: 长 is "long" (黑翅长脚鹬 hēi chì cháng jiǎo yù), never
# zhǎng; 藏 is Tibet (藏羚 zàng líng), never cáng.
READINGS = {"长": "cháng", "藏": "zàng"}


def pinyin(zh: str) -> str:
    from pypinyin import Style, lazy_pinyin

    syllables = lazy_pinyin(zh, style=Style.TONE)
    if len(syllables) == len(zh):  # one syllable per character: the readings can be fixed
        # 长者 is "elder" (长者头蜓, zhǎng zhě): the one 长 left as pypinyin reads it.
        syllables = [s if zh[i : i + 2] == "长者" else READINGS.get(c, s) for i, (c, s) in enumerate(zip(zh, syllables))]
    return " ".join(p.strip() for p in syllables if p.strip())


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cache", type=Path, default=CACHE)
    ap.add_argument("--out", type=Path, default=SPECIES_DIR / "names.json")
    args = ap.parse_args()
    args.cache.mkdir(parents=True, exist_ok=True)

    taxa = json.loads((SPECIES_DIR / "bioclip-2.json").read_text(encoding="utf-8"))["taxa"]
    ioc = ioc_names(args.cache)
    left = [f"{t[5]} {t[6]}" for t in taxa if t[5] and t[6] and not (t[2] == "Aves" and f"{t[5]} {t[6]}".lower() in ioc)]
    print(f"IOC: {len(ioc)} birds; Wikidata is asked for {len(set(left))} names", flush=True)
    latin = {f"{t[5]} {t[6]}".lower() for t in taxa}
    wikidata = wikidata_names(left, latin, args.cache)

    # Each keyword's taxa, with what each source says about each.
    by_key: dict[str, list[tuple[dict, str]]] = {}
    for t in taxa:
        sci = f"{t[5]} {t[6]}".lower()
        key = t[7].lower() if t[7] else sci
        sources = []
        if t[2] == "Aves" and sci in ioc:
            sources.append((ioc[sci], "ioc"))
        elif sci in wikidata:
            sources.append((wikidata[sci], "wikidata"))
        by_key.setdefault(key, []).extend(sources)

    names = {}
    counts = {"ioc": 0, "wikidata": 0}
    for key, sources in by_key.items():
        usable = [(s, src) for s, src in sources if s.get("fr") or s.get("zh")]
        if not usable:
            continue
        same = [(s, src) for s, src in usable if key in s["ens"]]
        s, src = (same or usable)[0]
        entry = {"fr": s.get("fr", ""), "zh": s.get("zh", "")}
        entry["pinyin"] = pinyin(entry["zh"]) if entry["zh"] else ""
        names[key] = entry
        counts[src] += 1

    keys = {(t[7].lower() if t[7] else f"{t[5]} {t[6]}".lower()) for t in taxa}
    out = {
        "source": f"IOC World Bird List 15.2 (CC BY 4.0) and Wikidata (CC0), pinyin by pypinyin, {date.today().isoformat()}",
        "names": names,
    }
    dest = args.out
    dest.write_text(json.dumps(out, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    with_fr = sum(1 for v in names.values() if v["fr"])
    with_zh = sum(1 for v in names.values() if v["zh"])
    print(
        f"wrote {dest}: {len(names)} of {len(keys)} names ({counts['ioc']} from IOC, {counts['wikidata']} from Wikidata); "
        f"French {with_fr}, Chinese {with_zh}",
        flush=True,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
