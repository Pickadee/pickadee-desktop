"""A copy of a Pickadee data folder's catalog for a rig, taken while Pickadee runs.

    python tools/perf/catalog_copy.py <to data folder> [<from data folder>]

The catalog is copied through SQLite's backup, so the copy is whole even while the installed app
writes; the source is opened read-only and nothing in it changes. The small files beside it
(the ranker's, the export choices) are copied too. The source defaults to
this repo's data folder.
"""

import os
import shutil
import sqlite3
import sys

DATA = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))), "data")
BESIDE = ("ranker.json", "ranker-samples.json", "export.json")


def main(argv):
    if not argv:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    to = argv[0]
    data = argv[1] if len(argv) > 1 else DATA
    if os.path.abspath(to).lower() == os.path.abspath(data).lower():
        print("The copy can't be the folder it is taken from.", file=sys.stderr)
        sys.exit(2)
    os.makedirs(to, exist_ok=True)
    target = os.path.join(to, "catalog.sqlite")
    for old in (target, target + "-wal", target + "-shm"):
        if os.path.exists(old):
            os.remove(old)
    uri = "file:" + os.path.join(data, "catalog.sqlite").replace("\\", "/") + "?mode=ro"
    src = sqlite3.connect(uri, uri=True)
    dst = sqlite3.connect(target)
    with dst:
        src.backup(dst)
    events = dst.execute("select count(*) from events").fetchone()[0]
    photos = dst.execute("select count(*) from photos").fetchone()[0]
    dst.close()
    src.close()
    for name in BESIDE:
        if os.path.exists(os.path.join(data, name)):
            shutil.copy2(os.path.join(data, name), os.path.join(to, name))
    print(f"{target}: {events} events, {photos} photos, {os.path.getsize(target) / 1e6:.0f} MB")


if __name__ == "__main__":
    main(sys.argv[1:])
