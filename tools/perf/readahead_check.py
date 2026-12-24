"""Does Windows' read-ahead hide card time from a copier's stopwatch? (read only)

Reads whole files from a drive in 8 MB chunks, as the import's copier does, and times only the
reads. Mode `plain` reads back to back; mode `pause` sleeps after each chunk, standing in for the
library write the copier does between two card reads. If read-ahead fills the cache during the
pause, the timed reads in `pause` look much faster than the drive really is.

Each file is read once only (Windows keeps what it read in RAM): give fresh files, the mode
alternates between them.

    python tools/perf/readahead_check.py --pause 0.25 <file> <file> [<file> ...]
"""
import os
import sys
import time

CHUNK = 8 * 1024 * 1024
MB = 1e6


def read(path, pause):
    timed, wall0, n, first = 0.0, time.perf_counter(), 0, None
    with open(path, "rb", buffering=0) as f:
        while True:
            t = time.perf_counter()
            b = f.read(CHUNK)
            d = time.perf_counter() - t
            timed += d
            if not b:
                break
            if first is None:
                first = (len(b), d)
            n += len(b)
            if pause:
                time.sleep(pause)
    return n, timed, time.perf_counter() - wall0, first


def main():
    args = sys.argv[1:]
    pause = 0.25
    if "--pause" in args:
        i = args.index("--pause")
        pause = float(args[i + 1])
        del args[i : i + 2]
    for k, path in enumerate(args):
        p = pause if k % 2 else 0.0
        n, timed, wall, (fn, fd) = read(path, p)
        mode = f"pause {p:.2f}s" if p else "plain"
        print(
            f"{os.path.basename(path):24} {mode:12} {n / MB:6.1f} MB  reads timed {timed:5.2f} s = "
            f"{n / MB / timed:6.1f} MB/s   first chunk {fn / MB / fd:6.1f} MB/s   wall {wall:5.2f} s"
        )


main()
