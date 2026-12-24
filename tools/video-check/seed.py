"""Seeds a developer catalog with one event pointing at a real event folder on the NAS (read only),
so Rescan folders lists its clips there. Run once the dev app has made its catalog and is closed.

Usage: python tools/video-check/seed.py <data folder> <event folder> [name]
"""
import datetime
import sqlite3
import sys
from pathlib import Path

data, folder = Path(sys.argv[1]), sys.argv[2]
name = sys.argv[3] if len(sys.argv) > 3 else Path(folder).name.split("_", 1)[-1]
db = sqlite3.connect(data / "catalog.sqlite")
now = datetime.datetime.now(datetime.timezone.utc).isoformat()
db.execute(
    "INSERT OR IGNORE INTO events (name, folder, first_day, last_day, created_at, origin) VALUES (?, ?, ?, ?, ?, 'found')",
    (name, folder, "2026-11-24", "2026-11-28", now),
)
db.commit()
print(db.execute("SELECT id, name, folder FROM events").fetchall())
