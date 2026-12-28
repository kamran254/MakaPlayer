//! شکستن نوشتهٔ یک نفس به خط‌هایی که می‌شود خواند، از روی زمان تک‌تک کلمه‌ها.

/// بیشترین نوشتهٔ یک زیرنویس (دو خط) و بیشترین زمان ماندنش
const MOST: usize = 84;
const LONGEST: f64 = 7.0;
/// سکوتی که یعنی جملهٔ بعدی جداست.
const PAUSE: f64 = 1.2;

/// یک کلمه، همراه فاصلهٔ پیش از آن، و زمان گفته شدنش
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub at: f64,
    pub text: String,
}

/// نوشته‌هایی از کلمه‌های پشت سر هم؛ زمان‌ها از اول تکه است.
pub fn split(words: &[Word]) -> Vec<(f64, f64, String)> {
    let mut words = words.to_vec();
    settle(&mut words);
    let mut lines = Vec::new();
    halve(&words, &mut lines);
    // زمان مدل کمی بعد از شروع کلمه است.
    for i in 0..lines.len() {
        let before = i.checked_sub(1).map_or(0.0, |b: usize| lines[b].1);
        lines[i].0 = (lines[i].0 - 0.25).max(before.min(lines[i].0));
    }
    lines
}

/// مدل کلمهٔ اول را گاهی در سکوت پیش از جمله می‌گذارد.
fn settle(words: &mut [Word]) {
    if let [first, second, ..] = words
        && second.at - first.at > PAUSE
    {
        first.at = second.at - 0.3;
    }
}

fn halve(words: &[Word], lines: &mut Vec<(f64, f64, String)>) {
    let (Some(first), Some(last)) = (words.first(), words.last()) else {
        return;
    };
    let length: usize = words.iter().map(|w| w.text.chars().count()).sum();
    let gap = |i: usize| words[i].at - words[i - 1].at;
    let longest = (1..words.len()).max_by(|a, b| gap(*a).total_cmp(&gap(*b)));
    let at = match longest {
        Some(i) if gap(i) > PAUSE => i,
        Some(_) if length > MOST || last.at - first.at > LONGEST => {
            let mut read = 0;
            let mut best = (f64::MAX, 1);
            for i in 1..words.len() {
                read += words[i - 1].text.chars().count();
                let off = (read as f64 / length as f64 - 0.5).abs();
                let ending = match words[i - 1].text.chars().last() {
                    Some('.' | '?' | '!' | '؟' | '…' | '。' | '？' | '！') => 0.4,
                    Some(',' | '،' | ';' | '؛' | ':' | '、' | '，') => 0.2,
                    _ => 0.0,
                };
                let score = off - ending - gap(i) * 0.1;
                if score < best.0 {
                    best = (score, i);
                }
            }
            best.1
        }
        _ => {
            let text: String = words.iter().map(|w| w.text.as_str()).collect();
            lines.push((first.at, last.at + 0.5, text.trim().to_owned()));
            return;
        }
    };
    halve(&words[..at], lines);
    halve(&words[at..], lines);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[(f64, &str)]) -> Vec<Word> {
        let word = |(at, text): &(f64, &str)| Word {
            at: *at,
            text: format!(" {text}"),
        };
        list.iter().map(word).collect()
    }

    #[test]
    fn a_pause_starts_a_new_line() {
        let lines = split(&words(&[
            (3.4, "We"),
            (5.2, "have"),
            (6.2, "started"),
            (24.1, "Look"),
            (25.1, "Celia"),
        ]));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].2, "We have started");
        assert!((lines[0].0 - 4.65).abs() < 0.01, "{lines:?}");
        assert_eq!(lines[1].2, "Look Celia");
        assert!((lines[1].0 - 23.85).abs() < 0.01, "{lines:?}");
    }

    #[test]
    fn a_long_breath_is_split_where_a_sentence_ends() {
        let text = "We have to follow our passions. You have your robotics, and I \
                    just want to be awesome in space, far away.";
        let words = text.split_whitespace().enumerate();
        let words: Vec<_> = words.map(|(i, w)| (i as f64 * 0.3, w)).collect();
        let lines = split(&self::words(&words));
        assert_eq!(lines[0].2, "We have to follow our passions.");
        assert_eq!(lines.len(), 2);
        assert!(lines[1].0 <= lines[0].1);
        assert!(split(&[]).is_empty());
    }
}
