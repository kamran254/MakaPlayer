#!/usr/bin/env python3
"""داستان و معرفی هر فیلم، تبدیل‌شده به بردار، برای سنجیدن شباهت حال و هوای فیلم‌ها.

استفاده: python3 stories.py پوشهٔ‌کار پوشهٔ‌مدل [شماره از چند]
پوشهٔ کار همان پوشهٔ build.py است و باید یک بار با آن پر شده باشد. پوشهٔ مدل model.onnx و
tokenizer.json مدل bge-small-en-v1.5 (مجوز MIT) را دارد. حدود ۱۴ گیگابایت خوانده می‌شود ولی فقط
مقالهٔ فیلم‌ها روی دیسک می‌ماند.

منبع‌ها: متن ویکی‌پدیای انگلیسی (CC BY-SA) و آمار رفت‌وآمد بین مقاله‌ها (Clickstream، CC0).
فقط بردارها حساب می‌شود و هیچ متنی وارد برنامه نمی‌شود. نتیجه: stories-N.npz و flows.tsv
"""

import collections
import concurrent.futures
import gzip
import json
import pathlib
import re
import sys
import urllib.parse
import urllib.request

import numpy as np

import build

ARTICLES = (
    "https://huggingface.co/datasets/NeuML/wikipedia-20260401/resolve/main/train/"
    "data-{:05}-of-00049.arrow"
)
FLOWS = "https://dumps.wikimedia.org/other/clickstream/{0}/clickstream-enwiki-{0}.tsv.gz"
MONTHS = ("2025-02", "2026-04", "2026-06")

PLOT = re.compile(
    r"^(plot|premise|synopsis|story|plot summary|plot synopsis|overview|series overview|setting"
    r"|summary|storyline|segments|concept|format)\b.{0,20}$", re.I,
)
CAST = re.compile(
    r"^(cast|main cast|voice cast|characters|cast and characters|main|starring|cast & characters)"
    r"\b.{0,20}$", re.I,
)
HEAD = re.compile(r"^[A-Z][^.,;:!?]{1,48}$")


def titles(work):
    """نام مقالهٔ انگلیسی هر فیلم"""
    ids = [row[0] for row in build.saved(work / "ids.tsv", list)]

    def some(start):
        values = " ".join("wd:" + i for i in ids[start : start + 400])
        return build.ask(
            f"SELECT ?f ?a WHERE {{ VALUES ?f {{ {values} }} ?a schema:about ?f; "
            "schema:isPartOf <https://en.wikipedia.org/> }"
        )

    def all_of_them():
        with concurrent.futures.ThreadPoolExecutor(3) as pool:
            for rows in pool.map(some, range(0, len(ids), 400)):
                for film, page in rows:
                    page = urllib.parse.unquote(page.strip("<>").split("/wiki/", 1)[1])
                    yield build.item(film), page

    return {page: film for film, page in build.saved(work / "titles.tsv", all_of_them)}


def articles(work, pages, number):
    import pyarrow

    path = work / f"articles-{number:02}.gz"
    if not path.exists():
        names = {page.replace("_", " "): film for page, film in pages.items()}
        part = path.with_suffix(".part")
        with urllib.request.urlopen(ARTICLES.format(number)) as source, gzip.open(part, "wt") as out:
            for batch in pyarrow.ipc.open_stream(source):
                for row, title in enumerate(batch.column(2).to_pylist()):
                    if title in names:
                        text = batch.column(3)[row].as_py()
                        out.write(json.dumps([names[title], title, text]) + "\n")
        part.rename(path)
    return [json.loads(line) for line in gzip.open(path, "rt")]


def flows(work, pages):
    def read():
        count = collections.Counter()
        for month in MONTHS:
            with urllib.request.urlopen(FLOWS.format(month)) as source:
                for line in gzip.open(source, "rt", encoding="utf8", errors="replace"):
                    row = line.rstrip("\n").split("\t")
                    if len(row) == 4 and row[0] in pages and row[1] in pages:
                        count[pages[row[0]], pages[row[1]]] += int(row[3])
        return ((a, b, str(n)) for (a, b), n in count.items())

    build.saved(work / "flows.tsv", read)


def sections(text):
    found, name, after_blank = {"": []}, "", True
    for line in text.split("\n"):
        line = line.rstrip()
        if after_blank and HEAD.match(line) and len(line.split()) < 8:
            name, after_blank = line, False
            found.setdefault(name, [])
            continue
        if line.strip():
            found[name].append(line.strip())
        after_blank = not line.strip()
    return found


def lead_and_plot(text):
    """نام شخصیت‌ها از داستان حذف می‌شود تا هم‌نام بودن، شباهت به حساب نیاید."""
    parts = sections(text)
    lead, plot, names = " ".join(parts[""]), "", set()
    for name, lines in parts.items():
        if name and PLOT.match(name) and len(plot) < 200:
            plot = " ".join(lines)
        if name and CAST.match(name):
            for line in lines:
                actor, _, role = line.partition(" as ")
                some = (role or actor)[:60] + " " + actor[:40]
                names.update(re.findall(r"\b[A-Z][\w'’-]+", some))
    kept = " ".join(w for w in plot.split() if re.sub(r"('s|’s)?\W*$", "", w) not in names)
    return lead, kept or lead


def embedder(folder):
    import onnxruntime
    from tokenizers import Tokenizer

    options = onnxruntime.SessionOptions()
    options.intra_op_num_threads = 1
    model = onnxruntime.InferenceSession(str(folder / "model.onnx"), options)
    words = Tokenizer.from_file(str(folder / "tokenizer.json")).compile()

    def embed(texts, longest):
        ids = [words.encode(t[: longest * 7]).ids[:longest] for t in texts]
        order = sorted(range(len(ids)), key=lambda i: len(ids[i]))
        out = np.zeros((len(ids), 384), "f4")
        for start in range(0, len(ids), 16):
            some = order[start : start + 16]
            width = max(len(ids[i]) for i in some)
            tokens = np.array([ids[i] + [0] * (width - len(ids[i])) for i in some], "i8")
            mask = np.array([[1] * len(ids[i]) + [0] * (width - len(ids[i])) for i in some], "i8")
            feed = {"input_ids": tokens, "attention_mask": mask, "token_type_ids": tokens * 0}
            got = model.run(None, feed)[0][:, 0]
            out[some] = got / np.linalg.norm(got, axis=1, keepdims=True)
        return out

    return embed


def main():
    work, model = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    number, count = (int(n) for n in sys.argv[3].split("/")) if len(sys.argv) > 3 else (0, 1)
    pages = titles(work)
    flows(work, pages)
    films = [film for shard in range(49) for film in articles(work, pages, shard)][number::count]
    embed = embedder(model)
    leads, plots = zip(*(lead_and_plot(text) for _, _, text in films))
    ids = np.array([film for film, _, _ in films])
    np.savez(work / f"stories-{number}.npz", ids=ids, lead=embed(leads, 96), plot=embed(plots, 320))


if __name__ == "__main__":
    main()
