#!/usr/bin/env python3
"""ساختن فهرست فیلم‌ها از ویکی‌داده (CC0) و حساب کردن فیلم‌های شبیه هر کدام.

استفاده: python3 build.py پوشهٔ‌کار ../data/films.txt.z
پاسخ‌های ویکی‌داده در پوشهٔ کار می‌ماند تا اجرای بعدی دوباره نپرسد.

هر سطر خروجی یک فیلم است، از معروف‌ترین، با ستون‌های جداشده با Tab:
نام، سال، f یا s (فیلم یا سریال)، ژانرها، نام فارسی، نام‌های دیگر با «|»، پیشنهادها.
پیشنهاد شمارهٔ سطر فیلم دیگر است و «*» یعنی کارگردان یکی است.
"""

import collections
import concurrent.futures
import math
import multiprocessing
import pathlib
import re
import sys
import time
import urllib.parse
import urllib.request
import zlib

ENDPOINT = "https://query.wikidata.org/sparql"
FILMS = "Q11424 Q202866 Q24862 Q506240 Q29168811 Q18011172 Q17517379 Q20650540 Q226730"
SERIES = "Q5398426 Q1259759 Q63952888 Q117467246 Q526877 Q21191270"
ANIMATED = set("Q202866 Q117467246 Q63952888 Q29168811 Q20650540".split())
# چند زبان ویکی‌پدیا مقاله دارند؛ فیلم کمتر شناخته‌شده به کار پیشنهاد نمی‌آید.
KNOWN = 12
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
                rows = ask(
                    f"SELECT ?f WHERE {{ ?f wdt:P31 wd:{one}; wikibase:sitelinks ?n. "
                    f"FILTER(?n >= {KNOWN}) }}"
                )
                for row in rows:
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
            "name": name, "persian": labels.get("fa", ""), "year": min(years),
            "kind": kinds[key], "known": known, "marks": len(marks),
            "good": (sum(marks) + 0.62 * 2) / (len(marks) + 2)
            + min(len(fact["P166"]), 6) * 0.012 + 0.03 * math.log(known / KNOWN + 1),
            "traits": genres | topics, "genres": genres & set(GENRES),
            "makers": {item(v) for p in ("P57", "P170") for v in fact[p]} - {None},
            "saga": {item(v) for v in fact["P179"]} - {None},
            "lands": {item(v) for v in fact["P495"]} - {None},
            "animated": "animation" in genres or any(item(v) in ANIMATED for v in fact["P31"]),
            "others": {re.sub(r'^"|"(@[\w-]+)?$', "", v) for p in ("other", "P1476") for v in fact[p]},
        })
    films.sort(key=lambda f: (-f["known"], f["name"], f["year"]))
    return films


def worthy(film):
    if film["traits"] & UNWANTED or not film["genres"]:
        return False
    if film["kind"] == "f":
        return film["good"] >= 0.70 and film["known"] >= 22 and film["marks"] >= 1
    return film["good"] >= 0.655 and film["known"] >= 28 and (film["marks"] or film["known"] >= 45)


def call_rank(number):
    return rank(number)


def suggest(films, only=None):
    count = collections.Counter(t for f in films for t in f["traits"])
    rare = {t: math.log(len(films) / n) for t, n in count.items() if n >= 4}
    weight = {t: (r * (0.6 if t[0] == "#" else 1)) ** 2 for t, r in rare.items()}
    broad = {g: max(0.5, rare.get(g, 0.5)) for g in GENRES}
    for film in films:
        film["size"] = math.sqrt(sum(weight.get(t, 0) for t in film["traits"])) or 1
    good = [(i, f) for i, f in enumerate(films) if worthy(f)]
    title = lambda f: f["name"].split(":")[0].lower()

    def ranked_for(number):
        film = films[number]
        own = sum(broad[g] for g in film["genres"])
        # وقتی فقط یک ژانر نوشته شده، سال و کشور بیشتر از هر چیز سبک را نشان می‌دهند. سریال هم
        # بیشتر از فیلم به کشور و سال خودش بسته است.
        plain = len(film["genres"]) < 2 or film["kind"] == "s"
        era, land = (0.34, 0.30) if plain else (0.16, 0.10)
        # ژانر اضافهٔ فیلم دیگر وقتی ایراد است که ژانرهای این فیلم کامل نوشته شده باشد.
        alike = 0.25 if len(film["genres"]) < 2 else 0.42
        ranked = []
        for i, other in good:
            if (
                i == number or not own
                or other["kind"] != film["kind"] or other["animated"] != film["animated"]
                or other["saga"] & film["saga"] or title(other) == title(film)
                or ("documentary" in film["genres"]) != ("documentary" in other["genres"])
                or ("sitcom" in film["traits"]) != ("sitcom" in other["traits"])
            ):
                continue
            shared = sum(broad[g] for g in film["genres"] & other["genres"])
            if shared / own < 0.3:
                continue
            every = sum(broad[g] for g in film["genres"] | other["genres"])
            close = sum(weight.get(t, 0) for t in film["traits"] & other["traits"])
            score = (
                0.45 * close / (film["size"] * other["size"])
                + alike * shared / every
                + era * math.exp(-abs(film["year"] - other["year"]) / 12)
                + land * bool(film["lands"] & other["lands"])
                - 0.20 * (abs(film["year"] - other["year"]) > 35)
                + 0.12 * bool(film["makers"] & other["makers"])
            )
            score *= 0.85 + 1.2 * (min(other["good"], 0.95) - 0.7)
            score *= 1 + 0.2 * math.log(other["known"] / 20)
            # کمتر از نصف ژانرها مشترک است: فقط وقتی که پیشنهاد بهتری نمانده باشد.
            ranked.append((shared / own >= 0.5, score, i))
        ranked.sort(reverse=True)
        chosen, makers, sagas, names = [], collections.Counter(), set(), set()
        for _, _, i in ranked:
            other = films[i]
            if (
                any(makers[m] >= 2 for m in other["makers"])
                or other["saga"] & sagas or title(other) in names
            ):
                continue
            makers.update(other["makers"])
            sagas |= other["saga"]
            names.add(title(other))
            chosen.append(f"{i}{'*' if film['makers'] & other['makers'] else ''}")
            if len(chosen) == MOST:
                break

        return chosen

    # هر پردازه یک کپی از فهرست را از پدرش به ارث می‌برد.
    global rank
    rank = ranked_for
    with multiprocessing.get_context("fork").Pool() as pool:
        wanted = [n for n, f in enumerate(films) if only is None or f["name"] in only]
        for number, chosen in zip(wanted, pool.imap(call_rank, wanted, chunksize=50)):
            films[number]["next"] = chosen


def main():
    work, target = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    work.mkdir(parents=True, exist_ok=True)
    films = understand(*gather(work))
    suggest(films)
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
