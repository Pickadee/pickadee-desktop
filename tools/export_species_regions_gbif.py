"""Per-country species lists from GBIF's openly licensed records.

Built only from GBIF records under CC0 or CC BY 4.0: for every country, the rows of
``bioclip-2.json`` recorded there and how many records each has. Birds come mostly from eBird.

It writes ``models\\species\\bioclip-2.regions.json`` (git-ignored) unless ``--out`` says otherwise.

GBIF counts records per species of its own backbone, and the species model's names are that backbone's:
a taxon takes the species of the same "Genus species" and class. GBIF calls some good species doubtful
(Aegithalos caudatus, the long-tailed tit), some beside an accepted one of the same name (Pipistrellus
kuhlii), so both are read and their records added up. A taxon no country lists stays
unplaced, and the app lets it through every region.

eBird has moved some birds to a genus GBIF does not have them in (Accipiter trivirgatus is its
Lophospiza trivirgata), and GBIF then files their records under no species. Those are counted by the
name eBird gives, for the taxon of the same family and last name that eBird no longer lists (``moved``).

A species known in a country only from museum specimens is listed when it has ``--specimens`` or more
(5; 0 for none). With none, only two thirds of the reptiles, amphibians and mammals are left; with a
lower number, more mislabelled ones come in. Extinct species (from Wikidata) are on no country's list
and go in ``extinct``: the app would otherwise take them, like any unlisted taxon, to live everywhere.
Fossils, living collections and zoo animals are never read.

Answers are cached under toolchains\\pickadee-tools-cache\\species\\gbif\\, so a rerun asks only for
what is missing. The first run takes about fifteen minutes, four requests at a time.

    toolchains\\pickadee-tools-venv\\Scripts\\python -I tools\\export_species_regions_gbif.py
    toolchains\\pickadee-tools-venv\\Scripts\\python -I tools\\export_species_regions_gbif.py --self-test
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import time
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from datetime import date
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
SPECIES_DIR = REPO / "models" / "species"
CACHE = REPO / "toolchains" / "pickadee-tools-cache" / "species" / "gbif"
API = "https://api.gbif.org/v1"
BACKBONE = "d7dddbf4-2cf0-4f39-9b2a-bb099caae36c"
EBIRD = "4fa7b334-ce0d-4e88-aaae-2e0c138d049e"
# GBIF's key: the classes the taxa file gives those animals.
GROUPS = {
    212: {"Aves"}, 359: {"Mammalia"}, 131: {"Amphibia"}, 11592253: {"Squamata"},
    11418114: {"Testudines"}, 11493978: {"Crocodylia"}, 789: {"Insecta"},
}  # fmt: skip
OPEN = [("license", "CC0_1_0"), ("license", "CC_BY_4_0")]
SOUND = [("occurrenceStatus", "PRESENT"), ("hasGeospatialIssue", "false")]
KINDS = {
    "seen": ["HUMAN_OBSERVATION", "MACHINE_OBSERVATION", "OBSERVATION"],
    "specimens": ["PRESERVED_SPECIMEN"],
}
# The spectacled cormorant, which Wikidata files under Urile.
EXTINCT_TOO = {"phalacrocorax perspicillatus"}
# Gould's mouse: found alive in 2021, as the Shark Bay mouse.
ALIVE = {"pseudomys gouldii"}
# New Britain's goshawk, which the taxa lack: not the barred hawk, their only "princeps" hawk.
NOT_MOVED = {"tachyspiza princeps"}
PAGE = 1000  # GBIF's most, for facets and for names
WORKERS = 4


def get(key: str, path: str, params: list) -> dict:
    """One API answer, from the cache when it is there."""
    file = CACHE / f"{key}.json"
    if file.exists():
        return json.loads(file.read_text(encoding="utf-8"))
    import requests

    for attempt in range(5):
        try:
            r = requests.get(f"{API}/{path}", params=params, timeout=120, headers={"User-Agent": "species-lists/0.1"})
        except (requests.ConnectionError, requests.Timeout):
            time.sleep(10 * (attempt + 1))
            continue
        if r.status_code == 200:
            tmp = file.with_suffix(".part")
            tmp.write_text(r.text, encoding="utf-8")
            tmp.replace(file)
            return r.json()
        if r.status_code != 429 and r.status_code < 500:
            r.raise_for_status()
        time.sleep(10 * (attempt + 1))
    raise RuntimeError(f"{path} {key}: no answer after 5 tries")


def names(group: int, status: str) -> dict[int, str]:
    """GBIF's species of the group: {key: "genus species"}."""
    out, offset = {}, 0
    while True:
        params = [("datasetKey", BACKBONE), ("highertaxonKey", group), ("rank", "SPECIES"), ("status", status)]
        j = get(f"names-{group}-{status}-{offset}", "species/search", [*params, ("limit", PAGE), ("offset", offset)])
        out |= {r["key"]: r["canonicalName"].casefold() for r in j["results"] if r.get("canonicalName")}
        offset += PAGE
        if j["endOfRecords"] or not j["results"]:
            return out


def facet(key: str, field: str, params: list) -> dict[str, int]:
    """Records per value of the field."""
    out: dict[str, int] = {}
    offset = 0
    while True:
        page = [("limit", 0), ("facet", field), ("facetLimit", PAGE), ("facetOffset", offset)]
        j = get(f"{key}-{offset}", "occurrence/search", page + params)
        found = j["facets"][0]["counts"] if j["facets"] else []
        for f in found:
            out[f["name"]] = out.get(f["name"], 0) + f["count"]
        if len(found) < PAGE:
            return out
        offset += PAGE


def counts(code: str, kind: str) -> dict[int, int]:
    """Records per GBIF species in the country."""
    params = [("country", code), *OPEN, *SOUND, *(("basisOfRecord", b) for b in KINDS[kind])]
    found = facet(f"{kind}-{code}", "speciesKey", params + [("taxonKey", g) for g in GROUPS])
    return {int(k): n for k, n in found.items()}


def ebird(code: str | None) -> dict[str, int]:
    """Records per "genus species" as eBird names it, in the country or everywhere."""
    where = [("country", code)] if code else []
    found = facet(f"ebird-{code or 'all'}", "verbatimScientificName", [("datasetKey", EBIRD), *SOUND, *where])
    return {name.casefold(): n for name, n in found.items()}


def stem(epithet: str) -> str:
    """The last name without the ending that follows the genus: trivirgatus, trivirgata."""
    return re.sub(r"(us|a|um|is|e|er|ra|rum)$", "", epithet.casefold())


def moved(taxa: list, now: set[str], lost) -> dict[str, int]:
    """{eBird's name: the taxon's row}, for the names GBIF has no species for (``lost`` tells). The family
    is that of the taxa of eBird's genus, else the one most of its species' last names point to."""
    rows, families, known = defaultdict(list), defaultdict(set), set()
    for i, t in enumerate(taxa):
        if t[2] == "Aves" and t[4] and t[5] and t[6]:
            name = f"{t[5]} {t[6]}".casefold()
            known.add(name)
            families[t[5].casefold()].add(t[4])
            if name not in now:
                rows[stem(t[6])].append(i)
    genera = defaultdict(dict)
    for name in sorted(now - known - NOT_MOVED):
        if len(name.split()) == 2:
            genus, epithet = name.split()
            genera[genus][name] = rows[stem(epithet)]
    out = {}
    for genus, species in genera.items():
        family = families[genus]
        if not family:
            votes = Counter(f for found in species.values() for f in {taxa[i][4] for i in found})
            most = max(votes.values(), default=0)
            family = {f for f, n in votes.items() if n == most}
            if len(family) > 1:
                continue
        for name, found in species.items():
            found = [i for i in found if taxa[i][4] in family]
            if len(found) == 1 and lost(name):
                out[name] = found[0]
    return out


def no_species(name: str) -> bool:
    j = get(f"match-{name.replace(' ', '-')}", "species/match", [("class", "Aves"), ("name", name)])
    return j["matchType"] in ("HIGHERRANK", "NONE")


def extinct() -> set[str]:
    """The "genus species" of the species Wikidata (CC0) has as extinct. The IUCN's own list is non-commercial."""
    file = CACHE / "extinct-wikidata.json"
    if not file.exists():
        import requests

        query = "SELECT DISTINCT ?name WHERE { ?s wdt:P141 wd:Q237350; wdt:P225 ?name. }"
        r = requests.get(
            "https://query.wikidata.org/sparql",
            params={"format": "json", "query": query},
            headers={"User-Agent": "species-lists/0.1"},
            timeout=120,
        )
        r.raise_for_status()
        file.write_text(r.text, encoding="utf-8")
    rows = json.loads(file.read_text(encoding="utf-8"))["results"]["bindings"]
    return ({r["name"]["value"].casefold() for r in rows} | EXTINCT_TOO) - ALIVE


def match(taxa: list, species: dict[int, dict[int, str]]) -> dict[int, list[int]]:
    """{GBIF's species key: the taxa's rows}, from {group: {key: name}}."""
    rows = defaultdict(list)
    for i, t in enumerate(taxa):
        if t[5] and t[6] and (t[2] != "Insecta" or t[3] == "Odonata"):
            rows[t[2], f"{t[5]} {t[6]}".casefold()].append(i)
    return {
        key: rows[cls, name]
        for group, found in species.items()
        for cls in GROUPS[group]
        for key, name in found.items()
        if (cls, name) in rows
    }


def self_test() -> None:
    def taxon(cls: str, name: str, family: str = "") -> list[str]:
        return ["Animalia", "Chordata", cls, "", family, *name.split(), ""]

    taxa = [taxon("Aves", "Milvus migrans"), taxon("Aves", "Aegithalos caudatus"), taxon("Mammalia", "Milvus migrans")]
    species = {212: {1: "milvus migrans", 2: "aegithalos caudatus", 3: "milvus migrans", 4: "ardea alba"}, 359: {}}
    assert match(taxa, species) == {1: [0], 2: [1], 3: [0]}, "by class, every entry of the name, no other animal"
    taxa = [taxon("Aves", n, f) for n, f in (
        ("Accipiter trivirgatus", "hawks"), ("Conopias trivirgatus", "flycatchers"), ("Accipiter griseiceps", "hawks"),
        ("Tyto griseiceps", "owls"), ("Ixobrychus minutus", "herons"), ("Falco minutus", "falcons"), ("Botaurus lentiginosus", "herons"),
        ("Luscinia calliope", "thrushes"), ("Pachycephala simplex", "whistlers"),
    )]  # fmt: skip
    now = {"lophospiza trivirgata", "lophospiza griseiceps", "botaurus minutus", "pachycephala calliope", "milvus migrans"}
    want = {"lophospiza trivirgata": 0, "lophospiza griseiceps": 2, "botaurus minutus": 4}
    assert moved(taxa, now, lambda n: True) == want, "in the family of the new genus only"
    assert moved(taxa, now, lambda n: False) == {}, "GBIF has counted it already"
    print("self-test ok")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", type=Path, default=SPECIES_DIR / "bioclip-2.regions.json")
    ap.add_argument("--specimens", type=int, default=5, metavar="N")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()
    if args.self_test:
        self_test()
        return 0

    import pycountry

    CACHE.mkdir(parents=True, exist_ok=True)
    countries = sorted(pycountry.countries, key=lambda c: c.alpha_2)
    with ThreadPoolExecutor(WORKERS) as pool:
        rows = {s: {g: pool.submit(names, g, s) for g in GROUPS} for s in ("ACCEPTED", "DOUBTFUL")}
        found = {(c.alpha_2, k): pool.submit(counts, c.alpha_2, k) for k in KINDS for c in countries}
        for i, f in enumerate(found.values(), 1):
            f.result()
            if i % 50 == 0:
                print(f"{i} of {len(found)} lists", flush=True)
        birds = {c.alpha_2: pool.submit(ebird, c.alpha_2) for c in countries}
        now = pool.submit(ebird, None).result()
        birds = {code: f.result() for code, f in birds.items()}
        species = {g: rows["ACCEPTED"][g].result() | rows["DOUBTFUL"][g].result() for g in GROUPS}

    sidecar = json.loads((SPECIES_DIR / "bioclip-2.json").read_text(encoding="utf-8"))
    taxa = sidecar["taxa"]
    rows_of = match(taxa, species)
    print(f"{len({i for rows in rows_of.values() for i in rows})} of {len(taxa)} taxa have a GBIF species")

    renamed = moved(taxa, set(now), no_species)
    print(f"{len(renamed)} birds eBird has moved:", ", ".join(f"{taxa[i][5]} {taxa[i][6]} = {n}" for n, i in renamed.items()))

    dead = extinct()
    gone = {i for i, t in enumerate(taxa) if t[0] == "Animalia" and f"{t[5]} {t[6]}".casefold() in dead}
    out, no_taxon = [], defaultdict(int)
    for c in countries:
        here = dict(found[c.alpha_2, "seen"].result())
        if args.specimens:
            for key, n in found[c.alpha_2, "specimens"].result().items():
                if n >= args.specimens:
                    here.setdefault(key, n)
        for key, n in here.items():
            if key not in rows_of:
                no_taxon[key] += n
        total = defaultdict(int)
        for key, n in here.items():
            for i in rows_of.get(key, []):
                total[i] += n
        for name, n in birds[c.alpha_2].items():
            if name in renamed:
                total[renamed[name]] += n
        listed = sorted((i, n) for i, n in total.items() if i not in gone)
        if listed:
            name = getattr(c, "common_name", None) or c.name
            out.append({"code": c.alpha_2, "name": name, "seen": len(here), "taxa": [i for i, _ in listed], "counts": [n for _, n in listed]})
    ranged = {i for c in out for i in c["taxa"]}
    fetched = date.fromtimestamp(max(f.stat().st_mtime for f in CACHE.glob("seen-*.json"))).isoformat()
    args.out.write_text(
        json.dumps(
            {
                "taxa_file": sidecar["taxa_file"],
                "taxa": len(taxa),
                "source": f"GBIF records under CC0 and CC BY 4.0, fetched {fetched}",
                "ranged": len(ranged),
                "extinct": sorted(gone),
                "countries": out,
            },
            separators=(",", ":"),
        ),
        encoding="utf-8",
    )
    print(f"wrote {args.out}: {len(out)} countries, {len(ranged)} of {len(taxa)} taxa placed, {len(gone)} extinct, {len(no_taxon)} GBIF species with no taxon")
    top = sorted(no_taxon.items(), key=lambda x: -x[1])[:15]
    label = {key: name for found in species.values() for key, name in found.items()}
    print("most recorded without a taxon:", ", ".join(f"{label.get(k, k)} {n}" for k, n in top))
    return 0


if __name__ == "__main__":
    sys.exit(main())
