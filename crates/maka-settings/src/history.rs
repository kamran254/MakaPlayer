//! یادِ فیلم‌ها: جای تماشا و تنظیم صدا و تصویر هر فیلم.
//!
//! فقط روی همین دستگاه و کنار تنظیمات نگه‌داری می‌شود.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// فیلم‌های قدیمی‌تر از این تعداد فراموش می‌شوند.
const REMEMBERED: usize = 200;
/// تماشای کوتاه‌تر از این (ثانیه) شروع حساب نمی‌شود.
const STARTED: f64 = 30.0;
/// پس از این کسر از فیلم، تیتراژ پایانی است و فیلم تمام‌شده حساب می‌شود.
const FINISHED: f64 = 0.95;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Film {
    /// مسیر فایل یا نشانی وب
    pub address: String,
    pub position: f64,
    pub duration: f64,
    /// آخرین تماشا، ثانیه از ۱۹۷۰؛ صفر یعنی معلوم نیست.
    pub seen: u64,
    /// تنظیم‌های صدا و تصویر که از حالت عادی خارج شده‌اند.
    pub tuning: BTreeMap<String, f32>,
}

impl Film {
    /// جایی که ادامهٔ تماشا معنی دارد.
    pub fn resume_at(&self) -> Option<f64> {
        (self.position > STARTED && self.position < self.duration * FINISHED)
            .then_some(self.position)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    film: Vec<Film>,
}

#[derive(Debug, Default)]
pub struct History {
    path: PathBuf,
    /// تازه‌ترین اول
    films: Vec<Film>,
}

impl History {
    /// فایل ناموجود یا خراب به فهرست خالی برمی‌گردد.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let file: File = fs::read_to_string(&path)
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default();
        let mut films = file.film;
        films.retain(|f| f.position.is_finite() && f.duration.is_finite());
        Self { path, films }
    }

    pub fn films(&self) -> &[Film] {
        &self.films
    }

    pub fn find(&self, address: &str) -> Option<&Film> {
        self.films.iter().find(|f| f.address == address)
    }

    /// ثبت وضعیت فیلم و آوردن آن به اول فهرست.
    pub fn remember(&mut self, film: Film) -> io::Result<()> {
        self.films.retain(|f| f.address != film.address);
        self.films.insert(0, film);
        self.films.truncate(REMEMBERED);
        self.save()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.films.clear();
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        let text = toml::to_string(&File {
            film: self.films.clone(),
        })
        .map_err(io::Error::other)?;
        super::replace_file(&self.path, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film(address: &str, position: f64) -> Film {
        Film {
            address: address.into(),
            position,
            duration: 1000.0,
            seen: 0,
            tuning: BTreeMap::from([("voice".into(), 0.5)]),
        }
    }

    #[test]
    fn films_come_back_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.toml");
        let mut history = History::open(&path);
        history.remember(film("D:\\فیلم\\یک.mkv", 100.0)).unwrap();
        history.remember(film("b", 200.0)).unwrap();
        history.remember(film("D:\\فیلم\\یک.mkv", 300.0)).unwrap();
        let history = History::open(&path);
        assert_eq!(history.films().len(), 2);
        assert_eq!(history.films()[0], film("D:\\فیلم\\یک.mkv", 300.0));
        assert_eq!(history.find("b"), Some(&film("b", 200.0)));
    }

    #[test]
    fn only_unfinished_films_are_resumed() {
        assert_eq!(film("a", 10.0).resume_at(), None);
        assert_eq!(film("a", 500.0).resume_at(), Some(500.0));
        assert_eq!(film("a", 980.0).resume_at(), None);
    }

    #[test]
    fn a_damaged_file_is_an_empty_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.toml");
        fs::write(&path, "film = 3").unwrap();
        assert!(History::open(&path).films().is_empty());
    }
}
