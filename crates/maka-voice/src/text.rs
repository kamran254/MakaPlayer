//! آماده کردن متن فارسی برای خواندن: یکدست کردن حرف‌ها، نوشتن عددها با حروف، و شکستن به
//! تکه‌هایی که مدل می‌شناسد.

use std::collections::HashMap;

/// تکه‌های متن به ترتیب شمارهٔ خودشان. هر چه تکه‌ای جلوتر باشد زودتر چسبانده می‌شود.
static WORDS: &str = include_str!("../data/words.txt");
/// نشانهٔ فاصله در فهرست تکه‌ها
const SPACE: char = '▁';
const HALF_SPACE: char = '\u{200c}';
const LETTERS: &str = "آابپتثجچحخدذرزژسشصضطظعغفقکگلمنوهیئ";
const MARKS: &str = ".،؛؟!:";
/// رقم‌های شماره‌ای بلندتر از این یکی‌یکی خوانده می‌شود.
const LONGEST_NUMBER: usize = 12;

const ONES: [&str; 20] = [
    "",
    "یک",
    "دو",
    "سه",
    "چهار",
    "پنج",
    "شش",
    "هفت",
    "هشت",
    "نه",
    "ده",
    "یازده",
    "دوازده",
    "سیزده",
    "چهارده",
    "پانزده",
    "شانزده",
    "هفده",
    "هجده",
    "نوزده",
];
const TENS: [&str; 10] = [
    "",
    "",
    "بیست",
    "سی",
    "چهل",
    "پنجاه",
    "شصت",
    "هفتاد",
    "هشتاد",
    "نود",
];
const HUNDREDS: [&str; 10] = [
    "",
    "صد",
    "دویست",
    "سیصد",
    "چهارصد",
    "پانصد",
    "ششصد",
    "هفتصد",
    "هشتصد",
    "نهصد",
];
const STEPS: [(u64, &str); 4] = [
    (1_000_000_000_000, "تریلیون"),
    (1_000_000_000, "میلیارد"),
    (1_000_000, "میلیون"),
    (1_000, "هزار"),
];

fn small(n: u64) -> String {
    let n = n as usize;
    let rest = n % 100;
    let mut parts = vec![HUNDREDS[n / 100]];
    if rest < 20 {
        parts.push(ONES[rest]);
    } else {
        parts.extend([TENS[rest / 10], ONES[rest % 10]]);
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" و ")
}

/// عدد با حروف
fn number(mut n: u64) -> String {
    if n == 0 {
        return "صفر".to_owned();
    }
    let mut parts = Vec::new();
    for (step, name) in STEPS {
        let count = n / step;
        n %= step;
        match count {
            0 => {}
            1 if step == 1000 => parts.push(name.to_owned()),
            _ => parts.push(format!("{} {name}", small(count))),
        }
    }
    if n > 0 {
        parts.push(small(n));
    }
    parts.join(" و ")
}

fn one_by_one(digits: &str) -> String {
    let words = digits.bytes().map(|d| match d {
        b'0' => "صفر",
        d => ONES[usize::from(d - b'0')],
    });
    words.collect::<Vec<_>>().join(" ")
}

fn read_number(whole: &str, part: &str) -> String {
    if whole.len() > LONGEST_NUMBER || (whole.len() > 1 && whole.starts_with('0')) {
        return format!("{} {}", one_by_one(whole), one_by_one(part));
    }
    let words = number(whole.parse().unwrap_or(0));
    let part = part.trim_end_matches('0');
    match part.len() {
        0 => words,
        n @ 1..=3 => {
            let unit = ["دهم", "صدم", "هزارم"][n - 1];
            format!("{words} ممیز {} {unit}", number(part.parse().unwrap_or(0)))
        }
        _ => format!("{words} ممیز {}", one_by_one(part)),
    }
}

/// رقم‌ها را با حروف می‌نویسد.
fn spell(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(|c: char| c.is_ascii_digit()) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let digits = |t: &str| t.bytes().take_while(u8::is_ascii_digit).count();
        let mut whole = rest[..digits(rest)].to_owned();
        rest = &rest[whole.len()..];
        // «1,250» یک عدد است.
        while let Some(more) = rest.strip_prefix(',').filter(|m| digits(m) == 3) {
            whole.push_str(&more[..3]);
            rest = &more[3..];
        }
        let part = rest.strip_prefix('.').map_or("", |p| &p[..digits(p)]);
        if !part.is_empty() {
            rest = &rest[1 + part.len()..];
        }
        out.push(' ');
        out.push_str(&read_number(&whole, part));
        out.push(' ');
    }
    out + rest
}

/// همان املایی که مدل با آن آموزش دیده است؛ هر چیز دیگری کنار می‌رود.
pub fn tidy(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'ي' | 'ى' | 'ۍ' | 'ې' => plain.push('ی'),
            'ك' | 'ڪ' => plain.push('ک'),
            'ة' | 'ۀ' | 'ۂ' | 'ۃ' => plain.push('ه'),
            'أ' | 'إ' | 'ٱ' | 'ٲ' | 'ٳ' => plain.push('ا'),
            'ؤ' => plain.push('و'),
            // حرکت‌ها و نشانه‌هایی که دیده نمی‌شوند
            'ء' | 'ـ' | '٬' | '\u{64b}'..='\u{65f}' | '\u{670}' | '\u{6d6}'..='\u{6ed}' => {}
            '\u{200b}' | '\u{200d}'..='\u{200f}' | '\u{202a}'..='\u{202e}' => {}
            '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{ad}' => {}
            '٫' => plain.push('.'),
            '٪' | '%' => plain.push_str(" درصد "),
            '۰'..='۹' => plain.push(char::from(b'0' + (c as u32 - '۰' as u32) as u8)),
            '٠'..='٩' => plain.push(char::from(b'0' + (c as u32 - '٠' as u32) as u8)),
            _ => plain.push(c),
        }
    }
    let mut out = String::with_capacity(plain.len());
    for c in spell(&plain).chars() {
        let c = match c {
            ',' => '،',
            '?' => '؟',
            ';' => '؛',
            '…' => '.',
            c if LETTERS.contains(c) || MARKS.contains(c) => c,
            // مدل نیم‌فاصله را هم مثل فاصله می‌خواند.
            _ => ' ',
        };
        if MARKS.contains(c) {
            while out.ends_with(' ') {
                out.pop();
            }
            if out.is_empty() || out.ends_with(c) {
                continue;
            }
        } else if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        out.push(c);
    }
    out.trim_end().to_owned()
}

/// آن‌چه مدل برای تمام کردن حرف لازم دارد
pub fn end(text: &str) -> String {
    let text = text.trim_end_matches(['،', '؛', ':', ' ']);
    if text.ends_with(['.', '!', '؟']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}

pub struct Words(HashMap<&'static str, u32>);

impl Words {
    pub fn new() -> Self {
        // سه تای اول نشانه‌های خود مدل‌اند.
        Self(WORDS.lines().zip(0..).skip(3).collect())
    }

    pub fn split(&self, text: &str) -> Vec<u32> {
        let mut ids = Vec::new();
        for word in text.split([' ', HALF_SPACE]).filter(|w| !w.is_empty()) {
            let word = format!("{SPACE}{word}");
            let ends = word.char_indices().map(|(at, c)| at + c.len_utf8());
            let mut cuts: Vec<usize> = std::iter::once(0).chain(ends).collect();
            // هر بار دو همسایه‌ای می‌چسبند که تکه‌شان جلوتر از همه است.
            while let Some((_, at)) = (1..cuts.len().saturating_sub(1))
                .filter_map(|i| Some((self.0.get(&word[cuts[i - 1]..cuts[i + 1]])?, i)))
                .min()
            {
                cuts.remove(at);
            }
            let pieces = cuts.windows(2);
            ids.extend(pieces.map(|w| self.0.get(&word[w[0]..w[1]]).copied().unwrap_or(0)));
        }
        ids
    }
}

/// متن را به تکه‌هایی می‌شکند که هر کدام بیشتر از `most` واژهٔ مدل نباشد؛ اول در آخر جمله‌ها،
/// بعد در میانشان و آخر از همه هر جا که شد.
pub fn chunks(words: &Words, text: &str, most: usize) -> Vec<String> {
    let mut parts = vec![text.to_owned()];
    for marks in [&['.', '!', '؟'][..], &['،', '؛', ':'], &[' ']] {
        let mut next: Vec<String> = Vec::new();
        for part in parts {
            if words.split(&part).len() <= most {
                next.push(part);
                continue;
            }
            let mut open = String::new();
            for piece in part.split_inclusive(marks) {
                let longer = format!("{open}{piece}");
                if !open.trim().is_empty() && words.split(&longer).len() > most {
                    next.push(std::mem::take(&mut open));
                    open.push_str(piece);
                } else {
                    open = longer;
                }
            }
            next.push(open);
        }
        parts = next;
    }
    let parts = parts.iter().map(|p| p.trim());
    parts
        .filter(|p| p.contains(|c| LETTERS.contains(c)))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_foreign_letter_forms_are_read_the_way_the_model_learned() {
        let cases = [
            (
                "سال ۱۴۰۲، ساعت 7:30 با ۱٬۲۵۰٬۰۰۰ تومان و ۳٫۵ درصد!",
                "سال هزار و چهارصد و دو، ساعت هفت: سی با یک میلیون و دویست و پنجاه هزار تومان و سه ممیز پنج دهم درصد!",
            ),
            ("«بیا...» گفت: برو؛ مؤمن!!", "بیا. گفت: برو؛ مومن!"),
            ("۰۹۱۲ زنگ بزن", "صفر نه یک دو زنگ بزن"),
            ("1,250 نفر", "هزار و دویست و پنجاه نفر"),
            ("- هيچ‌كس\n<i>نبود</i>", "هیچ کس نبود"),
            ("Hello!", ""),
        ];
        for (text, wanted) in cases {
            assert_eq!(tidy(text), wanted);
        }
    }

    #[test]
    fn text_is_split_exactly_like_the_model_was_taught() {
        let words = Words::new();
        let cases: [(&str, &[u32]); 3] = [
            (
                "سلام، حالت چطوره؟ خیلی وقته ندیدمت.",
                &[
                    528, 3984, 1596, 33, 3987, 309, 3988, 118, 444, 3963, 155, 41, 366, 3989,
                ],
            ),
            (
                "هیچ کس نمی دونه اون شب توی خونه قدیمی چه اتفاقی افتاد.",
                &[
                    269, 633, 100, 1083, 74, 524, 223, 441, 3098, 128, 1270, 1102, 3989,
                ],
            ),
            (
                "بیا. گفت: برو؛ مومن!",
                &[389, 3989, 126, 3997, 387, 3999, 5, 3200, 3998],
            ),
        ];
        for (text, wanted) in cases {
            assert_eq!(words.split(text), wanted, "{text}");
        }
    }

    #[test]
    fn long_text_breaks_at_the_end_of_sentences_first() {
        let words = Words::new();
        let text = tidy(
            "سلام، حالت چطوره؟ خیلی وقته ندیدمت. باید همین امشب از این شهر بریم، قبل از این که پلیس برسه.",
        );
        let parts = chunks(&words, &text, 18);
        assert_eq!(parts[0], "سلام، حالت چطوره؟ خیلی وقته ندیدمت.");
        assert!(parts.iter().all(|p| words.split(p).len() <= 18));
        assert_eq!(parts.join(" "), text);
        assert!(chunks(&words, "...", 18).is_empty());
    }
}
