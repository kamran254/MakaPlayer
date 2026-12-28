//! ترجمهٔ زیرنویس روی همین کامپیوتر.
//!
//! مدل‌های Firefox Translations یک بار دانلود می‌شوند و بعد از آن اینترنت لازم نیست. اجرای
//! مدل همین‌جا نوشته شده است و کتابخانهٔ جدایی نمی‌خواهد.

mod catalog;
mod engine;
mod network;
mod pieces;
mod text;

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use maka_subtitle::Line;

pub use catalog::{Pair, Piece, guess, is_written_in, known, route};
use engine::Engine;

/// تعداد گروه‌هایی که در هر نوبت ترجمه می‌شود؛ بعد از هر نوبت نتیجه نشان داده می‌شود.
const TURN: usize = 12;

const ARABIC: [&str; 3] = ["fa", "ar", "ur"];
const NOT_LATIN: [&str; 16] = [
    "fa", "ar", "ur", "he", "ru", "uk", "bg", "el", "ja", "ko", "zh", "hi", "bn", "ta", "te", "th",
];

/// همهٔ فایل‌هایی که این مسیر لازم دارد.
pub fn pieces(route: &[&Pair], folder: &Path) -> Vec<Piece> {
    route.iter().flat_map(|p| p.pieces(folder)).collect()
}

pub struct Translator {
    steps: Vec<(Engine, &'static str)>,
    /// خط دو زبان فرق دارد و جملهٔ از پیش ترجمه‌شده شناختنی است.
    scripts_differ: bool,
    /// جملهٔ تکراری دوباره ترجمه نمی‌شود.
    memory: Mutex<HashMap<String, String>>,
}

impl Translator {
    pub fn load(route: &[&'static Pair], folder: &Path) -> io::Result<Self> {
        let steps = route.iter().map(|p| Ok((p.load(folder)?, p.to)));
        Ok(Self {
            steps: steps.collect::<io::Result<_>>()?,
            scripts_differ: match (route.first(), route.last()) {
                (Some(first), Some(last)) if last.to == "fa" => !ARABIC.contains(&first.from),
                (Some(first), _) => NOT_LATIN.contains(&first.from),
                _ => false,
            },
            memory: Mutex::default(),
        })
    }

    fn to(&self) -> Option<&'static str> {
        self.steps.last().map(|(_, to)| *to)
    }

    pub fn translate(&self, text: &str) -> String {
        let known = |memory: &Mutex<HashMap<String, String>>| {
            let memory = memory.lock().unwrap_or_else(|e| e.into_inner());
            memory.get(text).cloned()
        };
        if let Some(done) = known(&self.memory) {
            return done;
        }
        if self.scripts_differ && self.to().is_some_and(|to| is_written_in(text, to)) {
            return text.to_owned();
        }
        let steps = self.steps.iter();
        let done = steps.fold(text.to_owned(), |text, (engine, to)| {
            step(engine, to, &text)
        });
        let mut memory = self.memory.lock().unwrap_or_else(|e| e.into_inner());
        memory.insert(text.to_owned(), done.clone());
        done
    }

    /// ترجمهٔ همهٔ جمله‌ها، از جای تماشا به بعد و سپس از اول.
    ///
    /// `report` بعد از هر نوبت آنچه را آماده است و سهم انجام‌شده را می‌گیرد؛ با `false` کار
    /// متوقف می‌شود. `viewer` جای فعلی تماشاست.
    pub fn lines(
        &self,
        lines: &[Line],
        threads: usize,
        viewer: impl Fn() -> f64,
        mut report: impl FnMut(Vec<Line>, f64) -> bool,
    ) {
        let groups = text::group(lines);
        let mut done: Vec<Option<Vec<Line>>> = vec![None; groups.len()];
        loop {
            let now = viewer();
            let open = |from: usize| (from..groups.len()).filter(|i| done[*i].is_none());
            let near = groups.partition_point(|g| lines[g.end - 1].end < now);
            let mut turn: Vec<usize> = open(near).take(TURN).collect();
            if turn.is_empty() {
                turn = open(0).take(TURN).collect();
            }
            if turn.is_empty() {
                break;
            }
            let next = AtomicUsize::new(0);
            let work = || {
                let mut mine = Vec::new();
                while let Some(i) = turn.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let lines = &lines[groups[*i].clone()];
                    let whole: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
                    let text = self.translate(&whole.join(" "));
                    mine.push((*i, text::spread(lines, &text)));
                }
                mine
            };
            let results: Vec<_> = std::thread::scope(|s| {
                let hands: Vec<_> = (1..threads).map(|_| s.spawn(work)).collect();
                let mut all = work();
                all.extend(hands.into_iter().filter_map(|h| h.join().ok()).flatten());
                all
            });
            for i in &turn {
                done[*i] = Some(Vec::new());
            }
            for (i, lines) in results {
                done[i] = Some(lines);
            }
            let count = done.iter().flatten().count();
            let ready = done.iter().flatten().flatten().cloned().collect();
            if !report(ready, count as f64 / groups.len() as f64) {
                break;
            }
        }
    }
}

fn step(engine: &Engine, to: &str, text: &str) -> String {
    let sentences = text::sentences(text);
    let parts = sentences.iter().map(|s| {
        if s.text.chars().all(|c| !c.is_alphabetic()) {
            // عددها ترجمه نمی‌خواهند ولی رقم فارسی می‌خواهند.
            let text = match to {
                "fa" => text::tidy_persian(s.text),
                _ => s.text.to_string(),
            };
            return format!("{}{text}{}", s.before, s.after);
        }
        let text = engine.translate(&text::calm(s.text));
        let text = text::finish(s.text, &text, to);
        format!("{}{text}{}", s.before, s.after)
    });
    parts.collect::<Vec<_>>().join(" ")
}
