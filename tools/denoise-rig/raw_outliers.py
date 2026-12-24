"""Where the dark specks of a high-ISO raw come from: outliers among same-colour photosites.

Reads a frame dumped by `cargo run -p pickadee-raw --example dump_cfa` and, for a patch of the frame
given as fractions, compares each photosite with the median of its 8 same-colour neighbours.
A normal distribution has 0.003% beyond -4 sigma; the A6700 at ISO 8000 showed about 0.2% on white
feathers, with the red channel near black on 5.7% of them in bluish morning light.

    python tools/denoise-rig/raw_outliers.py 2026-11-07_073107_DSC09521 0.60 0.47 0.64 0.52
"""
import json
import sys
from pathlib import Path

import numpy as np

REPO = Path(__file__).resolve().parents[2]
DATA = REPO / "data" / "dev" / "denoise-rig"


def main() -> None:
    stem = sys.argv[1]
    x0, y0, x1, y1 = (float(v) for v in sys.argv[2:6]) if len(sys.argv) >= 6 else (0.60, 0.47, 0.64, 0.52)
    meta = json.loads((DATA / f"{stem}.json").read_text())
    w, h = meta["width"], meta["height"]
    raw = np.fromfile(DATA / f"{stem}.bin", dtype="<u2").reshape(h, w).astype(np.float32)
    black, white = np.array(meta["black"]), np.array(meta["white"])
    print("cfa", meta["cfa"], "black", black, "white", white, "wb", meta["wb"])

    norm = np.empty_like(raw)
    for i in range(4):
        y, x = divmod(i, 2)
        norm[y::2, x::2] = (raw[y::2, x::2] - black[i]) / (white[i] - black[i])
    patch = norm[int(y0 * h) // 2 * 2:int(y1 * h) // 2 * 2, int(x0 * w) // 2 * 2:int(x1 * w) // 2 * 2]
    print(f"patch {patch.shape}")
    for i, c in enumerate(meta["cfa"]):
        y, x = divmod(i, 2)
        plane = patch[y::2, x::2]
        pad = np.pad(plane, 1, mode="edge")
        neigh = np.stack([pad[1 + dy:1 + dy + plane.shape[0], 1 + dx:1 + dx + plane.shape[1]]
                          for dy in (-1, 0, 1) for dx in (-1, 0, 1) if (dy, dx) != (0, 0)])
        d = plane - np.median(neigh, axis=0)
        mad = np.median(np.abs(d)) / 0.6745
        z = d / mad
        print(f"  {c}{i}: mean {plane.mean():.4f}  sigma {mad:.4f}  below -4 {np.mean(z < -4) * 100:.3f}%"
              f"  below -6 {np.mean(z < -6) * 100:.3f}%  above 4 {np.mean(z > 4) * 100:.3f}%"
              f"  near black {np.mean(plane < 0.002) * 100:.3f}%")


if __name__ == "__main__":
    main()
