"""Every file of a folder with its size and time, one per line, to compare before and after. Reads only.

    python tools/relink/list_library.py <folder> <out.txt>
"""
import concurrent.futures
import os
import sys


def listing(folder):
    out, below = [], []
    try:
        for f in os.scandir(folder):
            if f.is_dir():
                below.append(f.path)
            else:
                s = f.stat()
                out.append(f"{f.path}\t{s.st_size}\t{s.st_mtime_ns}")
    except OSError as e:
        out.append(f"{folder}\tcouldn't be listed: {e.errno}")
    return out, below


lines, todo = [], [sys.argv[1]]
with concurrent.futures.ThreadPoolExecutor(8) as pool:
    while todo:
        done = list(pool.map(listing, todo))
        todo = [b for _, below in done for b in below]
        lines += [line for out, _ in done for line in out]
with open(sys.argv[2], "w", encoding="utf-8") as out:
    out.write("\n".join(sorted(lines)))
print(len(lines), "files listed")
