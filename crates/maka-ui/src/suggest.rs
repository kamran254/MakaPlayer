//! «پیشنهاد فیلم»: نام چند فیلم خوب، هم‌ژانر و هم‌سبک با فیلم در حال پخش.

use std::cell::{Cell, OnceCell};
use std::path::Path;
use std::sync::Arc;

use maka_films::{Film, Films, Suggestion};
use slint::{ModelRc, VecModel};

use crate::app;
use crate::labels::persian;
use crate::web::is_web;
use crate::window::{Panel, PlayerWindow, SimilarEntry};

thread_local! {
    static FILMS: OnceCell<Arc<Films>> = const { OnceCell::new() };
    static LOADING: Cell<bool> = const { Cell::new(false) };
}

/// باز کردن فهرست چند ده هزار فیلم کمی طول می‌کشد و نباید رابط را نگه دارد.
fn films() -> Option<Arc<Films>> {
    let ready = FILMS.with(|films| films.get().cloned());
    if ready.is_none() && !LOADING.replace(true) {
        std::thread::spawn(|| {
            let films = Arc::new(Films::load());
            let _ = slint::invoke_from_event_loop(move || {
                FILMS.with(|ready| ready.set(films).ok());
                for window in app::windows() {
                    window.suggest();
                }
            });
        });
    }
    ready
}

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
        let film = if is_web(&address) {
            let title = self.shown_name().unwrap_or_default();
            films.recognize([title.as_str()])
        } else {
            films.of_file(Path::new(&address))
        };
        self.show_found(&films, film, || {
            "این فیلم را از نام فایلش نشناختم. نامش را بالا، به انگلیسی یا فارسی، بنویسید.".into()
        });
    }

    /// پیشنهاد برای نامی که بیننده نوشته است
    pub fn suggest_for(&self, words: &str) {
        if words.trim().is_empty() {
            self.suggest();
            return;
        }
        if let Some(films) = films() {
            self.show_found(&films, films.search(words), || {
                "فیلمی با این نام در فهرست نیست. نام اصلی یا انگلیسی‌اش را امتحان کنید.".into()
            });
        }
    }

    fn show_found(&self, films: &Films, film: Option<usize>, lost: impl FnOnce() -> String) {
        let Some(film) = film else {
            self.show_similar("", &lost(), &[]);
            return;
        };
        let like = films.like(film);
        let own = films.get(film);
        let title = format!("شبیه {}", titled(&own));
        let note = if like.is_empty() {
            "ژانر این فیلم در فهرست نوشته نشده و پیشنهادی برایش ندارم."
        } else {
            ""
        };
        self.show_similar(&title, note, &like);
    }

    fn show_similar(&self, title: &str, note: &str, like: &[Suggestion]) {
        let model = self.model();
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
fn titled(film: &Film) -> String {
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
    about.push(persian(&film.year.to_string()));
    about.push(
        film.genres
            .iter()
            .take(3)
            .copied()
            .collect::<Vec<_>>()
            .join("، "),
    );
    if one.same_maker {
        about.push("از همین سازنده".into());
    }
    SimilarEntry {
        name: film.name.as_str().into(),
        about: about.join("، ").into(),
    }
}
