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
}

/// نام فیلم، سال و سریال بودن آن از نام فایل (بدون پسوند) یا پوشه
pub fn guess(name: &str) -> Option<Guess> {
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
    if key(title).is_empty() {
        return None;
    }
    Some(Guess {
        title: title.to_owned(),
        year: year.map(|(_, year)| year),
        series,
    })
}

fn as_year(word: &str) -> Option<u16> {
    let year = word.parse().ok()?;
    (word.len() == 4 && (1900..2100).contains(&year)).then_some(year)
}

fn is_height(word: &str) -> bool {
    let digits = word.trim_end_matches(['p', 'i']);
    digits.len() < word.len() && digits.len() >= 3 && digits.bytes().all(|b| b.is_ascii_digit())
}

/// `s01e02`، `s01` یا `1x02`
fn is_episode(word: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = word.strip_prefix('s') {
        let (season, episode) = rest.split_once('e').unwrap_or((rest, "1"));
        let first = episode.split(['e', '-']).next().unwrap_or("");
        return digits(season) && season.len() <= 2 && digits(first);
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

fn plain_letter(c: char) -> char {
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
