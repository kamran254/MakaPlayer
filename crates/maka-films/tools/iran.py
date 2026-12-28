#!/usr/bin/env python3
"""افزودن فیلم‌ها و سریال‌های ایرانی به فهرستی که build.py و cast.py ساخته‌اند.

استفاده: python3 iran.py پوشهٔ‌کار ../data/films.txt.z ../data/cast.txt.z

بیشتر فیلم‌های ایرانی فقط در ویکی‌پدیای فارسی مقاله دارند و از مرز شهرت build.py رد
نمی‌شوند. این‌ها به انتهای هر دو فهرست می‌روند تا شمارهٔ سطرهای قبلی عوض نشود. ستون هشتم
سطرشان «i» است و پیشنهادهایشان هم ایرانی: با ژانر، سازنده، بازیگر و سال نزدیک. ستون هشتم
فیلم‌های ایرانیِ فهرست اصلی «j» می‌شود تا با نام فینگلیش هم پیدا شوند.
"""

import collections
import math
import pathlib
import re
import sys
import zlib

import build
import cast as actors

IRAN = "Q794"
MOST_ACTORS = 16


def answers(work):
    types = " ".join("wd:" + t for t in f"{build.FILMS} {build.SERIES}".split())
    rows = build.saved(work / "iran-ids.tsv", lambda: (
        (build.item(row[0]), build.item(row[1])) for row in build.ask(
            f"SELECT DISTINCT ?f ?t WHERE {{ VALUES ?t {{ {types} }} ?f wdt:P495 wd:{IRAN}; "
            "wdt:P31 ?t; wikibase:sitelinks ?n FILTER(?n >= 1) }")))
    kinds = {}
    for film, kind in rows:
        kinds[film] = "s" if kind in build.SERIES.split() or kinds.get(film) == "s" else "f"
    ids = list(kinds)
    wanted = " ".join("wdt:" + p for p in build.PROPERTIES)
    facts = collections.defaultdict(lambda: collections.defaultdict(list))
    rows = build.saved(work / "iran-facts.tsv", lambda: list(actors.in_parts(
        ids, 250, lambda some: build.ask(f"""SELECT ?f ?p ?o WHERE {{ VALUES ?f {{ {some} }}
            {{ VALUES ?p {{ {wanted} wikibase:sitelinks }} ?f ?p ?o }}
            UNION {{ ?f rdfs:label ?o. BIND("label" AS ?p) FILTER(LANG(?o) IN ("en", "fa", "mul")) }}
            UNION {{ ?f skos:altLabel ?o. BIND("other" AS ?p) FILTER(LANG(?o) IN ("en", "fa")) }} }}"""))))
    for film, name, value in rows:
        facts[build.item(film)][re.split(r"[/#]", name.strip('<>"'))[-1]].append(value)
    genres = sorted({build.item(v) for f in facts.values() for v in f["P136"]} - {None})
    words = dict(build.saved(work / "iran-words.tsv", lambda: (
        (build.item(row[0]), actors.text(row[1])) for row in build.ask(
            f"SELECT ?f ?l WHERE {{ VALUES ?f {{ {' '.join('wd:' + g for g in genres)} }} "
            '?f rdfs:label ?l FILTER(LANG(?l) = "en") }'))))
    played = collections.defaultdict(dict)
    for film, person, links in build.saved(
            work / "iran-cast.tsv", lambda: list(actors.casts(ids))):
        played[build.item(film)][build.item(person)] = int(re.sub(r"\D.*", "", links.strip('"')))
    everyone = sorted({p for some in played.values() for p in some})
    people = {}
    for row in build.saved(work / "iran-people.tsv", lambda: list(actors.people(everyone))):
        person, english, any_language, persian, image = (row + [""] * 5)[:5]
        name = actors.text(english) or actors.text(any_language) or actors.text(persian)
        picture = actors.urllib.parse.unquote(image.strip("<>").rsplit("/", 1)[-1])
        people.setdefault(build.item(person), (name, actors.text(persian), picture))
    return kinds, facts, words, played, people


def understand(kinds, facts, words, played):
    films = []
    for key, fact in facts.items():
        labels = {}
        for value in fact["label"]:
            text, _, language = value.rpartition("@")
            labels[language] = clean(text.strip('"'))
        persian = labels.get("fa", "")
        name = labels.get("en") or labels.get("mul") or bare(persian)
        if not name:
            continue
        years = [int(v[1:5]) for p in ("P577", "P580") for v in fact[p] if re.match(r'"\d{4}-', v)]
        genres = set()
        for value in fact["P136"]:
            genres |= build.styles(words.get(build.item(value), "")) & set(build.GENRES)
        marks = list(build.scores(fact["P444"]))
        known = int(re.sub(r"\D.*", "", fact["sitelinks"][0].strip('"')))
        films.append({
            "id": key, "name": name, "persian": persian, "year": min(years, default=0),
            "kind": kinds[key], "known": known, "genres": genres,
            "makers": {build.item(v) for p in ("P57", "P170") for v in fact[p]} - {None},
            "cast": set(played[key]),
            "worth": 0.5 * math.log(known) + 0.15 * min(len(fact["P166"]), 6)
            + (2 * (sum(marks) / len(marks) - 0.65) if marks else 0),
            "others": {clean(re.sub(r'^"|"(@[\w-]+)?$', "", v))
                       for p in ("other", "P1476") for v in fact[p]},
        })
    films.sort(key=lambda f: (-f["known"], f["name"], f["year"], f["id"]))
    return films


def clean(text):
    return re.sub(r"[\t\n|]+", " ", text).strip()


def bare(name):
    """«فسیل (فیلم ۱۴۰۱)» بدون پرانتز"""
    return re.sub(r"\s*\(.*\)$", "", name)


def suggest(films, numbers):
    good = [i for i, f in enumerate(films) if f["known"] >= 3 and f["year"]]
    for number, film in enumerate(films):
        ranked = []
        for i in good:
            other = films[i]
            if i == number or other["kind"] != film["kind"] or build.same_name(film, other):
                continue
            if bare(film["persian"]) and bare(film["persian"]) == bare(other["persian"]):
                continue
            both = film["genres"] & other["genres"]
            if film["genres"] and not both:
                continue
            score = 2 * len(both) / max(1, len(film["genres"] | other["genres"])) + other["worth"]
            score += 0.7 * bool(film["makers"] & other["makers"])
            score += 0.35 * min(len(film["cast"] & other["cast"]), 3)
            if film["year"]:
                score += 1.8 * math.exp(-abs(film["year"] - other["year"]) / 8)
            ranked.append((-score, i))
        chosen, makers = [], collections.Counter()
        for _, i in sorted(ranked):
            other = films[i]
            if any(makers[m] >= 2 for m in other["makers"]) or any(
                    build.same_name(films[c], other) for c in chosen):
                continue
            makers.update(other["makers"])
            chosen.append(i)
            if len(chosen) == build.MOST:
                break
        film["next"] = [
            f"{numbers[i]}{'*' if film['makers'] & films[i]['makers'] else ''}" for i in chosen]


def main():
    work, listed, casts = (pathlib.Path(p) for p in sys.argv[1:4])
    old = zlib.decompress(listed.read_bytes()).decode().split("\n")
    old = [line.removesuffix("\tj") for line in old if not line.endswith("\ti")]
    parts = zlib.decompress(casts.read_bytes()).decode().split("\n#\n")
    played_lines, names, others = (part.split("\n") for part in parts)
    played_lines = played_lines[:len(old)]
    assert len(played_lines) == len(old), "cast.txt.z از روی همین فهرست نیست"

    kinds, facts, words, played, people = answers(work)
    films = understand(kinds, facts, words, played)
    place = {}
    for number, line in enumerate(old):
        cells = line.split("\t")
        place.setdefault((cells[0], cells[1]), number)
    numbers, new = [], []
    for film in films:
        number = place.get((film["name"], str(film["year"])))
        if number is None:
            number = len(old) + len(new)
            new.append(film)
        elif number < len(old):
            old[number] = old[number].removesuffix("\tj") + "\tj"
        numbers.append(number)
    suggest(films, numbers)

    known = {(name, *(other + "\t").split("\t")[:2]): i
             for i, (name, other) in enumerate(zip(names, others))}
    lines = []
    for film in new:
        aliases = {bare(film["persian"])} | film["others"]
        aliases -= {film["name"], film["persian"], ""}
        lines.append("\t".join((
            film["name"], str(film["year"] or ""), film["kind"],
            "".join(chr(97 + build.GENRES.index(g))
                    for g in sorted(film["genres"], key=build.GENRES.index)),
            film["persian"], "|".join(sorted(aliases)), " ".join(film["next"]), "i",
        )))
        row = []
        some = played[film["id"]]
        for person in sorted(some, key=lambda p: (-some[p], p))[:MOST_ACTORS]:
            one = people.get(person, ("", "", ""))
            if not one[0]:
                continue
            if one not in known:
                known[one] = len(names)
                names.append(one[0])
                others.append("\t".join(one[1:]).rstrip("\t"))
            row.append(actors.short(known[one]))
        played_lines.append(" ".join(row))
    listed.write_bytes(zlib.compress("\n".join(old + lines).encode(), 9))
    casts.write_bytes(zlib.compress(
        "\n".join(played_lines + ["#"] + names + ["#"] + others).encode(), 9))
    print(len(new), "titles added,", sum(bool(f["next"]) for f in new), "with suggestions,",
          sum(bool(f["genres"]) for f in new), "with a genre,", len(names), "people,",
          listed.stat().st_size, casts.stat().st_size, "bytes")


if __name__ == "__main__":
    main()
