//! متن‌هایی که برای ترک‌ها و تأخیرها نشان داده می‌شود.

use std::path::Path;

use maka_library::display_name;
use maka_player::{Track, TrackKind};

/// نام یک ترک در پنل؛ `number` جای آن بین ترک‌های هم‌نوع است.
pub fn track_label(track: &Track, number: usize) -> String {
    let language = track.language.as_deref().map(language_name);
    let own = track.title.as_deref() == Some(OWN_SUBTITLE);
    let file = track
        .external_file
        .as_deref()
        .filter(|_| !own)
        .map(|f| display_name(&file_name(f)));
    // mpv عنوان فایل جدا را از نام خودش می‌سازد؛ نام کامل فایل روشن‌تر است.
    let title = file.or_else(|| track.title.as_deref().map(display_name));
    match (language, title) {
        (Some(language), Some(title)) => format!("{language}، {title}"),
        (Some(text), None) | (None, Some(text)) => text,
        (None, None) => match track.kind {
            TrackKind::Audio => persian(&format!("صدای {number}")),
            TrackKind::Subtitle => persian(&format!("زیرنویس {number}")),
        },
    }
}

/// عنوان زیرنویسی که خود برنامه از صدای فیلم ساخته است.
pub const OWN_SUBTITLE: &str = "ساخته‌شده از صدا";

/// نام کوتاه ترک برای نوار پایین؛ عنوان‌های بلند در پنل دیده می‌شوند.
pub fn short_label(track: &Track, number: usize) -> String {
    match track.language.as_deref() {
        Some(code) if code != "und" => language_name(code),
        _ => match track.kind {
            TrackKind::Audio => persian(&format!("شمارهٔ {number}")),
            TrackKind::Subtitle => "روشن".to_owned(),
        },
    }
}

/// نام ترک همراه با جای آن، مثل «فارسی، ۲ از ۳»
pub fn counted_label(track: &Track, number: usize, count: usize) -> String {
    let place = persian(&format!("{number} از {count}"));
    format!("{}، {place}", track_label(track, number))
}

/// چیدمان بلندگوها؛ دو صدای هم‌زبان را از هم جدا می‌کند.
pub fn channels_label(track: &Track) -> String {
    match track.channels {
        Some(1) => "مونو".to_owned(),
        Some(2) => "استریو".to_owned(),
        Some(6) => "۵٫۱".to_owned(),
        Some(8) => "۷٫۱".to_owned(),
        _ => String::new(),
    }
}

fn file_name(path: &str) -> String {
    // مسیر ویندوز روی سیستم‌های دیگر هم درست جدا شود.
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    Path::new(name)
        .file_name()
        .map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// نام فارسی زبان؛ کد ناشناخته همان‌طور که هست نشان داده می‌شود.
pub fn language_name(code: &str) -> String {
    // «fa-IR» و «fa» یک زبان‌اند.
    let base = code.split(['-', '_']).next().unwrap_or(code);
    let name = match base.to_ascii_lowercase().as_str() {
        "fa" | "fas" | "per" | "pes" => "فارسی",
        "en" | "eng" => "انگلیسی",
        "ar" | "ara" => "عربی",
        "tr" | "tur" => "ترکی",
        "az" | "aze" => "آذربایجانی",
        "ku" | "kur" | "ckb" | "kmr" => "کردی",
        "fr" | "fra" | "fre" => "فرانسوی",
        "de" | "deu" | "ger" => "آلمانی",
        "es" | "spa" => "اسپانیایی",
        "it" | "ita" => "ایتالیایی",
        "pt" | "por" => "پرتغالی",
        "ru" | "rus" => "روسی",
        "hi" | "hin" => "هندی",
        "ur" | "urd" => "اردو",
        "ja" | "jpn" => "ژاپنی",
        "ko" | "kor" => "کره‌ای",
        "zh" | "zho" | "chi" => "چینی",
        "und" => "زبان نامشخص",
        _ => return display_code(code),
    };
    name.to_owned()
}

fn display_code(code: &str) -> String {
    format!("\u{2066}{code}\u{2069}")
}

/// رقم‌های فارسی؛ بقیهٔ متن دست نمی‌خورد.
pub fn persian(text: &str) -> String {
    text.chars()
        .map(|c| match c.to_digit(10) {
            Some(d) if c.is_ascii() => char::from_u32('۰' as u32 + d).unwrap_or(c),
            _ => c,
        })
        .collect()
}

pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (s / 3600, s / 60 % 60, s % 60);
    persian(&if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    })
}

/// درصد با علامت، برای دستگیره‌هایی که وسطشان صفر است.
pub fn signed(value: f32) -> String {
    let percent = (value * 100.0).round() as i32;
    let sign = match percent {
        1.. => "+",
        0 => "",
        _ => "\u{2212}",
    };
    // علامت سمت چپ عدد بماند.
    format!(
        "\u{2066}{sign}{}\u{2069}",
        persian(&percent.abs().to_string())
    )
}

pub fn speed_label(speed: f32) -> String {
    let text = persian(&speed.to_string()).replace('.', "\u{66b}");
    format!("\u{2066}{text}\u{d7}\u{2069}")
}

/// تأخیر نسبت به تصویر، با یک رقم اعشار.
pub fn delay_label(seconds: f64) -> String {
    let tenths = (seconds * 10.0).round() as i64;
    if tenths == 0 {
        return "عادی".into();
    }
    let direction = if tenths > 0 {
        "دیرتر"
    } else {
        "زودتر"
    };
    let number = tenths.unsigned_abs();
    let number = if number.is_multiple_of(10) {
        (number / 10).to_string()
    } else {
        format!("{}.{}", number / 10, number % 10)
    };
    persian(&format!("{number} ثانیه {direction}")).replace('.', "\u{66b}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(language: Option<&str>, title: Option<&str>, file: Option<&str>) -> Track {
        Track {
            kind: TrackKind::Subtitle,
            id: 1,
            title: title.map(Into::into),
            language: language.map(Into::into),
            external_file: file.map(Into::into),
            channels: None,
            selected: false,
        }
    }

    #[test]
    fn the_short_label_is_only_the_language() {
        assert_eq!(
            short_label(&track(Some("fa"), Some("کامل"), None), 1),
            "فارسی"
        );
        let mut audio = track(Some("und"), Some("x"), None);
        audio.kind = TrackKind::Audio;
        audio.channels = Some(6);
        assert_eq!(short_label(&audio, 2), "شمارهٔ ۲");
        assert_eq!(channels_label(&audio), "۵٫۱");
    }

    #[test]
    fn labels_use_what_the_file_says() {
        assert_eq!(track_label(&track(Some("per"), None, None), 1), "فارسی");
        assert_eq!(
            track_label(&track(Some("fa-IR"), Some("کامل"), None), 1),
            "فارسی، کامل"
        );
        assert_eq!(track_label(&track(None, None, None), 3), "زیرنویس ۳");
        assert_eq!(
            track_label(&track(None, Some("x"), Some("D:\\فیلم\\a.srt")), 1),
            "a.srt"
        );
        assert_eq!(
            track_label(&track(Some("xx"), None, None), 1),
            "\u{2066}xx\u{2069}"
        );
    }

    #[test]
    fn delays_are_rounded_and_signed() {
        assert_eq!(delay_label(0.0), "عادی");
        assert_eq!(delay_label(-0.04), "عادی");
        assert_eq!(delay_label(0.30000000000000004), "۰٫۳ ثانیه دیرتر");
        assert_eq!(delay_label(-1.0), "۱ ثانیه زودتر");
    }

    #[test]
    fn numbers_are_persian() {
        assert_eq!(clock(-1.0), "۰:۰۰");
        assert_eq!(clock(65.9), "۱:۰۵");
        assert_eq!(clock(3661.0), "۱:۰۱:۰۱");
        assert_eq!(speed_label(1.25), "\u{2066}۱٫۲۵×\u{2069}");
        assert_eq!(signed(-0.5), "\u{2066}−۵۰\u{2069}");
        assert_eq!(signed(0.0), "\u{2066}۰\u{2069}");
    }
}
