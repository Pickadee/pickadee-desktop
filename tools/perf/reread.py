"""Is a raw read again from RAM? Reads the same raws twice, in a new process each run.

    python tools/perf/reread.py <camera folder> <start> <count> [--stride N]

Takes the ARW files sorted by name, every Nth (default: as nas_bench.py picks them), from `start`.
Opens files for reading only.
"""

import os
import sys
import time

PIECE = 4 * 1024 * 1024


def read(path):
    t = time.perf_counter()
    n = 0
    buf = bytearray(PIECE)
    with open(path, "rb", buffering=0) as f:
        while k := f.readinto(buf):
            n += k
    return time.perf_counter() - t, n


def main(folder, start, count, stride):
    files = sorted(os.path.join(folder, f) for f in os.listdir(folder) if f.lower().endswith(".arw"))
    stride = stride or max(1, len(files) // 400)
    pick = files[::stride][start:start + count]
    for rnd in (1, 2):
        times = [read(p) for p in pick]
        mb = sum(n for _, n in times) / 1e6
        s = sum(t for t, _ in times)
        print(f"pass {rnd}: {len(pick)} raws, {mb:.0f} MB in {s:.2f} s ({mb / s:.0f} MB/s),"
              f" each {sorted(t for t, _ in times)[len(times) // 2] * 1000:.0f} ms at the median")


if __name__ == "__main__":
    a = sys.argv[1:]
    stride = int(a[a.index("--stride") + 1]) if "--stride" in a else 0
    main(a[0], int(a[1]), int(a[2]), stride)
