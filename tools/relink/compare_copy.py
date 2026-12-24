"""What relinking changed in a catalog copy, against the catalog it was made from: missing photos per event and
whether their files are anywhere in the library, and rows per table. Reads only.

    python tools/relink/compare_copy.py <catalog.sqlite> <copy.sqlite> <library listing of list_library.py>
"""
import collections
import ntpath
import pathlib
import re
import sqlite3
import sys

DATED = re.compile(r"^\d{4}-\d\d-\d\d_\d{6}_")
was, now = (sqlite3.connect(f"{pathlib.Path(a).resolve().as_uri()}?mode=ro", uri=True) for a in sys.argv[1:3])
rows = lambda db, sql, *a: db.execute(sql, a).fetchall()
files, paths = collections.defaultdict(list), set()
for line in open(sys.argv[3], encoding="utf-8"):
    path, size, *_ = line.rstrip("\n").split("\t")
    if size.isdigit():
        files[(DATED.sub("", ntpath.basename(path)).lower(), int(size))].append(path)
        paths.add(path.lower())

for label, db in (("before", was), ("after", now)):
    print(label, "schema", rows(db, "PRAGMA user_version")[0][0], "check", rows(db, "PRAGMA integrity_check")[0][0],
          "foreign keys broken", len(rows(db, "PRAGMA foreign_key_check")))
    for e, n in rows(db, "SELECT event_id, count(*) FROM photos WHERE missing = 1 GROUP BY 1"):
        gone = rows(db, "SELECT path, size FROM photos WHERE missing = 1 AND event_id = ?", e)
        at = sum(p.lower() in paths for p, _ in gone)
        else_ = [files[(DATED.sub("", ntpath.basename(p)).lower(), s)] for p, s in gone]
        print(f"  event {e}: {n} missing, {at} are at their old path, {sum(bool(f) for f in else_)} have a file of that name and size")

tables = lambda db: {t for t, in rows(db, "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")}
for t in sorted(tables(was) | tables(now)):
    try:
        n = [rows(db, f'SELECT count(*) FROM "{t}"')[0][0] if t in tables(db) else None for db in (was, now)]
    except sqlite3.Error as e:
        n = [str(e), ""]
    if n[0] != n[1]:
        print(f"  {t}: {n[0]} -> {n[1]}")
