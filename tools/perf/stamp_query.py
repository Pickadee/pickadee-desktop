"""Times the per-event stamp query of the engine's start passes on a catalog copy:
the statement of `Library::engine_stamps` (crates/pickadee-library/src/engine.rs), with its plan.

    python tools/perf/stamp_query.py [<catalog.sqlite>]

Reads only (the file is opened read-only). Defaults to the stall rig's pristine copy.
"""

import os
import sqlite3
import sys
import time

CATALOG = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))), "data", "dev", "stall-check", "real", "pristine", "catalog.sqlite")
SCENE = "siglip2-b16-384"
QUERY = """
SELECT p.event_id, COUNT(*), COALESCE(SUM((p.id * COALESCE(p.burst_id, 0)) % 1000000007), 0),
       COUNT(r.photo_id), COALESCE(SUM(CAST(strftime('%s', r.at) AS INTEGER)), 0),
       COALESCE(SUM(CAST(substr(r.at, 21, 6) AS INTEGER)), 0), COUNT(v.photo_id)
FROM photos p
LEFT JOIN engine_results r ON r.photo_id = p.id AND r.engine = ?1 AND r.status IN ('done', 'failed')
LEFT JOIN scene_vectors v ON v.photo_id = p.id AND v.model = ?2
WHERE p.missing = 0
GROUP BY p.event_id
"""


def main(argv):
    path = argv[0] if argv else CATALOG
    for ext in ("", "-wal"):
        if os.path.exists(path + ext):
            print(f"{os.path.basename(path + ext)}: {os.path.getsize(path + ext) / 1e6:.0f} MB")
    db = sqlite3.connect("file:" + path.replace("\\", "/") + "?mode=ro", uri=True)
    print("sqlite", sqlite3.sqlite_version)
    engine = db.execute("SELECT engine FROM engine_results GROUP BY engine ORDER BY COUNT(*) DESC LIMIT 1").fetchone()[0]
    print("engine", engine, "| photos there", db.execute("SELECT COUNT(*) FROM photos WHERE missing = 0").fetchone()[0],
          "| notes", db.execute("SELECT COUNT(*) FROM catalog_info").fetchone()[0])
    for row in db.execute("EXPLAIN QUERY PLAN " + QUERY, (engine, SCENE)):
        print("  plan:", row[3])
    for run in range(3):
        start = time.perf_counter()
        rows = db.execute(QUERY, (engine, SCENE)).fetchall()
        print(f"run {run + 1}: {len(rows)} events in {(time.perf_counter() - start) * 1000:.0f} ms")


if __name__ == "__main__":
    main(sys.argv[1:])
