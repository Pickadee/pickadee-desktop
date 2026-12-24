"""What moved outside the app: the catalog against the library's folders. Reads only: the catalog is
opened read only, and of the library only names and sizes are listed.

    python tools/relink/survey.py [catalog.sqlite] [library folder]
"""
import collections
import concurrent.futures
import ntpath
import os
import pathlib
import re
import sqlite3
import sys

RAWS = {".arw", ".nef", ".dng", ".cr2", ".cr3", ".raf", ".orf", ".rw2"}
SKIPPED = {"clip", "sub", "take", "thmbnl", "general", "proxy", "video", "$recycle.bin", "system volume information"}
DATED = re.compile(r"^\d{4}-\d\d-\d\d_\d{6}_")


def raws(folder, out):
    for f in os.scandir(folder):
        name = f.name.lower()
        if f.is_dir():
            if name not in SKIPPED and name[0] not in ".@#":
                raws(f.path, out)
        elif os.path.splitext(name)[1] in RAWS and "-dxo_" not in name and "_dxo" not in name:
            out.append((f.path, f.stat().st_size))


def listing(folder):
    if not os.path.isdir(folder):
        return None
    out = []
    raws(folder, out)
    return out


def key(path, size):
    return DATED.sub("", ntpath.basename(path)).lower(), size


def main():
    here = pathlib.Path(__file__).resolve().parents[2]
    catalog = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else here / "data" / "catalog.sqlite"
    db = sqlite3.connect(f"{catalog.resolve().as_uri()}?mode=ro", uri=True)
    rows = lambda sql, *a: db.execute(sql, a).fetchall()
    root = sys.argv[2] if len(sys.argv) > 2 else rows("SELECT value FROM catalog_info WHERE key = 'library_root'")[0][0]
    print("schema", rows("PRAGMA user_version")[0][0], "| library", root)
    print("events", rows("SELECT count(*) FROM events")[0][0],
          "| photos", rows("SELECT count(*) FROM photos WHERE missing = 0")[0][0],
          "| missing", rows("SELECT count(*) FROM photos WHERE missing = 1")[0][0])
    known = {p.lower() for p, in rows("SELECT path FROM photos")}
    missing = collections.defaultdict(list)
    for i, e, p, s in rows("SELECT id, event_id, path, size FROM photos WHERE missing = 1"):
        missing[(ntpath.basename(p).lower(), s)].append((i, e))
    names = dict(rows("SELECT id, name FROM events"))
    events = rows("SELECT id, name, folder, origin FROM events ORDER BY id")
    folders = {e[2].lower() for e in events}
    # The library answers many small listings at once: 8 at a time.
    with concurrent.futures.ThreadPoolExecutor(8) as pool:
        listed = list(pool.map(listing, (e[2] for e in events)))
    for (i, name, folder, origin), found in zip(events, listed):
        if found is None:
            n = rows("SELECT count(*) FROM photos WHERE event_id = ?", i)[0][0]
            print(f"  no folder: {i} {name} ({origin}, {n} photos)")
            continue
        held = collections.Counter(key(p, s) for p, s in found)
        new = [(p, s) for p, s in found if p.lower() not in known]
        if new:
            moved = collections.Counter(names[e] for p, s in new for _, e in missing.get((ntpath.basename(p).lower(), s), [])[:1])
            print(f"  {i} {name} ({origin}): {len(new)} raws not in the catalog, "
                  f"{sum(n > 1 for n in held.values())} held twice, moved from {dict(moved)}")
    for i, n in rows("SELECT event_id, count(*) FROM photos WHERE missing = 1 GROUP BY 1"):
        print(f"  missing: {n} of {names[i]}")
    for f in os.scandir(root):
        if f.is_dir() and f.path.lower() not in folders and f.name[0] not in "._@#$":
            print("  folder that is no event:", f.name)


main()
