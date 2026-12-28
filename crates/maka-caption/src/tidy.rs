//! تمیز کردن نوشتهٔ مدل: مدل جایی که کسی حرف نمی‌زند هم گاهی چیزی می‌نویسد.

use std::ops::Range;

use maka_subtitle::Line;

const SPOKEN: f32 = 0.4;
/// هر خط زیرنویس روی تصویر
const WIDE: usize = 42;

/// زمان‌ها و `chances` هر دو از اول همان تکه‌اند.
pub fn tidy(heard: &[(f64, f64, String)], chances: &[f32], step: f64) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for (start, end, text) in heard {
        let Some(text) = clean(text) else { continue };
        let Some(spoken) = spoken_part(*start..*end, chances, step) else {
            continue;
        };
        // ته‌ماندهٔ تکه گاهی دوباره نوشته می‌شود.
        if lines
            .last()
            .is_some_and(|l| end - start < 1.2 && start - l.end < 1.0 && echoes(&l.text, &text))
        {
            continue;
        }
        // مدل گاهی روی یک جمله گیر می‌کند.
        let stuck = lines.iter().rev().take(2).filter(|l| l.text == text);
        if stuck.count() == 2 {
            continue;
        }
        if let Some(last) = lines.last_mut() {
            last.end = last.end.min(spoken.start.max(last.start + 0.3));
        }
        lines.push(Line {
            start: spoken.start,
            end: spoken.end,
            text,
        });
    }
    lines
}

/// بخشی از بازه که واقعاً کسی حرف می‌زند، با کمی حاشیه برای خواندن.
fn spoken_part(range: Range<f64>, chances: &[f32], step: f64) -> Option<Range<f64>> {
    let from = ((range.start - 0.2).max(0.0) / step) as usize;
    let to = ((range.end + 0.2) / step).ceil() as usize;
    let part = chances.get(from..to.min(chances.len()))?;
    let first = part.iter().position(|c| *c >= SPOKEN)?;
    let last = part.iter().rposition(|c| *c >= SPOKEN)?;
    let at = |i: usize| (from + i) as f64 * step;
    let start = (at(first) - 0.1).max(range.start - 0.2).max(0.0);
    Some(start..(at(last + 1) + 0.35).max(start + 0.8))
}

fn echoes(before: &str, text: &str) -> bool {
    let plain = |t: &str| {
        let words = t.split_whitespace();
        let words = words.map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        });
        words.collect::<Vec<_>>()
    };
    let (before, text) = (plain(before), plain(text));
    text.len() > 1 && before.ends_with(&text)
}

fn clean(text: &str) -> Option<String> {
    let text = text.trim().trim_start_matches(['-', '–', '—']).trim();
    let noted = |open: char, close: char| text.starts_with(open) && text.ends_with(close);
    // توضیح صدا مثل (موسیقی) گفت‌وگو نیست.
    if noted('(', ')') || noted('[', ']') || noted('*', '*') || text.contains('♪') {
        return None;
    }
    if !text.chars().any(char::is_alphanumeric) {
        return None;
    }
    Some(wrap(text))
}

/// جملهٔ بلند از نزدیک‌ترین فاصله به وسط دو خط می‌شود.
fn wrap(text: &str) -> String {
    let long = text.chars().count();
    if long <= WIDE {
        return text.to_owned();
    }
    let middle = text.char_indices().nth(long / 2).map_or(0, |(i, _)| i);
    let spaces = text.char_indices().filter(|(_, c)| *c == ' ');
    match spaces.min_by_key(|(i, _)| i.abs_diff(middle)) {
        Some((at, _)) => format!("{}\n{}", &text[..at], &text[at + 1..]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: f64, end: f64, text: &str) -> (f64, f64, String) {
        (start, end, text.to_owned())
    }

    #[test]
    fn only_what_someone_said_stays() {
        // از ثانیهٔ ۲ تا ۶ کسی حرف می‌زند.
        let mut chances = vec![0.05; 100];
        chances[20..60].fill(0.9);
        let heard = [
            line(0.0, 1.5, "Thanks for watching!"),
            line(1.0, 4.0, "- You're a jerk, Tom."),
            line(4.0, 6.0, "(soft music)"),
            line(
                4.0,
                9.0,
                "Look, we have to follow our passions, whatever it costs.",
            ),
        ];
        let lines = tidy(&heard, &chances, 0.1);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "You're a jerk, Tom.");
        assert!((lines[0].start - 1.9).abs() < 0.01, "{:?}", lines[0]);
        assert!(lines[0].end <= lines[1].start + 0.01);
        assert!(lines[1].text.contains('\n'));
        assert!((lines[1].end - 6.35).abs() < 0.01, "{:?}", lines[1]);
    }

    #[test]
    fn a_stuck_model_does_not_fill_the_screen() {
        let heard: Vec<_> = (0..8)
            .map(|i| line(f64::from(i), f64::from(i) + 1.0, "نه"))
            .collect();
        assert_eq!(tidy(&heard, &[0.9; 100], 0.1).len(), 2);
    }
}
