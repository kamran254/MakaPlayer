//! «پیشنهاد فیلم»: نام چند فیلم خوب، هم‌ژانر و هم‌سبک با فیلم در حال پخش.

use std::cell::{Cell, OnceCell, RefCell};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use maka_films::{Film, Films, Suggestion, guess};
use maka_settings::default_settings_path;
use slint::{ModelRc, VecModel};

use crate::app;
use crate::labels::persian;
use crate::lookup::{self, Candidate};
use crate::refresh;
use crate::web::is_web;
use crate::who::name_file;
use crate::window::{Panel, PlayerWindow, SimilarEntry};

thread_local! {
    static FILMS: OnceCell<Arc<Films>> = const { OnceCell::new() };
    static LOADING: Cell<bool> = const { Cell::new(false) };
}

/// پرسیدن از ویکی‌داده
#[derive(Default)]
pub struct Lookup {
    /// نامی که با زدن دکمه فرستاده می‌شود
    words: RefCell<String>,
    found: RefCell<Vec<Candidate>>,
    /// با هر پرسش تازه یا بستن جواب، جواب قبلی دیگر به کار نمی‌آید.
    turn: Cell<u64>,
}

/// فیلم‌هایی که بیننده در اینترنت پیدا کرده است
fn found_file() -> PathBuf {
    default_settings_path().with_file_name("films.json")
}

/// نوشتن آن‌ها؛ فایل نیمه‌کاره جای فایل درست را نمی‌گیرد.
pub fn keep_found(films: &Films) -> io::Result<()> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let file = found_file();
    let part = file.with_extension("part");
    fs::write(&part, films.save())?;
    fs::rename(&part, &file)
}

/// باز کردن فهرست چند ده هزار فیلم کمی طول می‌کشد و نباید رابط را نگه دارد.
pub fn films() -> Option<Arc<Films>> {
    let ready = FILMS.with(|films| films.get().cloned());
    if ready.is_none() && !LOADING.replace(true) {
        std::thread::spawn(|| {
            let films = Films::load();
            if let Ok(found) = fs::read(found_file()) {
                films.restore(&found);
            }
            let films = Arc::new(films);
            let _ = slint::invoke_from_event_loop(move || {
                FILMS.with(|ready| ready.set(films).ok());
                for window in app::windows() {
                    window.suggest();
                    window.films_ready();
                }
                refresh::films_ready();
            });
        });
    }
    ready
}

const FROM_BEFORE: &str = "تا آن وقت، این‌ها به فیلمی که پیش از این دیده‌اید شبیه‌اند.";

impl PlayerWindow {
    /// پر کردن منو برای فیلم در حال پخش، اگر باز باشد
    pub fn suggest(&self) {
        if self.ui.get_panel() != Panel::Suggest {
            return;
        }
        let Some(films) = films() else {
            self.show_similar("در حال باز کردن فهرست فیلم‌ها", "", &[]);
            return;
        };
        let address = self.address.borrow().clone();
        if address.is_empty() {
            self.show_similar("", "یک فیلم باز کنید یا نام فیلمی را بالا بنویسید.", &[]);
            return;
        }
        match self.film_number(&films) {
            Some(film) => self.show_found(&films, film),
            None => {
                let name = if is_web(&address) {
                    self.shown_name().unwrap_or_default()
                } else {
                    let stem = Path::new(&address).file_stem();
                    stem.unwrap_or_default().to_string_lossy().into_owned()
                };
                self.show_near(
                    &films,
                    &name,
                    "این فیلم را از نام فایلش نشناختم. نامش را بالا، به انگلیسی یا فارسی، بنویسید.",
                );
            }
        }
    }

    /// فیلم در حال پخش در فهرست، اگر از نامش پیدا باشد
    pub fn film_number(&self, films: &Films) -> Option<usize> {
        let address = self.address.borrow();
        let written = name_file(&address).and_then(|f| fs::read_to_string(f).ok());
        if let Some(number) = written.and_then(|name| films.search(&name)) {
            return Some(number);
        }
        if is_web(&address) {
            films.recognize([self.shown_name().unwrap_or_default().as_str()])
        } else {
            films.of_file(Path::new(&*address))
        }
    }

    /// پیشنهاد برای نامی که بیننده نوشته است
    pub fn suggest_for(&self, words: &str) {
        if words.trim().is_empty() {
            self.suggest();
            return;
        }
        if let Some(films) = films() {
            match films.search(words) {
                Some(film) => self.show_found(&films, film),
                None => self.show_near(
                    &films,
                    words,
                    "فیلمی با این نام در فهرست نیست. نام اصلی یا انگلیسی‌اش را امتحان کنید.",
                ),
            }
        }
    }

    /// فیلم پیدا نشد؛ تا وقتی پیدا شود، پیشنهادها از روی فیلم قبلی بیننده است.
    fn show_lost(&self, films: &Films, lost: &str) {
        match self.seen_before(films) {
            Some(film) => self.show_like(films, film, lost, FROM_BEFORE),
            None => self.show_similar("", lost, &[]),
        }
    }

    /// نام‌های نزدیک، تا بیننده یکی را بزند
    fn show_near(&self, films: &Films, name: &str, lost: &str) {
        let near = films.near(name);
        if near.is_empty() {
            self.show_lost(films, lost);
            return self.offer_lookup(name);
        }
        let like: Vec<_> = near
            .into_iter()
            .map(|film| Suggestion {
                film: films.get(film),
                same_maker: false,
            })
            .collect();
        self.show_similar(
            "کدام فیلم است؟",
            "همین نام را پیدا نکردم. یکی از این‌ها را بزنید تا فیلم‌های شبیهش را بیاورم.",
            &like,
        );
        self.model().set_similar_choosing(true);
        self.offer_lookup(name);
    }

    /// دکمهٔ «جست‌وجو در اینترنت» برای این نام
    fn offer_lookup(&self, name: &str) {
        let Some(guess) = guess(name) else { return };
        let year = guess.year.map(|y| format!(" ({y})")).unwrap_or_default();
        let words = format!("{}{year}", guess.title);
        self.model().set_similar_online(guess.title.into());
        self.lookup.words.replace(words);
    }

    /// بیننده دکمه را زد: نام فیلم از ویکی‌داده پرسیده می‌شود.
    pub fn look_online(&self) {
        let words = self.lookup.words.borrow().clone();
        self.show_similar("", "در حال جست‌وجو در ویکی‌داده…", &[]);
        let turn = self.lookup.turn.get();
        let window = self.id;
        std::thread::spawn(move || {
            let found = lookup::search(&words);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(this) = app::window(window)
                    && this.lookup.turn.get() == turn
                {
                    this.looked_online(&words, found);
                }
            });
        });
    }

    fn looked_online(&self, words: &str, found: io::Result<Vec<Candidate>>) {
        let found = match found {
            Ok(found) => found,
            Err(e) => return self.lookup_failed(&e),
        };
        if found.is_empty() {
            let note = "در ویکی‌داده هم پیدا نشد. نام اصلی یا انگلیسی فیلم را بالا بنویسید.";
            return match films() {
                Some(films) => self.show_lost(&films, note),
                None => self.show_similar("", note, &[]),
            };
        }
        if let Some(sure) = lookup::certain(words, &found) {
            return self.fetch_facts(sure.clone());
        }
        let entries = found.iter().map(|one| SimilarEntry {
            name: one.name.as_str().into(),
            about: about(&one.name, &one.persian, one.year, &[], one.series).into(),
            exact: one.id.as_str().into(),
        });
        let entries: Vec<_> = entries.collect();
        self.show_similar("کدام فیلم است؟", "این‌ها در ویکی‌داده پیدا شد.", &[]);
        let model = self.model();
        model.set_similar(ModelRc::new(VecModel::from(entries)));
        model.set_similar_choosing(true);
        self.lookup.found.replace(found);
    }

    fn lookup_failed(&self, error: &io::Error) {
        eprintln!("lookup: {error}");
        let words = self.lookup.words.borrow().clone();
        let note = if error.kind() == io::ErrorKind::QuotaExceeded {
            "ویکی‌داده فعلاً پرسش بیشتری نمی‌پذیرد. چند دقیقهٔ دیگر دوباره بزنید."
        } else {
            "ویکی‌داده جواب نداد. اینترنت را بررسی کنید و دوباره بزنید."
        };
        self.show_similar("", note, &[]);
        self.offer_lookup(&words);
    }

    /// ژانر، سازنده و بازیگران گرفته و پیشنهادها در پس‌زمینه ساخته می‌شود.
    fn fetch_facts(&self, film: Candidate) {
        let Some(films) = films() else { return };
        self.show_similar("", "در حال گرفتن اطلاعات فیلم…", &[]);
        let turn = self.lookup.turn.get();
        let window = self.id;
        std::thread::spawn(move || {
            let result = lookup::facts(&[film]).map(|mut found| {
                let number = films.learn(found.remove(0));
                if let Err(e) = keep_found(&films) {
                    eprintln!("lookup: {e}");
                }
                number
            });
            let _ = slint::invoke_from_event_loop(move || {
                let Some(this) = app::window(window) else {
                    return;
                };
                if this.lookup.turn.get() != turn {
                    return;
                }
                match (result, crate::suggest::films()) {
                    (Ok(number), Some(films)) => this.film_is(&films, number),
                    (Err(e), _) => this.lookup_failed(&e),
                    _ => {}
                }
            });
        });
    }

    /// این فیلم انتخاب شد. اگر فیلم در حال پخش ناشناس بود، برای بار بعد هم یادش می‌ماند.
    fn film_is(&self, films: &Films, film: usize) {
        let playing = self.film_number(films);
        if playing.is_none_or(|n| films.like(n).is_empty()) {
            self.keep_film_name(&films.tag(film));
        }
        self.show_found(films, film);
    }

    /// بیننده گفت فیلم کدام است.
    pub fn choose_similar(&self, name: &str) {
        // امانت همین‌جا تمام می‌شود؛ مرحلهٔ بعد این فهرست را پاک می‌کند.
        let found = self.lookup.found.borrow().clone();
        if let Some(one) = found.into_iter().find(|one| one.id == name) {
            return self.fetch_facts(one);
        }
        let Some(films) = films() else { return };
        let Some(film) = films.search(name) else {
            return;
        };
        self.film_is(&films, film);
    }

    fn show_found(&self, films: &Films, film: usize) {
        let like = films.like(film);
        if like.is_empty()
            && let Some(before) = self.seen_before(films)
        {
            let lost = format!("ژانر {} در فهرست نوشته نشده است.", titled(&films.get(film)));
            self.show_like(
                films,
                before,
                &lost,
                "این‌ها به فیلمی که پیش از این دیده‌اید شبیه‌اند.",
            );
            if !films.is_from_web(film) {
                self.offer_lookup(&films.tag(film));
            }
            return;
        }
        let own = films.get(film);
        let title = format!("شبیه {}", titled(&own));
        let online = films.is_from_web(film);
        let note = if like.is_empty() {
            "ژانر این فیلم در فهرست نوشته نشده و پیشنهادی برایش ندارم."
        } else if own.genres.is_empty() && !like.iter().any(|one| one.same_maker) {
            "ژانر این فیلم در فهرست نوشته نشده، پس این پیشنهادها دقیق نیستند."
        } else if online {
            "این فیلم در فهرست خود برنامه نبود. پیشنهادها از روی ژانر، سازنده و بازیگرانش ساخته شده‌اند."
        } else {
            ""
        };
        self.show_similar(&title, note, &like);
        if like.is_empty() && !online {
            self.offer_lookup(&films.tag(film));
        }
    }

    /// پیشنهادها از روی فیلم دیگری که بیننده دیده است؛ متن باید این را روشن بگوید.
    fn show_like(&self, films: &Films, film: usize, lost: &str, why: &str) {
        let title = format!("شبیه فیلم قبلی شما، {}", titled(&films.get(film)));
        self.show_similar(&title, &format!("{lost} {why}"), &films.like(film));
    }

    /// آخرین فیلم شناخته‌شده‌ای که بیننده پیش از این دیده است
    fn seen_before(&self, films: &Films) -> Option<usize> {
        let address = self.address.borrow().clone();
        let mut seen = app::films();
        seen.retain(|f| f.address != address && !is_web(&f.address));
        seen.sort_by_key(|f| std::cmp::Reverse(f.seen));
        seen.iter()
            .filter_map(|f| films.of_file(Path::new(&f.address)))
            .find(|film| !films.like(*film).is_empty())
    }

    fn show_similar(&self, title: &str, note: &str, like: &[Suggestion]) {
        let model = self.model();
        model.set_similar_choosing(false);
        model.set_similar_online("".into());
        self.lookup.turn.set(self.lookup.turn.get() + 1);
        self.lookup.found.take();
        let entries: Vec<_> = like.iter().map(entry).collect();
        model.set_similar_title(title.into());
        model.set_similar_note(note.into());
        model.set_similar(ModelRc::new(VecModel::from(entries)));
    }

    /// نام فیلم کپی شد تا بشود جایی دنبالش گشت.
    pub fn similar_copied(&self) {
        self.notify("نام فیلم کپی شد.");
    }
}

/// نام لاتین وسط جملهٔ فارسی جابه‌جا نشود.
pub fn titled(film: &Film) -> String {
    if film.year == 0 {
        return format!("\u{2068}{}\u{2069}", film.name);
    }
    let year = persian(&film.year.to_string());
    format!("\u{2068}{}\u{2069} ({year})", film.name)
}

fn entry(one: &Suggestion) -> SimilarEntry {
    let film = &one.film;
    let mut about = about(&film.name, &film.persian, film.year, &film.genres, false);
    if one.same_maker {
        about.push_str("، از همین سازنده");
    }
    SimilarEntry {
        name: film.name.as_str().into(),
        about: about.into(),
        exact: format!("{} ({})", film.name, film.year).into(),
    }
}

/// نام فارسی، سال و ژانرها در یک سطر
fn about(name: &str, persian_name: &str, year: u16, genres: &[&str], series: bool) -> String {
    let mut about = Vec::new();
    // «بیگانه (فیلم ۱۹۷۹)»: سال جداگانه نوشته می‌شود.
    let own_name = persian_name.split(" (").next().unwrap_or_default();
    if !own_name.is_empty() && own_name != name {
        about.push(own_name.to_owned());
    }
    if year > 0 {
        about.push(persian(&year.to_string()));
    }
    if series {
        about.push("سریال".to_owned());
    }
    about.extend(genres.iter().take(3).map(|g| (*g).to_owned()));
    about.join("، ")
}
