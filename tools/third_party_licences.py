"""Lists the Rust crates and npm packages built into Pickadee, with their licences.

    python tools/third_party_licences.py           # rewrite the generated part of THIRD-PARTY-NOTICES.md,
                                                   # and THIRD-PARTY-LICENCES.txt, every licence's full text
    python tools/third_party_licences.py --repo F  # the same for the program in folder F
    python tools/third_party_licences.py --check   # exit 1 if the file is out of date or a licence needs a look

Run it after changing dependencies and before each release. It needs cargo on the PATH (dot-source
scripts/env.ps1 first when this checkout has a toolchains folder) and node_modules installed.

Rust: the normal (not dev, not build) dependencies of the program on Windows x64.
npm: what Vite puts in the pages: package.json's dependencies, and the Svelte runtime with the two
packages it imports at run time. Models, data sets and fonts are written by hand in the notices file.
"""

import json
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parents[1]
REPO = pathlib.Path(sys.argv[sys.argv.index("--repo") + 1]).resolve() if "--repo" in sys.argv else HERE
NOTICES = REPO / "THIRD-PARTY-NOTICES.md"
TEXTS = REPO / "THIRD-PARTY-LICENCES.txt"  # the installer carries both files (tauri.conf.json, resources)
START, END = "<!-- packages:start -->", "<!-- packages:end -->"
SHIPPED = {"pickadee-app", "pickadee-training"}
TARGET = "x86_64-pc-windows-msvc"
# The Svelte compiler stays out of the pages; only its runtime and these imports of it are bundled.
SVELTE_RUNTIME = ["svelte", "clsx", "esm-env"]

# Licences that can be combined with AGPL-3.0-only in a program given out as a whole. Anything else is flagged.
FINE = {
    "MIT", "MIT-0", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause", "ISC",
    "Zlib", "0BSD", "BSL-1.0", "CC0-1.0", "Unlicense", "Unicode-3.0", "Unicode-DFS-2016", "MPL-2.0",
    "LGPL-2.1", "LGPL-2.1-only", "LGPL-2.1-or-later", "LGPL-3.0-or-later", "OFL-1.1", "AGPL-3.0-only",
    "AGPL-3.0-or-later", "GPL-3.0-or-later", "CDLA-Permissive-2.0", "bzip2-1.0.6", "NCSA",
}


def fine(expr: str) -> bool:
    """True when some choice in an SPDX expression uses only licences in FINE."""
    expr = expr.replace("/", " OR ").replace("(", " ").replace(")", " ")
    for choice in re.split(r"\s+OR\s+", expr):
        parts = [p.strip() for p in re.split(r"\s+AND\s+", choice) if p.strip()]
        if parts and all(p in FINE for p in parts):
            return True
    return False


# Each package's name and folder, filled by rust() and npm().
FOLDERS: dict[str, pathlib.Path] = {}


def texts() -> str:
    """Every package's licence and notice files, each different text once, under the packages that carry it."""
    by_text: dict[str, list[str]] = {}
    without = []
    for name, folder in sorted(FOLDERS.items(), key=lambda f: f[0].lower()):
        files = sorted(f for f in folder.iterdir() if f.is_file()
                       and re.match(r"(licen[cs]e|copying|copyright|notice|unlicense)", f.name, re.I)
                       and f.suffix.lower() not in (".html", ".rs", ".spdx"))
        # Of "MIT OR Apache-2.0" one is enough: the MIT, which names the authors. A notice always stays.
        mit = [f for f in files if "mit" in f.name.lower()]
        for f in [*mit, *(f for f in files if "notice" in f.name.lower())] if mit else files:
            text = "\n".join(s.rstrip() for s in f.read_text(encoding="utf-8", errors="replace").splitlines()).strip()
            by_text.setdefault(text, []).append(name)
        if not files:
            without.append(name)
    rule = "\n\n" + "=" * 100 + "\n"
    parts = ["The licences of the packages built into Pickadee. Written by tools/third_party_licences.py: do not edit."]
    parts += [f"{', '.join(dict.fromkeys(names))}\n\n{text}" for text, names in by_text.items()]
    if without:
        parts.append("These packages come without a licence file. THIRD-PARTY-NOTICES.md names the licence each states:\n\n"
                     + ", ".join(without))
    return rule.join(parts) + "\n"


def rust() -> dict[str, list[str]]:
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET],
        cwd=REPO, capture_output=True, text=True, encoding="utf-8", check=True).stdout)
    pkgs = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo = [i for i, p in pkgs.items() if p["name"] in SHIPPED]
    seen: set[str] = set()
    while todo:
        i = todo.pop()
        if i in seen:
            continue
        seen.add(i)
        for d in nodes[i]["deps"]:
            if any(k["kind"] is None for k in d["dep_kinds"]):
                todo.append(d["pkg"])
    members = set(meta["workspace_members"])
    out: dict[str, list[str]] = {}
    for i in seen - members:
        p = pkgs[i]
        out.setdefault(p["license"] or "none stated", []).append(f'{p["name"]} {p["version"]}')
        FOLDERS[f'{p["name"]} {p["version"]}'] = pathlib.Path(p["manifest_path"]).parent
    return out


def npm() -> dict[str, list[str]]:
    deps = json.loads((REPO / "package.json").read_text(encoding="utf-8"))["dependencies"]
    out: dict[str, list[str]] = {}
    for name in [*deps, *SVELTE_RUNTIME]:
        p = json.loads((REPO / "node_modules" / name / "package.json").read_text(encoding="utf-8"))
        out.setdefault(p.get("license") or "none stated", []).append(f'{name} {p["version"]}')
        FOLDERS[f'{name} {p["version"]}'] = REPO / "node_modules" / name
    return out


def table(groups: dict[str, list[str]]) -> tuple[str, list[str]]:
    rows, odd = [], []
    for lic in sorted(groups, key=lambda k: (-len(groups[k]), k)):
        names = sorted(groups[lic], key=str.lower)
        if not fine(lic):
            odd.append(f"{lic}: {', '.join(names)}")
        rows.append(f"| {lic} | {len(names)} | {', '.join(names)} |")
    return "| Licence | Count | Packages |\n|---|---|---|\n" + "\n".join(rows), odd


def main() -> int:
    r, n = rust(), npm()
    rt, rodd = table(r)
    nt, nodd = table(n)
    body = (
        f"{START}\n<!-- Written by tools/third_party_licences.py. Do not edit by hand. -->\n\n"
        f"### Rust crates ({sum(map(len, r.values()))})\n\n{rt}\n\n"
        f"### npm packages in the pages ({sum(map(len, n.values()))})\n\n{nt}\n{END}"
    )
    text = NOTICES.read_text(encoding="utf-8")
    a, b = text.index(START), text.index(END) + len(END)
    new = text[:a] + body + text[b:]
    odd = rodd + nodd
    full = texts()
    old = TEXTS.read_text(encoding="utf-8") if TEXTS.exists() else ""
    for line in odd:
        print("needs a look:", line)
    if "--check" in sys.argv:
        stale = new != text or full != old
        if stale:
            print("The third-party files are out of date: run python tools/third_party_licences.py")
        return 1 if stale or odd else 0
    NOTICES.write_text(new, encoding="utf-8", newline="\n")
    TEXTS.write_text(full, encoding="utf-8", newline="\n")
    print(f"{sum(map(len, r.values()))} crates, {sum(map(len, n.values()))} npm packages, {len(odd)} to look at")
    return 0


if __name__ == "__main__":
    sys.exit(main())
