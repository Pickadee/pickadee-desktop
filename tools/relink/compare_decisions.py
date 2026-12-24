"""Every photo of a catalog against the relinked copy of it: where each decision, analysis and export record
went. Reads only; prints counts and ids, no name and no path.

    python tools/relink/compare_decisions.py <catalog.sqlite> <copy.sqlite> <library listing of list_library.py>
"""
import collections
import ntpath
import pathlib
import re
import sqlite3
import sys

DATED = re.compile(r"^\d{4}-\d\d-\d\d_\d{6}_")
was, now = (sqlite3.connect(f"{pathlib.Path(a).resolve().as_uri()}?mode=ro", uri=True) for a in sys.argv[1:3])


def photos(db):
    out = {}
    for i, e, p, s, ms, gone, *d in db.execute(
            "SELECT p.id, p.event_id, p.path, p.size, p.captured_ms, p.missing, d.verdict, d.stars, d.reasons, d.eye_x,"
            " d.eye_y, d.species FROM photos p LEFT JOIN decisions d ON d.photo_id = p.id"):
        out[i] = ((DATED.sub("", ntpath.basename(p)).lower(), s, ms), e, p, gone, tuple(d))
    return out


old, new = photos(was), photos(now)
blank = collections.Counter(p[4] for p in old.values()).most_common(1)[0][0]
by_shot, old_shot = collections.defaultdict(list), collections.defaultdict(list)
for i, p in new.items():
    by_shot[p[0]].append(i)
for i, p in old.items():
    old_shot[p[0]].append(i)

n, bad = collections.Counter(), []
for i, (shot, event, path, gone, said) in old.items():
    n["photos before"] += 1
    at = [i] if i in new else by_shot[shot]
    if i in new and new[i][0] != shot:
        n["ROW HOLDS ANOTHER PHOTO NOW"] += 1
        bad.append(i)
    if not at:
        n["ROW GONE, NO OTHER"] += 1
        bad.append(i)
        continue
    if i not in new:
        n["rows joined into their double"] += 1
    if said == blank:
        n["had nothing decided"] += 1
        continue
    if any(new[k][4] == said for k in at):
        n["decision as it was"] += 1
    elif any(old[k][4] == new[a][4] and k != i for a in at for k in old_shot[shot]):
        n["decision of its double stands"] += 1
        bad.append(i)
    else:
        n["DECISION CHANGED"] += 1
        bad.append(i)
for table, where in (("engine_results", "WHERE status = 'done'"), ("photo_exports", "")):
    done = [{r[0] for r in db.execute(f"SELECT photo_id FROM {table} {where}")} for db in (was, now)]
    lost = [i for i in done[0] if not any(k in done[1] for k in ([i] if i in new else by_shot[old[i][0]]))]
    n[f"{table}: kept"] = len(done[0]) - len(lost)
    n[f"{table}: LOST"] = len(lost)
paths = {line.split("\t")[0].lower() for line in open(sys.argv[3], encoding="utf-8")}
n["photos now"] = len(new)
n["missing now"] = sum(bool(p[3]) for p in new.values())
n["shown, but NO FILE THERE"] = sum(not p[3] and p[2].lower() not in paths for p in new.values())
n["photo files twice in the catalog"] = len(new) - len({p[2].lower() for p in new.values()})
for k, v in n.items():
    print(f"{v:>8,}  {k}")
print("to look at:", bad[:20], "of", len(bad))
