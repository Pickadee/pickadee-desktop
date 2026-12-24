"""Makes the scenarios' camera card: small drawn "photos" written as real DNG raws, with a
capture time and no location, serial or owner. Nothing private: every pixel is drawn here.

    python tools/scenarios/fixture_card.py <card folder>

Eight frames on one day: two bursts of three and two single frames. Needs Pillow.
"""

import array
import io
import pathlib
import struct
import sys

from PIL import Image, ImageDraw

W, H = 1200, 800
# (frame number, seconds after 09:00:00): frames at most 2 s apart with following numbers are a burst.
FRAMES = [(1, 0), (2, 1), (3, 2), (4, 60), (5, 120), (6, 121), (7, 122), (8, 180)]
SHORT, LONG, ASCII, BYTE, RATIONAL, SRATIONAL = 3, 4, 2, 1, 5, 10


def picture(number):
    im = Image.new("RGB", (W, H), (60 + number * 8, 110, 90))
    d = ImageDraw.Draw(im)
    for y in range(0, H, 40):
        d.line([(0, y), (W, y + 120)], fill=(70, 130 + number * 6, 80), width=6)
    x = 250 + number * 80
    d.ellipse([x, 300, x + 320, 500], fill=(230, 225, 210))
    d.ellipse([x + 250, 240, x + 390, 360], fill=(235, 230, 215))
    d.ellipse([x + 330, 280, x + 350, 300], fill=(10, 10, 10))
    d.polygon([(x + 385, 300), (x + 480, 320), (x + 380, 330)], fill=(220, 150, 40))
    d.text((40, 40), f"FRAME {number}", fill=(255, 255, 255), font_size=72)
    return im


def ifd(entries, at):
    """An IFD placed at `at`, its long values right after it. Entries are (tag, type, value)."""
    head, tail = struct.pack("<H", len(entries)), b""
    data_at = at + 2 + len(entries) * 12 + 4
    for tag, kind, value in sorted(entries):
        if kind == ASCII:
            raw = value.encode() + b"\0"
            count = len(raw)
        elif kind in (RATIONAL, SRATIONAL):
            raw = b"".join(struct.pack("<ii", n, d) for n, d in value)
            count = len(value)
        else:
            values = value if isinstance(value, (list, tuple)) else [value]
            raw = struct.pack(f"<{len(values)}{ {BYTE: 'B', SHORT: 'H', LONG: 'I'}[kind] }".replace(" ", ""), *values)
            count = len(values)
        if len(raw) <= 4:
            field = raw.ljust(4, b"\0")
        else:
            field = struct.pack("<I", data_at + len(tail))
            tail += raw + b"\0" * (len(raw) % 2)
        head += struct.pack("<HHI", tag, kind, count) + field
    return head + b"\0\0\0\0" + tail


def dng(number, seconds):
    im = picture(number)
    jpeg = io.BytesIO()
    im.save(jpeg, "JPEG", quality=90)
    jpeg = jpeg.getvalue()
    # An RGGB mosaic of the picture, so the raw view shows the same colours as the preview.
    r, g, b = (band.tobytes() for band in im.split())
    values = array.array("H", (v << 6 for v in g))
    for y in range(0, H, 2):
        for x in range(0, W, 2):
            values[y * W + x] = r[y * W + x] << 6
            values[(y + 1) * W + x + 1] = b[(y + 1) * W + x + 1] << 6
    mosaic = values.tobytes()
    taken = f"2026:03:14 09:{seconds // 60:02}:{seconds % 60:02}"
    exif = [
        (0x829A, RATIONAL, [(1, 2000)]),
        (0x829D, RATIONAL, [(63, 10)]),
        (0x8827, SHORT, 400),
        (0x9003, ASCII, taken),
        (0x920A, RATIONAL, [(400, 1)]),
        (0x9291, ASCII, "000"),
        (0xA434, ASCII, "Fixture 400mm"),
    ]

    def ifd0(sub_at, exif_at, jpeg_at):
        return ifd(
            [
                (0x00FE, LONG, 1),
                (0x010F, ASCII, "Pickadee"),
                (0x0110, ASCII, "Fixture"),
                (0x0112, SHORT, 1),
                (0x014A, LONG, sub_at),
                (0x0201, LONG, jpeg_at),
                (0x0202, LONG, len(jpeg)),
                (0x8769, LONG, exif_at),
                (0xC612, BYTE, [1, 4, 0, 0]),
                (0xC614, ASCII, "Pickadee Fixture"),
                (0xC621, SRATIONAL, [(int(i % 4 == 0), 1) for i in range(9)]),
                (0xC628, RATIONAL, [(1, 1)] * 3),
                (0xC65A, SHORT, 21),
            ],
            8,
        )

    def sub(strip_at):
        return [
            (0x00FE, LONG, 0),
            (0x0100, LONG, W),
            (0x0101, LONG, H),
            (0x0102, SHORT, 16),
            (0x0103, SHORT, 1),
            (0x0106, SHORT, 32803),
            (0x0111, LONG, strip_at),
            (0x0115, SHORT, 1),
            (0x0116, LONG, H),
            (0x0117, LONG, len(mosaic)),
            (0x828D, SHORT, [2, 2]),
            (0x828E, BYTE, [0, 1, 1, 2]),
            (0xC61D, LONG, 255 << 6),
        ]

    sub_at = 8 + len(ifd0(0, 0, 0))
    exif_at = sub_at + len(ifd(sub(0), sub_at))
    jpeg_at = exif_at + len(ifd(exif, exif_at))
    strip_at = jpeg_at + len(jpeg) + len(jpeg) % 2
    out = b"II*\0" + struct.pack("<I", 8) + ifd0(sub_at, exif_at, jpeg_at) + ifd(sub(strip_at), sub_at)
    out += ifd(exif, exif_at) + jpeg + b"\0" * (len(jpeg) % 2) + mosaic
    return out


def main(card):
    folder = pathlib.Path(card) / "DCIM" / "100FIXTR"
    folder.mkdir(parents=True, exist_ok=True)
    for number, seconds in FRAMES:
        with open(folder / f"DSC{number:05}.DNG", "xb") as f:
            f.write(dng(number, seconds))
    print(f"{len(FRAMES)} frames in {folder}")


if __name__ == "__main__":
    main(sys.argv[1])
