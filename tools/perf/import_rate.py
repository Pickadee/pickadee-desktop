"""How fast an import really lands in the library, from the files it made (reads metadata only).

Each copied file is created as `<name>.part` when its copy starts and keeps that creation time when
it is moved into place, so the gap between two files' creation times is one file's whole cycle:
card read, library write, fsync, read-back and the catalog work.

    python tools/perf/import_rate.py <event folder> [--last 40]
"""
import os
import sys

MB = 1e6


def main():
    folder = sys.argv[1]
    last = int(sys.argv[sys.argv.index("--last") + 1]) if "--last" in sys.argv else 40
    files = []
    for name in os.listdir(folder):
        p = os.path.join(folder, name)
        if os.path.isfile(p) and not name.endswith(".part"):
            st = os.stat(p)
            files.append((st.st_birthtime if hasattr(st, "st_birthtime") else st.st_ctime, st.st_size, name))
    files.sort()
    files = files[-last:]
    if len(files) < 2:
        print("not enough files")
        return
    print(f"{'file':40} {'MB':>7} {'s':>6} {'MB/s':>7}")
    total_mb, total_s = 0.0, 0.0
    for (t0, size, name), (t1, _, _) in zip(files, files[1:]):
        s = t1 - t0
        total_mb += size / MB
        total_s += s
        print(f"{name:40} {size / MB:7.1f} {s:6.2f} {size / MB / s if s else 0:7.1f}")
    print(f"{len(files) - 1} files: {total_mb:.0f} MB in {total_s:.1f} s = {total_mb / total_s:.1f} MB/s (JPEG companions count as files)")


main()
