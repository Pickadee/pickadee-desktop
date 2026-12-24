"""How long does Windows keep a raw read from the NAS in RAM? Reads the same raws after growing pauses.

    python tools/perf/reread_delay.py <camera folder> <start> [--stride N]

Opens files for reading only.
"""

import os
import sys
import time

from reread import read


def main(folder, start, stride):
    files = sorted(os.path.join(folder, f) for f in os.listdir(folder) if f.lower().endswith(".arw"))
    pick = files[::stride][start:start + 4]
    first = [read(p)[0] for p in pick]
    print(f"first read: {[round(t * 1000) for t in first]} ms")
    waited = 0
    for pause in (5, 25, 60, 120):
        time.sleep(pause)
        waited += pause
        again = [read(p)[0] for p in pick]
        print(f"after {waited:>3} s: {[round(t * 1000) for t in again]} ms")
        if min(again) > 0.2:
            break


if __name__ == "__main__":
    a = sys.argv[1:]
    stride = int(a[a.index("--stride") + 1]) if "--stride" in a else 89
    main(a[0], int(a[1]), stride)
