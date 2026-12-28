//! ترجمهٔ یک جمله از زبانی به زبان دیگر.

use std::io;

use crate::network::{Network, State};
use crate::pieces::Pieces;

/// بلندتر از این یک‌جا ترجمه نمی‌شود؛ مدل با جمله‌های کوتاه‌تر آموزش دیده است.
const LONGEST: usize = 160;
/// تعداد ترجمه‌هایی که هم‌زمان جلو می‌روند تا بهترین انتخاب شود.
const BEAM: usize = 3;

pub struct Engine {
    network: Network,
    pieces: Pieces,
}

struct Attempt {
    words: Vec<u32>,
    score: f32,
    state: State,
}

impl Attempt {
    /// ترجمهٔ کوتاه‌تر نباید فقط به‌خاطر کوتاهی برنده شود.
    fn worth(&self) -> f32 {
        self.score / (self.words.len() + 1) as f32
    }
}

impl Engine {
    pub fn read(model: &[u8], vocabulary: &[u8]) -> io::Result<Self> {
        let network = Network::read(model)?;
        let pieces = Pieces::read(vocabulary)?;
        if pieces.end() as usize >= network.vocabulary() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "model and vocabulary differ",
            ));
        }
        Ok(Self { network, pieces })
    }

    pub fn translate(&self, text: &str) -> String {
        let mut words = self.pieces.encode(text);
        words.retain(|w| (*w as usize) < self.network.vocabulary());
        if words.iter().all(|w| *w == self.pieces.unknown()) {
            return text.trim().to_owned();
        }
        let parts = words.chunks(LONGEST).map(|part| {
            let mut part = part.to_vec();
            part.push(self.pieces.end());
            self.pieces.decode(&self.search(&part))
        });
        parts.collect::<Vec<_>>().join(" ")
    }

    fn search(&self, words: &[u32]) -> Vec<u32> {
        let source = self.network.read_source(words);
        let mut open = vec![Attempt {
            words: Vec::new(),
            score: 0.0,
            state: self.network.start(),
        }];
        let mut done: Vec<Attempt> = Vec::new();
        for _ in 0..words.len() * 2 + 8 {
            let mut next: Vec<(f32, usize, u32)> = Vec::new();
            for (i, attempt) in open.iter_mut().enumerate() {
                let last = attempt.words.last().copied();
                let scores = self.network.step(&source, &mut attempt.state, last);
                next.extend(self.best(&scores).map(|(w, s)| (attempt.score + s, i, w)));
            }
            next.sort_by(|a, b| b.0.total_cmp(&a.0));
            next.truncate(BEAM);
            let mut grown = Vec::new();
            for (score, from, word) in next {
                let from = &open[from];
                let mut attempt = Attempt {
                    words: from.words.clone(),
                    score,
                    state: from.state.clone(),
                };
                if word == self.pieces.end() {
                    done.push(attempt);
                } else {
                    attempt.words.push(word);
                    grown.push(attempt);
                }
            }
            open = grown;
            if open.is_empty() || done.len() >= BEAM {
                break;
            }
        }
        let best = |all: Vec<Attempt>| {
            all.into_iter()
                .max_by(|a, b| a.worth().total_cmp(&b.worth()))
        };
        best(done)
            .or_else(|| best(open))
            .map(|a| a.words)
            .unwrap_or_default()
    }

    /// محتمل‌ترین واژه‌های بعدی، به تعداد `beam`
    fn best(&self, scores: &[f32]) -> impl Iterator<Item = (u32, f32)> + use<> {
        let mut top: Vec<(u32, f32)> = Vec::with_capacity(BEAM + 1);
        for (word, score) in (0u32..).zip(scores) {
            let full = top.len() == BEAM;
            if (full && top.last().is_some_and(|t| t.1 >= *score)) || word == self.pieces.unknown()
            {
                continue;
            }
            let at = top.partition_point(|t| t.1 >= *score);
            top.insert(at, (word, *score));
            top.truncate(BEAM);
        }
        top.into_iter()
    }
}
