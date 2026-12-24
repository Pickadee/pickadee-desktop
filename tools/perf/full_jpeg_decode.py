"""What an eye inset costs today: reading and decoding a raw's full-size embedded JPEG.

    python tools/perf/full_jpeg_decode.py <camera folder> [--count N]

Pillow (libjpeg-turbo) stands in for the app's decoder, so the times are a lower bound.
Opens files for reading only.
"""

import io
import os
import sys
import time

from PIL import Image

from pack_size import HEAD, ifds, width


def full_jpeg(path):
    size = os.path.getsize(path)
    with open(path, "rb", buffering=0) as f:
        head = f.read(HEAD)
        best = None
        for ifd in ifds(head):
            if 0x0201 in ifd and 0x0202 in ifd:
                off, ln = ifd[0x0201][0], ifd[0x0202][0]
                if ln and off + ln <= size and (best is None or ln > best[1]):
                    best = (off, ln)
        f.seek(best[0])
        return f.read(best[1])


def main(folder, count):
    files = sorted(os.path.join(folder, f) for f in os.listdir(folder) if f.lower().endswith(".arw"))
    pick = files[5::max(1, len(files) // count)][:count]
    for p in pick:
        t = time.perf_counter()
        data = full_jpeg(p)
        read_ms = (time.perf_counter() - t) * 1000
        t = time.perf_counter()
        img = Image.open(io.BytesIO(data))
        img.load()
        dec_ms = (time.perf_counter() - t) * 1000
        t = time.perf_counter()
        img.draft("RGB", (img.width // 8, img.height // 8))
        print(f"{os.path.basename(p)} {img.width}x{img.height} {len(data) / 1e6:.1f} MB:"
              f" read {read_ms:.0f} ms, decode {dec_ms:.0f} ms")


if __name__ == "__main__":
    a = sys.argv[1:]
    count = int(a[a.index("--count") + 1]) if "--count" in a else 8
    main(a[0], count)
