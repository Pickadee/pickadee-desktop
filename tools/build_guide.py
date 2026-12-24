"""Check the species guide's slices and merge them into crates/pickadee-engine/guide.json (plan species-guide).

Reads every ``tools/guide/*.json`` (the seed and one slice per region) and checks them against the
species model's taxa (``models/species/bioclip-2.json``) and country lists
(``models/species/bioclip-2.regions.json``):

- every ``scientific`` is "Genus species" and is in the taxa (casefolded);
- the lengths and counts of the format (tools/guide/README.md), and every ``where`` code is a
  country of the lists;
- no species is written twice and no group id is used twice;
- every group member is in the taxa. A member with no species note is allowed, with a warning. A
  member's optional ``name`` (at most 40 characters) is passed through: the app shows it in place
  of the taxa's English name.

On any error it lists them all, exits 1 and writes nothing. Otherwise it writes guide.json (keys
casefolded, species and groups sorted, for stable diffs) and prints the totals and the warnings.

    toolchains\\pickadee-tools-venv\\Scripts\\python -I tools\\build_guide.py [--check]
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from datetime import date
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
GUIDE_DIR = REPO / "tools" / "guide"
SPECIES_DIR = REPO / "models" / "species"
DEST = REPO / "crates" / "pickadee-engine" / "guide.json"

MARKS = (1, 3)
MARK_LEN = 110
REMEMBER_LEN = 90
TITLE_LEN = 40
MEMBERS = (2, 7)
LINE_LEN = 80
NAME_LEN = 40
TELL = (1, 4)
TELL_LEN = 160
MISTAKE_LEN = 200
GROUP_ID = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
SPECIES_KEYS = {"scientific", "marks", "remember"}
GROUP_KEYS = {"id", "title", "where", "members", "tell", "mistake", "remember"}
# `name` is optional: the name birders use there when the taxa's differs ("Intermediate egret").
MEMBER_KEYS = {"scientific", "name", "line"}
MEMBER_REQUIRED = {"scientific", "line"}


class Checker:
    def __init__(self, taxa: dict[str, str], countries: set[str]):
        self.taxa = taxa  # casefolded "genus species" -> the taxa file's spelling
        self.countries = countries
        self.errors: list[str] = []
        self.warnings: list[str] = []

    def error(self, where: str, msg: str) -> None:
        self.errors.append(f"{where}: {msg}")

    def text(self, where: str, value, limit: int, optional: bool = False) -> str | None:
        """A non-empty string of at most ``limit`` characters (or None when optional and absent)."""
        if value is None and optional:
            return None
        if not isinstance(value, str) or not value.strip():
            self.error(where, "must be a non-empty string")
            return None
        if value != value.strip() or "  " in value:
            self.error(where, f"has stray spaces: {value!r}")
        if len(value) > limit:
            self.error(where, f"is {len(value)} characters, at most {limit}: {value!r}")
        if "!" in value:
            self.error(where, f"has an exclamation mark: {value!r}")
        return value

    def texts(self, where: str, value, bounds: tuple[int, int], limit: int) -> list[str]:
        if not isinstance(value, list):
            self.error(where, "must be a list")
            return []
        if not bounds[0] <= len(value) <= bounds[1]:
            self.error(where, f"has {len(value)} items, {bounds[0]} to {bounds[1]} allowed")
        return [t for i, v in enumerate(value) if (t := self.text(f"{where}[{i}]", v, limit)) is not None]

    def scientific(self, where: str, value) -> str | None:
        """The casefolded key of a "Genus species" in the taxa."""
        if not isinstance(value, str) or len(value.split()) != 2 or value != " ".join(value.split()):
            self.error(where, f"must be \"Genus species\": {value!r}")
            return None
        key = value.casefold()
        if key not in self.taxa:
            self.error(where, f"{value} is not in the taxa")
            return None
        if value != self.taxa[key]:
            self.warnings.append(f"{where}: {value} is spelled {self.taxa[key]} in the taxa; written as the taxa spell it")
        return key

    def keys(self, where: str, obj: dict, allowed: set[str], required: set[str]) -> None:
        for k in sorted(set(obj) - allowed):
            self.error(where, f"unknown field {k!r}")
        for k in sorted(required - set(obj)):
            self.error(where, f"missing field {k!r}")


def load_taxa() -> dict[str, str]:
    sidecar = json.loads((SPECIES_DIR / "bioclip-2.json").read_text(encoding="utf-8"))
    taxa: dict[str, str] = {}
    for t in sidecar["taxa"]:
        if t[5] and t[6]:
            taxa.setdefault(f"{t[5]} {t[6]}".casefold(), f"{t[5]} {t[6]}")
    return taxa


def load_countries() -> set[str]:
    regions = json.loads((SPECIES_DIR / "bioclip-2.regions.json").read_text(encoding="utf-8"))
    return {c["code"] for c in regions["countries"]}


def build(files: list[Path], c: Checker) -> tuple[dict, list, list[str]]:
    species: dict[str, dict] = {}
    written_in: dict[str, str] = {}
    groups: dict[str, dict] = {}
    group_in: dict[str, str] = {}
    members_named: list[tuple[str, str]] = []
    slices: list[str] = []

    for file in files:
        name = file.stem
        try:
            data = json.loads(file.read_text(encoding="utf-8"))
        except (OSError, UnicodeDecodeError, json.JSONDecodeError) as e:
            c.error(file.name, f"can't be read: {e}")
            continue
        if not isinstance(data, dict):
            c.error(file.name, "must be an object")
            continue
        c.keys(file.name, data, {"slice", "species", "groups"}, {"slice", "species", "groups"})
        if data.get("slice") != name:
            c.error(file.name, f"slice is {data.get('slice')!r}, the file name says {name!r}")
        slices.append(name)

        for i, s in enumerate(data.get("species") or []):
            where = f"{name}: species[{i}]"
            if not isinstance(s, dict):
                c.error(where, "must be an object")
                continue
            c.keys(where, s, SPECIES_KEYS, {"scientific", "marks"})
            key = c.scientific(f"{where}.scientific", s.get("scientific"))
            if key:
                where = f"{name}: {c.taxa[key]}"
            marks = c.texts(f"{where}.marks", s.get("marks"), MARKS, MARK_LEN)
            remember = c.text(f"{where}.remember", s.get("remember"), REMEMBER_LEN, optional=True)
            if key is None:
                continue
            if key in written_in:
                c.error(where, f"is also written in {written_in[key]}")
                continue
            written_in[key] = name
            species[key] = {"scientific": c.taxa[key], "marks": marks, "remember": remember}

        for i, g in enumerate(data.get("groups") or []):
            where = f"{name}: groups[{i}]"
            if not isinstance(g, dict):
                c.error(where, "must be an object")
                continue
            c.keys(where, g, GROUP_KEYS, {"id", "title", "where", "members", "tell"})
            gid = g.get("id")
            if not isinstance(gid, str) or not GROUP_ID.match(gid):
                c.error(f"{where}.id", f"must be kebab case: {gid!r}")
                gid = None
            else:
                where = f"{name}: group {gid}"
                if gid in group_in:
                    c.error(where, f"id is also used in {group_in[gid]}")
                    gid = None
                else:
                    group_in[gid] = name
            title = c.text(f"{where}.title", g.get("title"), TITLE_LEN)
            codes = g.get("where")
            if not isinstance(codes, list):
                c.error(f"{where}.where", "must be a list (empty for everywhere)")
                codes = []
            for code in codes:
                if code not in c.countries:
                    c.error(f"{where}.where", f"{code!r} is not a country code of the lists")
            if len(set(codes)) != len(codes):
                c.error(f"{where}.where", "lists a country twice")
            members = []
            raw = g.get("members")
            if not isinstance(raw, list):
                c.error(f"{where}.members", "must be a list")
                raw = []
            if not MEMBERS[0] <= len(raw) <= MEMBERS[1]:
                c.error(f"{where}.members", f"has {len(raw)} members, {MEMBERS[0]} to {MEMBERS[1]} allowed")
            seen: set[str] = set()
            for j, m in enumerate(raw):
                mwhere = f"{where}.members[{j}]"
                if not isinstance(m, dict):
                    c.error(mwhere, "must be an object")
                    continue
                c.keys(mwhere, m, MEMBER_KEYS, MEMBER_REQUIRED)
                key = c.scientific(f"{mwhere}.scientific", m.get("scientific"))
                shown = c.text(f"{mwhere}.name", m.get("name"), NAME_LEN, optional=True)
                line = c.text(f"{mwhere}.line", m.get("line"), LINE_LEN)
                if key is None:
                    continue
                if key in seen:
                    c.error(mwhere, f"{c.taxa[key]} is a member twice")
                    continue
                seen.add(key)
                member = {"scientific": c.taxa[key]}
                if shown is not None:
                    member["name"] = shown
                member["line"] = line
                members.append(member)
                members_named.append((where, key))
            tell = c.texts(f"{where}.tell", g.get("tell"), TELL, TELL_LEN)
            mistake = c.text(f"{where}.mistake", g.get("mistake"), MISTAKE_LEN, optional=True)
            remember = c.text(f"{where}.remember", g.get("remember"), REMEMBER_LEN, optional=True)
            if gid is None:
                continue
            groups[gid] = {
                "id": gid,
                "title": title,
                "where": codes,
                "members": members,
                "tell": tell,
                "mistake": mistake,
                "remember": remember,
            }

    for where, key in members_named:
        if key not in species:
            c.warnings.append(f"{where}: member {c.taxa[key]} has no species note")
    return species, [groups[k] for k in sorted(groups)], slices


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--check", action="store_true", help="validate only; don't write guide.json")
    args = ap.parse_args()

    files = sorted(GUIDE_DIR.glob("*.json"))
    if not files:
        print(f"no slices in {GUIDE_DIR}", file=sys.stderr)
        return 1
    c = Checker(load_taxa(), load_countries())
    species, groups, slices = build(files, c)

    for w in c.warnings:
        print(f"warning: {w}")
    if c.errors:
        for e in c.errors:
            print(f"error: {e}", file=sys.stderr)
        print(f"{len(c.errors)} errors, {len(c.warnings)} warnings; nothing written", file=sys.stderr)
        return 1

    totals = f"{len(species)} species, {len(groups)} groups, {len(slices)} slices ({', '.join(slices)}); {len(c.warnings)} warnings"
    if args.check:
        print(f"ok: {totals}")
        return 0
    out = {
        "version": 1,
        "built": date.today().isoformat(),
        "species": {k: species[k] for k in sorted(species)},
        "groups": groups,
    }
    DEST.write_text(json.dumps(out, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(f"wrote {DEST.relative_to(REPO)}: {totals}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
