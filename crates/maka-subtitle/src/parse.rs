//! تبدیل متن زیرنویس به جمله‌ها.

use crate::Line;

/// فایل‌های قدیمی فارسی یونیکد نیستند و با cp1256 نوشته شده‌اند.
pub fn decode(bytes: &[u8]) -> String {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return encoding.decode(bytes).0.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1256.decode(bytes).0.into_owned(),
    }
}

pub fn parse(text: &str) -> Vec<Line> {
    if text.contains("[Events]") {
        parse_ass(text)
    } else {
        parse_blocks(text)
    }
}

/// SRT و VTT: یک خط زمان و سپس متن تا خط خالی.
fn parse_blocks(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut rows = text.lines();
    while let Some(row) = rows.next() {
        let Some((start, end)) = row.split_once("-->") else {
            continue;
        };
        let end = end.split_whitespace().next().unwrap_or_default();
        let (Some(start), Some(end)) = (clock(start.trim()), clock(end)) else {
            continue;
        };
        let body: Vec<&str> = rows.by_ref().take_while(|r| !r.trim().is_empty()).collect();
        lines.push(Line {
            start,
            end,
            text: clean(&body.join("\n")),
        });
    }
    lines
}

fn parse_ass(text: &str) -> Vec<Line> {
    text.lines()
        .filter_map(|row| {
            let mut fields = row.strip_prefix("Dialogue:")?.splitn(10, ',');
            let start = clock(fields.nth(1)?.trim())?;
            let end = clock(fields.next()?.trim())?;
            Some(Line {
                start,
                end,
                text: clean(fields.nth(6)?),
            })
        })
        .collect()
}

/// `1:02:03,450`، `02:03.45` یا `0:02:03.45`.
fn clock(text: &str) -> Option<f64> {
    text.split(':').try_fold(0.0, |total, part| {
        let value: f64 = part.trim().replace(',', ".").parse().ok()?;
        (value.is_finite() && value >= 0.0).then_some(total * 60.0 + value)
    })
}

/// حذف برچسب‌های ظاهر، نشانه‌های جهت و ترسیم‌های ASS.
pub fn clean(text: &str) -> String {
    // ‎{\p1} یعنی ادامهٔ متن فرمان کشیدن شکل است.
    if text.contains("\\p1") || text.contains("\\p2") || text.contains("\\p4") {
        return String::new();
    }
    let text = text
        .replace("\\N", "\n")
        .replace("\\n", "\n")
        .replace("\\h", " ");
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let close = match c {
            '{' if chars.peek() == Some(&'\\') => '}',
            '<' if chars
                .peek()
                .is_some_and(|n| n.is_ascii_alphabetic() || *n == '/') =>
            {
                '>'
            }
            '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}' => continue,
            _ => {
                out.push(c);
                continue;
            }
        };
        chars.by_ref().find(|c| *c == close);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt_with_tags_bad_blocks_and_windows_line_ends() {
        let text = "1\r\n00:00:01,500 --> 00:00:03,000\r\n<i>سلام</i>\r\n{\\an8}دوست من\r\n\r\nx --> y\r\nbad\r\n\r\n3\r\n01:00:00,000 --> 01:00:02,000\r\n1 < 2 {ok}\r\n";
        let lines = parse(text);
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].start, lines[0].end), (1.5, 3.0));
        assert_eq!(lines[0].text, "سلام دوست من");
        assert_eq!(
            (lines[1].start, lines[1].text.as_str()),
            (3600.0, "1 < 2 {ok}")
        );
    }

    #[test]
    fn vtt_short_times_and_settings() {
        let lines = parse("WEBVTT\n\nNOTE hi\n\n00:02.000 --> 00:04.000 align:start\nHello\n");
        assert_eq!((lines[0].start, lines[0].end), (2.0, 4.0));
        assert_eq!(lines[0].text, "Hello");
    }

    #[test]
    fn ass_keeps_commas_and_drops_drawings() {
        let text = "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:02.50,Default,,0,0,0,,{\\b1}خب، برویم\\Nزود باش\nDialogue: 0,0:00:03.00,0:00:04.00,Default,,0,0,0,,{\\p1}m 0 0 l 10 10\n";
        let lines = parse(text);
        assert_eq!((lines[0].start, lines[0].end), (1.0, 2.5));
        assert_eq!(lines[0].text, "خب، برویم زود باش");
        assert_eq!(lines[1].text, "");
    }

    #[test]
    fn old_persian_files_are_decoded() {
        let (bytes, _, _) = encoding_rs::WINDOWS_1256.encode("سلام پدر");
        assert_eq!(decode(&bytes), "سلام پدر");
        assert_eq!(decode("سلام".as_bytes()), "سلام");
        assert_eq!(decode(b"\xff\xfeh\0i\0"), "hi");
    }
}
