"""What a local pack would weigh: the embedded JPEGs of raws in a folder, by size and width.

    python tools/perf/pack_size.py <folder> [--limit N]

Reads only each file's first 512 KB (the TIFF structure, as pickadee-raw does) and the first 64 KB
of each embedded JPEG (for its width). Opens files for reading only.
"""

import os
import struct
import sys

HEAD = 512 * 1024
RAW = (".arw", ".nef", ".dng", ".cr2", ".raf", ".orf", ".rw2")


def ifds(buf):
    """Every IFD in the chain and its SubIFDs: lists of (tag, values)."""
    le = buf[:2] == b"II"
    e = "<" if le else ">"
    u16 = lambda o: struct.unpack_from(e + "H", buf, o)[0]
    u32 = lambda o: struct.unpack_from(e + "I", buf, o)[0]
    out, todo, seen = [], [u32(4)], set()
    while todo:
        off = todo.pop()
        while off and off not in seen and off + 2 <= len(buf):
            seen.add(off)
            n = u16(off)
            if off + 2 + n * 12 + 4 > len(buf):
                break
            entries = {}
            for i in range(n):
                at = off + 2 + i * 12
                tag, typ, count = u16(at), u16(at + 2), u32(at + 4)
                size = {3: 2, 4: 4, 13: 4}.get(typ, 0) * count
                if size == 0:
                    continue
                vat = at + 8 if size <= 4 else u32(at + 8)
                if vat + size > len(buf):
                    continue
                vals = [u16(vat + 2 * k) if typ == 3 else u32(vat + 4 * k) for k in range(count)]
                entries[tag] = vals
            out.append(entries)
            todo.extend(entries.get(0x014A, []))
            off = u32(off + 2 + n * 12)
    return out


def width(jpeg):
    at = 2
    while at + 9 < len(jpeg):
        if jpeg[at] != 0xFF:
            return None
        m = at + 1
        while jpeg[m] == 0xFF:
            m += 1
        marker = jpeg[m]
        length = struct.unpack_from(">H", jpeg, m + 1)[0]
        if 0xC0 <= marker <= 0xCF and marker not in (0xC4, 0xC8, 0xCC):
            return struct.unpack_from(">HH", jpeg, m + 4)[::-1]
        at = m + 1 + length
    return None


def main(folder, limit):
    files = sorted(f for f in os.listdir(folder) if f.lower().endswith(RAW))[:limit]
    rows = []
    for name in files:
        path = os.path.join(folder, name)
        size = os.path.getsize(path)
        with open(path, "rb") as f:
            head = f.read(HEAD)
            jpegs = []
            for ifd in ifds(head):
                if 0x0201 in ifd and 0x0202 in ifd:
                    off, ln = ifd[0x0201][0], ifd[0x0202][0]
                    if ln and off + ln <= size:
                        f.seek(off)
                        wh = width(f.read(min(ln, 65536)))
                        if wh:
                            jpegs.append((wh, ln))
        rows.append((name, size, sorted(jpegs)))
        print(f"{name:20} {size / 1e6:6.1f} MB  " + "  ".join(f"{w}x{h} {ln / 1e3:.0f} KB" for (w, h), ln in sorted(jpegs)))
    # The pack keeps the smallest JPEG at least 1600 px wide (what the viewer shows first today).
    picks = [min((j for j in js if j[0][0] >= 1600), default=None) for _, _, js in rows]
    picks = [p[1] for p in picks if p]
    if picks:
        picks.sort()
        print(f"\n1600 px preview: median {picks[len(picks) // 2] / 1e3:.0f} KB, max {picks[-1] / 1e3:.0f} KB over {len(picks)} files")


if __name__ == "__main__":
    args = sys.argv[1:]
    limit = int(args[args.index("--limit") + 1]) if "--limit" in args else 40
    main(args[0], limit)
