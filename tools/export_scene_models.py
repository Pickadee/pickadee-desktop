"""Export SigLIP 2 for scene search (engine/scene-search-spike.md) to ONNX, with a JSON sidecar.

Writes, under ``models/scene/`` at the repo root (git-ignored):

    siglip2-b16-384.vision.onnx
        The image tower: 384x384 RGB squashed to the square, mean 0.5, std 0.5, NCHW; output the
        L2-normalised 768-d embedding. Weights and arithmetic float16, input and output float32
        (187 MB, 116 ms on the 1050 Ti). Runs in the engine worker on the GPU.
    siglip2-b16-384.text.onnx
        The text tower: input_ids [1, 64] int64 (Gemma tokens, <eos> after the text, padded with 0);
        output the L2-normalised 768-d embedding. Float32, its 256k-word embedding table int8 per
        row (539 MB instead of 1,129; cosine to float32 at least 0.99 on the check queries;
        80 ms a query on the CPU). Its MatMuls stay float32: int8 there loses too much (0.66).
        Runs in the app on the CPU, only when searching.
    siglip2-b16-384.tokenizer.json
        The model's own tokenizer.json, read by the `tokenizers` crate (the same ids as Python).
    siglip2-b16-384.json
        The sidecar.

Input: google/siglip2-base-patch16-384 (Apache-2.0), downloaded by hand into
toolchains\\pickadee-tools-cache\\scene\\siglip2-base-patch16-384 (safetensors, never a pickle).

    toolchains\\pickadee-tools-venv\\Scripts\\python tools\\export_scene_models.py
"""

from __future__ import annotations

import json
import shutil
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
SRC = REPO / "toolchains" / "pickadee-tools-cache" / "scene" / "siglip2-base-patch16-384"
OUT_DIR = REPO / "models" / "scene"
NAME = "siglip2-b16-384"
OPSET = 17
TOKENS = 64
CHECK = ["a cormorant with a fish in its beak", "un poisson qui saute hors de l'eau", "叼着鱼的鸬鹚",
         "Leopard Eye", "a cable-stayed bridge over the sea", "two black swans"]


def main() -> None:
    import numpy as np
    import onnx
    import onnxruntime as ort
    import torch
    from onnxruntime.quantization import QuantType, quantize_dynamic
    from onnxruntime.transformers.float16 import convert_float_to_float16
    from transformers import AutoModel, AutoProcessor

    torch.set_grad_enabled(False)
    model = AutoModel.from_pretrained(SRC, torch_dtype=torch.float32).eval()
    proc = AutoProcessor.from_pretrained(SRC)
    OUT_DIR.mkdir(parents=True, exist_ok=True)

    class Tower(torch.nn.Module):
        def __init__(self):
            super().__init__()
            self.m = model

    class Vision(Tower):
        def forward(self, pixel_values):
            f = self.m.get_image_features(pixel_values=pixel_values)
            f = f.pooler_output if hasattr(f, "pooler_output") else f
            return torch.nn.functional.normalize(f, dim=-1)

    class Text(Tower):
        def forward(self, input_ids):
            f = self.m.get_text_features(input_ids=input_ids)
            f = f.pooler_output if hasattr(f, "pooler_output") else f
            return torch.nn.functional.normalize(f, dim=-1)

    vision = OUT_DIR / f"{NAME}.vision.onnx"
    text = OUT_DIR / f"{NAME}.text.onnx"
    with tempfile.TemporaryDirectory() as tmp:
        x = torch.randn(1, 3, 384, 384)
        fp32 = Path(tmp) / "vision.onnx"
        torch.onnx.export(Vision(), (x,), str(fp32), input_names=["pixel_values"], output_names=["embedding"],
                          opset_version=OPSET, dynamo=False)
        onnx.save(convert_float_to_float16(onnx.load(str(fp32)), keep_io_types=True), str(vision))
        with torch.no_grad():
            want = Vision()(x).numpy()
        got = ort.InferenceSession(str(vision), providers=["CPUExecutionProvider"]).run(None, {"pixel_values": x.numpy()})[0]
        print(f"{vision.name}: {vision.stat().st_size / 1e6:.0f} MB, cosine to torch {float((got * want).sum()):.4f}")

        ids = proc(text=CHECK, padding="max_length", max_length=TOKENS, truncation=True, return_tensors="pt")["input_ids"]
        fp32 = Path(tmp) / "text.onnx"
        torch.onnx.export(Text(), (ids[:1],), str(fp32), input_names=["input_ids"], output_names=["embedding"],
                          opset_version=OPSET, dynamo=False)
        quantize_dynamic(str(fp32), str(text), weight_type=QuantType.QInt8, op_types_to_quantize=["Gather"],
                         per_channel=True)
        with torch.no_grad():
            want = Text()(ids).numpy()
        s = ort.InferenceSession(str(text), providers=["CPUExecutionProvider"])
        got = np.concatenate([s.run(None, {"input_ids": ids[k : k + 1].numpy()})[0] for k in range(len(CHECK))])
        cos = (got * want).sum(1)
        print(f"{text.name}: {text.stat().st_size / 1e6:.0f} MB, cosine to torch min {cos.min():.4f}")
        if cos.min() < 0.98:
            raise SystemExit("the text tower drifted too far from torch")

    shutil.copyfile(SRC / "tokenizer.json", OUT_DIR / f"{NAME}.tokenizer.json")
    sidecar = {
        "name": NAME,
        "source": "google/siglip2-base-patch16-384 (Apache-2.0)",
        "vision": {"file": vision.name, "input_name": "pixel_values", "input_shape": [1, 3, 384, 384],
                   "output_name": "embedding", "mean": [0.5, 0.5, 0.5], "std": [0.5, 0.5, 0.5],
                   "resize": "squash_bilinear"},
        "text": {"file": text.name, "input_name": "input_ids", "tokens": TOKENS, "output_name": "embedding",
                 "tokenizer": f"{NAME}.tokenizer.json"},
        "embedding": 768,
        "logit_scale": float(model.logit_scale.exp()),
        "logit_bias": float(model.logit_bias),
    }
    (OUT_DIR / f"{NAME}.json").write_text(json.dumps(sidecar, indent=1) + "\n", encoding="utf-8")
    print("wrote", OUT_DIR)


if __name__ == "__main__":
    main()
