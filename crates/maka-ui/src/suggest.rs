//! «پیشنهاد فیلم»: نام چند فیلم خوب، هم‌ژانر و هم‌سبک با فیلم در حال پخش.

use std::cell::{Cell, OnceCell};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use maka_films::{Film, Films, Suggestion};
use slint::{ModelRc, VecModel};

use crate::app;
use crate::labels::persian;
use crate::web::is_web;
use crate::who::name_file;
use crate::window::{Panel, PlayerWindow, SimilarEntry};

thread_local! {
    static FILMS: OnceCell<Arc<Films>> = const { OnceCell::new() };
    static LOADING: Cell<bool> = const { Cell::new(false) };
}

/// باز کردن فهرست چند ده هزار فیلم کمی طول می‌کشد و نباید رابط را نگه دارد.
pub fn films() -> Option<Arc<Films>> {
    let ready = FILMS.with(|films| films.get().cloned());
    if ready.is_none() && !LOADING.replace(true) {
        std::thread::spawn(|| {
            let films = Arc::new(Films::load());
            let _ = slint::invoke_from_event_loop(move || {
                FILMS.with(|ready| ready.set(films).ok());
                for window in app::windows() {
                    window.suggest();
                    window.films_ready();
                }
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

    /// نام‌های نزدیک، تا بیننده یکی را بزند
    fn show_near(&self, films: &Films, name: &str, lost: &str) {
        let near = films.near(name);
        if near.is_empty() {
            match self.seen_before(films) {
                Some(film) => self.show_like(films, film, lost, FROM_BEFORE),
                None => self.show_similar("", lost, &[]),
            }
            return;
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
    }

    /// بیننده گفت فیلم کدام است.
    pub fn choose_similar(&self, name: &str) {
        let Some(films) = films() else { return };
        let Some(film) = films.search(name) else {
            return;
        };
        // وقتی فیلم در حال پخش ناشناس بود، برای بار بعد هم یادش می‌ماند.
        if self.film_number(&films).is_none() {
            self.keep_film_name(name);
        }
        self.show_found(&films, film);
    }

    fn show_found(&self, films: &Films, film: usize) {
        let like = films.like(film);
        if like.is_empty()
            && let Some(before) = self.seen_before(films)
        {
            let lost = format!("ژانر {} در فهرست نوشته نشده است.", titled(&films.get(film)));
            return self.show_like(
                films,
                before,
                &lost,
                "این‌ها به فیلمی که پیش از این دیده‌اید شبیه‌اند.",
            );
        }
        let own = films.get(film);
        let title = format!("شبیه {}", titled(&own));
        let note = if like.is_empty() {
            "ژانر این فیلم در فهرست نوشته نشده و پیشنهادی برایش ندارم."
        } else if own.genres.is_empty() && !like.iter().any(|one| one.same_maker) {
            "ژانر این فیلم در فهرست نوشته نشده، پس این پیشنهادها دقیق نیستند."
        } else {
            ""
        };
        self.show_similar(&title, note, &like);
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
    let mut about = Vec::new();
    // «بیگانه (فیلم ۱۹۷۹)»: سال جداگانه نوشته می‌شود.
    let own_name = film.persian.split(" (").next().unwrap_or_default();
    if !own_name.is_empty() && own_name != film.name {
        about.push(own_name.to_owned());
    }
    if film.year > 0 {
        about.push(persian(&film.year.to_string()));
    }
    about.extend(film.genres.iter().take(3).map(|g| g.to_string()));
    if one.same_maker {
        about.push("از همین سازنده".into());
    }
    SimilarEntry {
        name: film.name.as_str().into(),
        about: about.join("، ").into(),
        exact: format!("{} ({})", film.name, film.year).into(),
    }
}
