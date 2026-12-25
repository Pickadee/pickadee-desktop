"""Writes src-tauri/models.json: the model files a new install downloads, with their sizes and SHA-256.

    python tools/models_list.py            # after a model changed, from models/
    python tools/models_list.py --check    # exit 1 when the list no longer matches models/

The app takes them from the GitHub release named in src-tauri/src/models.rs, where every file has its own
name with no folder. A file already published keeps its content for good: installed copies don't download it
again, and an older Pickadee checks it against the hash it was built with. So a changed model needs a new
file name, and a new release tag.

It also prints the command that publishes them. The release must not become the "latest" one: that is where
the app looks for its updates.
"""
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LIST = ROOT / "src-tauri" / "models.json"
# In the order they are downloaded: the engine starts once the first two parts are in.
PARTS = {
    "animal": ["detect/yolo11s-640.json", "detect/yolo11s-640.onnx", "scene/siglip2-b16-384.json", "scene/siglip2-b16-384.vision.onnx"],
    "species": [
        "species/bioclip-2.json",
        "species/bioclip-2.regions.json",
        "species/names.json",
        "species/places.json",
        "species/bioclip-2.taxa.f16",
        "species/bioclip-2.onnx",
    ],
    "search": ["scene/siglip2-b16-384.tokenizer.json", "scene/siglip2-b16-384.text.onnx"],
}


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while chunk := f.read(1 << 22):
            h.update(chunk)
    return h.hexdigest()


def main() -> None:
    files = []
    for part, names in PARTS.items():
        for name in names:
            path = ROOT / "models" / name
            files.append({"part": part, "file": name, "bytes": path.stat().st_size, "sha256": sha256(path)})
    text = json.dumps(files, indent=2) + "\n"
    if "--check" in sys.argv:
        same = LIST.read_text(encoding="utf-8") == text
        print("the list matches models/" if same else "models/ has changed: see the top of this file")
        sys.exit(0 if same else 1)
    LIST.write_text(text, encoding="utf-8", newline="\n")
    print(f"{len(files)} files, {sum(f['bytes'] for f in files) / 1e9:.2f} GB, in {LIST.relative_to(ROOT)}")
    paths = " ".join(f"models/{f['file']}" for f in files)
    print(f"\ngh release create models-1 --prerelease --latest=false --title Models THIRD-PARTY-NOTICES.md {paths}")


main()
