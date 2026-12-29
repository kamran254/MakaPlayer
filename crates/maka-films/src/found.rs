//! فیلمی که در فهرست همراه برنامه نیست و بیننده آن را در اینترنت پیدا کرده است.
//!
//! پیشنهادها این‌جا روی همین کامپیوتر ساخته می‌شوند: از ژانر، سازنده، بازیگران و مجموعهٔ فیلم.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{Films, GENRES, Person, name};

/// نام انگلیسی ژانرها در ویکی‌داده، به ترتیب [`GENRES`]
pub(crate) const ENGLISH: [&str; GENRES.len()] = [
    "science fiction",
    "drama",
    "comedy",
    "action",
    "thriller",
    "romance",
    "crime",
    "fantasy",
    "horror",
    "adventure",
    "biography",
    "musical",
    "war",
    "mystery",
    "children",
    "historical",
    "family",
    "western",
    "documentary",
    "spy",
    "superhero",
    "noir",
    "sport",
    "teen",
    "political",
];
/// نام‌های دیگر ژانرها و سبک‌هایی که ژانر را هم می‌گویند؛ مثل `MEANS` در `build.py`
const MEANS: &[(&str, &str)] = &[
    ("sci-fi", "science fiction"),
    ("cyberpunk", "science fiction"),
    ("space opera", "science fiction"),
    ("romantic", "romance"),
    ("biographical", "biography"),
    ("period drama", "historical"),
    ("samurai", "historical"),
    ("espionage", "spy"),
    ("children's", "children"),
    ("children's", "family"),
    ("sports", "sport"),
    ("slasher", "horror"),
    ("vampire", "horror"),
    ("zombie", "horror"),
    ("sitcom", "comedy"),
    ("comedy-drama", "drama"),
    ("gangster", "crime"),
    ("heist", "crime"),
    ("police", "crime"),
    ("detective", "mystery"),
    ("martial arts", "action"),
    ("coming-of-age", "drama"),
    ("docudrama", "drama"),
];
/// تعداد پیشنهادها
const MOST: usize = 10;
/// بیشترین فیلم از یک سازنده بین پیشنهادها
const MOST_OF_ONE: usize = 2;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    /// شمارهٔ فیلم در ویکی‌داده، مثل `Q131839725`
    pub id: String,
    pub name: String,
    pub persian: String,
    pub year: u16,
    pub series: bool,
    pub iranian: bool,
    /// نام ژانرها، همان‌طور که در ویکی‌داده به انگلیسی نوشته شده است
    pub genres: Vec<String>,
    /// فیلم‌های دیگر سازنده‌ها، با سالشان
    pub same_maker: Vec<(String, u16)>,
    /// معروف‌ترین اول
    pub cast: Vec<Person>,
}

impl Found {
    /// شمارهٔ ژانرها در [`GENRES`]
    pub(crate) fn styles(&self) -> Vec<usize> {
        let has = |text: &str, word: &str| {
            text.match_indices(word).any(|(at, _)| {
                let before = text[..at].chars().next_back();
                let after = text[at + word.len()..].chars().next();
                let inside = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
                !inside(before) && !inside(after)
            })
        };
        let labels: Vec<String> = self.genres.iter().map(|g| g.to_lowercase()).collect();
        let is = |word: &str| labels.iter().any(|label| has(label, word));
        (0..ENGLISH.len())
            .filter(|n| {
                let genre = ENGLISH[*n];
                is(genre) || MEANS.iter().any(|(other, m)| *m == genre && is(other))
            })
            .collect()
    }
}

/// آنچه برای سنجیدن شباهت از کل فهرست لازم است
struct Shelf {
    /// فیلم‌هایی که ارزش پیشنهاد دارند
    good: Vec<usize>,
    /// ژانرهای کمیاب‌تر بیشتر می‌گویند.
    rare: [f32; GENRES.len()],
}

/// آنچه بین چند فیلم مشترک است و ساختنش وقت می‌برد
pub(crate) struct Library {
    /// برای ایرانی یا خارجی، و فیلم یا سریال
    shelves: HashMap<(bool, bool), Shelf>,
    appearances: HashMap<String, Vec<usize>>,
}

impl Library {
    pub(crate) fn new(appearances: HashMap<String, Vec<usize>>) -> Self {
        Self {
            shelves: HashMap::new(),
            appearances,
        }
    }

    /// فیلم‌هایی که این بازیگرها هم در آن‌اند، با تعدادشان
    fn shared_cast(&self, people: &[Person]) -> HashMap<usize, usize> {
        let mut shared = HashMap::new();
        for film in people
            .iter()
            .filter_map(|p| self.appearances.get(&p.name))
            .flatten()
        {
            *shared.entry(*film).or_default() += 1;
        }
        shared
    }
}

impl Films {
    fn shelf(&self, found: &Found) -> Shelf {
        let mut good = HashSet::new();
        let mut count = [1_usize; GENRES.len()];
        for film in 0..self.lines.len() {
            // پیشنهادهای فیلم ایرانی ایرانی است.
            if (self.column(film, 7) == "i") != found.iranian {
                continue;
            }
            good.extend(self.next(film).map(|(number, _)| number));
        }
        good.retain(|n| self.is_series(*n) == found.series);
        let mut good: Vec<usize> = good.into_iter().collect();
        good.sort_unstable();
        for genre in good.iter().flat_map(|n| self.styles(*n)) {
            count[genre] += 1;
        }
        let rare = count.map(|n| (good.len().max(1) as f32 / n as f32).ln().max(0.1));
        Shelf { good, rare }
    }

    pub(crate) fn styles(&self, film: usize) -> impl Iterator<Item = usize> + '_ {
        let letters = self.column(film, 3).bytes();
        letters
            .map(|g| usize::from(g.wrapping_sub(b'a')))
            .filter(|g| *g < GENRES.len())
    }

    /// فیلم فهرست با همین نام و سال
    pub fn listed(&self, title: &str, year: u16) -> Option<usize> {
        let known = self.names.get(&name::key(title))?;
        let known = known.iter().map(|n| *n as usize);
        let mut known = known.filter(|n| self.year(*n).abs_diff(year) <= 1);
        known.next()
    }

    /// فیلم‌های خوب شبیه `found`، شبیه‌ترین اول، و این که از همان سازنده‌اند یا نه
    pub(crate) fn resembling(&self, found: &Found, library: &mut Library) -> Vec<(usize, bool)> {
        let kind = (found.iranian, found.series);
        let shared = library.shared_cast(&found.cast);
        let shelf = library.shelves.entry(kind);
        let shelf = shelf.or_insert_with(|| self.shelf(found));
        let makers: Vec<usize> = found
            .same_maker
            .iter()
            .filter_map(|(title, year)| self.listed(title, *year))
            .collect();
        let relatives = self.relatives(&found.name);

        // فیلم‌های نزدیک به این یکی؛ آنچه برنامه برایشان می‌داند به این هم می‌خورد.
        let mut seeds: HashMap<usize, f32> = HashMap::new();
        for film in &relatives {
            *seeds.entry(*film).or_default() += 1.5;
        }
        for film in &makers {
            *seeds.entry(*film).or_default() += 1.0;
        }
        for (film, count) in &shared {
            let near = self.year(*film).abs_diff(found.year) <= 12 || found.year == 0;
            if near && self.is_series(*film) == found.series {
                *seeds.entry(*film).or_default() += 0.25 * (*count).min(3) as f32;
            }
        }

        let own = found.styles();
        let mut taste = [0.0; GENRES.len()];
        let all: f32 = seeds.values().sum();
        for (film, weight) in &seeds {
            for genre in self.styles(*film) {
                taste[genre] += weight / all;
            }
        }
        if !own.is_empty() {
            taste = taste.map(|t| t * 0.3);
            own.iter().for_each(|g| taste[*g] += 1.0);
        }
        if taste.iter().all(|t| *t == 0.0) {
            return Vec::new();
        }
        let mut votes: HashMap<usize, f32> = HashMap::new();
        for (film, weight) in &seeds {
            for (next, _) in self.next(*film) {
                *votes.entry(next).or_default() += weight;
            }
            *votes.entry(*film).or_default() += weight;
        }
        let most = votes.values().copied().fold(1.0, f32::max);

        let size = |taste: &[f32]| taste.iter().map(|t| t * t).sum::<f32>().sqrt();
        let weighed: Vec<f32> = taste.iter().zip(shelf.rare).map(|(t, r)| t * r).collect();
        let whole = size(&weighed);
        let title = name::key(&found.name);
        let mut ranked: Vec<(f32, usize)> = Vec::new();
        for (rank, film) in shelf.good.iter().copied().enumerate() {
            let (mut both, mut theirs) = (0.0, 0.0);
            for genre in self.styles(film) {
                both += weighed[genre] * shelf.rare[genre];
                theirs += shelf.rare[genre].powi(2);
            }
            if both == 0.0 || name::key(self.column(film, 0)) == title {
                continue;
            }
            let mut score = GENRE * both / (whole * theirs.sqrt());
            if found.year > 0 {
                let away = f32::from(self.year(film).abs_diff(found.year));
                score += YEAR * (-away / 15.0).exp();
            }
            score += VOTE * votes.get(&film).unwrap_or(&0.0) / most;
            score += MAKER * f32::from(u8::from(makers.contains(&film)));
            score += CAST * shared.get(&film).map_or(0.0, |n| (*n).min(2) as f32);
            score += FAME * (1.0 - rank as f32 / shelf.good.len() as f32);
            ranked.push((score, film));
        }
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        ranked.truncate(40);
        self.gather(&mut ranked);

        let mut chosen: Vec<(usize, bool)> = Vec::new();
        for (_, film) in ranked {
            let same = makers.contains(&film);
            let enough = chosen.iter().filter(|(_, same)| *same).count() >= MOST_OF_ONE;
            let known = |(one, _): &(usize, bool)| self.of_one_series(*one, film);
            if same && enough || chosen.iter().any(known) {
                continue;
            }
            chosen.push((film, same));
            if chosen.len() == MOST {
                break;
            }
        }
        chosen
    }

    /// فیلم‌هایی که خودشان به هم شبیه‌اند جلو می‌آیند، تا فهرست پراکنده نباشد.
    fn gather(&self, ranked: &mut [(f32, usize)]) {
        let best: Vec<usize> = ranked.iter().map(|(_, film)| *film).collect();
        let mut liked: HashMap<usize, f32> = HashMap::new();
        for film in &best {
            for (next, _) in self.next(*film) {
                *liked.entry(next).or_default() += 1.0;
            }
        }
        for (score, film) in ranked.iter_mut() {
            *score += TOGETHER * liked.get(film).unwrap_or(&0.0).min(5.0);
        }
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    }

    /// «احضار» و «احضار ۲» هر دو با هم نمی‌آیند.
    fn of_one_series(&self, one: usize, other: usize) -> bool {
        let start = |film| {
            let title = self.column(film, 0);
            let title = title.split(':').next().unwrap_or(title);
            let title = title.trim_end_matches(|c: char| {
                c.is_ascii_digit() || c.is_whitespace() || matches!(c, 'I' | 'V' | 'X')
            });
            name::key(title)
        };
        let (one, other) = (start(one), start(other));
        !one.is_empty() && one == other
    }

    /// فیلم‌های همان مجموعه: «Batman: Knightfall» و «Batman»
    fn relatives(&self, title: &str) -> Vec<usize> {
        let words: Vec<&str> = title.split_whitespace().collect();
        for count in (1..words.len()).rev() {
            let start = name::key(&words[..count].join(" "));
            let telling = start.chars().count() >= if count > 1 { 6 } else { 5 };
            // «The Last Attack» دنبالهٔ «The Last» نیست؛ نام مجموعه با دونقطه یا شماره تمام می‌شود.
            let next = words[count];
            let ends = words[count - 1].ends_with([':', '-', '–'])
                || next.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '–'))
                || matches!(next, "II" | "III" | "IV" | "V" | "Part" | "Chapter");
            if let Some(known) = self.names.get(&start).filter(|_| telling && ends) {
                return known.iter().take(4).map(|n| *n as usize).collect();
            }
        }
        Vec::new()
    }
}

const GENRE: f32 = 2.0;
const YEAR: f32 = 1.2;
const VOTE: f32 = 0.8;
const MAKER: f32 = 0.5;
const CAST: f32 = 0.25;
const FAME: f32 = 0.3;
const TOGETHER: f32 = 0.1;
