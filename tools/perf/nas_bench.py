"""What the NAS link gives Pickadee: pack reads, whole raws, parallel reads, stats.

    python tools/perf/nas_bench.py <event camera folder> [--out data/dev/perf/nas_bench.json]

Opens files for reading only. Picks files spread across the event, and a different set for each
test, so each test reads files this computer has not just read (the NAS's own cache may still hold them).
"""

import json
import os
import statistics
import struct
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, os.path.dirname(__file__))
from pack_size import HEAD, ifds, width  # noqa: E402

PIECE = 4 * 1024 * 1024


def now():
    return time.perf_counter()


def jpegs_of(f, size):
    head = f.read(HEAD)
    out = []
    for ifd in ifds(head):
        if 0x0201 in ifd and 0x0202 in ifd:
            off, ln = ifd[0x0201][0], ifd[0x0202][0]
            if ln and off + ln <= size:
                out.append((off, ln))
    return out


def pack_read(path, full_jpeg=False):
    """What the pack builder reads: the head, the 1600 px preview, and maybe the full-size JPEG."""
    t = now()
    size = os.path.getsize(path)
    got = HEAD
    with open(path, "rb", buffering=0) as f:
        found = []
        for off, ln in jpegs_of(f, size):
            f.seek(off)
            first = f.read(min(ln, 65536))
            got += len(first)
            wh = width(first)
            if wh:
                found.append((wh[0], off, ln))
        found.sort()
        preview = next((j for j in found if j[0] >= 1600), None)
        if preview:
            f.seek(preview[1])
            got += len(f.read(preview[2]))
        full = found[-1] if found else None
        if full_jpeg and full and full is not preview:
            f.seek(full[1])
            got += len(f.read(full[2]))
    return {"ms": (now() - t) * 1000, "bytes": got,
            "preview": preview and (preview[0], preview[2]), "full": full and (full[0], full[2])}


def whole_read(path, pieces=True):
    t = now()
    n = 0
    with open(path, "rb", buffering=0) as f:
        if pieces:
            buf = bytearray(PIECE)
            view = memoryview(buf)
            while True:
                k = f.readinto(view)
                if not k:
                    break
                n += k
        else:
            n = len(f.read())
    s = now() - t
    return {"s": s, "mb": n / 1e6, "mbps": n / 1e6 / s}


def pct(xs, p):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(p / 100 * (len(xs) - 1))))]


def summary(xs):
    return {"median": statistics.median(xs), "p95": pct(xs, 95), "max": max(xs), "n": len(xs)}


def main(folder, out):
    files = sorted(os.path.join(folder, f) for f in os.listdir(folder) if f.lower().endswith(".arw"))
    sizes = {p: os.path.getsize(p) for p in files}
    print(f"{len(files)} raws, {sum(sizes.values()) / 1e9:.1f} GB")
    # Files spread over the event, handed out so no test reuses another's.
    stride = max(1, len(files) // 400)
    pool = files[::stride]
    taken = 0

    def take(n):
        nonlocal taken
        got = pool[taken:taken + n]
        taken += n
        return got

    res = {"folder": folder, "raws": len(files)}

    # 1. stat: what checking a window copy against its original costs.
    st = []
    for p in take(40):
        t = now()
        os.stat(p)
        st.append((now() - t) * 1000)
    res["stat_ms"] = summary(st)
    print("stat", res["stat_ms"])

    # 2. pack reads, one at a time: head + preview.
    one = [pack_read(p) for p in take(40)]
    res["pack_serial_ms"] = summary([r["ms"] for r in one])
    res["pack_serial_kb"] = summary([r["bytes"] / 1e3 for r in one])
    res["preview_kb"] = summary([r["preview"][1] / 1e3 for r in one if r["preview"]])
    res["preview_px"] = sorted({r["preview"][0] for r in one if r["preview"]})
    res["full_kb"] = summary([r["full"][1] / 1e3 for r in one if r["full"]])
    res["full_px"] = sorted({r["full"][0] for r in one if r["full"]})
    print("pack serial", res["pack_serial_ms"], "preview KB", res["preview_kb"], res["preview_px"],
          "full KB", res["full_kb"], res["full_px"])

    # 3. pack reads with the full-size JPEG too (an eye inset due), one at a time.
    eye = [pack_read(p, True) for p in take(20)]
    res["pack_eye_serial_ms"] = summary([r["ms"] for r in eye])
    res["pack_eye_serial_mb"] = summary([r["bytes"] / 1e6 for r in eye])
    print("pack + full jpeg serial", res["pack_eye_serial_ms"], res["pack_eye_serial_mb"])

    # 4. pack reads on 2, 4 and 8 threads: photos per second.
    for threads in (2, 4, 8):
        batch = take(80)
        t = now()
        with ThreadPoolExecutor(threads) as ex:
            rs = list(ex.map(pack_read, batch))
        s = now() - t
        res[f"pack_{threads}t"] = {"photos_per_s": len(batch) / s, "ms": summary([r["ms"] for r in rs])}
        print(f"pack {threads} threads", res[f"pack_{threads}t"])

    # 5. whole raws, one at a time, in 4 MB pieces and in one read.
    w = [whole_read(p) for p in take(8)]
    res["raw_pieces"] = {"s": summary([r["s"] for r in w]), "mbps": summary([r["mbps"] for r in w]),
                         "mb": summary([r["mb"] for r in w])}
    print("raw 4 MB pieces", res["raw_pieces"])
    w1 = [whole_read(p, False) for p in take(8)]
    res["raw_one_read"] = {"s": summary([r["s"] for r in w1]), "mbps": summary([r["mbps"] for r in w1])}
    print("raw one read", res["raw_one_read"])

    # 6. the same raws again: does anything (NAS SSD, Windows) cache them?
    again = [whole_read(p) for p in [x for x in pool[taken - 16:taken - 8]]]
    res["raw_again"] = {"s": summary([r["s"] for r in again]), "mbps": summary([r["mbps"] for r in again])}
    print("raw again", res["raw_again"])

    # 7. whole raws on 2 and 4 threads: the link's total.
    for threads in (2, 4):
        batch = take(8)
        t = now()
        with ThreadPoolExecutor(threads) as ex:
            rs = list(ex.map(whole_read, batch))
        s = now() - t
        res[f"raw_{threads}t"] = {"total_mbps": sum(r["mb"] for r in rs) / s,
                                  "s_each": summary([r["s"] for r in rs])}
        print(f"raw {threads} threads", res[f"raw_{threads}t"])

    # 8. a pack read while a whole raw is being read: what the builder does to the viewer.
    big = take(1)[0]
    small = take(10)
    done = threading.Event()
    lat = []

    def background():
        whole_read(big)
        done.set()

    th = threading.Thread(target=background)
    th.start()
    for p in small:
        if done.is_set():
            break
        lat.append(pack_read(p)["ms"])
    th.join()
    res["pack_during_raw_ms"] = summary(lat) if lat else None
    print("pack read during a raw read", res["pack_during_raw_ms"])

    if out:
        os.makedirs(os.path.dirname(out), exist_ok=True)
        with open(out, "w", encoding="utf-8") as f:
            json.dump(res, f, indent=1)
        print("written", out)


if __name__ == "__main__":
    a = sys.argv[1:]
    out = a[a.index("--out") + 1] if "--out" in a else None
    main(a[0], out)
