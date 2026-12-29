#!/usr/bin/env python3
"""ساختن data/ از دو مدل OpenCV Zoo:

python3 build.py face_detection_yunet_2023mar.onnx face_recognition_sface_2021dec_int8bq.onnx

یابندهٔ چهره (YuNet، مجوز MIT) کوچک است و وزن‌هایش همراه برنامه می‌آید. شناسندهٔ چهره
(SFace، مجوز Apache 2.0) دانلود می‌شود و این‌جا فقط جای وزن‌هایش در فایل نوشته می‌شود.
"""

import pathlib
import sys

import onnx
from onnx import numpy_helper

DATA = pathlib.Path(__file__).parent.parent / "data"


def finder(path):
    graph = onnx.load(path).graph
    values = {i.name: numpy_helper.to_array(i) for i in graph.initializer}
    out = b""
    for node in graph.node:
        if node.op_type == "Conv":
            weight, bias = (values[name].astype("<f4") for name in node.input[1:])
            # بایاس اول تا تعداد خروجی‌ها کنار وزن‌ها باشد
            out += bias.tobytes() + weight.tobytes()
    (DATA / "finder.bin").write_bytes(out)
    print("finder:", len(out), "bytes")


def knower(path):
    whole = pathlib.Path(path).read_bytes()
    lines = []
    for i in onnx.load(path).graph.initializer:
        if i.data_type not in (1, 3) or i.name.startswith(("scalar", "pre_fc1_bias")):
            continue
        raw = numpy_helper.to_array(i).tobytes()
        at = whole.find(raw)
        assert at >= 0, i.name
        lines.append(f"{i.name} {len(raw)} {at}")
    (DATA / "weights.txt").write_text("\n".join(sorted(lines)) + "\n")
    print("knower:", len(lines), "weights,", len(whole), "bytes")


if __name__ == "__main__":
    finder(sys.argv[1])
    knower(sys.argv[2])
