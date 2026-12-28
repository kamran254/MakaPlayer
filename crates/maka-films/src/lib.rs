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
/// بازیگرها، با همان ترتیب فیلم‌ها؛ ساختهٔ `tools/cast.py`
static CAST: &[u8] = include_bytes!("../data/cast.txt.z");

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

/// یکی از بازیگران یک فیلم
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub persian: String,
    /// نام فایل تصویرش در ویکی‌انبار
    pub picture: Option<String>,
}

/// بازیگران فیلم شمارهٔ `film` در [`Films`]، معروف‌ترین اول. فهرست بزرگ هر بار باز و بسته
/// می‌شود تا در حافظه نماند.
pub fn cast(film: usize) -> Vec<Person> {
    let data = miniz_oxide::inflate::decompress_to_vec_zlib(CAST).unwrap_or_default();
    let text = String::from_utf8(data).unwrap_or_default();
    let mut parts = text.split("\n#\n");
    let mut part = || parts.next().unwrap_or("").split('\n');
    let (mut films, names, others) = (part(), part(), part());
    let Some(line) = films.nth(film) else {
        return Vec::new();
    };
    let numbers = line.split(' ').map(|n| usize::from_str_radix(n, 36));
    let wanted: Vec<usize> = numbers.filter_map(Result::ok).collect();
    let mut found: Vec<_> = names
        .zip(others)
        .enumerate()
        .filter_map(|(number, (name, other))| {
            let place = wanted.iter().position(|w| *w == number)?;
            let (persian, picture) = other.split_once('\t').unwrap_or((other, ""));
            let person = Person {
                name: name.to_owned(),
                persian: persian.to_owned(),
                picture: (!picture.is_empty()).then(|| picture.to_owned()),
            };
            Some((place, person))
        })
        .collect();
    found.sort_by_key(|(place, _)| *place);
    found.into_iter().map(|(_, person)| person).collect()
}

/// همخوان‌های نام با نشانهٔ خطش: `~` لاتین و `^` فارسی
fn sound(name: &str) -> String {
    let mark = if name.is_ascii() { '~' } else { '^' };
    format!("{mark}{}", name::consonants(name))
}

/// فهرست بازشده؛ چند مگابایت است و فقط هنگام نیاز ساخته می‌شود.
pub struct Films {
    text: String,
    lines: Vec<Range<usize>>,
    /// از نام ساده‌شده به شمارهٔ سطرها، معروف‌ترین اول
    names: HashMap<String, Vec<u32>>,
    /// همان، با نام‌های ساده‌تر؛ وقتی خود نام پیدا نشود
    loose: HashMap<String, Vec<u32>>,
}

/// نام فیلم بدون «(فیلم ۱۴۰۱)»
fn bare(name: &str) -> &str {
    name.split(" (").next().unwrap_or(name)
}

impl Films {
    pub fn load() -> Self {
        let data = miniz_oxide::inflate::decompress_to_vec_zlib(DATA).unwrap_or_default();
        Self::read(String::from_utf8(data).unwrap_or_default())
    }

    fn read(text: String) -> Self {
        let mut lines = Vec::new();
        let mut names: HashMap<String, Vec<u32>> = HashMap::new();
        let mut loose: HashMap<String, Vec<u32>> = HashMap::new();
        let mut from = 0;
        for line in text.split('\n') {
            let number = lines.len() as u32;
            lines.push(from..from + line.len());
            from += line.len() + 1;
            let column: Vec<_> = line.split('\t').collect();
            let add = |map: &mut HashMap<String, Vec<u32>>, key: String| {
                let known = map.entry(key).or_default();
                if known.last() != Some(&number) {
                    known.push(number);
                }
            };
            let title = column.first().copied().unwrap_or("");
            let persian = bare(column.get(4).copied().unwrap_or(""));
            let others = column.get(5).into_iter().flat_map(|o| o.split('|'));
            for one in [title, persian].into_iter().chain(others) {
                add(&mut names, name::key(one));
            }
            for one in title
                .split_once(':')
                .map(|(first, _)| first)
                .into_iter()
                .chain([title])
            {
                add(&mut loose, name::loose_key(one));
            }
            // «اینترستلار» و `Zakhm Kari`: نام به خطی دیگر، همان‌طور که شنیده می‌شود
            if column.get(7).is_some() {
                add(&mut loose, sound(persian));
            } else if title.len() > 5 {
                add(&mut loose, sound(title));
            }
        }
        names.remove("");
        loose.remove("");
        Self {
            text,
            lines,
            names,
            loose,
        }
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
        self.fitting(self.names.get(&name::key(&guess.title))?, guess)
    }

    /// با نام ساده‌شده؛ سال باید بخواند وگرنه «Alien 3» هر فیلمی می‌شود.
    fn find_loosely(&self, guess: &Guess) -> Option<usize> {
        let numbered = guess.title.ends_with(|c: char| c.is_ascii_digit());
        let plain = self.loose.get(&name::loose_key(&guess.title));
        let plain = plain.filter(|_| guess.year.is_some() || numbered);
        let heard = sound(&guess.title);
        let long = heard.chars().count() >= if guess.year.is_some() { 4 } else { 5 };
        // خط نام فهرست باید خط دیگری باشد.
        let other = match heard.as_bytes().first() {
            Some(b'~') => heard.replacen('~', "^", 1),
            _ => heard.replacen('^', "~", 1),
        };
        let sound = long.then(|| self.loose.get(&other)).flatten();
        [plain, sound]
            .into_iter()
            .flatten()
            .find_map(|known| self.fitting(known, guess))
    }

    fn fitting(&self, known: &[u32], guess: &Guess) -> Option<usize> {
        let known = || known.iter().map(|n| *n as usize);
        let fits = |n: &usize| match guess.year {
            // سال پخش در کشورهای مختلف گاهی یکی فرق دارد. سال یک سریال سال همان فصل است.
            Some(year) if guess.series => self.year(*n) <= year + 1,
            Some(year) => self.year(*n).abs_diff(year) <= 1,
            None => true,
        };
        // فیلمی که سالش معلوم نیست فقط وقتی می‌آید که هیچ فیلم سال‌داری نخواند.
        let undated = |n: &usize| self.year(*n) == 0;
        let dated = |n: &usize| !undated(n) && fits(n);
        let kind = |n: &usize| self.is_series(*n) == guess.series;
        // «فسیل» به خط فارسی بیشتر فیلم ایرانی است تا فیلمی ژاپنی به همین نام.
        let persian = !guess.title.is_ascii();
        let own = |n: &usize| persian && !self.column(*n, 7).is_empty();
        known()
            .find(|n| dated(n) && kind(n) && own(n))
            .or_else(|| known().find(|n| dated(n) && kind(n)))
            .or_else(|| known().find(dated))
            .or_else(|| known().find(|n| undated(n) && kind(n)))
            .or_else(|| known().find(undated))
    }

    /// فیلمی که این نام‌ها دربارهٔ آن است؛ نام‌های اول مهم‌ترند.
    pub fn recognize<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Option<usize> {
        names.into_iter().filter_map(guess).find_map(|own| {
            let short = own.without_leading();
            let all = || [Some(&own), short.as_ref()].into_iter().flatten();
            all()
                .flat_map(|g| g.clone().shorter())
                .find_map(|g| self.find(&g))
                .or_else(|| all().find_map(|g| self.find_loosely(g)))
                .or_else(|| all().find_map(|g| self.misspelled(g)))
        })
    }

    /// نامی با سال درست که یک یا دو حرفش جابه‌جا نوشته شده است
    fn misspelled(&self, guess: &Guess) -> Option<usize> {
        guess.year?;
        let close = self.close_to(&guess.title);
        let mut close = close.iter().filter(|(away, _)| *away <= 2);
        close.find_map(|(_, known)| {
            let fits = |n: &usize| self.year(*n).abs_diff(guess.year.unwrap_or(0)) <= 1;
            known.iter().map(|n| *n as usize).find(fits)
        })
    }

    /// نام‌هایی که با چند حرف تفاوت همین‌اند، نزدیک‌ترین و بعد معروف‌ترین اول
    fn close_to(&self, title: &str) -> Vec<(usize, &[u32])> {
        let wanted: Vec<char> = name::key(title).chars().collect();
        let most = match wanted.len() {
            0..4 => return Vec::new(),
            4..8 => 1,
            8..14 => 2,
            _ => 3,
        };
        let mut found: Vec<_> = self
            .names
            .iter()
            .filter(|(name, _)| name.len().abs_diff(wanted.len()) <= most * 4 + wanted.len())
            .filter_map(|(name, known)| {
                let name: Vec<char> = name.chars().collect();
                Some((name::distance(&wanted, &name, most)?, known.as_slice()))
            })
            .collect();
        found.sort_by_key(|(away, known)| (*away, known.first().copied()));
        found
    }

    /// فیلم‌هایی که شاید منظور همین‌ها باشد؛ برای نامی که دقیق پیدا نشده است.
    pub fn near(&self, name: &str) -> Vec<usize> {
        const MOST: usize = 8;
        let Some(guess) = guess(name) else {
            return Vec::new();
        };
        let guess = guess.without_leading().unwrap_or(guess);
        let mut found: Vec<usize> = Vec::new();
        let mut add = |number: u32| {
            let number = number as usize;
            if !found.contains(&number) {
                found.push(number);
            }
        };
        for (_, known) in self.close_to(&guess.title) {
            known.iter().take(2).for_each(|n| add(*n));
        }
        // «Whistle» در آغاز نام یا نامی که همهٔ کلمه‌هایش این‌جاست
        let wanted = name::key(&guess.title);
        if wanted.chars().count() >= 4 {
            let mut longer: Vec<u32> = self
                .names
                .iter()
                .filter(|(name, _)| name.starts_with(&wanted))
                .flat_map(|(_, known)| known.iter().copied())
                .collect();
            longer.sort_unstable();
            longer.into_iter().take(MOST).for_each(&mut add);
        }
        // قسمتی از یک مجموعه که خودش در فهرست نیست: «Attack on Titan The Last Attack»
        let words: Vec<&str> = guess.title.split(' ').collect();
        for count in (1..words.len()).rev() {
            let start = name::key(&words[..count].join(" "));
            let telling = start.chars().count() >= if count > 1 { 5 } else { 6 };
            if let Some(known) = self.names.get(&start).filter(|_| telling) {
                known.iter().take(MOST / 2).for_each(|n| add(*n));
                break;
            }
        }
        found.truncate(MOST);
        found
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
    fn actors_of_a_film_are_known() {
        let films = Films::load();
        let film = films.recognize(["The.Matrix.1999.1080p"]).unwrap();
        let cast = cast(film);
        let keanu = cast.iter().find(|p| p.name == "Keanu Reeves").unwrap();
        assert_eq!(keanu.persian, "کیانو ریوز");
        assert!(keanu.picture.is_some());
        assert!(cast.iter().any(|p| p.name == "Carrie-Anne Moss"));
        assert!(super::cast(usize::MAX).is_empty());
    }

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
    fn cluttered_and_misspelled_names_are_recognized() {
        let films = Films::load();
        for (file, name) in [
            ("Film2Movie_Oppenheimer_2023_1080p.mkv", "Oppenheimer"),
            ("01 - Inception.mkv", "Inception"),
            ("www.film2movie.asia_Inception.2010.mkv", "Inception"),
            ("tt1375666.Inception.mkv", "Inception"),
            ("2010.Inception.mkv", "Inception"),
            ("John.Wick.4.2023.mkv", "John Wick: Chapter 4"),
            ("Rocky 4.mkv", "Rocky IV"),
            ("Intersteller.2014.mkv", "Interstellar"),
            ("دانلود فیلم جوکر 2019.mp4", "Joker"),
            ("فیلم اینترستلار.mp4", "Interstellar"),
            ("Whistle.2025.1080p.mkv", "Whistle"),
            ("Whilstle.2025.mkv", "Whistle"),
        ] {
            let found = films.of_file(Path::new(file)).map(|n| films.get(n).name);
            assert_eq!(found.as_deref(), Some(name), "{file}");
        }
        let fossil = films.of_file(Path::new("فسیل.mkv")).unwrap();
        assert_eq!(films.get(fossil).year, 2023);
        for file in [
            "holiday in shiraz.mp4",
            "Lecture 4 physics.mp4",
            "قسمت 2.mp4",
        ] {
            assert_eq!(films.of_file(Path::new(file)), None, "{file}");
        }
    }

    #[test]
    fn iranian_films_are_known_by_every_spelling() {
        let films = Films::load();
        for (file, persian) in [
            ("متری شیش و نیم.mp4", "متری شیش و نیم"),
            ("برادران لیلا.mkv", "برادران لیلا"),
            ("Leilas.Brothers.2022.mkv", "برادران لیلا"),
            ("فسیل.1402.1080p.mkv", "فسیل"),
            ("Zakhm.Kari.S02E01.mkv", "زخم کاری"),
            ("Hoor.Dar.Atash.mkv", "هور در آتش"),
            ("Paytakht.S07E01.mkv", "پایتخت"),
            ("Poost.Shir.E01.mkv", "پوست شیر"),
        ] {
            let film = films.of_file(Path::new(file)).expect(file);
            assert_eq!(bare(&films.get(film).persian), persian, "{file}");
            assert!(films.like(film).len() >= 5, "{file}");
        }
    }

    #[test]
    fn near_names_are_offered_when_a_name_is_unclear() {
        let films = Films::load();
        let near = |name: &str| -> Vec<String> {
            let found = films.near(name).into_iter();
            found.map(|n| films.get(n).name).collect()
        };
        assert_eq!(near("Opnheimer")[0], "Oppenheimer");
        assert!(near("whilstle").contains(&"Whistle".to_owned()));
        assert!(
            near("Attack.On.Titan.The.Last.Attack.2024").contains(&"Attack on Titan".to_owned())
        );
        assert!(near("VID_20240101_120000").is_empty());
    }

    #[test]
    fn a_folder_helps_only_when_the_file_says_nothing() {
        let films = Films::load();
        let name = |path: &str| films.of_file(Path::new(path)).map(|n| films.get(n).name);
        let is = |path, title: &str| assert_eq!(name(path).as_deref(), Some(title), "{path}");
        is("/tv/Breaking Bad/Season 2/S02E05.mkv", "Breaking Bad");
        is("/films/Inception (2010)/ab12-video.mkv", "Inception");
        assert_eq!(name("/home/Taxi Driver/holiday in shiraz.mp4"), None);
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
