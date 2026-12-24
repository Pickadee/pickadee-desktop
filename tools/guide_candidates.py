"""The species each slice of the species guide writes, with grounding text (plan species-guide).

Reads ``models/species/bioclip-2.json`` (the taxa), ``models/species/bioclip-2.regions.json`` (the
per-country counts) and ``tools/guide/seed.json``, and writes one Markdown file per slice to
toolchains\\pickadee-tools-cache\\guide\\<slice>.md for the agent that writes that slice.

The species: for each country, its 100 most observed Animalia taxa (by ``counts``), folded to
"Genus species". A species belongs to the first slice, in the owner order below, that has it in a
country's top 100. Every other slice that has it lists it under "Also here, written by <slice>", so
its groups can name it. The seed's species are written by the seed, never by a slice.

Each file has, per species: the scientific and English names, class, order and family, the rank
and count in each of the slice's countries, and the first 700 characters of its English Wikipedia
article's Description or Identification section (the lead when there is none). Then the slice's
species by family, the families with two or more first, as a start for look-alike groups.

``--wiki`` first fetches the Wikipedia articles that aren't cached yet, one at a time and at most
two a second, into toolchains\\pickadee-tools-cache\\wiki\\<genus_species>.json (the API's answer
as is). A cached file is never fetched again. Without ``--wiki`` the files use what is cached.

    toolchains\\pickadee-tools-venv\\Scripts\\python -I tools\\guide_candidates.py [--wiki]
"""

from __future__ import annotations

import argparse
import json
import os
import re
import ssl
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from datetime import date
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
SPECIES_DIR = REPO / "models" / "species"
SEED = REPO / "tools" / "guide" / "seed.json"
OUT = REPO / "toolchains" / "pickadee-tools-cache" / "guide"
WIKI = REPO / "toolchains" / "pickadee-tools-cache" / "wiki"

# The slices in owner order, with their countries.
SLICES = [
    ("china", ["CN", "HK", "TW"]),
    ("europe", ["FR", "ES"]),
    ("east-asia", ["JP", "KR", "VN", "TH", "KH", "MY", "SG"]),
    ("indian-ocean", ["ID", "LK", "MV", "SC"]),
    ("africa-and-more", ["TZ", "CL", "AE"]),
]
TOP = 100
GROUNDING = 700

API = "https://en.wikipedia.org/w/api.php"
USER_AGENT = "Pickadee/0.4 (https://github.com/Pickadee/pickadee-desktop)"
GAP = 0.5  # seconds between two requests: at most two a second
# After a 429: Wikimedia limits clients without an account to about 500 requests an hour
# (mediawiki.org/wiki/Wikimedia_APIs/Rate_limits), so the rest goes at that pace.
SLOW_GAP = 7.5
# The section headings that describe the animal, as the app reads them (plan task 3). The first
# three count as "Description or Identification" in the totals.
DESCRIPTION = ("description", "identification", "description and identification")
OTHER_DESCRIPTION = ("appearance", "characteristics", "morphology")
HEADING = re.compile(r"^(=+)\s*(.*?)\s*\1$")


def key_of(genus: str, species: str) -> str:
    return f"{genus} {species}".casefold()


def load_species() -> tuple[list, dict[str, dict]]:
    """The taxa rows, and per folded "genus species" its names and classification."""
    sidecar = json.loads((SPECIES_DIR / "bioclip-2.json").read_text(encoding="utf-8"))
    taxa = sidecar["taxa"]
    species: dict[str, dict] = {}
    for t in taxa:
        if t[0] != "Animalia" or not t[5] or not t[6]:
            continue
        info = species.setdefault(
            key_of(t[5], t[6]),
            {"scientific": f"{t[5]} {t[6]}", "genus": t[5], "english": t[7], "class": t[2], "order": t[3], "family": t[4]},
        )
        for field, value in (("english", t[7]), ("class", t[2]), ("order", t[3]), ("family", t[4])):
            if not info[field] and value:
                info[field] = value
    return taxa, species


def country_tops(taxa: list) -> tuple[dict[str, str], dict[str, dict[str, tuple[int | None, int]]]]:
    """Per country code: its name, and every listed species with its rank (None past the top
    100) and its count."""
    regions = json.loads((SPECIES_DIR / "bioclip-2.regions.json").read_text(encoding="utf-8"))
    wanted = {code for _, codes in SLICES for code in codes}
    names: dict[str, str] = {}
    listed: dict[str, dict[str, tuple[int | None, int]]] = {}
    for c in regions["countries"]:
        if c["code"] not in wanted:
            continue
        counts: dict[str, int] = {}
        for i, n in zip(c["taxa"], c["counts"]):
            t = taxa[i]
            if t[0] != "Animalia" or not t[5] or not t[6]:
                continue
            k = key_of(t[5], t[6])
            counts[k] = max(counts.get(k, 0), int(n))
        ranked = sorted(counts.items(), key=lambda kv: (-kv[1], kv[0]))
        names[c["code"]] = c["name"]
        listed[c["code"]] = {k: (rank if rank <= TOP else None, n) for rank, (k, n) in enumerate(ranked, 1)}
    missing = sorted(wanted - set(listed))
    if missing:
        raise SystemExit(f"bioclip-2.regions.json has no list for {', '.join(missing)}")
    return names, listed


def seed_species() -> set[str]:
    seed = json.loads(SEED.read_text(encoding="utf-8"))
    return {s["scientific"].casefold() for s in seed["species"]}


def seed_names() -> set[str]:
    """Every species the seed names, in its notes or its groups."""
    seed = json.loads(SEED.read_text(encoding="utf-8"))
    names = {s["scientific"].casefold() for s in seed["species"]}
    names |= {m["scientific"].casefold() for g in seed["groups"] for m in g["members"]}
    return names


# Wikipedia ------------------------------------------------------------------------------------


def wiki_file(key: str) -> Path:
    return WIKI / (re.sub(r"[^a-z0-9]+", "_", key).strip("_") + ".json")


def wiki_url(scientific: str) -> str:
    params = [
        ("action", "query"),
        ("format", "json"),
        ("formatversion", "2"),
        ("redirects", "1"),
        ("prop", "extracts|pageprops|langlinks|info"),
        ("explaintext", "1"),
        ("lllimit", "max"),
        ("inprop", "url"),
        ("ppprop", "wikibase_item"),
        ("titles", scientific),
    ]
    return API + "?" + urllib.parse.urlencode(params, quote_via=urllib.parse.quote, safe="|")


class Wiki:
    """Sequential requests, at most two a second; each answer saved as it comes."""

    def __init__(self) -> None:
        self.last = 0.0
        self.gap = GAP
        self.fetched = 0
        self.failed: list[str] = []
        # certifi's roots when the venv has them: Windows' own store on this machine holds an
        # expired root that Python's OpenSSL 1.1.1 picks for Wikipedia's chain.
        try:
            import certifi

            self.tls = ssl.create_default_context(cafile=certifi.where())
        except ImportError:
            self.tls = ssl.create_default_context()

    def _get(self, url: str) -> bytes:
        for attempt in range(5):
            wait = self.last + self.gap - time.monotonic()
            if wait > 0:
                time.sleep(wait)
            self.last = time.monotonic()
            req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT, "Accept": "application/json"})
            try:
                with urllib.request.urlopen(req, timeout=60, context=self.tls) as r:
                    return r.read()
            except urllib.error.HTTPError as e:
                if e.code not in (429, 500, 502, 503, 504):
                    raise
                retry = e.headers.get("Retry-After")
                pause = int(retry) if retry and retry.isdigit() else 15 * (attempt + 1)
                if e.code == 429 and self.gap < SLOW_GAP:
                    self.gap = SLOW_GAP
                    print(f"  HTTP 429: one request every {SLOW_GAP} s from now on", flush=True)
                print(f"  HTTP {e.code}; waiting {pause} s", flush=True)
                time.sleep(pause)
            except urllib.error.URLError as e:
                if isinstance(e.reason, ssl.SSLError):
                    raise
                print(f"  {e.reason}; waiting {15 * (attempt + 1)} s", flush=True)
                time.sleep(15 * (attempt + 1))
            except (TimeoutError, ConnectionError) as e:
                print(f"  {e!r}; waiting {15 * (attempt + 1)} s", flush=True)
                time.sleep(15 * (attempt + 1))
        raise RuntimeError("no answer after 5 tries")

    def fetch(self, key: str, name: str) -> None:
        """The article called ``name``, saved under ``key``, or the answer that there is none."""
        file = wiki_file(key)
        if file.exists():
            return
        try:
            body = self._get(wiki_url(name))
            data = json.loads(body)
            if "error" in data or "query" not in data:
                raise RuntimeError(f"unexpected answer: {str(data)[:200]}")
        except Exception as e:  # noqa: BLE001 - one failure must not stop the run
            self.failed.append(name)
            print(f"  {name}: {e}", flush=True)
            return
        WIKI.mkdir(parents=True, exist_ok=True)
        tmp = file.with_suffix(".tmp")
        tmp.write_bytes(body)
        os.replace(tmp, file)
        self.fetched += 1


def read_wiki(key: str, genus: str) -> dict | None:
    """The cached article: None when not cached, {"missing": True} when there is no article."""
    file = wiki_file(key)
    if not file.exists():
        return None
    data = json.loads(file.read_text(encoding="utf-8"))
    pages = data.get("query", {}).get("pages", [])
    if not pages or pages[0].get("missing") or pages[0].get("invalid"):
        return {"missing": True}
    page = pages[0]
    lead, heading, body = split_extract(page.get("extract", ""))
    text = " ".join(body if heading else lead)
    if len(text) > GROUNDING:
        text = text[:GROUNDING].rstrip() + "…"
    query = data["query"]
    asked = (query.get("redirects") or query.get("normalized") or [{"from": page.get("title", "")}])[0]["from"]
    return {
        "missing": False,
        "asked": asked,
        "title": page.get("title", ""),
        "url": page.get("fullurl", ""),
        "section": heading,
        "kind": "described" if heading and heading.casefold() in DESCRIPTION else "other" if heading else "lead",
        "text": text,
        "genus_article": page.get("title", "").casefold() == genus.casefold(),
    }


def split_extract(extract: str) -> tuple[list[str], str | None, list[str]]:
    """The lead's paragraphs, and the first describing section's heading and paragraphs (with its
    subsections' text, without their headings)."""
    lines = [line.strip() for line in extract.splitlines()]
    lead: list[str] = []
    heading = None
    level = 0
    body: list[str] = []
    seen_heading = False
    for line in lines:
        m = HEADING.match(line)
        if m:
            seen_heading = True
            depth, title = len(m.group(1)), m.group(2)
            if heading is None:
                if title.casefold() in DESCRIPTION + OTHER_DESCRIPTION:
                    heading, level = title, depth
            elif depth <= level:
                break
            continue
        if not line:
            continue
        if not seen_heading:
            lead.append(line)
        elif heading is not None:
            body.append(line)
    return lead, heading, body


# The Markdown ---------------------------------------------------------------------------------


def taxon_order(species: dict[str, dict]):
    def order(k: str):
        s = species[k]
        return (s["class"], s["order"], s["family"], s["scientific"])

    return order


def where_text(k: str, codes: list[str], listed: dict) -> list[str]:
    where = []
    for code in codes:
        if k in listed.get(code, {}):
            rank, n = listed[code][k]
            where.append(f"{code} #{rank} ({n:,})" if rank else f"{code} ({n:,}, past the top {TOP})")
    return where


def species_block(
    k: str, s: dict, codes: list[str], listed: dict, writer: str | None, extra: list[str] | None = None
) -> list[str]:
    head = f"### {s['scientific']}"
    if s["english"]:
        head += f" ({s['english']})"
    if writer:
        head += f", written by `{writer}`"
    lines = [head, "", " · ".join([p for p in (s["class"], s["order"], s["family"]) if p] + where_text(k, codes, listed))]
    lines += extra or []
    w = read_wiki(k, s["genus"])
    if w is None:
        lines.append("Wikipedia: not fetched (run with --wiki).")
    elif w["missing"]:
        lines.append("Wikipedia: no English article under this name.")
    else:
        where_from = f"its {w['section']}" if w["section"] else "the lead (no Description or Identification section)"
        note = " The article is titled after the genus: check it is about this species." if w["genus_article"] else ""
        if w["asked"].casefold() != s["scientific"].casefold():
            note += f" Found as {w['asked']}: there is none under the taxa's name."
        lines.append(f"Wikipedia, [{w['title']}]({w['url']}), {where_from}:{note}")
        lines.append("")
        lines.append(f"> {w['text']}")
    lines.append("")
    return lines


def family_lines(keys: list[str], species: dict[str, dict], writer: dict[str, str], name: str) -> list[str]:
    out = [
        "## Families",
        "",
        "Every species here by family, the families with two or more first: a start for look-alike groups.",
        "A species another slice or the seed writes says who writes it.",
        "",
    ]
    families: dict[tuple[str, str, str], list[str]] = {}
    for k in keys:
        s = species[k]
        families.setdefault((s["class"], s["order"], s["family"] or "(no family)"), []).append(k)
    for (cls, order, family), members in sorted(families.items(), key=lambda kv: (len(kv[1]) < 2, -len(kv[1]), kv[0][2])):
        out.append(f"### {family} ({', '.join(p for p in (cls, order) if p)}): {len(members)}")
        out.append("")
        for k in sorted(members, key=lambda k: species[k]["scientific"]):
            s = species[k]
            line = f"- {s['scientific']}"
            if s["english"]:
                line += f" ({s['english']})"
            if writer[k] != name:
                line += f", written by `{writer[k]}`"
            out.append(line)
        out.append("")
    return out


def write_slice(
    name: str,
    codes: list[str],
    country_names: dict[str, str],
    listed: dict,
    species: dict[str, dict],
    owner: dict[str, str],
    seeded: set[str],
) -> tuple[int, int, int]:
    present = {k for code in codes for k, (rank, _) in listed[code].items() if rank}
    owned = sorted((k for k in present if owner[k] == name and k not in seeded), key=taxon_order(species))
    others = sorted((k for k in present if owner[k] != name or k in seeded), key=taxon_order(species))
    writer = {k: ("seed" if k in seeded else owner[k]) for k in present}

    out = [
        f"# Species guide candidates: {name}",
        "",
        "Countries: " + ", ".join(f"{c} {country_names[c]}" for c in codes) + f". In each, its {TOP} most observed",
        "animals (open records on GBIF, from `bioclip-2.regions.json`). Generated "
        f"{date.today().isoformat()} by `tools/guide_candidates.py`.",
        "",
        f"Write `tools/guide/{name}.json`: a note for every species under \"Yours to write\". Groups may name",
        "any species in this file, and any other species in the taxa, when it occurs here with the members.",
        "",
        f"- Yours to write: {len(owned)} species",
        f"- Also here, written by another slice or the seed: {len(others)}",
        "",
    ]
    out += family_lines(owned + others, species, writer, name)

    out += [f"## Yours to write ({len(owned)})", ""]
    for k in owned:
        out += species_block(k, species[k], codes, listed, None)
    for w in [s for s, _ in SLICES] + ["seed"]:
        keys = [k for k in others if writer[k] == w]
        if not keys:
            continue
        out += [f"## Also here, written by `{w}` ({len(keys)})", ""]
        for k in keys:
            out += species_block(k, species[k], codes, listed, w)

    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / f"{name}.md").write_text("\n".join(out), encoding="utf-8")
    return len(owned), len([k for k in others if writer[k] != "seed"]), len([k for k in others if writer[k] == "seed"])


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--wiki", action="store_true", help="fetch the Wikipedia articles that aren't cached")
    args = ap.parse_args()

    taxa, species = load_species()
    country_names, listed = country_tops(taxa)
    seeded = seed_species()
    unknown = sorted(n for n in seed_names() if n not in species)
    if unknown:
        print(f"the seed names species that aren't in the taxa: {', '.join(unknown)}", flush=True)

    owner: dict[str, str] = {}
    for name, codes in SLICES:
        for code in codes:
            for k, (rank, _) in listed[code].items():
                if rank:
                    owner.setdefault(k, name)

    # Fetched slice by slice in owner order (the seed's first), so the first slices are complete
    # early: at Wikimedia's pace the whole run takes about two hours.
    rank = {name: i for i, (name, _) in enumerate(SLICES)}
    wanted = sorted(
        set(owner) | {n for n in seed_names() if n in species},
        key=lambda k: (-1 if k in seeded or k not in owner else rank[owner[k]], species[k]["scientific"]),
    )
    if args.wiki:
        wiki = Wiki()
        todo = [k for k in wanted if not wiki_file(k).exists()]
        print(f"Wikipedia: {len(wanted) - len(todo)} cached, {len(todo)} to fetch", flush=True)
        in_a_row = 0
        part = {k: "seed" if k in seeded or k not in owner else owner[k] for k in todo}
        for n, k in enumerate(todo, 1):
            failed = len(wiki.failed)
            wiki.fetch(k, species[k]["scientific"])
            in_a_row = in_a_row + 1 if len(wiki.failed) > failed else 0
            if n % 50 == 0 or n == len(todo) or in_a_row == 5:
                print(f"  {n}/{len(todo)} asked, {wiki.fetched} saved, {len(wiki.failed)} failed", flush=True)
            if n == len(todo) or part[todo[n]] != part[k]:
                print(f"  the {part[k]} articles are asked for", flush=True)
            if in_a_row == 5:
                print("Wikipedia: 5 failures in a row; stopped (rerun with --wiki to go on)", flush=True)
                break
        if wiki.failed:
            print(f"Wikipedia failed for {len(wiki.failed)}: {', '.join(wiki.failed)}", flush=True)

    total_owned = 0
    for name, codes in SLICES:
        owned, also, by_seed = write_slice(name, codes, country_names, listed, species, owner, seeded)
        total_owned += owned
        print(
            f"{name} ({', '.join(codes)}): {owned} to write, {also} also here, {by_seed} written by the seed",
            flush=True,
        )
    in_seed = len([k for k in owner if k in seeded])
    print(f"total: {len(owner)} species ({total_owned} written by the slices, {in_seed} by the seed); files in {OUT}", flush=True)

    kinds = {"none": 0, "missing": 0, "described": 0, "other": 0, "lead": 0, "genus": 0}
    for k in wanted:
        w = read_wiki(k, species[k]["genus"])
        if w is None:
            kinds["none"] += 1
        elif w["missing"]:
            kinds["missing"] += 1
        else:
            kinds[w["kind"]] += 1
            kinds["genus"] += w["genus_article"]
    print(
        f"Wikipedia texts for {len(wanted)} species: {len(wanted) - kinds['none']} cached, {kinds['missing']} with no article, "
        f"{kinds['described']} with a Description or Identification section, {kinds['other']} with another describing "
        f"section, {kinds['lead']} with neither (the lead is used), {kinds['genus']} answered by the genus's article, "
        f"{kinds['none']} not fetched",
        flush=True,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
