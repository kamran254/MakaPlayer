//! آماده کردن جمله‌ها برای مدل، و مرتب کردن ترجمه برای نمایش.

use std::ops::Range;

use maka_subtitle::Line;

/// مکث بلندتر از این یعنی جملهٔ بعد ادامهٔ همین نیست.
const PAUSE: f64 = 1.2;
const MOST_LINES: usize = 4;
const MOST_LETTERS: usize = 240;

fn ends_sentence(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', '”', '’', '»', ')', ']', '♪', ' '])
        .ends_with(['.', '!', '?', '…', '؟', '。', '！', '？', ':', '-', '–'])
}

fn starts_speaker(text: &str) -> bool {
    text.starts_with(['-', '–', '—', '‐'])
}

/// متنی که مثل صدا یا شعر، جمله‌ای تمام و جداست.
fn stands_alone(text: &str) -> bool {
    text.starts_with(['[', '(', '♪', '♫']) || starts_speaker(text)
}

/// یک جمله گاهی در چند زیرنویس پشت هم آمده است؛ با هم ترجمه می‌شوند تا معنی نشکند.
pub fn group(lines: &[Line]) -> Vec<Range<usize>> {
    let mut groups: Vec<Range<usize>> = Vec::new();
    let mut letters = 0;
    for (i, line) in lines.iter().enumerate() {
        let size = line.text.chars().count();
        let joins = groups.last().is_some_and(|g| {
            let before = &lines[i - 1];
            g.len() < MOST_LINES
                && letters + size < MOST_LETTERS
                && line.start - before.end < PAUSE
                && !ends_sentence(&before.text)
                && !stands_alone(&before.text)
                && !stands_alone(&line.text)
        });
        match groups.last_mut() {
            Some(last) if joins => {
                last.end = i + 1;
                letters += size;
            }
            _ => {
                groups.push(i..i + 1);
                letters = size;
            }
        }
    }
    groups
}

/// بخش کردن ترجمهٔ یک گروه بین زمان‌های همان زیرنویس‌ها.
pub fn spread(lines: &[Line], text: &str) -> Vec<Line> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return Vec::new();
    };
    if words.len() < lines.len() * 2 {
        return vec![Line {
            start: first.start,
            end: last.end,
            text: words.join(" "),
        }];
    }
    let size = |text: &str| text.chars().count() as f64;
    let whole: f64 = lines.iter().map(|l| size(&l.text)).sum();
    let all: f64 = words.iter().map(|w| size(w) + 1.0).sum();
    let mut parts = Vec::with_capacity(lines.len());
    let (mut from, mut wanted) = (0, 0.0);
    for (i, line) in lines.iter().enumerate() {
        let left = lines.len() - i - 1;
        wanted += size(&line.text) / whole.max(1.0) * all;
        let to = if left == 0 {
            words.len()
        } else {
            let mut so_far: f64 = words[..=from].iter().map(|w| size(w) + 1.0).sum();
            let mut best = (f64::INFINITY, from + 1);
            for to in from + 1..=words.len() - left {
                // شکستن بعد از ویرگول یا نقطه طبیعی‌تر است.
                let natural = words[to - 1].ends_with(['،', ',', '.', '؟', '?', '!', '؛', ';']);
                let cost = (so_far - wanted).abs() - if natural { 8.0 } else { 0.0 };
                if cost < best.0 {
                    best = (cost, to);
                }
                so_far += words.get(to).map_or(0.0, |w| size(w) + 1.0);
            }
            best.1
        };
        parts.push(Line {
            text: words[from..to].join(" "),
            ..line.clone()
        });
        from = to;
    }
    parts
}

/// تکه‌ای که جدا ترجمه می‌شود، با نشانه‌های دو طرفش که همان‌طور می‌مانند.
#[derive(Debug, PartialEq)]
pub struct Sentence<'a> {
    pub before: &'a str,
    pub text: &'a str,
    pub after: &'a str,
}

/// بعد از این‌ها نقطه پایان جمله نیست.
const SHORT: [&str; 14] = [
    "mr", "mrs", "ms", "dr", "st", "jr", "sr", "prof", "lt", "col", "sgt", "capt", "gen", "vs",
];

fn is_short(word: &str) -> bool {
    let word = word.trim_start_matches(|c: char| !c.is_alphabetic());
    let one = word.chars().count() == 1 && word.chars().all(char::is_uppercase) && word != "I";
    one || SHORT.contains(&word.to_lowercase().as_str())
}

pub fn sentences(text: &str) -> Vec<Sentence<'_>> {
    let mut cuts = vec![0];
    let mut letters = text.char_indices().peekable();
    while let Some((i, c)) = letters.next() {
        let next = letters.peek().map(|(_, c)| *c);
        let end = i + c.len_utf8();
        let cut = match c {
            '。' | '！' | '？' => next.is_none_or(|n| !"。！？」』".contains(n)),
            '.' | '!' | '?' | '…' | '؟' if next == Some(' ') => {
                let word = text[..i].rsplit(' ').next().unwrap_or_default();
                // «صبر کن… من» ادامهٔ همان جمله است.
                let goes_on = text[end..].trim_start().starts_with(char::is_lowercase);
                !(goes_on || c == '.' && is_short(word))
            }
            // حرف نفر بعدی در همان زیرنویس
            ' ' => starts_speaker(text) && starts_speaker(&text[end..]),
            ']' => next == Some(' '),
            _ => false,
        };
        if cut {
            cuts.push(end);
        }
    }
    cuts.push(text.len());
    let parts = cuts.windows(2).map(|w| text[w[0]..w[1]].trim());
    parts.filter(|p| !p.is_empty()).map(bare).collect()
}

fn bare(text: &str) -> Sentence<'_> {
    let mark = |c: char| {
        c.is_whitespace()
            || matches!(c, '-' | '–' | '—' | '♪' | '♫' | '[' | ']' | '(' | ')' | '#')
            || matches!(
                c,
                '"' | '“' | '”' | '«' | '»' | '「' | '」' | '『' | '』' | '*'
            )
    };
    let start = text.find(|c| !mark(c)).unwrap_or(text.len());
    let end = start + text[start..].trim_end_matches(mark).len();
    Sentence {
        before: &text[..start],
        text: &text[start..end],
        after: &text[end..],
    }
}

/// متنی که همه‌اش با حرف بزرگ است، برای مدل عادی نوشته می‌شود.
pub fn calm(text: &str) -> String {
    let words = text.split_whitespace().count();
    let shouted = text.chars().any(char::is_uppercase) && !text.chars().any(char::is_lowercase);
    if !shouted || words < 2 {
        return text.to_owned();
    }
    let lower = text.to_lowercase();
    let mut letters = lower.chars();
    letters.next().map_or(String::new(), |c| {
        c.to_uppercase().chain(letters).collect::<String>()
    })
}

/// نشانهٔ آخر ترجمه با نشانهٔ آخر خود جمله یکی باشد.
fn same_end(source: &str, text: &str, persian: bool) -> String {
    let marks = ['.', '!', '?', '…', '؟', '。', '！', '？', ',', '،', ' '];
    let end = &source[source.trim_end_matches(marks).len()..];
    let body = text.trim_end_matches(marks);
    if body.is_empty() {
        return text.trim().to_owned();
    }
    let question = if persian { "؟" } else { "?" };
    let mut mark = String::new();
    if end.contains("...") || end.contains('…') {
        mark.push('…');
    }
    if end.contains(['?', '؟', '？']) {
        mark.push_str(question);
    }
    if end.contains(['!', '！']) {
        mark.push('!');
    }
    if mark.is_empty() {
        if end.contains(['.', '。']) {
            mark.push('.');
        } else if end.contains([',', '،']) {
            mark.push(if persian { '،' } else { ',' });
        }
    }
    format!("{body}{mark}")
}

pub fn finish(source: &str, text: &str, to: &str) -> String {
    let persian = to == "fa";
    let text = same_end(source, text, persian);
    if persian {
        return tidy_persian(&text);
    }
    // ادامهٔ جملهٔ قبل با حرف بزرگ شروع نمی‌شود.
    let small = source.chars().next().is_some_and(char::is_lowercase);
    let mut letters = text.chars();
    match letters.next() {
        Some(c) if !small => c.to_uppercase().chain(letters).collect(),
        _ => text,
    }
}

const HALF_SPACE: char = '\u{200c}';

/// فعل‌هایی که بعد از «می» می‌آیند؛ «میدان» و «میمون» فعل نیستند.
const STEMS: [&str; 44] = [
    "کن",
    "خوا",
    "تون",
    "توان",
    "دون",
    "دانم",
    "دانی",
    "داند",
    "دانست",
    "بین",
    "زن",
    "گیر",
    "گرد",
    "ذار",
    "گذ",
    "خور",
    "مونم",
    "مونی",
    "مونه",
    "مانم",
    "ماند",
    "پرس",
    "فهم",
    "ترس",
    "کش",
    "نویس",
    "خون",
    "شد",
    "شه",
    "شم",
    "شن",
    "شو",
    "گم",
    "گی",
    "گه",
    "گن",
    "گو",
    "ره",
    "رم",
    "رو",
    "رس",
    "خند",
    "دم",
    "ده",
];

fn split_verb(word: &str) -> Option<(&str, &str)> {
    let (head, rest) = ["نمی", "می"]
        .iter()
        .find_map(|h| word.strip_prefix(h).map(|rest| (*h, rest)))?;
    let known = STEMS.iter().any(|s| rest.starts_with(s));
    (known && rest.chars().count() > 1).then_some((head, rest))
}

/// حرف‌های عربی، نیم‌فاصله و نشانه‌ها، به رسم فارسی.
pub fn tidy_persian(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| match c {
            'ي' | 'ى' => 'ی',
            'ك' => 'ک',
            '?' => '؟',
            ',' => '،',
            ';' => '؛',
            '0'..='9' => char::from_u32('۰' as u32 + (c as u32 - '0' as u32)).unwrap_or(c),
            '٠'..='٩' => char::from_u32('۰' as u32 + (c as u32 - '٠' as u32)).unwrap_or(c),
            _ => c,
        })
        .collect();
    let mut out = String::with_capacity(text.len() + 8);
    let mut prefix = false;
    for word in text.split_whitespace() {
        let bare = word.trim_end_matches(|c: char| !c.is_alphabetic());
        // بعد از ویرگول و نقطه، «ها؟» خودش یک کلمه است.
        let after_word = out.ends_with(char::is_alphabetic);
        let suffix = matches!(
            bare,
            "ها" | "های"
                | "هایی"
                | "هام"
                | "هات"
                | "هاش"
                | "هامون"
                | "هاتون"
                | "هاشون"
                | "هایم"
                | "هایت"
                | "هایش"
                | "هایمان"
                | "هایتان"
                | "هایشان"
                | "ترین"
        ) && after_word;
        let mark = word.starts_with(['،', '؛', '؟', '.', '!', ':', '…', '»', ')']);
        if !out.is_empty() && !mark {
            out.push(if prefix || suffix { HALF_SPACE } else { ' ' });
        }
        match split_verb(word) {
            Some((head, rest)) => {
                out.push_str(head);
                out.push(HALF_SPACE);
                out.push_str(rest);
            }
            None => out.push_str(word),
        }
        prefix = matches!(word, "می" | "نمی");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: f64, end: f64, text: &str) -> Line {
        Line {
            start,
            end,
            text: text.into(),
        }
    }

    #[test]
    fn a_sentence_over_two_lines_is_one_group() {
        let lines = [
            line(0.0, 2.0, "I always thought that"),
            line(2.1, 4.0, "you would come back."),
            line(4.2, 5.0, "I waited"),
            line(9.0, 10.0, "for years."),
            line(10.1, 11.0, "[door opens]"),
            line(11.1, 12.0, "who is"),
            line(12.0, 13.0, "- there?"),
        ];
        assert_eq!(group(&lines), [0..2, 2..3, 3..4, 4..5, 5..6, 6..7]);
    }

    #[test]
    fn translation_goes_back_to_the_same_times() {
        let lines = [
            line(0.0, 2.0, "aaaa bbbb cccc"),
            line(2.1, 4.0, "dddd eeee"),
        ];
        let out = spread(&lines, "یک دو سه، چهار پنج");
        assert_eq!(out[0], line(0.0, 2.0, "یک دو سه،"));
        assert_eq!(out[1], line(2.1, 4.0, "چهار پنج"));
        // برای دو تکه کوتاه است و یک‌جا می‌ماند.
        assert_eq!(spread(&lines, "بله"), [line(0.0, 4.0, "بله")]);
        for words in 1..12 {
            let text = vec!["کلمه"; words].join(" ");
            let parts = spread(
                &[lines[0].clone(), lines[1].clone(), lines[1].clone()],
                &text,
            );
            let joined: Vec<&str> = parts.iter().map(|l| l.text.as_str()).collect();
            assert_eq!(joined.join(" "), text);
            assert!(parts.iter().all(|l| !l.text.is_empty()));
        }
    }

    #[test]
    fn sentences_keep_their_marks() {
        let parts = |t| -> Vec<&str> { sentences(t).iter().map(|s| s.text).collect() };
        assert_eq!(
            parts("Mr. Smith is here. Run!"),
            ["Mr. Smith is here.", "Run!"]
        );
        assert_eq!(parts("It costs 3.5 dollars."), ["It costs 3.5 dollars."]);
        assert_eq!(parts("Wait... don't go."), ["Wait... don't go."]);
        assert_eq!(parts("- Hi there - Hello."), ["Hi there", "Hello."]);
        assert_eq!(parts("逃げろ！早く。"), ["逃げろ！", "早く。"]);
        assert_eq!(parts("well-known man"), ["well-known man"]);
        let song = &sentences("♪ Let it be ♪")[0];
        assert_eq!(
            (song.before, song.text, song.after),
            ("♪ ", "Let it be", " ♪")
        );
        assert_eq!(parts("♪ ♪"), [""]);
    }

    #[test]
    fn persian_is_written_properly() {
        assert_eq!(tidy_persian("من نمي خواهم , باشه?"), "من نمی‌خواهم، باشه؟");
        assert_eq!(tidy_persian("چیکار میکنی"), "چیکار می‌کنی");
        assert_eq!(tidy_persian("میمون ها در میدان"), "میمون‌ها در میدان");
        assert_eq!(tidy_persian("میای، ها ؟"), "میای، ها؟");
        assert_eq!(tidy_persian("ساعت 10"), "ساعت ۱۰");
        assert_eq!(finish("Who?", "کی.", "fa"), "کی؟");
        assert_eq!(finish("so I", "پس من.", "fa"), "پس من");
        assert_eq!(finish("بیا.", "come", "en"), "Come.");
    }

    #[test]
    fn shouting_is_calmed() {
        assert_eq!(calm("GET OUT OF HERE!"), "Get out of here!");
        assert_eq!(calm("NASA"), "NASA");
        assert_eq!(calm("Get OUT"), "Get OUT");
    }
}
