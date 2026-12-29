//! پیشنهاد فیلم‌های خوب شبیه فیلم در حال پخش، بدون اینترنت.
//!
//! فهرست فیلم‌ها از ویکی‌داده (CC0) با `tools/build.py` ساخته و همراه برنامه می‌آید؛ پس نام
//! هیچ فیلمی به جایی فرستاده نمی‌شود.

mod found;
mod name;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::{PoisonError, RwLock, RwLockReadGuard};

use serde::{Deserialize, Serialize};

pub use found::Found;
use found::Library;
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    pub persian: String,
    /// نام فایل تصویرش در ویکی‌انبار
    pub picture: Option<String>,
}

/// بخش‌های فهرست بازیگران: سطر فیلم‌ها، نام‌ها، و نام فارسی و تصویر. فهرست بزرگ هر بار باز و
/// بسته می‌شود تا در حافظه نماند.
fn with_cast<T>(read: impl FnOnce([std::str::Split<'_, char>; 3]) -> T) -> T {
    let data = miniz_oxide::inflate::decompress_to_vec_zlib(CAST).unwrap_or_default();
    let text = String::from_utf8(data).unwrap_or_default();
    let mut parts = text.split("\n#\n");
    read([(); 3].map(|()| parts.next().unwrap_or("").split('\n')))
}

fn numbers(line: &str) -> impl Iterator<Item = usize> + '_ {
    line.split(' ')
        .filter_map(|n| usize::from_str_radix(n, 36).ok())
}

fn listed_cast(film: usize) -> Vec<Person> {
    with_cast(|[mut films, names, others]| {
        let wanted: Vec<usize> = films.nth(film).into_iter().flat_map(numbers).collect();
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
    })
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
    /// فیلم‌هایی که بیننده در اینترنت پیدا کرده است؛ شماره‌شان بعد از فهرست می‌آید.
    more: RwLock<Vec<More>>,
}

#[derive(Clone, Serialize, Deserialize)]
struct More {
    found: Found,
    next: Vec<(usize, bool)>,
}

/// آنچه از فیلم‌های پیداشده روی دیسک می‌ماند.
#[derive(Default, Serialize, Deserialize)]
struct Saved {
    /// شمارهٔ پیشنهادها فقط با همان فهرست معنی دارد.
    list: usize,
    films: Vec<More>,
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
            more: RwLock::default(),
        }
    }

    fn more(&self) -> RwLockReadGuard<'_, Vec<More>> {
        self.more.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn with_more<T>(&self, film: usize, read: impl FnOnce(&More) -> T) -> Option<T> {
        let place = film.checked_sub(self.lines.len())?;
        self.more().get(place).map(read)
    }

    /// فیلمی از اینترنت به فهرست اضافه می‌شود. پیشنهادهایش همین‌جا ساخته می‌شود و کمی طول
    /// می‌کشد.
    pub fn learn(&self, found: Found) -> usize {
        self.learn_all(vec![found])[0]
    }

    /// چند فیلم با هم؛ آنچه برای سنجیدن شباهت لازم است فقط یک بار آماده می‌شود.
    pub fn learn_all(&self, films: Vec<Found>) -> Vec<usize> {
        let people = films.iter().flat_map(|f| &f.cast).map(|p| p.name.as_str());
        let mut library = Library::new(self.appearances(&people.collect()));
        let learn = |found: Found| {
            // همین فیلم، با نامی دیگر، شاید از اول در فهرست باشد.
            if let Some(film) = self.listed(&found.name, found.year)
                && !self.next_is_empty(film)
            {
                return film;
            }
            let next = self.resembling(&found, &mut library);
            self.add(More { found, next })
        };
        films.into_iter().map(learn).collect()
    }

    /// این فیلم را با پیشنهادهایش می‌شناسیم؛ `id` شمارهٔ ویکی‌داده است.
    pub fn knows(&self, id: &str, names: &[&str], year: u16) -> bool {
        let found = self
            .more()
            .iter()
            .any(|m| m.found.id == id && !m.next.is_empty());
        found
            || names
                .iter()
                .any(|n| !n.is_empty() && self.listed(n, year).is_some())
    }

    fn add(&self, one: More) -> usize {
        let mut more = self.more.write().unwrap_or_else(PoisonError::into_inner);
        let place = more.iter().position(|m| m.found.id == one.found.id);
        let place = match place {
            Some(place) => {
                more[place] = one;
                place
            }
            None => {
                more.push(one);
                more.len() - 1
            }
        };
        self.lines.len() + place
    }

    /// فیلم‌های پیداشده، برای نوشتن در فایل
    pub fn save(&self) -> Vec<u8> {
        let films = self.more().clone();
        let list = DATA.len();
        serde_json::to_vec(&Saved { list, films }).unwrap_or_default()
    }

    /// خواندن آنچه [`Films::save`] داده است؛ با فهرست تازه، پیشنهادها از نو ساخته می‌شوند.
    pub fn restore(&self, data: &[u8]) {
        let saved: Saved = serde_json::from_slice(data).unwrap_or_default();
        if saved.list == DATA.len() {
            for one in saved.films {
                self.add(one);
            }
        } else {
            self.learn_all(saved.films.into_iter().map(|one| one.found).collect());
        }
    }

    /// نوشته‌ای که [`Films::search`] با آن دقیقاً همین فیلم را پیدا می‌کند.
    pub fn tag(&self, film: usize) -> String {
        self.with_more(film, |m| m.found.id.clone())
            .unwrap_or_else(|| {
                let film = self.film(film);
                format!("{} ({})", film.name, film.year)
            })
    }

    /// بیننده این فیلم را در اینترنت پیدا کرده است.
    pub fn is_from_web(&self, film: usize) -> bool {
        film >= self.lines.len()
    }

    fn next_is_empty(&self, film: usize) -> bool {
        self.next(film).next().is_none()
    }

    /// فیلمی که قبلاً در اینترنت پیدا شده است
    fn learned(&self, guess: &Guess) -> Option<usize> {
        let title = name::key(&guess.title);
        let more = self.more();
        let place = more.iter().position(|m| {
            let year = m.found.year;
            let names = [&m.found.name, bare(&m.found.persian)];
            let dated = guess
                .year
                .is_none_or(|y| year == 0 || y.abs_diff(year) <= 1);
            names.iter().any(|n| name::key(n) == title) && (dated || guess.series)
        });
        place.map(|place| self.lines.len() + place)
    }

    /// بازیگران فیلم، معروف‌ترین اول
    pub fn cast(&self, film: usize) -> Vec<Person> {
        self.with_more(film, |m| m.found.cast.clone())
            .unwrap_or_else(|| listed_cast(film))
    }

    /// فیلم‌های هر کدام از این بازیگرها
    fn appearances(&self, wanted: &HashSet<&str>) -> HashMap<String, Vec<usize>> {
        let mut of: HashMap<String, Vec<usize>> = HashMap::new();
        if wanted.is_empty() {
            return of;
        }
        with_cast(|[films, names, _]| {
            let known = names.enumerate().filter(|(_, name)| wanted.contains(name));
            let known: HashMap<usize, &str> = known.collect();
            for (film, line) in films.enumerate() {
                for name in numbers(line).filter_map(|n| known.get(&n)) {
                    of.entry((*name).to_owned()).or_default().push(film);
                }
            }
        });
        of
    }

    fn column(&self, film: usize, column: usize) -> &str {
        let line = self.lines.get(film).map_or("", |l| &self.text[l.clone()]);
        line.split('\t').nth(column).unwrap_or("")
    }

    fn film(&self, number: usize) -> Film {
        if let Some(film) = self.with_more(number, |m| m.film()) {
            return film;
        }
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
            if let Some(film) = all().find_map(|g| self.learned(g)) {
                return Some(film);
            }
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
        let more = self.more().iter().position(|m| m.found.id == words);
        if let Some(place) = more {
            return Some(self.lines.len() + place);
        }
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
        let more = self.with_more(film, |m| m.next.clone());
        let next = more.unwrap_or_else(|| self.next(film).collect());
        let next = next.into_iter().map(|(number, same_maker)| Suggestion {
            film: self.film(number),
            same_maker,
        });
        next.collect()
    }

    /// پیشنهادهای نوشته‌شده در فهرست، و این که از همان سازنده‌اند یا نه
    fn next(&self, film: usize) -> impl Iterator<Item = (usize, bool)> + '_ {
        self.column(film, 6).split(' ').filter_map(|one| {
            let number = one.trim_end_matches('*').parse().ok()?;
            Some((number, one.ends_with('*')))
        })
    }
}

impl More {
    fn film(&self) -> Film {
        let own = &self.found;
        Film {
            name: own.name.clone(),
            persian: own.persian.clone(),
            year: own.year,
            series: own.series,
            genres: own.styles().into_iter().map(|g| GENRES[g]).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// همان فیلم فهرست، ولی انگار از اینترنت آمده باشد
    fn as_found(films: &Films, film: usize) -> Found {
        let one = films.get(film);
        let genres = films.styles(film).map(|g| found::ENGLISH[g].to_owned());
        Found {
            id: "Q1".into(),
            year: one.year,
            series: one.series,
            genres: genres.collect(),
            cast: films.cast(film),
            name: one.name,
            ..Found::default()
        }
    }

    #[test]
    fn films_from_the_web_get_suggestions_like_the_listed_ones() {
        let films = Films::load();
        let (mut hits, mut all) = (0, 0);
        for title in ["goodfellas", "interstellar", "shane", "dunkirk", "smile"] {
            let film = films.search(title).unwrap();
            let next: Vec<_> = films.next(film).collect();
            let one = as_found(&films, film);
            let people = one.cast.iter().map(|p| p.name.as_str()).collect();
            let mut library = Library::new(films.appearances(&people));
            let made = films.resembling(&one, &mut library);
            assert_eq!(made.len(), 10, "{title}");
            all += made.len();
            hits += made
                .iter()
                .filter(|m| next.iter().any(|n| n.0 == m.0))
                .count();
        }
        // تصادفی، از هر هزار تا دوتا یکی می‌شد.
        assert!(hits * 4 >= all, "{hits}/{all}");
    }

    #[test]
    fn a_film_from_the_web_is_known_from_then_on() {
        let films = Films::load();
        let file = Path::new("Zxqvw.Kplorm.2031.1080p.mkv");
        assert_eq!(films.of_file(file), None);
        let found = Found {
            id: "Q999999999".into(),
            name: "Zxqvw Kplorm".into(),
            year: 2031,
            genres: vec!["slasher film".into(), "comedy horror".into()],
            ..Found::default()
        };
        let film = films.learn(found);
        assert_eq!(films.of_file(file), Some(film));
        assert_eq!(films.get(film).genres, ["کمدی", "ترسناک"]);
        assert_eq!(films.like(film).len(), 10);
        let again = Films::load();
        again.restore(&films.save());
        let film = again.search("Q999999999").unwrap();
        assert_eq!(again.tag(film), "Q999999999");
        assert_eq!(again.like(film), films.like(film));
        again.restore(b"broken");
        // فیلمی که در فهرست هست دوباره ساخته نمی‌شود.
        let matrix = films.search("The Matrix").unwrap();
        assert_eq!(films.learn(as_found(&films, matrix)), matrix);
    }

    #[test]
    fn actors_of_a_film_are_known() {
        let films = Films::load();
        let film = films.recognize(["The.Matrix.1999.1080p"]).unwrap();
        let cast = films.cast(film);
        let keanu = cast.iter().find(|p| p.name == "Keanu Reeves").unwrap();
        assert_eq!(keanu.persian, "کیانو ریوز");
        assert!(keanu.picture.is_some());
        assert!(cast.iter().any(|p| p.name == "Carrie-Anne Moss"));
        assert!(films.cast(usize::MAX).is_empty());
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
