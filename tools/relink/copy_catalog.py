"""A copy of the catalog to try relinking on, made with SQLite's own backup: the catalog is opened read
only, and recent writes still in its -wal file are in the copy.

    python tools/relink/copy_catalog.py <catalog.sqlite> <copy.sqlite>
"""
import pathlib
import sqlite3
import sys

source, copy = (pathlib.Path(a).resolve() for a in sys.argv[1:3])
if copy.exists() or "copy" not in copy.name.lower():
    sys.exit("The copy must be a new file with \"copy\" in its name.")
copy.parent.mkdir(parents=True, exist_ok=True)
db = sqlite3.connect(f"{source.as_uri()}?mode=ro", uri=True)
out = sqlite3.connect(copy)
db.backup(out)
print("schema", out.execute("PRAGMA user_version").fetchone()[0],
      "| check", out.execute("PRAGMA quick_check").fetchone()[0],
      "| photos", out.execute("SELECT count(*) FROM photos").fetchone()[0],
      "| missing", out.execute("SELECT count(*) FROM photos WHERE missing = 1").fetchone()[0])
out.close()
db.close()
