"""Makes the app's icons from the two drawings in src-tauri/icons: python tools/make_icons.py

bulbul.svg is the whole logo. bulbul-small.svg has no corners and a stronger circle, for 16 to 32
pixels, where thin lines would be a blur. Needs `npm install` (the Tauri command) and Pillow.
"""
import shutil
import subprocess
import tempfile
from pathlib import Path

from PIL import Image

REPO = Path(__file__).resolve().parent.parent
ICONS = REPO / "src-tauri" / "icons"
SMALL = (16, 24, 32)
LARGE = (48, 64, 256)


def drawn(name: str, sizes: tuple[int, ...], into: Path) -> dict[int, Image.Image]:
    """The drawing at each size, as the Tauri command renders it."""
    sizes_arg = ",".join(map(str, sizes))
    npx = shutil.which("npx") or "npx"
    subprocess.run([npx, "tauri", "icon", str(ICONS / name), "-o", str(into), "-p", sizes_arg], cwd=REPO, check=True)
    return {s: Image.open(into / f"{s}x{s}.png").convert("RGBA") for s in sizes}


with tempfile.TemporaryDirectory() as tmp:
    small = drawn("bulbul-small.svg", SMALL, Path(tmp) / "small")
    large = drawn("bulbul.svg", (*LARGE, 128), Path(tmp) / "large")

small[32].save(ICONS / "32x32.png", optimize=True)
large[128].save(ICONS / "128x128.png", optimize=True)
large[256].save(ICONS / "128x128@2x.png", optimize=True)
frames = [large[256], large[64], large[48], small[32], small[24], small[16]]
frames[0].save(ICONS / "icon.ico", sizes=[f.size for f in frames], append_images=frames[1:])
