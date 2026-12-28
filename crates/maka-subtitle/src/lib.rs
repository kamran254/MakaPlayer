//! جمله‌های زیرنویس: خواندن، جست‌وجو و پیدا کردن جملهٔ قبل و بعد.
//!
//! نمایش زیرنویس کار mpv است؛ این‌جا فقط متن و زمان جمله‌ها لازم است.
//! منبع می‌تواند فایل جدا (SRT، VTT، ASS/SSA) یا زیرنویس متنی داخل MKV و MP4 باشد.

mod matroska;
mod mp4;
mod parse;
pub mod sync;

use std::fs;
use std::io;
use std::path::Path;

/// بزرگ‌ترین فایل زیرنویسی که خوانده می‌شود؛ زیرنویس‌های واقعی چند صد کیلوبایت‌اند.
const LARGEST_FILE: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// جمله‌های یک فیلم به ترتیب زمان.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dialogue {
    lines: Vec<Line>,
}

impl Dialogue {
    pub fn new(mut lines: Vec<Line>) -> Self {
        lines.retain(|l| !l.text.is_empty() && l.end > l.start);
        lines.sort_by(|a, b| a.start.total_cmp(&b.start));
        // در ASS یک جمله گاهی چند بار با لایه‌های مختلف نوشته می‌شود.
        lines.dedup_by(|b, a| {
            a.text == b.text && b.start <= a.end && {
                a.end = a.end.max(b.end);
                true
            }
        });
        Self { lines }
    }

    /// زیرنویس جدا؛ قالب نشناخته یا تصویری خطا نیست و خالی برمی‌گردد.
    pub fn from_file(file: &Path) -> io::Result<Self> {
        if fs::metadata(file)?.len() > LARGEST_FILE {
            return Ok(Self::default());
        }
        Ok(Self::new(parse::parse(&parse::decode(&fs::read(file)?))))
    }

    /// زیرنویس متنی شمارهٔ `track` (از ۱) داخل فایل ویدئو.
    ///
    /// `cancelled` گهگاه پرسیده می‌شود تا خواندن فایل بزرگ بی‌دلیل ادامه پیدا نکند.
    pub fn from_video(
        video: &Path,
        track: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> io::Result<Self> {
        let mut lines = matroska::read(video, track, cancelled)?;
        if lines.is_empty() && !cancelled() {
            lines = mp4::read(video, track, cancelled)?;
        }
        Ok(Self::new(lines))
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// همان جمله‌ها، با زمان‌هایی `speed` برابر.
    pub fn at_speed(&self, speed: f64) -> Self {
        let mut stretched = self.clone();
        for line in &mut stretched.lines {
            line.start *= speed;
            line.end *= speed;
        }
        stretched
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn at(&self, time: f64) -> Option<&Line> {
        self.lines
            .iter()
            .rev()
            .find(|l| l.start <= time && time <= l.end)
    }

    /// آخرین جمله‌ای که پیش از `time` شروع شده است.
    pub fn before(&self, time: f64) -> Option<&Line> {
        self.lines.iter().rev().find(|l| l.start < time)
    }

    /// مثل [`Self::before`]، اگر آن جمله حداکثر `reach` ثانیه پیش از `time` تمام شده باشد.
    ///
    /// زیرنویس همیشه کامل نیست: گاهی فقط نوشتهٔ اول فایل یا جمله‌های خارجی را دارد، یا هنوز
    /// در حال ساخته شدن است. آن‌جا آخرین جمله می‌تواند یک ساعت عقب‌تر باشد.
    pub fn just_before(&self, time: f64, reach: f64) -> Option<&Line> {
        self.before(time).filter(|l| time - l.end <= reach)
    }

    pub fn after(&self, time: f64) -> Option<&Line> {
        self.lines.iter().find(|l| l.start > time)
    }

    /// جمله‌هایی که همهٔ واژه‌های `query` را دارند؛ جست‌وجوی خالی چیزی پیدا نمی‌کند.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let query = normalize(query);
        let words: Vec<&str> = query.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, line)| {
                let text = normalize(&line.text);
                words.iter().all(|w| text.contains(w))
            })
            .map(|(i, _)| i)
            .collect()
    }
}

/// جمله‌ها به قالب SRT
pub fn to_srt(lines: &[Line]) -> String {
    let clock = |t: f64| {
        let ms = (t.max(0.0) * 1000.0).round() as u64;
        let (s, ms) = (ms / 1000, ms % 1000);
        format!("{:02}:{:02}:{:02},{ms:03}", s / 3600, s / 60 % 60, s % 60)
    };
    let lines = lines.iter().enumerate();
    let lines = lines.map(|(i, line)| {
        let (number, start, end) = (i + 1, clock(line.start), clock(line.end));
        format!("{number}\n{start} --> {end}\n{}\n\n", line.text)
    });
    lines.collect()
}

/// یکسان کردن نوشتار: ی و ک عربی، نیم‌فاصله، اعراب، نشانه‌ها و حروف بزرگ.
pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'ي' | 'ى' => out.push('ی'),
            'ك' => out.push('ک'),
            'ة' | 'ۀ' => out.push('ه'),
            'أ' | 'إ' | 'آ' | 'ٱ' => out.push('ا'),
            '\u{064b}'..='\u{0655}' | '\u{0670}' | '\u{0640}' | '\'' | '’' => {}
            '۰'..='۹' => out.push((b'0' + (c as u32 - '۰' as u32) as u8) as char),
            '٠'..='٩' => out.push((b'0' + (c as u32 - '٠' as u32) as u8) as char),
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => out.push(' '),
        }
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

    fn sample() -> Dialogue {
        Dialogue::new(vec![
            line(5.0, 7.0, "نمی‌دانم کِی می‌آیی؟"),
            line(1.0, 3.0, "Wait, I'm coming!"),
            line(10.0, 12.0, "ساعت ۱۰ در ایستگاه"),
        ])
    }

    #[test]
    fn neighbours_are_found_by_time() {
        let d = sample();
        assert_eq!(d.at(2.0).unwrap().start, 1.0);
        assert_eq!(d.at(4.0), None);
        assert_eq!(d.before(4.0).unwrap().start, 1.0);
        assert_eq!(d.before(1.0), None);
        assert_eq!(d.after(5.0).unwrap().start, 10.0);
        assert_eq!(d.after(10.0), None);
    }

    #[test]
    fn a_line_from_long_ago_is_not_what_was_just_said() {
        // زیرنویسی که فقط اول فیلم را دارد
        let d = sample();
        assert_eq!(d.just_before(20.0, 15.0).unwrap().start, 10.0);
        assert_eq!(d.just_before(4000.0, 15.0), None);
        assert_eq!(d.just_before(0.5, 15.0), None);
    }

    #[test]
    fn search_forgives_spelling_marks_and_letter_case() {
        let d = sample();
        assert_eq!(d.search("نمي دانم كي"), [1]);
        assert_eq!(d.search("IM coming"), [0]);
        assert_eq!(d.search("ایستگاه 10"), [2]);
        assert!(d.search("  ").is_empty() && d.search("هرگز").is_empty());
    }

    #[test]
    fn repeated_layers_become_one_line() {
        let d = Dialogue::new(vec![
            line(1.0, 2.0, "سلام"),
            line(1.0, 2.5, "سلام"),
            line(9.0, 10.0, "سلام"),
            line(3.0, 3.0, "خالی"),
        ]);
        assert_eq!(d.lines(), [line(1.0, 2.5, "سلام"), line(9.0, 10.0, "سلام")]);
    }
}
