"""Downloads raw samples from https://raw.pixls.us into data/dev/rawpixls/files, for the read report.

    python tools/rawpixls/fetch.py                # what the site holds, by format; downloads nothing
    python tools/rawpixls/fetch.py --get format   # the smallest file of each format
    python tools/rawpixls/fetch.py --get camera   # one full-size file per camera
    python tools/rawpixls/fetch.py --get all      # every file
    python tools/rawpixls/fetch.py --get all --match "OM-1|X-T5"   # every file of those cameras

Only the public-domain (CC0) files the site received since --since are taken. A run goes on where the
last one stopped, smallest files first, and each file is checked against the site's sha256. Then

    cargo run --release -p pickadee-raw --example read_report -- data/dev/rawpixls/files

says what Pickadee reads of them.
"""

import argparse
import hashlib
import json
import re
import sys
import time
import urllib.parse
import urllib.request
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SITE = "https://raw.pixls.us/"
LIST = SITE + "json/getrepository.php?set=all"
OUT = Path(__file__).resolve().parents[2] / "data" / "dev" / "rawpixls"
AGENT = {"User-Agent": "raw-sample-fetch"}
# Modes that hold less than the sensor's own picture: a camera's sample is taken from the others.
REDUCED = re.compile(r"sraw|mraw|small|medium|crop|binned|pixel.?shift|hi-?res|multi", re.I)


def row(r):
    """One line of the site's list as a dict, or None when it is not a CC0 file on the site."""
    make, model, mode, _, _, licence, date, file, _ = r
    href = re.search(r"href='([^']+)'", file)
    sha = re.search(r"\b([0-9a-f]{64})\b", file)
    size = re.search(r"\(([\d.]+)MB\)", file)
    if "publicdomain/zero" not in licence or not (href and sha and size) or not href[1].startswith(SITE):
        return None
    name = href[1].rsplit("/", 1)[1]
    return {
        "make": make, "model": model, "mode": mode, "date": date, "url": href[1], "name": name,
        "ext": name.rsplit(".", 1)[-1].upper(), "sha256": sha[1], "mb": float(size[1]),
    }  # fmt: skip


def plain(text):
    """The list is downloaded data: only plain names become folders and files."""
    return re.sub(r"[^A-Za-z0-9 ._()+-]", "_", text).strip(" .") or "_"


def chosen(rows, get):
    if get == "all":
        return rows
    best = {}
    for r in sorted(rows, key=lambda r: r["mb"]):
        if get == "format":
            best.setdefault(r["ext"], r)
        else:
            # A full-size file when the camera has one, else its smallest.
            key = (r["make"], r["model"])
            if key not in best or (REDUCED.search(best[key]["mode"]) and not REDUCED.search(r["mode"])):
                best[key] = r
    return list(best.values())


def download(r, path):
    """Resumes a partial download, and keeps the file only when its sha256 is the site's."""
    part = path.with_name(path.name + ".part")
    url = urllib.parse.quote(r["url"], safe=":/")
    for attempt in range(8):
        have = part.stat().st_size if part.exists() else 0
        try:
            req = urllib.request.Request(url, headers={**AGENT, "Range": f"bytes={have}-"})
            with urllib.request.urlopen(req, timeout=60) as res, open(part, "ab" if res.status == 206 else "wb") as f:
                while chunk := res.read(1 << 16):
                    f.write(chunk)
        except OSError as e:
            if getattr(e, "code", None) != 416:  # 416: the part already holds the whole file
                print(f"  {e}; trying again", flush=True)
                time.sleep(5 * (attempt + 1))
                continue
        digest = hashlib.sha256(part.read_bytes()).hexdigest()
        if digest == r["sha256"]:
            part.replace(path)
            return True
        part.unlink()  # only the download made here
        print("  wrong sha256, downloading again", flush=True)
    return False


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--get", choices=["format", "camera", "all"])
    p.add_argument("--since", default="2016-12-26", help="first day the site received the file (default: ten years)")
    p.add_argument("--max-mb", type=float, default=200, help="skip larger files")
    p.add_argument("--match", default="", help="only the files whose name matches this regular expression")
    p.add_argument("--refresh", action="store_true", help="download the site's list again")
    p.add_argument("--jobs", type=int, default=6, help="downloads at a time: the site gives each about 13 KB/s")
    a = p.parse_args()

    listing = OUT / "repository.json"
    if a.refresh or not listing.exists():
        OUT.mkdir(parents=True, exist_ok=True)
        with urllib.request.urlopen(urllib.request.Request(LIST, headers=AGENT), timeout=900) as res:
            listing.write_bytes(res.read())
    every = json.loads(listing.read_text(encoding="utf-8"))["data"]
    rows = [r for r in map(row, every) if r and r["date"] >= a.since and r["mb"] <= a.max_mb]
    rows = [r for r in rows if re.search(a.match, r["name"], re.I)]

    if not a.get:
        if a.match:
            for r in sorted(rows, key=lambda r: r["name"]):
                print(f"{r['mb']:7.1f} MB  {r['name']}")
        print(f"{len(every)} files on the site; {len(rows)} are CC0, since {a.since} and under {a.max_mb:.0f} MB")
        for get in ("format", "camera", "all"):
            pick = chosen(rows, get)
            print(f"--get {get}: {len(pick)} files, {sum(r['mb'] for r in pick) / 1024:.1f} GB")
        cameras = Counter()
        for make, model, ext in {(r["make"], r["model"], r["ext"]) for r in rows}:
            cameras[ext] += 1
        files = Counter(r["ext"] for r in rows)
        print("format: cameras, files")
        for ext, n in cameras.most_common():
            print(f"  {ext}: {n}, {files[ext]}")
        return 0

    pick = sorted(chosen(rows, a.get), key=lambda r: r["mb"])

    def one(job):
        i, r = job
        # The site has several files of one name: the start of the sha256 tells them apart.
        stem, _, ext = plain(r["name"]).rpartition(".")
        path = OUT / "files" / plain(r["make"]) / plain(r["model"]) / f"{stem} {r['sha256'][:8]}.{ext}"
        if path.exists():
            return True
        path.parent.mkdir(parents=True, exist_ok=True)
        print(f"[{i}/{len(pick)}] {r['name']} ({r['mb']:.1f} MB)", flush=True)
        return download(r, path)

    with ThreadPoolExecutor(a.jobs) as pool:
        failed = sum(not ok for ok in pool.map(one, enumerate(pick, 1)))
    print(f"{len(pick) - failed} of {len(pick)} files are in {OUT / 'files'}")
    return 1 if failed else 0


if __name__ == "__main__":
    # Self-check of the list's layout, on a line as the site sends it.
    _r = row(["Canon", "EOS 7D", "RAW (3:2)", 17.92, "", "<a href='https://creativecommons.org/publicdomain/zero/1.0/'>co</a>", "2016-12-29", "<a href='https://raw.pixls.us/getfile.php/131/nice/Canon - EOS 7D - RAW (3:2).CR2'>x</a><span>" + "ab" * 32 + "</span>&nbsp;(23.99MB)", ""])  # fmt: skip
    assert _r and _r["ext"] == "CR2" and _r["mb"] == 23.99 and _r["sha256"] == "ab" * 32, _r
    assert plain("../a:b") == "_a_b" and row(["", "", "", 0, "", "by-nc-sa", "", "", ""]) is None
    sys.exit(main())
