"""Fills data/dev/ui-photos/ with real photos for the mock UI (`?photos=<n>`), so screenshots show birds
instead of the drawn placeholder.

    python tools/ui-sweep/real_photos.py <folders with raws or JPEGs...> [--max 60]

A raw gives its largest embedded JPEG. Each picture is turned upright, cut to 1600 px on its long side and
saved without any metadata, so no location or camera serial leaves the original. The output folder is
git-ignored: these are the maintainer's photos, never committed.
"""
import argparse, io, os, sys
from PIL import Image, ImageOps

RAWS = {".arw", ".nef", ".cr2", ".cr3", ".dng", ".orf", ".raf", ".rw2"}
JPEGS = {".jpg", ".jpeg"}
OUT = os.path.join(os.path.dirname(__file__), "..", "..", "data", "dev", "ui-photos")


def largest_embedded(data: bytes):
    """The largest JPEG inside a raw that Pillow can open, found by its start marker."""
    best, at = None, 0
    while True:
        at = data.find(b"\xff\xd8\xff", at)
        if at < 0:
            return best
        try:
            im = Image.open(io.BytesIO(data[at:]))
            im.load()
            if best is None or im.width * im.height > best.width * best.height:
                best = im
        except Exception:
            pass
        at += 3


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("folders", nargs="+")
    ap.add_argument("--max", type=int, default=60)
    a = ap.parse_args()
    files = []
    for root, _, names in (w for f in a.folders for w in os.walk(f)):
        for n in sorted(names):
            ext = os.path.splitext(n)[1].lower()
            if ext in RAWS or ext in JPEGS:
                files.append(os.path.join(root, n))
    os.makedirs(OUT, exist_ok=True)
    for old in os.listdir(OUT):
        if old.endswith(".jpg"):
            os.remove(os.path.join(OUT, old))  # our own previous output, regenerated below
    n = 0
    for f in files:
        if n >= a.max:
            break
        try:
            if os.path.splitext(f)[1].lower() in RAWS:
                with open(f, "rb") as fh:
                    im = largest_embedded(fh.read())
                if im is None or im.width < 800:
                    continue
            else:
                im = Image.open(f)
            im = ImageOps.exif_transpose(im).convert("RGB")
            im.thumbnail((1600, 1600))
            im.save(os.path.join(OUT, f"{n}.jpg"), quality=85)  # no exif= argument: no metadata kept
            n += 1
        except Exception as e:
            print(f"skipped {os.path.basename(f)}: {e}", file=sys.stderr)
    print(f"{n} photos in {os.path.abspath(OUT)}; open the mock with ?photos={n}")


if __name__ == "__main__":
    main()
