"""Export Pickadee's species candidates to ONNX, with a JSON sidecar each (plan 2f).

Writes, under ``models/species/`` at the repo root (git-ignored):

    bioclip-2.onnx      + .json + bioclip-2.taxa.f16
        BioCLIP 2 (imageomics, MIT) vision tower: 224x224 RGB, CLIP mean/std, bicubic
        resize of the short side and centre crop; output a 768-d image embedding. Its weights
        and arithmetic are float16 (609 MB, 1.2 GB less GPU memory, the same names on the
        samples: engine/kestrel-experiments.md); its input and output stay float32. The taxa
        file holds the TreeOfLife-200M text embeddings (CC0) cut down to birds, mammals,
        reptiles, amphibians and dragonflies: float16, rows of 768, in sidecar order.
    speciesnet-4.0.3b.onnx  + .json
        Google SpeciesNet v4.0.3b whole-image classifier (Apache-2.0), from a published ONNX
        export (no pickle is loaded): 480x480 RGB, 0..1, NHWC, the crop stretched to the
        square; output logits over 2,498 labels.

Every graph is batch 1, static shape, fp32 (BioCLIP 2 fp16 inside). Inputs were downloaded by hand into their own
folders (never the repo), under toolchains\\pickadee-tools-cache\\species\\:

    bioclip-2\\onnx\\vision.fp32.onnx, bioclip-2\\datasets\\TreeOfLife200M.{json,npy}
        https://huggingface.co/Lumilio-Photos/bioclip-2 (an ONNX export of imageomics/bioclip-2)
    speciesnet-onnx\\speciesnet-v4.0.3b-full_image.onnx, speciesnet-onnx\\labels.txt
        https://huggingface.co/sasakiuri/speciesnet-v4.0.3b-onnx (SHA-256 checked below)

    toolchains\\pickadee-tools-venv\\Scripts\\python tools\\export_species_models.py
"""

from __future__ import annotations

import argparse
import json
import shutil
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
OUT_DIR = REPO / "models" / "species"
DEFAULT_CACHE = REPO / "toolchains" / "pickadee-tools-cache" / "species"
OPSET = 17

# What the taxa list keeps: whole classes, plus single orders from other classes. TreeOfLife
# files lizards and snakes under the class "Squamata", turtles and crocodiles under their orders.
KEEP_CLASSES = {"Aves", "Mammalia", "Amphibia", "Reptilia", "Squamata", "Testudines", "Crocodylia"}
KEEP_ORDERS = {"Odonata", "Testudines", "Crocodylia"}
# CLIP's usual logit scale (exp of the learned temperature, clamped at 100). The ONNX export
# leaves it out; it only sets how peaked the probabilities are, never the ranking.
LOGIT_SCALE = 100.0


def summary(path: Path) -> dict:
    import onnx

    m = onnx.load(str(path), load_external_data=False)

    def dims(vi):
        return [d.dim_value if d.HasField("dim_value") else d.dim_param for d in vi.type.tensor_type.shape.dim]

    init = {i.name for i in m.graph.initializer}
    return {
        "inputs": [(i.name, dims(i)) for i in m.graph.input if i.name not in init],
        "outputs": [(o.name, dims(o)) for o in m.graph.output],
        "opset": next(o.version for o in m.opset_import if o.domain in ("", "ai.onnx")),
    }


def fix_batch(path: Path, out: Path) -> None:
    """Copies an ONNX file with its dynamic batch axis fixed to 1 (DirectML wants static shapes)."""
    import onnx

    m = onnx.load(str(path))
    for vi in list(m.graph.input) + list(m.graph.output):
        d0 = vi.type.tensor_type.shape.dim[0]
        if not d0.HasField("dim_value"):
            d0.ClearField("dim_param")
            d0.dim_value = 1
    onnx.save(m, str(out))


def to_fp16(path: Path) -> None:
    """Rewrites an ONNX file with float16 weights and arithmetic, its inputs and outputs kept
    float32 so the engine reads it unchanged."""
    import onnx
    from onnxruntime.transformers.float16 import convert_float_to_float16

    m = convert_float_to_float16(onnx.load(str(path)), keep_io_types=True)
    onnx.save(m, str(path))


def write_sidecar(name: str, sidecar: dict) -> None:
    (OUT_DIR / f"{name}.json").write_text(json.dumps(sidecar, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")


def export_bioclip(cache: Path) -> None:
    import numpy as np

    src = cache / "bioclip-2"
    name = "bioclip-2"
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    out = OUT_DIR / f"{name}.onnx"
    fix_batch(src / "onnx" / "vision.fp32.onnx", out)
    to_fp16(out)
    s = summary(out)
    (in_name, in_shape), (out_name, out_shape) = s["inputs"][0], s["outputs"][0]

    rows = json.loads((src / "datasets" / "TreeOfLife200M.json").read_text(encoding="utf-8"))
    emb = np.load(src / "datasets" / "TreeOfLife200M.npy", mmap_mode="r")
    if emb.shape[0] != len(rows):
        raise RuntimeError(f"{emb.shape[0]} embeddings for {len(rows)} names")
    keep = [
        i
        for i, r in enumerate(rows)
        if (r["class"] in KEEP_CLASSES or r["order"] in KEEP_ORDERS) and r["genus"] and r["species"]
    ]
    taxa = np.asarray(emb[keep], dtype=np.float32)
    taxa /= np.linalg.norm(taxa, axis=1, keepdims=True)
    taxa_file = OUT_DIR / f"{name}.taxa.f16"
    taxa.astype("<f2").tofile(taxa_file)
    fields = ["kingdom", "phylum", "class", "order", "family", "genus", "species", "common_name"]
    write_sidecar(
        name,
        {
            "name": name,
            "kind": "clip",
            "file": out.name,
            "input_name": in_name,
            "input_shape": in_shape,
            "layout": "nchw",
            "scale": "0_1",
            "mean": [0.48145466, 0.4578275, 0.40821073],
            "std": [0.26862954, 0.26130258, 0.27577711],
            "resize": "short_side_bicubic_centre_crop",
            "output_name": out_name,
            "precision": "fp16 inside, fp32 input and output",
            "embedding": int(emb.shape[1]),
            "logit_scale": LOGIT_SCALE,
            "taxa_file": taxa_file.name,
            "taxa_fields": fields,
            # One row per taxon, the same order as the taxa file; species is the epithet only.
            "taxa": [[rows[i][f] for f in fields] for i in keep],
            "opset": s["opset"],
            "source": {
                "weights": "imageomics/bioclip-2 (MIT), ONNX by Lumilio-Photos/bioclip-2",
                "taxa": "TreeOfLife-200M text embeddings (CC0), cut to " + ", ".join(sorted(KEEP_CLASSES | KEEP_ORDERS)),
            },
        },
    )
    print(f"[{name}] {out} ({out.stat().st_size / 1e6:.1f} MB) {in_name} {in_shape} -> {out_name} {out_shape}")
    print(f"[{name}] {len(keep)} taxa of {len(rows)} ({taxa_file.stat().st_size / 1e6:.1f} MB)")


SPECIESNET_SHA256 = {
    "speciesnet-v4.0.3b-full_image.onnx": "7d345ad09a2132910e6e811c8ccd9c2b08967fe5cb42b0c2213068fd863986f5",
    "labels.txt": "e0c41415d9b29dfd6d2e2494205d1197d28595cc6f69cb129495f9827155547e",
}


def export_speciesnet(cache: Path) -> None:
    """SpeciesNet from a published ONNX export, checked against its SHA-256 hashes.

    Google ships SpeciesNet as a pickled PyTorch graph, and loading a pickle runs code. The
    ONNX export (sasakiuri/speciesnet-v4.0.3b-onnx, made from Google's Kaggle weights, with
    its conversion script and hashes published) needs no pickle. It is the whole-image
    variant (v4.0.3b), fed the subject's crop.
    """
    import hashlib

    src = cache / "speciesnet-onnx"
    for file, want_hash in SPECIESNET_SHA256.items():
        got = hashlib.sha256((src / file).read_bytes()).hexdigest()
        if got != want_hash:
            raise RuntimeError(f"{file}: SHA-256 {got}, expected {want_hash}")
    name = "speciesnet-4.0.3b"
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    out = OUT_DIR / f"{name}.onnx"
    fix_batch(src / "speciesnet-v4.0.3b-full_image.onnx", out)
    labels = []
    for line in (src / "labels.txt").read_text(encoding="utf-8").splitlines():
        parts = line.strip().split(";")
        if len(parts) < 7:
            continue
        uuid, klass, order, family, genus, species, common = parts[:7]
        labels.append({"id": uuid, "class": klass, "order": order, "family": family, "genus": genus, "species": species, "common": common})
    s = summary(out)
    write_sidecar(
        name,
        {
            "name": name,
            "kind": "classifier",
            "file": out.name,
            "input_name": "image",
            "input_shape": [1, 480, 480, 3],
            "layout": "nhwc",
            "scale": "0_1",
            "mean": None,
            "std": None,
            "resize": "stretch",
            "output_name": "logits",
            "labels": labels,
            "opset": s["opset"],
            "source": {
                "weights": "SpeciesNet v4.0.3b full_image, ONNX by sasakiuri/speciesnet-v4.0.3b-onnx from Google's Kaggle release",
                "licence": "Apache-2.0",
            },
        },
    )
    print(f"[{name}] {out} ({out.stat().st_size / 1e6:.1f} MB) {s['inputs']} -> {s['outputs']}, {len(labels)} labels")


EXPORTS = {"bioclip-2": export_bioclip, "speciesnet": export_speciesnet}


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--only", nargs="*", help="export just these: " + ", ".join(EXPORTS))
    ap.add_argument("--cache", type=Path, default=DEFAULT_CACHE, help="where the downloaded inputs are")
    args = ap.parse_args()
    failed = []
    for name, fn in EXPORTS.items():
        if args.only and name not in args.only:
            continue
        try:
            fn(args.cache)
        except Exception as e:
            failed.append(name)
            print(f"[{name}] FAILED: {type(e).__name__}: {e}")
    print(f"\nDone; failed: {failed or 'none'}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
