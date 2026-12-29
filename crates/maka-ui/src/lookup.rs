//! پیدا کردن فیلمی که در فهرست همراه برنامه نیست، در ویکی‌داده.
//!
//! فقط وقتی بیننده دکمه‌اش را بزند، و فقط نام فیلم فرستاده می‌شود. برای تازه کردن فهرست
//! (`refresh.rs`) فقط تاریخ و شمارهٔ فیلم‌های تازه پرسیده می‌شود، نه چیزی از بیننده. آنچه پیدا شود روی همین
//! کامپیوتر می‌ماند و پیشنهادها هم همین‌جا ساخته می‌شوند.

use std::collections::HashMap;
use std::io;
use std::time::Duration;

use maka_films::{Found, Person, guess};
use serde_json::Value;

use crate::who::escaped;

const PLACE: &str = "https://query.wikidata.org/sparql?format=json&query=";
/// فیلم، انیمیشن، فیلم کوتاه، تلویزیونی، …
const FILMS: &str = "Q11424 Q202866 Q24862 Q506240 Q29168811 Q18011172 Q17517379 Q20650540 Q226730";
const SERIES: &str = "Q5398426 Q1259759 Q63952888 Q117467246 Q526877 Q21191270";
const IRAN: &str = "Q794";
/// جواب‌ها کمتر از یک مگابایت‌اند.
const LARGEST: u64 = 8_000_000;
const MOST: usize = 8;
/// بازیگرها و فیلم‌های دیگر سازنده، برای هر فیلم
const MOST_FACTS: usize = 24;
/// فیلم تازه در چند زبان ویکی‌پدیا مقاله داشته باشد؛ مثل `FRESH` در `build.py`
const KNOWN: u8 = 3;

/// فیلمی که شاید منظور بیننده باشد
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub name: String,
    pub persian: String,
    pub year: u16,
    pub series: bool,
}

type Row = HashMap<String, String>;

fn ask(query: &str) -> io::Result<Vec<Row>> {
    let address = format!("{PLACE}{}", escaped(query));
    let once = || rows(&maka_stream::fetch(&address, LARGEST, "film lookup")?);
    // سرور شلوغ گاهی یک بار جواب نمی‌دهد.
    once().or_else(|e| {
        if e.kind() == io::ErrorKind::QuotaExceeded {
            return Err(e);
        }
        eprintln!("lookup: {e}");
        std::thread::sleep(Duration::from_secs(2));
        once()
    })
}

fn rows(answer: &[u8]) -> io::Result<Vec<Row>> {
    let answer: Value = serde_json::from_slice(answer)?;
    let rows = answer["results"]["bindings"].as_array();
    let rows = rows.ok_or_else(|| io::Error::other("not an answer of the query service"))?;
    let read = |row: &Value| {
        let cells = row.as_object().into_iter().flatten();
        cells
            .filter_map(|(name, cell)| Some((name.clone(), cell["value"].as_str()?.to_owned())))
            .collect()
    };
    Ok(rows.iter().map(read).collect())
}

fn cell<'a>(row: &'a Row, name: &str) -> &'a str {
    row.get(name).map_or("", String::as_str)
}

/// `http://www.wikidata.org/entity/Q42` می‌شود `Q42`.
fn last(address: &str) -> &str {
    address.rsplit('/').next().unwrap_or("")
}

fn name(row: &Row) -> &str {
    let names = ["en", "mul", "fa", "any"].map(|language| cell(row, language));
    names.into_iter().find(|n| !n.is_empty()).unwrap_or("")
}

fn number(row: &Row, name: &str) -> u16 {
    cell(row, name).parse().unwrap_or(0)
}

/// جمله‌هایی که یکی پس از دیگری جست‌وجو می‌شوند، تا یکی جواب بدهد.
fn wordings(title: &str) -> Vec<String> {
    let plain: String = title
        .chars()
        .filter(|c| !matches!(c, '\'' | '’'))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let words: Vec<&str> = plain.split_whitespace().take(12).collect();
    let mut few: Vec<&str> = Vec::new();
    for word in &words {
        let lower = word.to_lowercase();
        let empty = ["the", "a", "an", "movie", "film", "part", "chapter", "فیلم"];
        if !empty.contains(&&*lower) && !few.contains(word) {
            few.push(word);
        }
    }
    // «whilstle~» کلمه‌های نزدیک را هم پیدا می‌کند.
    let loose = few.iter().map(|word| {
        let long = word.chars().count() >= 5;
        format!("{word}{}", if long { "~" } else { "" })
    });
    let loose = loose.collect::<Vec<_>>().join(" ");
    let mut all = vec![words.join(" "), few.join(" "), loose];
    all.retain(|w| !w.is_empty());
    all.dedup();
    all
}

fn search_query(words: &str) -> String {
    let kinds: Vec<_> = FILMS.split(' ').chain(SERIES.split(' ')).collect();
    let kinds: Vec<_> = kinds.iter().map(|k| format!("P31={k}")).collect();
    let series: Vec<_> = SERIES.split(' ').map(|k| format!("wd:{k}")).collect();
    format!(
        "SELECT ?f ?en ?mul ?fa ?any ?n (MIN(YEAR(?d)) AS ?year) (SAMPLE(?s) AS ?series) WHERE {{
        SERVICE wikibase:mwapi {{
          bd:serviceParam wikibase:endpoint \"www.wikidata.org\"; wikibase:api \"Search\";
            mwapi:srsearch \"{words} haswbstatement:{}\"; mwapi:srlimit \"40\".
          ?f wikibase:apiOutputItem mwapi:title. }}
        ?f wikibase:sitelinks ?n.
        OPTIONAL {{ ?f wdt:P577|wdt:P580 ?d }}
        OPTIONAL {{ ?f wdt:P31 ?s FILTER(?s IN ({})) }}
        OPTIONAL {{ ?f wdt:P1476 ?any }}
        {}
        }} GROUP BY ?f ?en ?mul ?fa ?any ?n",
        kinds.join("|"),
        series.join(", "),
        labels("?f"),
    )
}

fn labels(of: &str) -> String {
    ["en", "mul", "fa"]
        .map(|l| format!("OPTIONAL {{ {of} rdfs:label ?{l} FILTER(LANG(?{l}) = \"{l}\") }}"))
        .join(" ")
}

/// فیلم‌هایی که نامشان به `title` می‌خورد، نزدیک‌ترین اول
pub fn search(title: &str) -> io::Result<Vec<Candidate>> {
    let known = guess(title);
    let own = known.as_ref().map_or(title, |g| &g.title);
    let year = known.as_ref().and_then(|g| g.year);
    for words in wordings(own) {
        let found = candidates(&ask(&search_query(&words))?, own, year);
        if !found.is_empty() {
            return Ok(found);
        }
    }
    Ok(Vec::new())
}

/// نامی که فقط حرف و رقم دارد، برای مقایسه
fn plain(name: &str) -> String {
    let name = name.to_lowercase();
    let name = name.strip_prefix("the ").unwrap_or(&name);
    name.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn candidates(rows: &[Row], title: &str, year: Option<u16>) -> Vec<Candidate> {
    let title = plain(title);
    let mut found: Vec<(_, Candidate)> = Vec::new();
    for row in rows {
        let one = Candidate {
            id: last(cell(row, "f")).to_owned(),
            name: name(row).to_owned(),
            persian: cell(row, "fa").to_owned(),
            year: number(row, "year"),
            series: !cell(row, "series").is_empty(),
        };
        if one.name.is_empty() || found.iter().any(|(_, f)| f.id == one.id) {
            continue;
        }
        let names = ["en", "mul", "fa", "any"].map(|l| plain(cell(row, l)));
        let same = names.contains(&title);
        let part = names.iter().any(|n| n.contains(&title));
        let dated = year.is_some_and(|y| one.year.abs_diff(y) <= 1);
        let known: i32 = cell(row, "n").parse().unwrap_or(0);
        let place = i32::from(same) * 4 + i32::from(part) * 2 + i32::from(dated) * 3;
        found.push(((-place, -known), one));
    }
    found.sort_by_key(|a| a.0);
    found.truncate(MOST);
    found.into_iter().map(|(_, one)| one).collect()
}

/// یکی از جواب‌ها که بی‌شک خود فیلم است و پرسیدن نمی‌خواهد
pub fn certain<'a>(title: &str, found: &'a [Candidate]) -> Option<&'a Candidate> {
    let known = guess(title);
    let own = plain(known.as_ref().map_or(title, |g| &g.title));
    let year = known.as_ref().and_then(|g| g.year);
    // تنها جواب، با همان نام و چیزی بیشتر: «Batman: Knightfall Part 2: Knightquest»
    if let [only] = found
        && own.chars().count() >= 8
        && plain(&only.name).starts_with(&own)
        && year.is_none_or(|y| only.year == 0 || only.year.abs_diff(y) <= 1)
    {
        return Some(only);
    }
    let same = |c: &&Candidate| {
        let named = [&c.name, &c.persian].iter().any(|n| plain(n) == own);
        named && year.is_none_or(|y| c.year.abs_diff(y) <= 1)
    };
    let mut same = found.iter().filter(same);
    let first = same.next()?;
    // بی‌سال، دو فیلم هم‌نام را فقط بیننده می‌تواند جدا کند.
    same.next().is_none().then_some(first)
}

/// ژانر، کشور و بازیگران
fn facts_query(ids: &str) -> String {
    format!(
        "SELECT ?f ?k ?o ?en ?mul ?fa ?x ?n WHERE {{
        VALUES ?f {{ {ids} }}
        {{ ?f wdt:P136 ?o. BIND(\"genre\" AS ?k) }}
        UNION {{ ?f wdt:P495 ?o. BIND(\"land\" AS ?k) }}
        UNION {{ ?f wdt:P161 ?o. ?o wikibase:sitelinks ?n.
          OPTIONAL {{ ?o wdt:P18 ?x }} BIND(\"actor\" AS ?k) }}
        {} }}",
        labels("?o")
    )
}

/// فیلم‌های دیگر سازنده‌ها؛ جدا از [`facts_query`]، چون با هم چند برابر طول می‌کشند.
fn same_query(ids: &str) -> String {
    format!(
        "SELECT ?f (\"same\" AS ?k) ?o ?en ?mul ?fa ?x ?n WHERE {{
        {{ SELECT ?f ?o ?n (MIN(YEAR(?d)) AS ?x) WHERE {{
          hint:Query hint:optimizer \"None\". VALUES ?f {{ {ids} }}
          ?f wdt:P57|wdt:P170 ?m. ?o wdt:P57|wdt:P170 ?m. FILTER(?o != ?f)
          ?o wikibase:sitelinks ?n. FILTER(?n >= 6)
          ?o wdt:P577|wdt:P580 ?d. }} GROUP BY ?f ?o ?n }}
        {} }}",
        labels("?o")
    )
}

fn is_id(id: &str) -> bool {
    let digits = id.strip_prefix('Q').unwrap_or("");
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// ژانر، سازنده و بازیگران چند فیلم، به همان ترتیب
pub fn facts(films: &[Candidate]) -> io::Result<Vec<Found>> {
    if films.is_empty() || !films.iter().all(|f| is_id(&f.id)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let ids: Vec<_> = films.iter().map(|f| format!("wd:{}", f.id)).collect();
    let ids = ids.join(" ");
    let mut of: HashMap<String, Vec<Row>> = HashMap::new();
    let mut rows = ask(&facts_query(&ids))?;
    rows.extend(ask(&same_query(&ids))?);
    for row in rows {
        of.entry(last(cell(&row, "f")).to_owned())
            .or_default()
            .push(row);
    }
    let read = |film| understood(film, of.get(&film.id).map_or(&[], Vec::as_slice));
    Ok(films.iter().map(read).collect())
}

fn fresh_query(since: &str, series: bool) -> String {
    let (kinds, date) = if series {
        (SERIES, "P580")
    } else {
        (FILMS, "P577")
    };
    let kinds: Vec<_> = kinds.split(' ').map(|k| format!("wd:{k}")).collect();
    // اول تاریخ، بعد نوع: با ترتیب دلخواه سرور، همین پرسش به جای چند ثانیه تمام نمی‌شود.
    format!(
        "SELECT ?f ?en ?mul ?fa ?n ?year WHERE {{
        {{ SELECT ?f ?n (MIN(YEAR(?e)) AS ?year) WHERE {{
          hint:Query hint:optimizer \"None\".
          ?f wdt:{date} ?d. hint:Prior hint:rangeSafe true.
          FILTER(?d >= \"{since}T00:00:00Z\"^^xsd:dateTime) FILTER(?d <= NOW())
          ?f wikibase:sitelinks ?n. FILTER(?n >= {KNOWN})
          ?f wdt:P31 ?t. VALUES ?t {{ {} }}
          ?f wdt:{date} ?e. }} GROUP BY ?f ?n }}
        {} }} ORDER BY DESC(?n)",
        kinds.join(" "),
        labels("?f"),
    )
}

/// فیلم‌ها و سریال‌هایی که از `since` (مثل `2026-01-01`) به بعد آمده‌اند، معروف‌ترین اول
pub fn fresh(since: &str) -> io::Result<Vec<Candidate>> {
    let first: u16 = since.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0);
    let mut all = Vec::new();
    for series in [false, true] {
        all.extend(released(&ask(&fresh_query(since, series))?, first, series));
    }
    Ok(all)
}

/// نمایش دوبارهٔ فیلم‌های قدیمی هم تاریخ تازه دارد؛ سال اول فیلم مهم است.
fn released(rows: &[Row], first: u16, series: bool) -> Vec<Candidate> {
    let films = rows.iter().map(|row| Candidate {
        id: last(cell(row, "f")).to_owned(),
        name: name(row).to_owned(),
        persian: cell(row, "fa").to_owned(),
        year: number(row, "year"),
        series,
    });
    films
        .filter(|f| f.year >= first && !f.name.is_empty() && is_id(&f.id))
        .collect()
}

fn understood(film: &Candidate, rows: &[Row]) -> Found {
    let of = |kind: &str| -> Vec<&Row> {
        let mut some: Vec<_> = rows.iter().filter(|r| cell(r, "k") == kind).collect();
        some.sort_by_key(|r| std::cmp::Reverse(cell(r, "n").parse().unwrap_or(0_u32)));
        // چند تصویر یا چند نام از یک نفر
        let mut seen: Vec<&str> = Vec::new();
        some.retain(|r| {
            let id = cell(r, "o");
            let new = !seen.contains(&id) && !name(r).is_empty();
            seen.push(id);
            new
        });
        some.truncate(MOST_FACTS);
        some
    };
    let person = |row: &Row| {
        let picture = unescaped(last(cell(row, "x")));
        Person {
            name: name(row).to_owned(),
            persian: cell(row, "fa").to_owned(),
            picture: (!picture.is_empty()).then_some(picture),
        }
    };
    Found {
        id: film.id.clone(),
        name: film.name.clone(),
        persian: film.persian.clone(),
        year: film.year,
        series: film.series,
        iranian: rows
            .iter()
            .any(|r| cell(r, "k") == "land" && last(cell(r, "o")) == IRAN),
        genres: of("genre")
            .into_iter()
            .map(|r| name(r).to_owned())
            .collect(),
        same_maker: of("same")
            .into_iter()
            .map(|r| (name(r).to_owned(), number(r, "x")))
            .collect(),
        cast: of("actor").into_iter().map(person).collect(),
    }
}

fn unescaped(text: &str) -> String {
    let mut out = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = after.get(..2).filter(|_| *first == b'%');
        let code = code.and_then(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok());
        out.push(code.unwrap_or(*first));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cells: &[(&str, &str)]) -> Row {
        cells
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    #[test]
    fn a_name_is_tried_in_easier_wordings() {
        assert_eq!(
            wordings("Attack On Titan: The Movie \"The Last Attack\""),
            [
                "Attack On Titan The Movie The Last Attack",
                "Attack On Titan Last",
                "Attack~ On Titan~ Last"
            ]
        );
        assert_eq!(wordings("پوست شیر"), ["پوست شیر"]);
        assert!(wordings("\"}").is_empty());
    }

    #[test]
    fn the_right_film_comes_first() {
        let rows = [
            row(&[
                ("f", "x/Q1"),
                ("en", "Whistle Stop"),
                ("n", "9"),
                ("year", "1946"),
            ]),
            row(&[
                ("f", "x/Q2"),
                ("en", "Whistle"),
                ("n", "2"),
                ("year", "2026"),
            ]),
            row(&[
                ("f", "x/Q2"),
                ("en", "Whistle"),
                ("n", "2"),
                ("year", "2026"),
            ]),
            row(&[
                ("f", "x/Q3"),
                ("en", "Bird Box"),
                ("n", "42"),
                ("year", "2018"),
            ]),
            row(&[("f", "x/Q4"), ("n", "42")]),
        ];
        let found = candidates(&rows, "Whistle", Some(2025));
        let ids: Vec<_> = found.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["Q2", "Q1", "Q3"]);
        assert_eq!(certain("Whistle.2025.1080p", &found).unwrap().id, "Q2");
        assert_eq!(certain("Whistle.1999.1080p", &found), None);
        let twins = [found[0].clone(), found[0].clone()];
        assert_eq!(certain("Whistle", &twins), None);
        let longer = Candidate {
            name: "Whistle Down: The Return".into(),
            ..found[0].clone()
        };
        assert!(certain("Whistle.Down.2026", &[longer]).is_some());
    }

    #[test]
    fn an_answer_becomes_a_film() {
        let answer = r#"{"results":{"bindings":[
            {"k":{"value":"genre"},"o":{"value":"e/Q9"},"en":{"value":"horror film"}},
            {"k":{"value":"land"},"o":{"value":"e/Q794"}},
            {"k":{"value":"actor"},"o":{"value":"e/Q5"},"en":{"value":"A"},"n":{"value":"3"}},
            {"k":{"value":"actor"},"o":{"value":"e/Q6"},"en":{"value":"B"},"fa":{"value":"ب"},
             "n":{"value":"30"},"x":{"value":"http://c/Special:FilePath/B%20%28b%29.jpg"}},
            {"k":{"value":"same"},"o":{"value":"e/Q7"},"mul":{"value":"C"},"x":{"value":"2001"}}
        ]}}"#;
        let film = Candidate {
            id: "Q1".into(),
            name: "Film".into(),
            persian: String::new(),
            year: 2020,
            series: false,
        };
        let found = understood(&film, &rows(answer.as_bytes()).unwrap());
        assert!(found.iranian);
        assert_eq!(found.genres, ["horror film"]);
        assert_eq!(found.same_maker, [("C".to_owned(), 2001)]);
        assert_eq!(found.cast[0].picture.as_deref(), Some("B (b).jpg"));
        assert_eq!(found.cast[1].name, "A");
        assert!(rows(b"{}").is_err());
        let bad = Candidate {
            id: "Q1 }".into(),
            ..film
        };
        assert!(facts(&[bad]).is_err());
    }

    #[test]
    fn old_films_shown_again_are_not_new() {
        let one = |id, year| row(&[("f", id), ("en", "A"), ("year", year)]);
        let rows = [
            one("x/Q1", "2026"),
            one("x/Q2", "1999"),
            row(&[("f", "x/Q3")]),
        ];
        let found = released(&rows, 2026, false);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "Q1");
    }
}
