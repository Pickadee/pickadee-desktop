"""Read whole files from a drive (read only) and print MB/s, to see how fast a card or a camera on
USB really is. Pick files nothing has read yet: Windows keeps what it read in RAM.

Usage: python tools/perf/read_speed.py <file> [<file> ...]
"""
import os
import sys
import time

CHUNK = 8 * 1024 * 1024
total_bytes, total_s = 0, 0.0
for path in sys.argv[1:]:
    start = time.perf_counter()
    n = 0
    with open(path, "rb", buffering=0) as f:
        while True:
            b = f.read(CHUNK)
            if not b:
                break
            n += len(b)
    s = time.perf_counter() - start
    total_bytes, total_s = total_bytes + n, total_s + s
    print(f"{os.path.basename(path)}: {n / 1e6:.1f} MB in {s:.2f} s = {n / 1e6 / s:.1f} MB/s")
if total_s:
    print(f"all: {total_bytes / 1e6:.1f} MB at {total_bytes / 1e6 / total_s:.1f} MB/s")
