//! تبدیل‌های کوچک متن که در پیام‌های UPnP لازم است.

/// متن برای نشستن میان دو برچسب یا در یک ویژگی XML
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // نویسه‌های کنترلی در XML مجاز نیستند.
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// `H:MM:SS`، همان‌طور که UPnP می‌خواهد.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// بعضی تلویزیون‌ها کسر ثانیه هم می‌نویسند و جایی که نمی‌دانند `NOT_IMPLEMENTED`.
pub fn seconds(clock: &str) -> Option<f64> {
    let parts: Vec<_> = clock.trim().split(':').collect();
    let [hours, minutes, seconds] = parts[..] else {
        return None;
    };
    let whole = hours.parse::<u32>().ok()? * 3600 + minutes.parse::<u32>().ok()? * 60;
    let seconds: f64 = seconds.parse().ok()?;
    (seconds.is_finite() && seconds >= 0.0).then_some(f64::from(whole) + seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_goes_there_and_back() {
        assert_eq!(clock(3_725.9), "1:02:05");
        assert_eq!(seconds("1:02:05"), Some(3725.0));
        assert_eq!(seconds("00:00:07.500"), Some(7.5));
        for wrong in ["NOT_IMPLEMENTED", "", "12:30", "0:0:nan"] {
            assert_eq!(seconds(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn film_names_cannot_break_the_message() {
        assert_eq!(
            escape("Tom & \"J\" <3\u{1}"),
            "Tom &amp; &quot;J&quot; &lt;3 "
        );
    }
}
