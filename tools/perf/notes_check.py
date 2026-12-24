"""Which events the engine's start passes would look at again: compares each event's
note in a catalog with its line as `Library::engine_stamps` works it out now.

    python tools/perf/notes_check.py [<catalog.sqlite>]

Reads only. Defaults to the stall rig's catalog.
"""

import os
import sqlite3
import sys

from stamp_query import QUERY, SCENE

CATALOG = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))), "data", "dev", "stall-check", "real", "data", "catalog.sqlite")


def main(argv):
    path = argv[0] if argv else CATALOG
    db = sqlite3.connect("file:" + path.replace("\\", "/") + "?mode=ro", uri=True)
    engine = db.execute("SELECT engine FROM engine_results GROUP BY engine ORDER BY COUNT(*) DESC LIMIT 1").fetchone()[0]
    stamps = {r[0]: " ".join(str(x) for x in r[1:]) for r in db.execute(QUERY, (engine, SCENE))}
    notes = dict(db.execute("SELECT key, value FROM catalog_info"))
    analysed = {r[0]: r[1] for r in db.execute(
        "SELECT p.event_id, COUNT(*) FROM photos p JOIN engine_results r ON r.photo_id = p.id AND r.engine = ?1 "
        "WHERE p.missing = 0 AND r.status IN ('done', 'failed') GROUP BY 1", (engine,))}
    print(f"{len(stamps)} events with photos there, {len(analysed)} of them analysed")
    # What a pass still asks of each event it has no note for: `Library::analysed`.
    import time

    start = time.perf_counter()
    for (event,) in db.execute("SELECT id FROM events").fetchall():
        db.execute(
            "SELECT COUNT(*) FROM photos p JOIN engine_results r ON r.photo_id = p.id AND r.engine = ?2 "
            "WHERE p.event_id = ?1 AND p.missing = 0 AND r.status IN ('done', 'failed')", (event, engine)).fetchone()
    print(f"asking every event whether it is analysed: {(time.perf_counter() - start) * 1000:.0f} ms")
    for kind in ("species.", "bursts."):
        same = stale = none = 0
        photos = 0
        for event, n in sorted(analysed.items()):
            note = notes.get(f"{kind}{event}")
            if note is None:
                none += 1
                photos += n
            elif note.rsplit("|", 1)[-1] == stamps[event]:
                same += 1
            else:
                stale += 1
                photos += n
                print(f"  {kind}{event}: noted {note.rsplit('|', 1)[-1]!r}, now {stamps[event]!r}")
        print(f"{kind} {same} would be passed over, {stale} changed since their note, {none} have no note; "
              f"{photos} analysed photos to look at again")


if __name__ == "__main__":
    main(sys.argv[1:])
