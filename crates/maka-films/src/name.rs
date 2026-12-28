//! نام فیلم از نام فایل، مثل `The.Matrix.1999.1080p.BluRay.x264`.

/// کلمه‌هایی که بعد از نام فیلم می‌آیند و دربارهٔ فایل‌اند
const TECHNICAL: &[&str] = &[
    "bluray",
    "bdrip",
    "brrip",
    "bdremux",
    "blu",
    "webrip",
    "webdl",
    "web",
    "hdrip",
    "hdtv",
    "dvdrip",
    "dvd",
    "dvdscr",
    "hdcam",
    "hdts",
    "remux",
    "x264",
    "x265",
    "h264",
    "h265",
    "hevc",
    "avc",
    "av1",
    "xvid",
    "divx",
    "10bit",
    "8bit",
    "aac",
    "ac3",
    "eac3",
    "dts",
    "truehd",
    "atmos",
    "ddp5",
    "dd5",
    "hdr",
    "hdr10",
    "sdr",
    "uhd",
    "4k",
    "imax",
    "proper",
    "repack",
    "extended",
    "unrated",
    "remastered",
    "uncut",
    "dubbed",
    "dual",
    "multi",
    "farsi",
    "persian",
    "subbed",
    "softsub",
    "hardsub",
    "sub",
    "complete",
    "yts",
    "yify",
    "rarbg",
    "nf",
    "amzn",
    "dsnp",
    "دوبله",
    "زیرنویس",
    "فارسی",
    "کیفیت",
    "سانسور",
    "کامل",
    "دانلود",
];

/// آنچه سایت‌ها پیش از نام فیلم می‌نویسند
const LEADING: &[&str] = &[
    "دانلود",
    "تماشای",
    "پخش",
    "فیلم",
    "سینمایی",
    "سریال",
    "انیمیشن",
    "انیمه",
    "مستند",
    "کارتون",
    "movie",
    "film",
    "download",
    "www",
];

/// نام سایت‌های فیلم؛ `Film2Movie` و مانندش
const SITES: &[&str] = &[
    "film2movie",
    "film2media",
    "digimoviez",
    "mobomovies",
    "filmkade",
    "filmkio",
    "filmkhor",
    "avamovie",
    "donyayeserial",
    "bia2movies",
    "nightmovie",
    "uptvs",
    "hastidl",
    "zarfilm",
    "tinymoviez",
    "valamovie",
    "doostihaa",
    "subsmovies",
    "aiofilm",
    "iranfilm",
    "filmgir",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guess {
    pub title: String,
    pub year: Option<u16>,
    pub series: bool,
}

impl Guess {
    /// همین حدس و بعد با کلمه‌های کمتر؛ گاهی چیزی ناآشنا به نام چسبیده است.
    pub(crate) fn shorter(self) -> impl Iterator<Item = Guess> {
        let words = self.title.split(' ').count();
        // نام کوتاه یا سال‌دار دقیق است و کوتاه کردنش فیلم دیگری را می‌آورد.
        let least = if self.year.is_some() { words } else { 2 };
        let least = least.min(words);
        (least..=words).rev().map(move |count| Guess {
            title: self
                .title
                .split(' ')
                .take(count)
                .collect::<Vec<_>>()
                .join(" "),
            ..self.clone()
        })
    }

    /// همین حدس بدون نام سایت، شماره یا «دانلود فیلم» در آغاز نام
    pub(crate) fn without_leading(&self) -> Option<Guess> {
        let words: Vec<&str> = self.title.split(' ').collect();
        let mut from = 0;
        let mut year = self.year;
        while let Some(word) = words.get(from) {
            let lower = word.to_lowercase();
            let site = lower.trim_start_matches('@');
            let first_year = (year.is_none() && from == 0)
                .then(|| as_year(word))
                .flatten();
            let number = word.len() <= 3 && word.bytes().all(|b| b.is_ascii_digit());
            let number = number
                || lower.len() > 7
                    && lower
                        .strip_prefix("tt")
                        .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
            let known = LEADING.contains(&&*lower) || SITES.contains(&site);
            let ending = from > 0
                && [
                    "com", "net", "org", "ir", "asia", "co", "info", "in", "tv", "xyz", "site",
                ]
                .contains(&&*lower)
                && !LEADING[..10].contains(&words[from - 1]);
            if first_year.is_some() {
                year = first_year;
            } else if !(known || number || ending || word.starts_with('@') || *word == "-") {
                break;
            }
            from += 1;
        }
        let title = words[from..].join(" ");
        (from > 0 && !key(&title).is_empty()).then_some(Guess {
            title,
            year,
            series: self.series,
        })
    }
}

/// نام فیلم، سال و سریال بودن آن از نام فایل (بدون پسوند) یا پوشه
pub fn guess(name: &str) -> Option<Guess> {
    /// نام فایل‌هایی که هیچ چیز نمی‌گویند
    const NOTHING: &[&str] = &["movie", "film", "video", "فیلم", "ویدیو", "ویدئو"];
    let mut plain = String::new();
    let mut depth = 0;
    for c in name.chars() {
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' => depth = (depth - 1).max(0),
            _ if depth > 0 => {}
            '.' | '_' | '(' | ')' | '+' => plain.push(' '),
            '-' | '–' | '—' => plain.push_str(" - "),
            c => plain.push(c),
        }
    }
    let words: Vec<&str> = plain.split_whitespace().collect();
    let mut end = words.len();
    let mut series = false;
    for (i, word) in words.iter().enumerate() {
        let lower = word.to_lowercase();
        let next = words.get(i + 1).copied().unwrap_or("");
        let numbered = next.starts_with(|c: char| c.is_numeric());
        let part = matches!(lower.as_str(), "season" | "episode" | "فصل" | "قسمت");
        if is_episode(&lower) || part && (numbered || lower == "فصل") {
            (end, series) = (i, true);
            break;
        }
        if i > 0 && (TECHNICAL.contains(&lower.as_str()) || is_height(&lower)) {
            end = i;
            break;
        }
    }
    // آخرین سال، تا «2012» و «1917» که خودشان نام فیلم‌اند گم نشوند.
    let last = words.len().min(end + 1);
    let year = (1..last).rev().find_map(|i| Some((i, as_year(words[i])?)));
    if let Some((i, _)) = year {
        end = end.min(i);
    }
    let title = words[..end].join(" ");
    let title = title.trim_matches(|c: char| c == '-' || c.is_whitespace());
    let plain = key(title);
    if plain.is_empty() || NOTHING.contains(&&*plain) {
        return None;
    }
    Some(Guess {
        title: title.to_owned(),
        year: year.map(|(_, year)| year),
        series,
    })
}

fn as_year(word: &str) -> Option<u16> {
    let digits: String = word.chars().map(plain_letter).collect();
    let year = digits.parse().ok()?;
    match year {
        _ if digits.len() != 4 => None,
        1900..2100 => Some(year),
        // سال خورشیدی فیلم‌های ایرانی
        1310..1420 => Some(year + 621),
        _ => None,
    }
}

fn is_height(word: &str) -> bool {
    let digits = word.trim_end_matches(['p', 'i']);
    digits.len() < word.len() && digits.len() >= 3 && digits.bytes().all(|b| b.is_ascii_digit())
}

/// `s01e02`، `s01`، `e01` یا `1x02`
fn is_episode(word: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = word.strip_prefix('s') {
        let (season, episode) = rest.split_once('e').unwrap_or((rest, "1"));
        let first = episode.split(['e', '-']).next().unwrap_or("");
        return digits(season) && season.len() <= 2 && digits(first);
    }
    let number = word.strip_prefix("ep").or(word.strip_prefix('e'));
    if number.is_some_and(|n| digits(n) && matches!(n.len(), 2 | 3)) {
        return true;
    }
    word.split_once('x')
        .is_some_and(|(s, e)| digits(s) && s.len() <= 2 && digits(e) && e.len() == 2)
}

/// نام ساده‌شده: فقط حرف و رقم، بی‌تفاوت به بزرگی حرف، لهجه و فاصله
pub(crate) fn key(name: &str) -> String {
    let name = name.to_lowercase().replace('&', " and ");
    let name = name.strip_prefix("the ").unwrap_or(&name);
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .map(plain_letter)
        .collect()
}

/// نام بدون «Chapter» و «Part» و با شمارهٔ معمولی: `John Wick 4` همان `John Wick: Chapter 4` است.
pub(crate) fn loose_key(name: &str) -> String {
    let name = name.to_lowercase().replace('&', " ");
    let words = name.split(|c: char| !c.is_alphanumeric() && c != '\'');
    words
        .filter_map(|word| match word {
            "the" | "a" | "an" | "and" | "chapter" | "part" | "volume" | "vol" | "episode"
            | "movie" | "film" => None,
            "ii" => Some("2"),
            "iii" => Some("3"),
            "iv" => Some("4"),
            "vi" => Some("6"),
            "vii" => Some("7"),
            "viii" => Some("8"),
            word => Some(word),
        })
        .map(key)
        .collect()
}

/// همخوان‌های یک نام، تا «زخم کاری» با `Zakhm Kari` یکی شود
pub(crate) fn consonants(name: &str) -> String {
    let mut name = name.to_lowercase();
    for (latin, one) in [
        ("x", "ks"),
        ("kh", "ḵ"),
        ("sh", "š"),
        ("ch", "č"),
        ("gh", "q"),
        ("zh", "ž"),
    ] {
        name = name.replace(latin, one);
    }
    let mut out = String::new();
    for c in name.chars() {
        let c = if "ḵščž".contains(c) {
            c
        } else {
            plain_letter(c)
        };
        let plain = match c {
            'خ' => 'ḵ',
            'ش' => 'š',
            'چ' => 'č',
            'ق' | 'غ' => 'q',
            'ژ' => 'ž',
            'ز' | 'ذ' | 'ض' | 'ظ' => 'z',
            'س' | 'ص' | 'ث' => 's',
            'ت' | 'ط' => 't',
            'ب' => 'b',
            'پ' => 'p',
            'ج' => 'j',
            'د' => 'd',
            'ر' => 'r',
            'ف' => 'f',
            'ک' | 'c' => 'k',
            'گ' => 'g',
            'ل' => 'l',
            'م' => 'm',
            'ن' => 'n',
            // مصوت‌ها و حرف‌هایی که در فینگلیش گاهی نوشته نمی‌شوند
            'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'h' | 'v' | 'w' | '\'' => continue,
            c if c.is_ascii_alphanumeric() || "ḵščž".contains(c) => c,
            _ => continue,
        };
        if !out.ends_with(plain) {
            out.push(plain);
        }
    }
    out
}

/// چند حرف باید عوض، کم، زیاد یا جابه‌جا شود؛ بیشتر از `most` شمرده نمی‌شود.
pub(crate) fn distance(one: &[char], other: &[char], most: usize) -> Option<usize> {
    if one.len().abs_diff(other.len()) > most {
        return None;
    }
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=other.len()).collect();
    for i in 1..=one.len() {
        let mut row = vec![i];
        for j in 1..=other.len() {
            let change = usize::from(one[i - 1] != other[j - 1]);
            let mut best = (last[j - 1] + change).min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && one[i - 1] == other[j - 2] && one[i - 2] == other[j - 1] {
                best = best.min(before[j - 2] + 1);
            }
            row.push(best);
        }
        if row.iter().min().is_none_or(|least| *least > most) {
            return None;
        }
        before = std::mem::replace(&mut last, row);
    }
    last.last().copied().filter(|d| *d <= most)
}

pub(crate) fn plain_letter(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'ī' | 'ı' => 'i',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ś' | 'š' | 'ş' => 's',
        'ź' | 'ż' | 'ž' => 'z',
        'ğ' => 'g',
        'ł' => 'l',
        'ř' => 'r',
        'ي' | 'ى' => 'ی',
        'ك' => 'ک',
        'أ' | 'إ' | 'آ' => 'ا',
        'ة' | 'ۀ' => 'ه',
        '۰'..='۹' => char::from(b'0' + (c as u32 - '۰' as u32) as u8),
        c => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str) -> (String, Option<u16>, bool) {
        let g = guess(name).unwrap();
        (g.title, g.year, g.series)
    }

    #[test]
    fn a_title_ends_where_the_file_talk_begins() {
        let is = |name, title: &str, year, series| {
            assert_eq!(read(name), (title.to_owned(), year, series), "{name}");
        };
        is(
            "The.Matrix.1999.1080p.BluRay",
            "The Matrix",
            Some(1999),
            false,
        );
        is("2012.2009.720p", "2012", Some(2009), false);
        is(
            "Blade.Runner.2049.2017.HDR",
            "Blade Runner 2049",
            Some(2017),
            false,
        );
        is("Up 1080p", "Up", None, false);
        is("Dark S01E03 WEBRip", "Dark", None, true);
        is(
            "House.of.Cards.2013.S01E01",
            "House of Cards",
            Some(2013),
            true,
        );
        is("Friends 1x05", "Friends", None, true);
        is("شهرزاد قسمت 3", "شهرزاد", None, true);
        is("Spider-Man (2002)", "Spider - Man", Some(2002), false);
        assert_eq!(guess("[group]"), None);
        assert_eq!(guess("S01E01"), None);
    }

    #[test]
    fn spelling_differences_do_not_matter() {
        assert_eq!(key("Spider - Man"), key("Spiderman"));
        assert_eq!(key("Amélie"), key("AMELIE"));
        assert_eq!(key("The Fast & the Furious"), key("fast and the furious"));
        assert_eq!(key("پدرخواندۀ ۲"), key("پدرخوانده 2"));
    }
}
