"""Place names for guessing an event's countries from its name (plan 2g).

Writes ``models/species/places.json`` (git-ignored) with two tables of squashed names (lower
case, accents dropped, letters and digits only, so "Pyrénées", "Bois Clair" and "BoisClair" all look
alike):

    countries   name -> ISO 3166 alpha-2 code: English and French names from pycountry, the
                part before a comma ("Tanzania, United Republic of" -> "Tanzania"), and a few
                everyday names (HK, UK, USA, Korea, Vietnam...).
    places      name -> [codes, weight]: GeoNames regions (admin 1, weight 5,000,000), their
                subdivisions (admin 2, weight 20,000) and every place of 1,000 people or more
                (weight = population), each also without a leading article. A name shared by
                several places keeps the heaviest. A short list of wildlife places that are no
                town (the Pyrenees, Borneo, Mai Po...) outweighs them all and may name several
                countries ("FR,ES").
    stop        words that never name a place on their own nor teach one ("birding", "park").

GeoNames (CC BY 4.0) files are downloaded once into toolchains\\pickadee-tools-cache\\places\\:
cities1000.zip, admin1CodesASCII.txt and admin2Codes.txt from
https://download.geonames.org/export/dump/.

    toolchains\\pickadee-tools-venv\\Scripts\\python -I tools\\export_places.py
"""

from __future__ import annotations

import argparse
import gettext
import io
import json
import re
import sys
import unicodedata
import zipfile
from datetime import date
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
OUT = REPO / "models" / "species" / "places.json"
DEFAULT_CACHE = REPO / "toolchains" / "pickadee-tools-cache" / "places"
GEONAMES = "https://download.geonames.org/export/dump/"
FILES = ["cities1000.zip", "admin1CodesASCII.txt", "admin2Codes.txt"]
ADMIN1 = 5_000_000
ADMIN2 = 20_000
NATURE_WEIGHT = 50_000_000

# Letters NFKD leaves whole; the app folds the same way (pickadee-engine places::fold).
FOLD = {"ø": "o", "ł": "l", "đ": "d", "ð": "d", "æ": "ae", "œ": "oe", "ß": "ss", "þ": "th", "ı": "i"}

ALIASES = {
    "hk": "HK", "hongkong": "HK", "macau": "MO", "macao": "MO",
    "uk": "GB", "england": "GB", "scotland": "GB", "wales": "GB", "ecosse": "GB", "angleterre": "GB",
    "greatbritain": "GB", "britain": "GB", "usa": "US", "etatsunis": "US",
    "korea": "KR", "southkorea": "KR", "coree": "KR", "coreedusud": "KR", "northkorea": "KP",
    "vietnam": "VN", "laos": "LA", "russia": "RU", "russie": "RU", "iran": "IR", "syria": "SY",
    "taiwan": "TW", "tanzania": "TZ", "tanzanie": "TZ", "bolivia": "BO", "venezuela": "VE",
    "holland": "NL", "czechia": "CZ", "burma": "MM", "myanmar": "MM", "uae": "AE",
    "emirates": "AE", "turkey": "TR", "turquie": "TR", "capeverde": "CV", "ivorycoast": "CI",
    "borneo": "MY",
}
# Words around admin names that people leave out ("Kabupaten Raja Ampat" is "Raja Ampat").
ADMIN_WORDS = {
    "kabupaten", "kota", "regency", "district", "county", "province", "prefecture", "municipality",
    "city", "shi", "xian", "qu", "sheng", "zizhiqu", "region", "governorate", "state", "oblast",
    "departement", "department", "de", "of", "du", "la", "autonomous", "special", "administrative",
}
# Wildlife places that are no town or region, some across borders. They outweigh every other place.
NATURE = {
    "pyrenees": "FR,ES", "pyrenee": "FR,ES", "alps": "FR,CH,IT,AT,DE,SI", "alpes": "FR,CH,IT,AT,DE,SI",
    "dolomites": "IT", "dolomiti": "IT", "camargue": "FR", "paysbasque": "FR,ES", "cevennes": "FR",
    "vercors": "FR", "brenne": "FR", "dombes": "FR", "baiedesomme": "FR", "medoc": "FR",
    "lapland": "FI,SE,NO", "laponie": "FI,SE,NO", "hebrides": "GB", "azores": "PT", "acores": "PT",
    "canaries": "ES", "canarias": "ES", "canaryislands": "ES", "himalaya": "NP,IN,CN,BT",
    "himalayas": "NP,IN,CN,BT", "tibet": "CN", "gobi": "MN,CN", "borneo": "MY,ID,BN", "sumatra": "ID",
    "komodo": "ID", "rajaampat": "ID", "papua": "ID,PG", "kinabalu": "MY", "maipo": "HK",
    "serengeti": "TZ", "ngorongoro": "TZ", "masaimara": "KE", "maasaimara": "KE", "okavango": "BW",
    "kruger": "ZA", "etosha": "NA", "amazon": "BR,PE,CO,EC,BO", "amazonie": "BR,PE,CO,EC,BO",
    "pantanal": "BR,BO,PY", "patagonia": "AR,CL", "patagonie": "AR,CL", "galapagos": "EC",
    "yellowstone": "US", "everglades": "US", "yosemite": "US",
}
# Words that never name a place on their own, nor teach one (pickadee-engine places).
STOP = sorted(set("""
    with avec and et the les des day days night shots shot trip trek park parc home birding bird birds
    oiseaux photo photos visit weekend vacances holiday holidays family parents friends copains first
    second new old north south east west nord sud est ouest city ville island ile lake lac river beach
    plage forest foret mountain montagne festival wedding xmas christmas noel appt balcony office gala
    diving running trail ski rooftop downstairs getaway various part shooting tour sortie balade moto
    boucle road walk hike experience bday birthday ans pool central western eastern northern southern
    coast plateau highland highlands delta center centre capital national light dragon boat country
    culture desert cliff asia europe africa oceania america saint sainte san santa port mont mount
    cap cape bay baie isla isle zoo garden jardin reserve wildlife safari camp lodge hotel morning
    evening sunset sunrise rain snow spring summer autumn winter printemps ete automne hiver
""".split()))


def squash(text: str) -> str:
    text = "".join(FOLD.get(c, c) for c in text.lower())
    text = unicodedata.normalize("NFKD", text)
    return re.sub(r"[^a-z0-9]", "", text)


def fetch(cache: Path) -> None:
    import requests

    cache.mkdir(parents=True, exist_ok=True)
    for name in FILES:
        dest = cache / name
        if dest.exists():
            continue
        r = requests.get(GEONAMES + name, timeout=300, headers={"User-Agent": "pickadee-desktop-tools/0.1"})
        r.raise_for_status()
        dest.write_bytes(r.content)
        print(f"downloaded {name}: {len(r.content) / 1e6:.1f} MB", flush=True)


def country_names() -> dict[str, str]:
    import pycountry

    out: dict[str, str] = {}
    fr = gettext.translation("iso3166-1", pycountry.LOCALES_DIR, languages=["fr"])
    for c in pycountry.countries:
        names = {c.name, getattr(c, "common_name", None), getattr(c, "official_name", None)}
        names |= {fr.gettext(n) for n in list(names) if n}
        for n in [n for n in names if n]:
            for variant in {n, n.split(",")[0], n.split("(")[0]}:
                key = squash(variant)
                if len(key) >= 4:
                    out.setdefault(key, c.alpha_2)
    out.update(ALIASES)
    return out


def add(places: dict[str, list], key: str, code: str, weight: int) -> None:
    if len(key) < 3 or key.isdigit():
        return
    if key not in places or places[key][1] < weight:
        places[key] = [code, weight]


def variants(name: str) -> set[str]:
    """The name, and without a leading article ("L'Île-d'Yeu" is also "Île d'Yeu")."""
    out = {squash(name)}
    m = re.match(r"(?i)^(l'|le |la |les |the )(.+)$", name)
    if m:
        out.add(squash(m.group(2)))
    return out


def admin_variants(name: str) -> set[str]:
    words = re.split(r"[\s\-']+", name)
    kept = [w for w in words if squash(w) not in ADMIN_WORDS]
    return variants(name) | ({squash(" ".join(kept))} if kept else set())


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cache", type=Path, default=DEFAULT_CACHE)
    args = ap.parse_args()
    fetch(args.cache)

    countries = country_names()
    places: dict[str, list] = {}
    for line in (args.cache / "admin1CodesASCII.txt").read_text(encoding="utf-8").splitlines():
        code, name, ascii_name, _ = line.split("\t")
        for n in (name, ascii_name):
            for key in admin_variants(n):
                add(places, key, code.split(".")[0], ADMIN1)
    for line in (args.cache / "admin2Codes.txt").read_text(encoding="utf-8").splitlines():
        code, name, ascii_name, _ = line.split("\t")
        for n in (name, ascii_name):
            for key in admin_variants(n):
                add(places, key, code.split(".")[0], ADMIN2)
    with zipfile.ZipFile(args.cache / "cities1000.zip") as z:
        text = io.TextIOWrapper(z.open("cities1000.txt"), encoding="utf-8")
        for line in text:
            f = line.rstrip("\n").split("\t")
            name, ascii_name, alternates, code, pop = f[1], f[2], f[3], f[8], int(f[14] or 0)
            names = {name, ascii_name}
            if pop >= 15_000:
                # Latin-script alternate names, without codes such as "PAR".
                names |= {
                    a for a in alternates.split(",") if a and not (a.isupper() and len(a) <= 4) and squash(a) and a.isascii()
                }
            for n in names:
                for key in variants(n):
                    add(places, key, code, max(pop, 1_000))
    # A country's own name never counts as a place; the wildlife places outweigh every other.
    for key in countries:
        places.pop(key, None)
    for key, codes in NATURE.items():
        places[key] = [codes, NATURE_WEIGHT]

    out = {
        "source": f"GeoNames (CC BY 4.0) and pycountry, {date.today().isoformat()}",
        "countries": countries,
        "places": places,
        "stop": STOP,
    }
    OUT.write_text(json.dumps(out, separators=(",", ":"), ensure_ascii=True), encoding="utf-8")
    print(f"wrote {OUT}: {len(countries)} country names, {len(places)} place names, {OUT.stat().st_size / 1e6:.1f} MB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
