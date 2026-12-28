#!/usr/bin/env python3
"""جای وزن‌ها در فایل‌های آمادهٔ SigLIP 2 و واژه‌های لازم را برای برنامه می‌نویسد.

    python3 -I build.py <پوشهٔ مدل‌ها> <پوشهٔ data>

پوشهٔ مدل‌ها این سه فایل و `tokenizer.json` را از
https://huggingface.co/onnx-community/siglip2-base-patch32-256-ONNX دارد. برنامه فقط بخش‌های لازم
آن‌ها را می‌گیرد؛ `weights.txt` نشانی این چهار بخش و جای هر وزن در بخش خودش است.
"""

import hashlib
import json
import pathlib
import re
import sys
import zlib

import onnx

VISION, TEXT, WORDS = "vision_model_q4f16.onnx", "text_model_q4f16.onnx", "text_model_int8.onnx"
SIZE = 768
# توصیف همیشه انگلیسی است و واژه‌های پرکاربرد اول آمده‌اند. حرف‌های تکی آخر فهرست‌اند.
COMMON, LETTERS = 128_000, (235_240, 235_400)


def main():
    folder, target = map(pathlib.Path, sys.argv[1:3])
    files = {n: (folder / n).read_bytes() for n in (VISION, TEXT, WORDS)}
    parts, lines = [], []

    def tensors(name):
        model = onnx.load_from_string(files[name])
        return model.graph.node, {t.name: t for t in model.graph.initializer}

    def place(name, tensor):
        at = files[name].find(tensor.raw_data)
        assert at >= 0 and files[name].find(tensor.raw_data, at + 1) < 0, tensor.name
        return at

    def read(name, skip=()):
        nodes, all_tensors = tensors(name)
        found = []
        for node in nodes:
            inputs = [all_tensors[i] for i in node.input if i in all_tensors]
            inputs = [t for t in inputs if t.data_type in (2, 10) and len(t.raw_data) > 512]
            if not inputs or inputs[0].name in skip:
                continue
            label = re.sub(r"^/(vision|text)_model/(encoder/)?", "", node.name)
            for t in inputs:
                kind = "scale" if t.name.endswith("_scales") else "q4" if t.data_type == 2 else "f16"
                found.append((label, kind, len(t.raw_data), place(name, t)))
        return found

    def add(name, found):
        """یک تکهٔ پیوسته که همهٔ این وزن‌ها در آن است"""
        start, end = min(f[3] for f in found), max(f[3] + f[2] for f in found)
        parts.append((name, start, end))
        for label, kind, length, at in found:
            lines.append(f"{len(parts) - 1} {label} {kind} {length} {at - start}")

    add(VISION, read(VISION))
    add(TEXT, read(TEXT, {"text_model.embeddings.token_embedding.weight"}))
    _, inside = tensors(WORDS)
    table = inside["text_model.embeddings.token_embedding.weight_quantized"]
    at = place(WORDS, table)
    for first, last in ((0, COMMON), LETTERS):
        parts.append((WORDS, at + first * SIZE, at + last * SIZE))

    header = []
    for number, (name, start, end) in enumerate(parts):
        data = files[name][start:end]
        header.append(f"{name} {start} {end - start} {hashlib.sha256(data).hexdigest()}")
        (folder / f"scene-{number}.bin").write_bytes(data)
    print("\n".join(header))
    (target / "weights.txt").write_text("\n".join(header) + "\n\n" + "\n".join(lines) + "\n")

    vocabulary = json.loads((folder / "tokenizer.json").read_text())["model"]["vocab"]
    kept = {
        i: t for t, i in vocabulary.items()
        if (i < COMMON or LETTERS[0] <= i < LETTERS[1]) and re.fullmatch(r"[▁!-@\[-~]+", t)
    }
    packed = zlib.compress("\n".join(f"{t} {i}" for i, t in sorted(kept.items())).encode(), 9)
    (target / "words.txt.z").write_bytes(packed)
    print(len(kept), "words,", len(packed), "bytes")


if __name__ == "__main__":
    main()
