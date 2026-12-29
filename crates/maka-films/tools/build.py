#!/usr/bin/env python3
"""ساختن فهرست فیلم‌ها از ویکی‌داده (CC0) و حساب کردن فیلم‌های شبیه هر کدام.

استفاده: python3 build.py پوشهٔ‌کار ../data/films.txt.z
پاسخ‌های ویکی‌داده در پوشهٔ کار می‌ماند تا اجرای بعدی دوباره نپرسد. شباهت داستان‌ها از
stories.py می‌آید: یک بار build.py (برای گرفتن فهرست)، بعد stories.py، و دوباره build.py.

هر سطر خروجی یک فیلم است، از معروف‌ترین، با ستون‌های جداشده با Tab:
نام، سال، f یا s (فیلم یا سریال)، ژانرها، نام فارسی، نام‌های دیگر با «|»، پیشنهادها.
پیشنهاد شمارهٔ سطر فیلم دیگر است و «*» یعنی کارگردان یکی است.
"""

import collections
import concurrent.futures
import math
import pathlib
import re
import sys
import time
import urllib.parse
import urllib.request
import zlib

import numpy as np

ENDPOINT = "https://query.wikidata.org/sparql"
FILMS = "Q11424 Q202866 Q24862 Q506240 Q29168811 Q18011172 Q17517379 Q20650540 Q226730"
SERIES = "Q5398426 Q1259759 Q63952888 Q117467246 Q526877 Q21191270"
ANIMATED = set("Q202866 Q117467246 Q63952888 Q29168811 Q20650540".split())
# چند زبان ویکی‌پدیا مقاله دارند. فیلم تازه هنوز مقالهٔ کمی دارد ولی بیشتر دیده می‌شود؛ این‌ها
# فقط باید شناخته شوند و پیشنهاد نمی‌شوند (نگاه کنید به worthy).
KNOWN = 6
FRESH, SINCE = 3, 2018
FAMOUS = 12
PROPERTIES = "P136 P57 P170 P444 P577 P580 P921 P179 P495 P31 P166 P1476".split()

GENRES = [
    "science fiction", "drama", "comedy", "action", "thriller", "romance", "crime", "fantasy",
    "horror", "adventure", "biography", "musical", "war", "mystery", "children", "historical",
    "family", "western", "documentary", "spy", "superhero", "noir", "sport", "teen", "political",
]
STYLES = [
    "heist", "martial arts", "psychological", "animation", "supernatural", "epic", "slasher",
    "police", "detective", "gothic", "erotic", "zombie", "vampire", "space", "coming-of-age",
    "disaster", "apocalyptic", "dystopia", "melodrama", "lgbt", "anthology", "medical", "legal",
    "black comedy", "monster",
]
MEANS = {
    "slasher": "horror", "vampire": "horror", "zombie": "horror", "sitcom": "comedy",
    "black comedy": "comedy", "gangster": "crime", "heist": "crime", "police": "crime",
    "detective": "mystery", "neo-noir": "noir", "peplum": "historical", "samurai": "historical",
    "cyberpunk": "science fiction", "space opera": "science fiction", "martial arts": "action",
    "vigilante": "action", "coming-of-age": "drama", "docudrama": "drama", "children": "family",
}
UNWANTED = {
    "pornographic", "sexploitation", "exploitation", "erotic", "softcore", "hardcore",
    "rape and revenge", "erotic thriller", "sex comedy", "propaganda",
}
MOST = 10
JAPAN = "Q17"
# ژانرها و سبک‌هایی که از روی متن هر فیلم حدس زده می‌شوند.
MOODS = GENRES + [
    "heist", "martial arts", "psychological", "supernatural", "epic", "slasher", "detective",
    "zombie", "vampire", "space", "coming-of-age", "disaster", "dystopia", "melodrama",
    "black comedy", "sitcom", "monster", "anthology", "medical", "legal", "animation",
]


def ask(query):
    data = urllib.parse.urlencode({"query": query}).encode()
    headers = {"Accept": "text/tab-separated-values", "User-Agent": "film-list-builder/1.0"}
    for wait in (5, 10, 20, 40, None):
        try:
            request = urllib.request.Request(ENDPOINT, data=data, headers=headers)
            answer = urllib.request.urlopen(request, timeout=75).read().decode()
            if "Exception" in answer[-3000:]:
                raise OSError("the answer was cut")
            return [line.split("\t") for line in answer.split("\n")[1:] if line]
        except OSError as error:
            print("wikidata:", error, file=sys.stderr)
            if wait is None:
                raise
            time.sleep(wait)


def item(cell):
    return cell[1:-1].rsplit("/", 1)[1] if "/entity/Q" in cell else None


def saved(path, make):
    if not path.exists():
        path.write_text("\n".join("\t".join(row) for row in make()))
    return [line.split("\t") for line in path.read_text().split("\n") if line]


def gather(work):
    def listed():
        kinds = {}
        for kind, types in (("f", FILMS), ("s", SERIES)):
            for one in types.split():
                old = f"FILTER(?n >= {KNOWN})"
                new = (
                    f"wdt:P577|wdt:P580 ?d FILTER(?n >= {FRESH} && ?n < {KNOWN} "
                    f'&& ?d >= "{SINCE}-01-01T00:00:00Z"^^xsd:dateTime)'
                )
                for some in (f". {old}", f"; {new}"):
                    for row in ask(
                        f"SELECT DISTINCT ?f WHERE {{ ?f wdt:P31 wd:{one}; "
                        f"wikibase:sitelinks ?n{some} }}"
                    ):
                        kinds.setdefault(item(row[0]), kind)
        return kinds.items()

    kinds = dict(saved(work / "ids.tsv", listed))
    ids = list(kinds)

    def details(start):
        some = " ".join("wd:" + i for i in ids[start : start + 250])
        wanted = " ".join("wdt:" + p for p in PROPERTIES)
        return saved(
            work / f"facts-{start}.tsv",
            lambda: ask(f"""SELECT ?f ?p ?o WHERE {{ VALUES ?f {{ {some} }}
                {{ VALUES ?p {{ {wanted} wikibase:sitelinks }} ?f ?p ?o }}
                UNION {{ ?f rdfs:label ?o. BIND("label" AS ?p) FILTER(LANG(?o) IN ("en", "fa", "mul")) }}
                UNION {{ ?f skos:altLabel ?o. BIND("other" AS ?p) FILTER(LANG(?o) = "en") }} }}"""),
        )

    facts = collections.defaultdict(lambda: collections.defaultdict(list))
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        for rows in pool.map(details, range(0, len(ids), 250)):
            for film, name, value in rows:
                name = re.split(r"[/#]", name.strip('<>"'))[-1]
                facts[item(film)][name].append(value)

    used = collections.Counter(
        item(v) for f in facts.values() for p in ("P136", "P921") for v in f.get(p, [])
    )
    words = sorted(i for i, n in used.items() if i and n >= 4)

    def named():
        for start in range(0, len(words), 400):
            some = " ".join("wd:" + i for i in words[start : start + 400])
            for row in ask(
                f"SELECT ?f ?l WHERE {{ VALUES ?f {{ {some} }} ?f rdfs:label ?l "
                'FILTER(LANG(?l) IN ("en", "mul")) }'
            ):
                yield item(row[0]), re.sub(r'^"|"@\w+$', "", row[1])

    return kinds, facts, dict(saved(work / "words.tsv", named))


def styles(label):
    """«science fiction horror film» را به ژانرهای جدا و خود ترکیب می‌شکند."""
    text = label.lower()
    for old, new in (
        ("sci-fi", "science fiction"), ("romantic", "romance"), ("biographical", "biography"),
        ("period drama", "historical drama"), ("espionage", "spy"), ("children's", "children"),
        ("sword-and-sandal", "peplum"), ("dystopian", "dystopia"), ("animated", "animation"),
        ("post-apocalyptic", "apocalyptic"), ("sports", "sport"), ("lgbtq", "lgbt"),
        ("-related", ""), ("science fiction", "sciencefic"),
    ):
        text = text.replace(old, new)
    text = re.sub(
        r"\b(television|tv|anime and manga|anime|manga|films?|series|program(me)?s?|fiction"
        r"|genre|cinema|theatre|on)\b", " ", text,
    )
    text = " ".join(text.replace("sciencefic", "science fiction").split())
    found = {text} if text else set()
    for one in GENRES + STYLES:
        if re.search(rf"(?<![\w-]){re.escape(one)}(?![\w-])", text):
            found.add(one)
    return found | {MEANS[one] for one in found if one in MEANS}


def scores(values):
    """نمره‌ها به شکل «8.7/10»، «83%» یا «3/4» نوشته شده‌اند."""
    for value in values:
        match = re.fullmatch(r"([\d.,]+)\s*(?:%|/\s*(\d+))", value.strip('"'))
        if match:
            try:
                number = float(match[1].replace(",", "."))
            except ValueError:
                continue
            whole = float(match[2] or 100)
            if whole >= 4 and number <= whole:
                yield number / whole


def understand(kinds, facts, words):
    films = []
    for key, fact in facts.items():
        labels = {}
        for value in fact["label"]:
            text, _, language = value.rpartition("@")
            labels[language] = text.strip('"')
        name = labels.get("en") or labels.get("mul")
        years = [int(v[1:5]) for p in ("P577", "P580") for v in fact[p] if re.match(r'"\d{4}-', v)]
        if not name or not years:
            continue
        genres = set()
        for value in fact["P136"]:
            genres |= styles(words.get(item(value), ""))
        # موضوع هم بخشی از سبک است، ولی با ژانر هم‌نام قاطی نشود.
        topics = {"#" + words[item(v)] for v in fact["P921"] if item(v) in words}
        marks = list(scores(fact["P444"]))
        known = int(re.sub(r"\D.*", "", fact["sitelinks"][0].strip('"')))
        films.append({
            "id": key, "name": name, "persian": labels.get("fa", ""), "year": min(years),
            "kind": kinds[key], "known": known, "marks": len(marks),
            "good": (sum(marks) + 0.62 * 2) / (len(marks) + 2)
            + min(len(fact["P166"]), 6) * 0.012 + 0.03 * math.log(known / FAMOUS + 1),
            "traits": genres | topics, "genres": genres & set(GENRES),
            "makers": {item(v) for p in ("P57", "P170") for v in fact[p]} - {None},
            "saga": {item(v) for v in fact["P179"]} - {None},
            "lands": {item(v) for v in fact["P495"]} - {None},
            # نوع خود اثر قطعی است؛ ژانر به فیلم زندهٔ پر از جلوه هم داده شده است.
            "animated": any(item(v) in ANIMATED for v in fact["P31"])
            or (None if "animation" in genres else False),
            "others": {re.sub(r'^"|"(@[\w-]+)?$', "", v) for p in ("other", "P1476") for v in fact[p]},
        })
    films.sort(key=lambda f: (-f["known"], f["name"], f["year"]))
    return films


def worthy(film):
    if film["traits"] & UNWANTED or not film["genres"]:
        return False
    if film["kind"] == "f":
        return film["good"] >= 0.66 and film["known"] >= 22 and film["marks"] >= 1
    # انیمه‌ها در ویکی‌داده کمتر نمره دارند.
    if film["animated"] and JAPAN in film["lands"]:
        return film["good"] >= 0.62 and film["known"] >= 20
    return film["good"] >= 0.655 and film["known"] >= 28 and (film["marks"] or film["known"] >= 45)


def stories(work, films):
    """بردار معرفی و داستان هر فیلم؛ فیلم بی‌مقاله صفر می‌ماند."""
    place = {film["id"]: i for i, film in enumerate(films)}
    found = [np.zeros((len(films), 384), "f4") for _ in range(2)]
    for path in sorted(work.glob("stories-*.npz")):
        data = np.load(path)
        some = [(row, place[i]) for row, i in enumerate(data["ids"].tolist()) if i in place]
        rows, places = (list(n) for n in zip(*some))
        for vectors, name in zip(found, ("lead", "plot")):
            vectors[places] = data[name][rows]
    told = found[0].any(axis=1)
    for vectors in found:
        # آنچه بین همهٔ فیلم‌ها مشترک است شباهت نیست.
        vectors[told] -= vectors[told].mean(axis=0)
        vectors[told] /= np.linalg.norm(vectors[told], axis=1, keepdims=True)
    return found, told


def moods(films, vectors, told):
    """ژانر نوشته‌شده ناقص است؛ متن فیلم‌های دیگر نشان می‌دهد جایش چه باید باشد."""
    written = np.array([[t in f["traits"] for t in MOODS] for f in films], "f4")
    text = np.hstack([*vectors, np.ones((len(films), 1), "f4")])
    known = told & np.array([bool(f["genres"]) for f in films])
    sure = text[known]
    learned = np.linalg.solve(sure.T @ sure + 3 * np.eye(sure.shape[1]), sure.T @ written[known])
    guessed = np.clip(text @ learned, 0, 1) * told[:, None]
    rare = np.sqrt(np.log(1 / written[known].mean(axis=0)))
    drawn = guessed[:, MOODS.index("animation")]
    for film, looks_drawn in zip(films, drawn):
        # آواتار انیمیشن نیست، ولی پدینگتون نیمی زنده و نیمی نقاشی است و با هر دو می‌آید (None).
        if film["animated"] is None and looks_drawn < 0.06:
            film["animated"] = False
    guessed /= np.maximum(guessed.max(axis=1, keepdims=True), 0.05)
    mood = (0.6 * guessed + 0.4 * written) * rare
    return mood / np.maximum(np.linalg.norm(mood, axis=1, keepdims=True), 1e-6)


def same_name(one, other):
    """«احضار» و «احضار ۲» دنبالهٔ هم‌اند، حتی اگر در ویکی‌داده نوشته نشده باشد."""
    one, other = sorted((one["name"].lower(), other["name"].lower()), key=len)
    return other.split(":")[0] == one.split(":")[0] or re.match(
        re.escape(one) + r" (\d|[ivx]+\b|super\b|z\b)", other
    )


def suggest(films, work):
    vectors, told = stories(work, films)
    mood = moods(films, vectors, told)
    good = [i for i, f in enumerate(films) if worthy(f)]
    row = {film: n for n, film in enumerate(good)}

    # فیلم‌هایی که به همه شبیه‌اند نباید همه‌جا پیشنهاد شوند.
    crowded = [np.sort(v[good] @ v[good].T, axis=0)[-60:].mean(axis=0) for v in vectors]

    count = collections.Counter(t for f in films for t in f["traits"])
    weight = {
        t: math.log(len(films) / n) * (0.6 if t[0] == "#" else 1)
        for t, n in count.items() if n >= 4
    }
    column = {t: i for i, t in enumerate(weight)}

    def traits(film):
        found = np.zeros(len(column), "f4")
        for trait in film["traits"] & weight.keys():
            found[column[trait]] = weight[trait]
        return found / (np.linalg.norm(found) or 1)

    good_traits = np.array([traits(films[i]) for i in good])

    # خواننده‌ها از مقالهٔ کدام فیلم به کدام فیلم رفته‌اند
    place = {film["id"]: i for i, film in enumerate(films)}
    visits, total = collections.defaultdict(collections.Counter), collections.Counter()
    for one, other, number in rows_of(work / "flows.tsv"):
        one, other = place.get(one), place.get(other)
        if one is not None and other is not None and one != other:
            for a, b in ((one, other), (other, one)):
                visits[a][b] += int(number)
                total[a] += int(number)

    def column_of(value):
        return np.array([value(films[i]) for i in good])

    years = column_of(lambda f: f["year"])
    worth = column_of(lambda f: 2 * (min(f["good"], 0.95) - 0.7) + 0.4 * math.log(f["known"] / 20))
    kinds = column_of(lambda f: f["kind"])
    drawn, alive = (column_of(lambda f: f["animated"] is not no) for no in (False, True))
    japanese = column_of(lambda f: JAPAN in f["lands"])
    factual = column_of(lambda f: "documentary" in f["genres"])
    genres = column_of(lambda f: [g in f["genres"] for g in GENRES]).astype("f4")
    owners = {name: collections.defaultdict(list) for name in ("lands", "makers")}
    for n, i in enumerate(good):
        for name, rows in owners.items():
            for one in films[i][name]:
                rows[one].append(n)

    def same(name, film):
        found = np.zeros(len(good))
        for one in film[name]:
            found[owners[name].get(one, [])] = 1
        return found

    for number, film in enumerate(films):
        film["next"] = []
        if not film["genres"] and not told[number]:
            continue
        near = []
        for vector, crowd in zip(vectors, crowded):
            close = vector[good] @ vector[number] - crowd / 2
            near.append((close - close.mean()) / (close.std() or 1) * told[number])
        both = np.zeros(len(good))
        for other, times in visits[number].items():
            if other in row:
                both[row[other]] = min(math.sqrt(times / math.sqrt(total[number] * total[other])), 0.4)
        own = np.array([g in film["genres"] for g in GENRES], "f4")
        common = genres @ own
        shared = common / np.maximum(1, genres.sum(axis=1) + own.sum() - common)
        score = (
            0.45 * near[0] + 0.5 * near[1]
            + 4 * (mood[good] @ mood[number]) + 0.8 * (good_traits @ traits(film)) + 0.6 * shared
            + 2 * both + 0.6 * np.exp(-np.abs(years - film["year"]) / 12)
            + (0.3 if told[number] else 1.2) * same("lands", film)
            + 0.4 * same("makers", film)
            + 1.5 * (film["animated"] is True and japanese == (JAPAN in film["lands"])) + worth
        )
        wrong = (
            (kinds != film["kind"]) | ~(alive if film["animated"] is False else drawn)
            | (factual != ("documentary" in film["genres"]))
        )
        score[wrong] = -np.inf
        chosen, makers, sagas = [], collections.Counter(), set(film["saga"])
        for n in np.argsort(-score)[:200]:
            other = films[good[n]]
            if score[n] == -np.inf or len(chosen) == MOST:
                break
            if (
                good[n] == number or other["saga"] & sagas or same_name(film, other)
                or any(same_name(films[i], other) for i in chosen)
                or any(makers[m] >= 2 for m in other["makers"])
            ):
                continue
            makers.update(other["makers"])
            sagas |= other["saga"]
            chosen.append(good[n])
        film["next"] = [
            f"{i}{'*' if film['makers'] & films[i]['makers'] else ''}" for i in chosen
        ]


def rows_of(path):
    return (line.split("\t") for line in path.read_text().split("\n") if line)


def main():
    work, target = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    work.mkdir(parents=True, exist_ok=True)
    films = understand(*gather(work))
    suggest(films, work)
    clean = lambda text: re.sub(r"[\t\n|]+", " ", text).strip()
    lines = []
    for film in films:
        others = {clean(o) for o in film["others"]} - {film["name"], film["persian"], ""}
        lines.append("\t".join((
            clean(film["name"]), str(film["year"]), film["kind"],
            "".join(chr(97 + GENRES.index(g)) for g in sorted(film["genres"], key=GENRES.index)),
            clean(film["persian"]), "|".join(sorted(others)), " ".join(film["next"]),
        )))
    data = zlib.compress("\n".join(lines).encode(), 9)
    target.write_bytes(data)
    print(len(films), "titles,", sum(map(worthy, films)), "worth suggesting,", len(data), "bytes")


if __name__ == "__main__":
    main()
