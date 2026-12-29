#!/usr/bin/env python3
"""ساختن فهرست بازیگران فیلم‌های films.txt.z از ویکی‌داده (CC0).

استفاده: python3 cast.py پوشهٔ‌کار ../data/cast.txt.z
پوشهٔ کار همان است که build.py ساخته و همان نسخه‌ای که films.txt.z از رویش درآمده است.

خروجی سه بخش دارد که با سطر «#» جدا می‌شوند: برای هر فیلم یک سطر با شمارهٔ بازیگرها در
مبنای ۳۶، بعد نام بازیگرها، و بعد نام فارسی و نام فایل تصویرشان در ویکی‌انبار (جدا با Tab).
"""

import collections
import concurrent.futures
import pathlib
import re
import sys
import urllib.parse
import zlib

import build

# معروف‌ترها؛ بیشتر از این هم دانلود را طولانی می‌کند و هم اشتباه را بیشتر.
MOST = 24
DIGITS = "0123456789abcdefghijklmnopqrstuvwxyz"


def text(cell):
    if not cell.startswith('"'):
        return ""
    value = cell[1:].rsplit('"', 1)[0].replace('\\"', '"')
    return re.sub(r"\s+", " ", value).strip()


def in_parts(items, size, ask):
    parts = [items[i:i + size] for i in range(0, len(items), size)]
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for rows in pool.map(lambda part: ask(" ".join(f"wd:{i}" for i in part)), parts):
            yield from rows


def casts(films):
    return in_parts(films, 300, lambda ids: build.ask(
        f"SELECT ?f ?p ?n WHERE {{ VALUES ?f {{ {ids} }} ?f wdt:P161 ?p. "
        "?p wdt:P31 wd:Q5; wikibase:sitelinks ?n }"))


def people(ids):
    label = lambda name, lang: (
        f'OPTIONAL {{ ?p rdfs:label ?{name}. FILTER(lang(?{name})="{lang}") }}')
    return in_parts(ids, 400, lambda ids: build.ask(
        f"SELECT ?p ?en ?mul ?fa ?i WHERE {{ VALUES ?p {{ {ids} }} "
        f"{label('en', 'en')} {label('mul', 'mul')} {label('fa', 'fa')} "
        "OPTIONAL { ?p wdt:P18 ?i } }"))


def short(number):
    digits = ""
    while True:
        number, last = divmod(number, 36)
        digits = DIGITS[last] + digits
        if not number:
            return digits


def main():
    work, target = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    films = [f["id"] for f in build.understand(*build.gather(work))]
    known, cast = {}, collections.defaultdict(set)
    for film, person, links in build.saved(work / "cast.tsv", lambda: casts(films)):
        person = build.item(person)
        known[person] = int(re.sub(r"\D", "", links.split("^")[0]))
        cast[build.item(film)].add(person)
    best = lambda ids: sorted(ids, key=lambda p: (-known[p], p))
    cast = {film: best(ids)[:MOST] for film, ids in cast.items()}
    wanted = best({p for ids in cast.values() for p in ids})

    faces = {}
    for row in build.saved(work / "people.tsv", lambda: people(wanted)):
        person, english, any_language, persian, image = (row + [""] * 5)[:5]
        name = text(english) or text(any_language) or text(persian)
        picture = urllib.parse.unquote(image.strip("<>").rsplit("/", 1)[-1])
        faces.setdefault(build.item(person), (name, text(persian), picture))
    wanted = [p for p in wanted if faces.get(p, ("",))[0]]
    number = {p: i for i, p in enumerate(wanted)}
    lines = [" ".join(short(number[p]) for p in cast.get(f, ()) if p in number) for f in films]
    names = [faces[p][0] for p in wanted]
    others = ["\t".join(faces[p][1:]).rstrip("\t") for p in wanted]
    data = zlib.compress("\n".join(lines + ["#"] + names + ["#"] + others).encode(), 9)
    target.write_bytes(data)
    pictures = sum(bool(faces[p][2]) for p in wanted)
    print(sum(map(bool, lines)), "films,", len(wanted), "people,", pictures, "pictures,",
          sum(bool(faces[p][1]) for p in wanted), "Persian names,", len(data), "bytes")


if __name__ == "__main__":
    main()
