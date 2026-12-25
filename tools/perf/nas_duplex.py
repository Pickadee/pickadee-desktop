"""Can the NAS take a write and give a read at the same time?

    python tools/perf/nas_duplex.py <writable folder on the library's drive> [--gb 2] [--raws <folder>] [--out data/dev/perf/nas_duplex.json]

Makes a folder `pickadee-duplex-bench` in the given folder, and in it:
  1. writes file A alone (fsync'd)                         -> what an import's copy gets
  2. reads A back alone, past this computer's cache              -> what the read-back gets
  3. writes file B while reading A back, at the same time  -> what the import gets when it checks one
                                                              photo while the next one copies
With --raws, also 4: writes file C while reading raws in that folder (read only), files the NAS has
probably not read lately, so its disks have to work for both.

Removes only the files it made, and its folder when that is empty. Never touches anything else.
"""

import argparse
import ctypes
import json
import os
import sys
import threading
import time
from ctypes import wintypes

CHUNK = 8 * 1024 * 1024
MB = 1e6

kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
kernel32.CreateFileW.restype = wintypes.HANDLE
kernel32.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, wintypes.LPVOID,
                                 wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
kernel32.ReadFile.argtypes = [wintypes.HANDLE, wintypes.LPVOID, wintypes.DWORD,
                              ctypes.POINTER(wintypes.DWORD), wintypes.LPVOID]
kernel32.VirtualAlloc.restype = wintypes.LPVOID
kernel32.VirtualAlloc.argtypes = [wintypes.LPVOID, ctypes.c_size_t, wintypes.DWORD, wintypes.DWORD]
kernel32.CloseHandle.argtypes = [wintypes.HANDLE]

GENERIC_READ = 0x80000000
FILE_SHARE_READ_WRITE = 0x1 | 0x2
OPEN_EXISTING = 3
FILE_FLAG_NO_BUFFERING = 0x20000000
FILE_FLAG_SEQUENTIAL_SCAN = 0x08000000
INVALID = wintypes.HANDLE(-1).value


def now():
    return time.perf_counter()


def write_file(path, size, out):
    """Write `size` bytes of varied data, fsync, close. Puts MB/s in out."""
    chunks = [os.urandom(CHUNK) for _ in range(4)]
    t = now()
    n = 0
    with open(path, "wb", buffering=0) as f:
        i = 0
        while n < size:
            f.write(chunks[i % 4])
            n += CHUNK
            i += 1
        os.fsync(f.fileno())
    s = now() - t
    out.update({"mb": n / MB, "s": s, "mbps": n / MB / s})


def read_uncached(path, out, buf):
    """Read a whole file with FILE_FLAG_NO_BUFFERING, as Pickadee's read-back does. Puts MB/s in out."""
    t = now()
    h = kernel32.CreateFileW(path, GENERIC_READ, FILE_SHARE_READ_WRITE, None, OPEN_EXISTING,
                             FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN, None)
    if h == INVALID:
        raise OSError(ctypes.get_last_error(), f"cannot open {path} unbuffered")
    n = 0
    got = wintypes.DWORD(0)
    try:
        while True:
            if not kernel32.ReadFile(h, buf, CHUNK, ctypes.byref(got), None):
                raise OSError(ctypes.get_last_error(), f"read failed in {path}")
            if got.value == 0:
                break
            n += got.value
            if got.value < CHUNK:
                break
    finally:
        kernel32.CloseHandle(h)
    s = now() - t
    out.update({"mb": n / MB, "s": s, "mbps": n / MB / s})


def read_many(paths, out, buf, stop_after_s):
    """Read whole files one after another until stop_after_s. Puts MB/s in out."""
    t = now()
    n = 0
    files = 0
    for p in paths:
        one = {}
        read_uncached(p, one, buf)
        n += one["mb"] * MB
        files += 1
        if now() - t > stop_after_s:
            break
    s = now() - t
    out.update({"mb": n / MB, "s": s, "mbps": n / MB / s, "files": files})


def together(write_path, size, read_target, buf):
    """Write and read at once, on two threads. Returns each side's speed and the overlap."""
    w, r = {}, {}
    start = now()
    tw = threading.Thread(target=write_file, args=(write_path, size, w))
    tr = threading.Thread(target=read_target, args=(r, buf))
    tw.start()
    tr.start()
    tw.join()
    tr.join()
    wall = now() - start
    return {"write": w, "read": r, "wall_s": wall,
            "both_mbps": (w["mb"] + r["mb"]) / wall,
            # How much of the shorter side ran while the other did: 1.0 = fully side by side.
            "overlap": min(w["s"], r["s"]) / wall}


def aligned_buffer():
    MEM_COMMIT_RESERVE = 0x1000 | 0x2000
    PAGE_READWRITE = 0x04
    p = kernel32.VirtualAlloc(None, CHUNK, MEM_COMMIT_RESERVE, PAGE_READWRITE)
    if not p:
        raise MemoryError("VirtualAlloc failed")
    return p


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("folder")
    ap.add_argument("--gb", type=float, default=2.0)
    ap.add_argument("--raws", help="a folder of photos already on the NAS, read only")
    ap.add_argument("--out")
    a = ap.parse_args()

    size = int(a.gb * 1024) // 8 * CHUNK
    bench = os.path.join(a.folder, "pickadee-duplex-bench")
    os.makedirs(bench, exist_ok=True)
    made = [os.path.join(bench, n) for n in ("A.bin", "B.bin", "C.bin")]
    for p in made:
        if os.path.exists(p):
            sys.exit(f"{p} already exists: remove it or pick another folder")
    buf = aligned_buffer()
    res = {"folder": a.folder, "gb": size / 2**30}
    try:
        res["write_alone"] = {}
        write_file(made[0], size, res["write_alone"])
        print(f"1. write alone:        {res['write_alone']['mbps']:6.1f} MB/s")

        res["read_alone"] = {}
        read_uncached(made[0], res["read_alone"], buf)
        print(f"2. read back alone:    {res['read_alone']['mbps']:6.1f} MB/s")

        res["write_and_read_back"] = together(made[1], size, lambda out, b: read_uncached(made[0], out, b), buf)
        t = res["write_and_read_back"]
        print(f"3. together:  write {t['write']['mbps']:6.1f} MB/s, read back {t['read']['mbps']:6.1f} MB/s, "
              f"both {t['both_mbps']:6.1f} MB/s, overlap {t['overlap']:.0%}")

        if a.raws:
            raws = sorted(os.path.join(a.raws, f) for f in os.listdir(a.raws)
                          if f.lower().endswith((".arw", ".jpg", ".hif", ".mp4")))
            budget = res["write_alone"]["s"]
            res["write_and_read_old"] = together(made[2], size, lambda out, b: read_many(raws, out, b, budget), buf)
            t = res["write_and_read_old"]
            print(f"4. with old photos: write {t['write']['mbps']:6.1f} MB/s, read {t['read']['mbps']:6.1f} MB/s "
                  f"({t['read']['files']} files), both {t['both_mbps']:6.1f} MB/s, overlap {t['overlap']:.0%}")

        alone = res["write_alone"]["s"] + res["read_alone"]["s"]
        side = res["write_and_read_back"]["wall_s"]
        res["one_after_other_vs_together"] = alone / side
        print(f"one after the other {alone:.1f} s, together {side:.1f} s: {alone / side:.2f}x faster together")
    finally:
        for p in made:
            if os.path.exists(p):
                os.remove(p)
        try:
            os.rmdir(bench)
        except OSError:
            pass
    if a.out:
        os.makedirs(os.path.dirname(a.out), exist_ok=True)
        with open(a.out, "w") as f:
            json.dump(res, f, indent=1)


if __name__ == "__main__":
    main()
