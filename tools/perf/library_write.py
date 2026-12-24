"""How fast a folder takes writes: writes one file of fresh bytes in 8 MB chunks, fsyncs it, times
both, then removes the file it made (and only that file).

    python tools/perf/library_write.py <folder> [--mb 300]
"""
import os
import sys
import time

CHUNK = 8 * 1024 * 1024
MB = 1e6


def main():
    folder = sys.argv[1]
    size = int(sys.argv[sys.argv.index("--mb") + 1]) if "--mb" in sys.argv else 300
    path = os.path.join(folder, f"pickadee-write-bench-{os.getpid()}.tmp")
    data = os.urandom(CHUNK)
    n, chunks = 0, max(1, size * 1_000_000 // CHUNK)
    t0 = time.perf_counter()
    with open(path, "xb", buffering=0) as f:
        write = 0.0
        for _ in range(chunks):
            t = time.perf_counter()
            f.write(data)
            write += time.perf_counter() - t
            n += CHUNK
        t = time.perf_counter()
        os.fsync(f.fileno())
        sync = time.perf_counter() - t
    wall = time.perf_counter() - t0
    os.remove(path)
    print(f"{n / MB:.0f} MB: writes {write:.2f} s, fsync {sync:.2f} s, all {wall:.2f} s = {n / MB / wall:.1f} MB/s")


main()
