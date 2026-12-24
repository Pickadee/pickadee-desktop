"""Export Pickadee's animal-detector candidates to ONNX, one layout for all of them.

Writes, under ``models/detect/`` at the repo root (git-ignored):

    yolo11s-640.onnx   + .json   Ultralytics YOLO11s, COCO, NMS baked into the graph
    yolo26s-640.onnx   + .json   Ultralytics YOLO26s, COCO, NMS-free one-to-one head
    yolo26s-1024.onnx  + .json   same at 1024 px, for small birds
    yoloe26s-640.onnx  + .json   YOLOE-26s-seg with fixed text prompts (falls back to
                                 YOLOE-11s-seg as ``yoloe11s-640`` if YOLOE-26 is missing)

Every model is opset 17, batch 1, static shape, fp32, input ``images`` [1, 3, S, S]
(RGB, 0..1, NCHW, centred letterbox with fill 114). ``output0`` is [1, K, 6 + extra]:

    x1, y1, x2, y2   box corners in input (letterboxed) pixels
    score            class confidence, already sigmoid, 0..1
    class            class id as float
    extra...         YOLOE-seg only: 32 mask coefficients (``output1`` holds the
                     [1, 32, S/4, S/4] prototypes); Pickadee can ignore both

Rows are sorted by score. YOLO11 (NMS in graph) zero-pads rows below ``conf_in_graph``;
YOLO26/YOLOE-26 (NMS-free) always return K=300 rows, so the reader applies its own
threshold. The JSON sidecar next to each file records names, shapes and classes.

Setup, once (keep the venv and caches outside the repo):

    python -m venv toolchains\\pickadee-tools-venv
    toolchains\\pickadee-tools-venv\\Scripts\\python -m pip install ultralytics onnx onnxslim onnxruntime
    toolchains\\pickadee-tools-venv\\Scripts\\python -m pip install git+https://github.com/ultralytics/CLIP.git

Run from anywhere:

    toolchains\\pickadee-tools-venv\\Scripts\\python tools\\export_detectors.py [--only NAME ...]

Downloaded weights (.pt) and YOLOE's MobileCLIP text encoder go to ``--cache``
(default ``toolchains\\pickadee-tools-cache``), never into the repo. The text encoder is
only needed at export time: the prompts are baked into the ONNX graph.

Licence note: all of these weights are AGPL-3.0 (Ultralytics).
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import sys
from dataclasses import dataclass, field
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
OUT_DIR = REPO / "models" / "detect"
DEFAULT_CACHE = REPO / "toolchains" / "pickadee-tools-cache"

OPSET = 17
LETTERBOX_FILL = 114
LAYOUT = "xyxy_score_class"
# Score floor baked into the NMS graph of non-end-to-end models (YOLO11). Ultralytics'
# default is 0.25; we keep it low so weak birds survive and Pickadee picks its own threshold.
NMS_CONF = 0.05
NMS_IOU = 0.7  # Ultralytics default
MAX_DET = 300

COCO_ANIMALS = {"bird", "cat", "dog", "horse", "sheep", "cow", "elephant", "bear", "zebra", "giraffe"}
YOLOE_PROMPTS = ["bird", "mammal", "insect", "dragonfly", "butterfly", "reptile"]


@dataclass
class Spec:
    name: str  # output stem in models/detect
    weights: str  # Ultralytics asset name, downloaded into the cache on first use
    imgsz: int
    prompts: list[str] = field(default_factory=list)  # YOLOE text prompts; empty for COCO models
    fallback: tuple[str, str] | None = None  # (name, weights) if the weights can't be loaded


SPECS = [
    Spec("yolo11s-640", "yolo11s.pt", 640),
    Spec("yolo26s-640", "yolo26s.pt", 640),
    Spec("yolo26s-1024", "yolo26s.pt", 1024),
    Spec(
        "yoloe26s-640",
        "yoloe-26s-seg.pt",
        640,
        prompts=YOLOE_PROMPTS,
        fallback=("yoloe11s-640", "yoloe-11s-seg.pt"),
    ),
]


def load_model(spec: Spec):
    """Load the weights (downloading into the cwd = cache) and apply YOLOE prompts."""
    if spec.prompts:
        from ultralytics import YOLOE

        model = YOLOE(spec.weights)
        model.set_classes(spec.prompts)  # embeds the prompts with MobileCLIP (downloaded once)
        return model
    from ultralytics import YOLO

    return YOLO(spec.weights)


def has_nms_free_head(model) -> bool:
    """True when the detection head carries a one-to-one (NMS-free) branch, as YOLO26 does."""
    head = model.model.model[-1]
    return getattr(head, "one2one_cv2", None) is not None


def onnx_summary(path: Path) -> dict:
    """Read input/output names and static shapes plus the default-domain opset."""
    import onnx

    m = onnx.load(str(path))
    onnx.checker.check_model(m)

    def dims(vi):
        return [d.dim_value if d.HasField("dim_value") else d.dim_param for d in vi.type.tensor_type.shape.dim]

    init = {i.name for i in m.graph.initializer}
    inputs = [(i.name, dims(i)) for i in m.graph.input if i.name not in init]
    outputs = [(o.name, dims(o)) for o in m.graph.output]
    opset = next(o.version for o in m.opset_import if o.domain in ("", "ai.onnx"))
    return {"inputs": inputs, "outputs": outputs, "opset": opset}


def check_layout(summary: dict, side: int) -> list[str]:
    """Return a list of problems with the agreed layout (empty list = it matches)."""
    problems = []
    if len(summary["inputs"]) != 1 or summary["inputs"][0][1] != [1, 3, side, side]:
        problems.append(f"input is {summary['inputs']}, expected one [1, 3, {side}, {side}]")
    shape = summary["outputs"][0][1]
    if len(shape) != 3 or shape[0] != 1 or not all(isinstance(d, int) for d in shape) or shape[2] < 6:
        problems.append(f"output0 is {shape}, expected static [1, K, >=6]")
    elif shape[1] < shape[2]:
        # [1, 4 + nc (+ extra), anchors] is the raw, un-NMSed head; don't mistake it for detections
        problems.append(f"output0 {shape} looks like the raw head (channels x anchors), not detections")
    if summary["opset"] != OPSET:
        problems.append(f"opset is {summary['opset']}, expected {OPSET}")
    return problems


def export_one(spec: Spec) -> dict:
    import ultralytics

    name, weights = spec.name, spec.weights
    try:
        model = load_model(spec)
    except Exception as e:  # e.g. YOLOE-26 missing from an older ultralytics
        if not spec.fallback:
            raise
        name, weights = spec.fallback
        print(f"[{spec.name}] could not load {spec.weights} ({e}); falling back to {weights} as {name}")
        model = load_model(Spec(name, weights, spec.imgsz, spec.prompts))

    nms_free = has_nms_free_head(model)
    # nms=False keeps YOLO26's one-to-one head (top-300, no NMS needed). In ultralytics 8.4
    # the default nms=None would export the raw one-to-many head instead. Models without a
    # one-to-one head (YOLO11, YOLOE-11) get NMS embedded in the graph with nms=True.
    export_args = dict(
        format="onnx",
        imgsz=spec.imgsz,
        opset=OPSET,
        batch=1,
        dynamic=False,  # static shapes for DirectML
        simplify=True,  # onnxslim; precision stays fp32 (no `quantize`)
        device="cpu",
        max_det=MAX_DET,
        nms=not nms_free,
    )
    if not nms_free:
        export_args.update(conf=NMS_CONF, iou=NMS_IOU)
    print(f"[{name}] exporting {weights} at {spec.imgsz} px ({'NMS-free head' if nms_free else 'NMS in graph'})")
    produced = Path(model.export(**export_args))

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    onnx_path = OUT_DIR / f"{name}.onnx"
    onnx_path.unlink(missing_ok=True)
    shutil.move(str(produced), onnx_path)  # both yolo26s sizes export to yolo26s.onnx, so move right away

    names = {int(k): v for k, v in dict(model.names).items()}
    summary = onnx_summary(onnx_path)
    problems = check_layout(summary, spec.imgsz)
    if spec.prompts:
        animal_ids = sorted(names)  # every prompt is an animal group
    else:
        animal_ids = sorted(i for i, n in names.items() if n in COCO_ANIMALS)

    out_name, out_shape = summary["outputs"][0]
    sidecar = {
        "name": name,
        "file": onnx_path.name,
        "input": spec.imgsz,
        "input_name": summary["inputs"][0][0],
        "output_name": out_name,
        "output_shape": out_shape,
        "layout": LAYOUT if not problems else "unknown",
        "letterbox_fill": LETTERBOX_FILL,
        "classes": {str(i): n for i, n in sorted(names.items())},
        "animal_classes": animal_ids,
        # Extras for the reader; not needed to decode output0.
        "opset": summary["opset"],
        "outputs": [{"name": n, "shape": s} for n, s in summary["outputs"]],
        "extra_columns": out_shape[2] - 6 if isinstance(out_shape[-1], int) else None,
        "postprocess": "nms_free_topk" if nms_free else "nms_in_graph",
        "conf_in_graph": None if nms_free else NMS_CONF,
        "iou_in_graph": None if nms_free else NMS_IOU,
        "prompts": spec.prompts or None,
        "source": {"weights": weights, "ultralytics": ultralytics.__version__},
    }
    (OUT_DIR / f"{name}.json").write_text(json.dumps(sidecar, indent=2) + "\n", encoding="utf-8")

    size_mb = onnx_path.stat().st_size / 1e6
    print(f"[{name}] {onnx_path} ({size_mb:.1f} MB) opset {summary['opset']}")
    print(f"[{name}]   inputs  {summary['inputs']}")
    print(f"[{name}]   outputs {summary['outputs']}")
    for p in problems:
        print(f"[{name}]   LAYOUT MISMATCH: {p}")
    return sidecar


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--only", nargs="*", help="export just these names, e.g. yolo26s-640")
    ap.add_argument("--cache", type=Path, default=DEFAULT_CACHE, help="where .pt weights and the text encoder go")
    args = ap.parse_args()

    args.cache.mkdir(parents=True, exist_ok=True)
    os.chdir(args.cache)  # Ultralytics downloads assets into the working directory

    from ultralytics.utils.events import events

    events.enabled = False  # no Ultralytics usage analytics from this run (in-process only)

    specs = [s for s in SPECS if not args.only or s.name in args.only]
    failed = []
    for spec in specs:
        try:
            export_one(spec)
        except Exception as e:
            failed.append(spec.name)
            print(f"[{spec.name}] FAILED: {type(e).__name__}: {e}")
    print(f"\nDone: {len(specs) - len(failed)}/{len(specs)} exported to {OUT_DIR}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
