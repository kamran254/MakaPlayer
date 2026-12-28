//! پیشنهاد فیلم‌های خوب شبیه فیلم در حال پخش، بدون اینترنت.
//!
//! فهرست فیلم‌ها از ویکی‌داده (CC0) با `tools/build.py` ساخته و همراه برنامه می‌آید؛ پس نام
//! هیچ فیلمی به جایی فرستاده نمی‌شود.

mod name;

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

pub use name::{Guess, guess};

static DATA: &[u8] = include_bytes!("../data/films.txt.z");

/// به همان ترتیبی که `build.py` می‌نویسد
const GENRES: [&str; 25] = [
    "علمی‌تخیلی",
    "درام",
    "کمدی",
    "اکشن",
    "هیجان‌انگیز",
    "عاشقانه",
    "جنایی",
    "فانتزی",
    "ترسناک",
    "ماجراجویی",
    "زندگی‌نامه",
    "موزیکال",
    "جنگی",
    "معمایی",
    "کودکان",
    "تاریخی",
    "خانوادگی",
    "وسترن",
    "مستند",
    "جاسوسی",
    "ابرقهرمانی",
    "نوآر",
    "ورزشی",
    "نوجوان",
    "سیاسی",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Film {
    pub name: String,
    pub persian: String,
    pub year: u16,
    pub series: bool,
    /// ژانرهای اصلی، به فارسی
    pub genres: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub film: Film,
    pub same_maker: bool,
}

/// فهرست بازشده؛ چند مگابایت است و فقط هنگام نیاز ساخته می‌شود.
pub struct Films {
    text: String,
    lines: Vec<Range<usize>>,
    /// از نام ساده‌شده به شمارهٔ سطرها، معروف‌ترین اول
    names: HashMap<String, Vec<u32>>,
}

impl Films {
    pub fn load() -> Self {
        let data = miniz_oxide::inflate::decompress_to_vec_zlib(DATA).unwrap_or_default();
        Self::read(String::from_utf8(data).unwrap_or_default())
    }

    fn read(text: String) -> Self {
        let mut lines = Vec::new();
        let mut names: HashMap<String, Vec<u32>> = HashMap::new();
        let mut from = 0;
        for line in text.split('\n') {
            let number = lines.len() as u32;
            lines.push(from..from + line.len());
            from += line.len() + 1;
            let column: Vec<_> = line.split('\t').collect();
            let all = column.first().into_iter().chain(column.get(4));
            let others = column.get(5).into_iter().flat_map(|o| o.split('|'));
            for one in all.copied().chain(others) {
                let known = names.entry(name::key(one)).or_default();
                if known.last() != Some(&number) {
                    known.push(number);
                }
            }
        }
        names.remove("");
        Self { text, lines, names }
    }

    fn column(&self, film: usize, column: usize) -> &str {
        let line = self.lines.get(film).map_or("", |l| &self.text[l.clone()]);
        line.split('\t').nth(column).unwrap_or("")
    }

    fn film(&self, number: usize) -> Film {
        let genres = self.column(number, 3).bytes();
        Film {
            name: self.column(number, 0).to_owned(),
            persian: self.column(number, 4).to_owned(),
            year: self.year(number),
            series: self.is_series(number),
            genres: genres
                .filter_map(|g| GENRES.get(usize::from(g.wrapping_sub(b'a'))).copied())
                .collect(),
        }
    }

    fn year(&self, film: usize) -> u16 {
        self.column(film, 1).parse().unwrap_or(0)
    }

    fn is_series(&self, film: usize) -> bool {
        self.column(film, 2) == "s"
    }

    fn find(&self, guess: &Guess) -> Option<usize> {
        let known = self.names.get(&name::key(&guess.title))?;
        let known = || known.iter().map(|n| *n as usize);
        let fits = |n: &usize| match guess.year {
            // سال پخش در کشورهای مختلف گاهی یکی فرق دارد. سال یک سریال سال همان فصل است.
            Some(year) if guess.series => self.year(*n) <= year + 1,
            Some(year) => self.year(*n).abs_diff(year) <= 1,
            None => true,
        };
        known()
            .find(|n| fits(n) && self.is_series(*n) == guess.series)
            .or_else(|| known().find(fits))
    }

    /// فیلمی که این نام‌ها دربارهٔ آن است؛ نام‌های اول مهم‌ترند.
    pub fn recognize<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Option<usize> {
        let guesses = names.into_iter().filter_map(guess);
        guesses.flat_map(Guess::shorter).find_map(|g| self.find(&g))
    }

    /// فیلمی که این فایل آن است. نام پوشه وقتی به کار می‌آید که نام فایل چیزی نگوید (مثل
    /// `S01E02.mkv`) یا خود پوشه با سال نوشته شده باشد؛ پوشهٔ «Downloads» فیلم نیست.
    pub fn of_file(&self, file: &Path) -> Option<usize> {
        let name = |path: &Path| path.file_name()?.to_str().map(str::to_owned);
        let stem = file.file_stem()?.to_str()?;
        let own = guess(stem);
        let vague = own.as_ref().is_none_or(|g| g.series);
        if let Some(film) = self.recognize([stem]) {
            return Some(film);
        }
        let mut folders = file.ancestors().skip(1).take(2).filter_map(name);
        folders.find_map(|folder| {
            let dated = guess(&folder).is_some_and(|g| g.year.is_some() || g.series);
            (vague || dated).then(|| self.recognize([folder.as_str()]))?
        })
    }

    /// فیلمی که بیننده نامش را نوشته است
    pub fn search(&self, words: &str) -> Option<usize> {
        // بین فیلم و سریال هم‌نام، آن که معروف‌تر است؛ ترتیب فهرست همین است.
        let known = self.names.get(&name::key(words)).and_then(|k| k.first());
        known
            .map(|n| *n as usize)
            .or_else(|| self.recognize([words]))
    }

    pub fn get(&self, film: usize) -> Film {
        self.film(film)
    }

    pub fn like(&self, film: usize) -> Vec<Suggestion> {
        let next = self.column(film, 6).split(' ');
        next.filter_map(|one| {
            let number = one.trim_end_matches('*').parse().ok()?;
            Some(Suggestion {
                film: self.film(number),
                same_maker: one.ends_with('*'),
            })
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_films_are_recognized_from_messy_names() {
        let films = Films::load();
        assert!(films.lines.len() > 20_000);
        for (file, name, year) in [
            (
                "The.Matrix.1999.1080p.BluRay.x264-GROUP",
                "The Matrix",
                1999,
            ),
            (
                "Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1",
                "Dune: Part Two",
                2024,
            ),
            ("1917.2019.BluRay", "1917", 2019),
            ("[YTS] Parasite (2019) [1080p]", "Parasite", 2019),
            ("Amelie 2001 Farsi Dubbed", "Amélie", 2001),
            ("جدایی نادر از سیمین", "A Separation", 2011),
            ("Breaking.Bad.S02E05.720p", "Breaking Bad", 2008),
            ("Inception", "Inception", 2010),
        ] {
            let found = films.recognize([file]).map(|n| films.get(n));
            let found = found.map(|f| (f.name, f.year));
            assert_eq!(found, Some((name.to_owned(), year)), "{file}");
        }
        for file in ["VID_20240101_120000", "movie", "Lecture 4 physics", ""] {
            assert_eq!(films.recognize([file]), None, "{file}");
        }
    }

    #[test]
    fn a_folder_helps_only_when_the_file_says_nothing() {
        let films = Films::load();
        let name = |path: &str| films.of_file(Path::new(path)).map(|n| films.get(n).name);
        let is = |path, title: &str| assert_eq!(name(path).as_deref(), Some(title), "{path}");
        is("/tv/Breaking Bad/Season 2/S02E05.mkv", "Breaking Bad");
        is("/films/Inception (2010)/ab12-video.mkv", "Inception");
        assert_eq!(name("/home/Taxi Driver/birthday party.mp4"), None);
    }

    #[test]
    fn suggestions_are_of_the_same_kind_and_genre() {
        let films = Films::load();
        for (words, series) in [
            ("the godfather", false),
            ("پدرخوانده", false),
            ("friends", true),
        ] {
            let film = films.search(words).unwrap();
            let own = films.get(film);
            assert_eq!(own.series, series, "{words}");
            let like = films.like(film);
            assert!(like.len() >= 8, "{words}: {}", like.len());
            for one in like {
                assert_eq!(one.film.series, series);
                assert_ne!(one.film.name, own.name);
                assert!(one.film.genres.iter().any(|g| own.genres.contains(g)));
            }
        }
    }
}
