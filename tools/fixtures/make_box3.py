"""Writes box3.onnx: one 3x3 box-blur convolution on a 1x1x64x64 image (zero padding).

The engine runs it at start-up on the GPU and compares the result with the same blur done on
the CPU, so a broken DirectML driver is caught before any real model runs.

Usage: python tools/fixtures/make_box3.py crates/pickadee-engine/tests/fixtures/box3.onnx
"""

import sys

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper

weights = numpy_helper.from_array(np.full((1, 1, 3, 3), 1.0 / 9.0, dtype=np.float32), name="w")
conv = helper.make_node("Conv", ["x", "w"], ["y"], pads=[1, 1, 1, 1])
graph = helper.make_graph(
    [conv],
    "box3",
    [helper.make_tensor_value_info("x", TensorProto.FLOAT, [1, 1, 64, 64])],
    [helper.make_tensor_value_info("y", TensorProto.FLOAT, [1, 1, 64, 64])],
    initializer=[weights],
)
model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 17)], producer_name="pickadee-desktop")
model.ir_version = 8
onnx.checker.check_model(model)
onnx.save(model, sys.argv[1])
print(f"wrote {sys.argv[1]}")
