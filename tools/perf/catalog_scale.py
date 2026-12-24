"""How big the catalog is, and what opening an event or Home costs in catalog queries.

Run it on a COPY of the catalog (never the one Pickadee has open):

    python tools/perf/catalog_scale.py data/dev/perf/catalog.sqlite

It asks the questions the app's commands ask, in the same shape (one statement per photo where
the Rust code does that, prepared again each time as rusqlite's `query_row` does), so the times
are a fair lower bound of the time those commands hold the catalog and the main thread.
"""

import json
import sqlite3
import sys
import time


def ms(start):
    return (time.perf_counter() - start) * 1000


def main(path):
    # cached_statements=0: every statement is prepared again, as `Connection::query_row` does.
    db = sqlite3.connect(path, cached_statements=0)
    version = db.execute("PRAGMA user_version").fetchone()[0]
    events = db.execute("SELECT COUNT(*) FROM events").fetchone()[0]
    photos = db.execute("SELECT COUNT(*) FROM photos WHERE missing = 0").fetchone()[0]
    results = db.execute("SELECT status, COUNT(*) FROM engine_results GROUP BY status").fetchall()
    facts_mb = db.execute("SELECT COALESCE(SUM(LENGTH(facts)), 0) FROM engine_results").fetchone()[0] / 1e6
    print(f"catalog V{version}: {events} events, {photos} photos; engine results {dict(results)}, facts {facts_mb:.0f} MB")

    print("\nthe newest events")
    newest = db.execute(
        "SELECT e.id, e.name, e.first_day, COUNT(p.id) FROM events e LEFT JOIN photos p ON p.event_id = e.id"
        " AND p.missing = 0 GROUP BY e.id ORDER BY e.first_day DESC LIMIT 8"
    ).fetchall()
    for eid, name, day, n in newest:
        done = db.execute(
            "SELECT COUNT(*) FROM photos p JOIN engine_results r ON r.photo_id = p.id"
            " WHERE p.event_id = ? AND p.missing = 0 AND r.status = 'done'",
            (eid,),
        ).fetchone()[0]
        print(f"  {eid:>5} {day} {name[:40]:40} {n:>6} photos, {done:>6} analysed")

    print("\nopening an event on Cull (the queries of photos, bursts and assessments)")
    for eid, name, day, n in sorted(newest, key=lambda r: -r[3])[:3]:
        start = time.perf_counter()
        ids = [r[0] for r in db.execute(
            "SELECT * FROM photos WHERE event_id = ? AND missing = 0 ORDER BY captured_ms IS NULL, captured_ms, id",
            (eid,),
        ).fetchall()]
        for pid in ids:
            db.execute("SELECT verdict, stars, reasons, dxo, eye_x, eye_y, species FROM decisions WHERE photo_id = ?", (pid,)).fetchone()
        photos_ms = ms(start)

        start = time.perf_counter()
        db.execute(
            "SELECT b.id, b.position, p.id FROM bursts b JOIN photos p ON p.burst_id = b.id"
            " WHERE b.event_id = ? AND p.missing = 0 ORDER BY b.position, p.captured_ms IS NULL, p.captured_ms, p.id",
            (eid,),
        ).fetchall()
        bursts_ms = ms(start)

        start = time.perf_counter()
        size = 0
        for pid in ids:
            row = db.execute("SELECT status, facts, error FROM engine_results WHERE photo_id = ?", (pid,)).fetchone()
            if row and row[1]:
                size += len(row[1])
                json.loads(row[1])
        assess_ms = ms(start)
        print(
            f"  {name[:36]:36} {n:>5} photos: photos {photos_ms:6.0f} ms, bursts {bursts_ms:5.0f} ms,"
            f" assessments {assess_ms:6.0f} ms ({size / 1e6:.1f} MB of facts)"
        )

    print("\nHome (one card per event: counts, cover, analysed, steps)")
    start = time.perf_counter()
    for (eid,) in db.execute("SELECT id FROM events").fetchall():
        db.execute(
            "SELECT COUNT(*), COALESCE(SUM(d.verdict <> 'undecided'), 0), COALESCE(SUM(d.verdict = 'keep'), 0)"
            " FROM photos p JOIN decisions d ON d.photo_id = p.id WHERE p.event_id = ? AND p.missing = 0",
            (eid,),
        ).fetchone()
        db.execute(
            "SELECT p.id FROM photos p JOIN decisions d ON d.photo_id = p.id WHERE p.event_id = ? AND p.missing = 0"
            " ORDER BY (d.verdict = 'keep') DESC, d.stars DESC, p.captured_ms IS NULL, p.captured_ms, p.id LIMIT 1",
            (eid,),
        ).fetchone()
        db.execute(
            "SELECT COUNT(*) FROM photos p JOIN engine_results r ON r.photo_id = p.id"
            " WHERE p.event_id = ? AND p.missing = 0 AND r.status IN ('done', 'failed')",
            (eid,),
        ).fetchone()
        db.execute("SELECT step FROM event_steps WHERE event_id = ?", (eid,)).fetchall()
    print(f"  {events} cards: {ms(start):.0f} ms")


if __name__ == "__main__":
    main(sys.argv[1])
