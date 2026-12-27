//! هماهنگ کردن زیرنویس با گفتار فیلم.
//!
//! جای جمله‌ها روی احتمال گفتار لغزانده می‌شود تا بیشترین گفتار زیر جمله‌ها بیفتد.
//! زیرنویسی که برای نسخهٔ دیگری از فیلم ساخته شده، گاهی جابه‌جا و گاهی هم کمی تندتر
//! یا کندتر است، چون همان فیلم با نرخ فریم دیگری پخش شده است.

use crate::Line;

/// نسبت نرخ فریم نسخه‌های رایج: ۲۳٫۹۷۶، ۲۴ و ۲۵. حالت بدون تغییر اول است.
const SPEEDS: [f64; 7] = [
    1.0,
    24.0 / 23.976,
    23.976 / 24.0,
    25.0 / 23.976,
    23.976 / 25.0,
    25.0 / 24.0,
    24.0 / 25.0,
];
/// بیشترین جابه‌جایی که جست‌وجو می‌شود، به ثانیه.
const REACH: f64 = 120.0;
/// زیرنویس معمولاً بعد از تمام شدن حرف هم می‌ماند؛ فقط اول آن حساب می‌شود.
const SPOKEN: f64 = 2.5;
/// بخش‌های پرحرف و کم‌حرف فیلم با میانگین همین‌قدر دور و برشان سنجیده می‌شوند.
const AROUND: f64 = 90.0;
/// جمله‌ها به این تعداد دسته تقسیم می‌شوند و همه باید به یک جواب برسند.
const WITNESSES: usize = 3;
const AGREEMENT: f64 = 0.6;
/// با جمله‌های کمتر از این نمی‌شود مطمئن بود.
const FEWEST: usize = 24;
/// جابه‌جایی کمتر از این به چشم نمی‌آید و زیرنویس دست نمی‌خورد.
const UNNOTICED: f64 = 0.35;
/// تشخیص گفتار همین‌قدر دیرتر از شروع حرف واکنش نشان می‌دهد.
const LATE: f64 = 0.1;

/// زمان تازهٔ هر جمله: `زمان × speed + delay`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub speed: f64,
    pub delay: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    /// زیرنویس از قبل با فیلم هماهنگ است.
    Fine,
    Move(Fit),
    /// جمله‌ها کم‌اند یا به گفتار این فیلم نمی‌خورند.
    Unsure,
}

/// `speech` احتمال گفتار در هر `step` ثانیه از اول فیلم است.
pub fn compare(lines: &[Line], speech: &[f32], step: f64) -> Verdict {
    let spans: Vec<_> = lines
        .iter()
        .filter(|l| is_spoken(&l.text))
        .map(|l| (l.start, l.end))
        .collect();
    if spans.len() < FEWEST || speech.is_empty() {
        return Verdict::Unsure;
    }
    let track = Track::new(speech, step);
    let mut best = track.best(&spans, 1.0);
    let mut speed = 1.0;
    for other in &SPEEDS[1..] {
        let found = track.best(&spans, *other);
        // تغییر سرعت فقط وقتی پذیرفته می‌شود که واقعاً بهتر باشد.
        if found.score > best.score * 1.02 {
            (best, speed) = (found, *other);
        }
    }
    let agreed = (0..WITNESSES).all(|w| {
        let some: Vec<_> = spans.iter().copied().skip(w).step_by(WITNESSES).collect();
        (track.best(&some, speed).delay - best.delay).abs() < AGREEMENT
    });
    if !agreed || best.score <= 0.0 {
        return Verdict::Unsure;
    }
    let delay = best.delay - LATE;
    let moved = |time: f64| (time * (speed - 1.0) + delay).abs();
    let (first, last) = (spans[0].0, spans[spans.len() - 1].0);
    if moved(first).max(moved(last)) < UNNOTICED {
        return Verdict::Fine;
    }
    Verdict::Move(Fit { speed, delay })
}

/// شرح صداها و ترانه‌ها گفتار نیستند.
fn is_spoken(text: &str) -> bool {
    let text = text.trim();
    let wrapped = |open, close| text.starts_with(open) && text.ends_with(close);
    !(text.contains(['♪', '♫', '#']) || wrapped('[', ']') || wrapped('(', ')'))
}

struct Found {
    score: f64,
    delay: f64,
}

struct Track {
    /// جمع گفتار از اول فیلم تا هر لحظه، نسبت به میانگین دور و برش
    sums: Vec<f64>,
    step: f64,
}

impl Track {
    fn new(speech: &[f32], step: f64) -> Self {
        let running = |values: &mut dyn Iterator<Item = f64>| {
            let mut sum = 0.0;
            let mut sums = vec![0.0];
            sums.extend(values.map(|v| {
                sum += v;
                sum
            }));
            sums
        };
        let raw = running(&mut speech.iter().map(|v| f64::from(*v)));
        let half = (AROUND / 2.0 / step) as usize;
        let mut above = speech.iter().enumerate().map(|(i, v)| {
            let (from, to) = (i.saturating_sub(half), (i + half + 1).min(speech.len()));
            f64::from(*v) - (raw[to] - raw[from]) / (to - from) as f64
        });
        Self {
            sums: running(&mut above),
            step,
        }
    }

    /// بهترین جابه‌جایی برای جمله‌هایی که `speed` برابر کشیده شده‌اند.
    fn best(&self, spans: &[(f64, f64)], speed: f64) -> Found {
        let last = self.sums.len() as i64 - 1;
        let reach = (REACH / self.step) as i64;
        let mut scores = vec![0.0; (2 * reach + 1) as usize];
        let mut length = 0.0;
        for (start, end) in spans {
            let start = start * speed;
            let end = (end * speed).min(start + SPOKEN);
            length += end - start;
            let index = |time: f64| (time / self.step).round() as i64 - reach;
            let (from, to) = (index(start), index(end));
            for (i, score) in scores.iter_mut().enumerate() {
                let at = |base: i64| self.sums[(base + i as i64).clamp(0, last) as usize];
                *score += at(to) - at(from);
            }
        }
        let (best, score) = scores
            .into_iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or_default();
        Found {
            // جمله‌های کشیده‌تر نباید فقط به‌خاطر طولشان برنده شوند.
            score: score / length.max(self.step).sqrt(),
            delay: (best as i64 - reach) as f64 * self.step,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f64 = 0.032;

    /// جمله‌هایی با فاصله و طول نامنظم در یک فیلم ۳۰ دقیقه‌ای.
    fn talk(seed: u64) -> Vec<Line> {
        let mut state = seed;
        let mut random = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 40) as f64 / (1u64 << 24) as f64
        };
        let mut time = 40.0;
        std::iter::from_fn(|| {
            time += 0.4 + random() * random() * 25.0;
            let line = Line {
                start: time,
                end: time + 0.8 + random() * 2.5,
                text: "سلام".into(),
            };
            time = line.end;
            (time < 1750.0).then_some(line)
        })
        .collect()
    }

    fn heard(lines: &[Line]) -> Vec<f32> {
        (0..(1800.0 / STEP) as usize)
            .map(|i| {
                let time = i as f64 * STEP - LATE;
                let talking = lines.iter().any(|l| l.start <= time && time < l.end);
                if talking { 0.9 } else { 0.05 }
            })
            .collect()
    }

    fn change(lines: &[Line], speed: f64, delay: f64) -> Vec<Line> {
        lines
            .iter()
            .map(|l| Line {
                start: (l.start - delay) / speed,
                end: (l.end - delay) / speed,
                text: l.text.clone(),
            })
            .collect()
    }

    #[test]
    fn a_moved_or_stretched_subtitle_is_found() {
        let lines = talk(1);
        let speech = heard(&lines);
        for (speed, delay) in [(1.0, 2.4), (1.0, -37.0), (25.0 / 23.976, 0.0), (0.96, 8.0)] {
            let Verdict::Move(fit) = compare(&change(&lines, speed, delay), &speech, STEP) else {
                panic!("{speed} {delay}");
            };
            assert!((fit.speed - speed).abs() < 1e-9, "{fit:?}");
            assert!((fit.delay - delay).abs() < 0.1, "{fit:?} {delay}");
        }
    }

    #[test]
    fn a_good_subtitle_is_left_alone() {
        let lines = talk(2);
        let speech = heard(&lines);
        assert_eq!(compare(&lines, &speech, STEP), Verdict::Fine);
        assert_eq!(
            compare(&change(&lines, 1.0, 0.2), &speech, STEP),
            Verdict::Fine
        );
    }

    #[test]
    fn a_strange_or_tiny_subtitle_is_not_trusted() {
        let lines = talk(3);
        let speech = heard(&lines);
        for other in 4..12 {
            assert_eq!(compare(&talk(other), &speech, STEP), Verdict::Unsure);
        }
        assert_eq!(compare(&lines[..10], &speech, STEP), Verdict::Unsure);
        assert_eq!(compare(&lines, &[], STEP), Verdict::Unsure);
        assert_eq!(compare(&lines, &vec![0.0; 50_000], STEP), Verdict::Unsure);
    }

    #[test]
    fn sounds_and_songs_are_not_speech() {
        assert!(is_spoken("سلام (آرام)"));
        for text in ["[در می‌زند]", "(music)", "♪ la la ♪"] {
            assert!(!is_spoken(text), "{text}");
        }
    }
}
