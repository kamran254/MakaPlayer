//! چیدن دوبله روی فیلم: زیرنویس به نوبت‌های حرف زدن شکسته می‌شود و هر نوبت سر جایش می‌نشیند.

use std::collections::BTreeMap;

use crate::RATE;

/// جمله‌ای که از زیرنویس بعدی ادامه پیدا می‌کند با این فاصله از آن جدا نیست.
const JOINED: f64 = 0.45;
/// حرف خیلی کوتاه با این فاصله به جملهٔ کناری می‌چسبد؛ مدل تنها آن را بد می‌گوید.
const NEAR: f64 = 0.9;
/// کوتاه‌تر از این تنها گفته نمی‌شود، اگر بشود.
const BRIEF: usize = 14;
/// بلندترین متن و زمان یک نوبت
const LONGEST: usize = 110;
const LONGEST_TIME: f64 = 7.5;
/// دوبله می‌تواند این‌قدر از پایان نوشته رد شود.
const SPILL: f64 = 0.35;
/// تندتر از این دیگر طبیعی نیست.
const FASTEST: f32 = 1.4;
/// فاصلهٔ دو جملهٔ پشت سر هم
const GAP: f64 = 0.06;

/// یک بار حرف زدن یک نفر
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// چیزهایی که گفته نمی‌شود: توضیح داخل کروشه و پرانتز، و نشانهٔ ترانه.
fn spoken(text: &str) -> String {
    let mut depth = 0u32;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth = depth.saturating_sub(1),
            '♪' | '♫' | '#' | '"' | '«' | '»' => out.push(' '),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

fn is_dash(c: char) -> bool {
    matches!(c, '-' | '–' | '—' | '‐')
}

/// هر گوینده جدا، اگر زیرنویس با خط تیره دو نفر را نشان داده باشد.
fn speakers(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for row in text.lines().map(str::trim).filter(|r| !r.is_empty()) {
        let bare = row.trim_start_matches(|c: char| is_dash(c) || c.is_whitespace());
        let bare = bare.trim_end_matches(is_dash).trim();
        let starts = row.starts_with(is_dash);
        match out.last_mut() {
            Some(last) if !starts => {
                last.push(' ');
                last.push_str(bare);
            }
            _ => out.push(bare.to_owned()),
        }
    }
    out.retain(|t| t.chars().any(is_persian));
    out
}

fn is_persian(c: char) -> bool {
    matches!(c, '\u{0620}'..='\u{064a}' | '\u{0671}'..='\u{06d3}')
}

fn is_finished(text: &str) -> bool {
    text.ends_with(['.', '؟', '!', '?', '…', ':'])
}

fn size(text: &str) -> usize {
    text.chars().count()
}

/// نوبت‌های حرف زدن از روی جمله‌های زیرنویس (شروع، پایان، متن) که به ترتیب زمان‌اند.
pub fn turns<'a>(lines: impl IntoIterator<Item = (f64, f64, &'a str)>) -> Vec<Turn> {
    let mut out: Vec<Turn> = Vec::new();
    // نفر بعدی که با خط تیره آمده، به قبلی نمی‌چسبد.
    let mut closed = true;
    for (start, end, text) in lines {
        let parts = speakers(&spoken(text));
        let all: usize = parts.iter().map(|p| size(p)).sum();
        let mut from = start;
        let alone = parts.len() == 1;
        for text in parts {
            let to = from + (end - start).max(0.3) * size(&text) as f64 / all.max(1) as f64;
            let last = out.last_mut().filter(|_| alone && !closed);
            let joins = last.as_ref().is_some_and(|last| {
                let gap = from - last.end;
                let brief = size(&last.text).min(size(&text)) < BRIEF;
                size(&last.text) + size(&text) < LONGEST
                    && to - last.start < LONGEST_TIME
                    && (gap < JOINED && !is_finished(&last.text) || gap < NEAR && brief)
            });
            match last.filter(|_| joins) {
                Some(last) => {
                    last.end = to;
                    last.text.push(' ');
                    last.text.push_str(&text);
                }
                None => out.push(Turn {
                    start: from,
                    end: to,
                    text,
                }),
            }
            from = to;
        }
        closed = !alone;
    }
    out
}

/// سکوت دو سر برداشته و بلندی همهٔ جمله‌ها یکی می‌شود.
pub fn finish(sound: &[f32]) -> Vec<f32> {
    /// −۲۱ دسی‌بل در بخش‌هایی که حرف زده می‌شود
    const LEVEL: f32 = 0.09;
    const STEP: usize = RATE as usize / 100;
    let power = |part: &[f32]| part.iter().map(|v| v * v).sum::<f32>() / part.len() as f32;
    let powers: Vec<f32> = sound.chunks(STEP).map(power).collect();
    let peak = powers.iter().copied().fold(0.0, f32::max);
    let heard = |p: &f32| *p > peak * 1e-3;
    let Some(first) = powers.iter().position(heard).filter(|_| peak > 1e-7) else {
        return Vec::new();
    };
    let last = powers.iter().rposition(heard).unwrap_or(first);
    let loud: Vec<f32> = powers
        .iter()
        .copied()
        .filter(|p| *p > peak * 0.02)
        .collect();
    let level = (loud.iter().sum::<f32>() / loud.len() as f32).sqrt();
    let from = first.saturating_sub(2) * STEP;
    let to = ((last + 4) * STEP).min(sound.len());
    let mut out: Vec<f32> = sound[from..to].to_vec();
    let gain = LEVEL / level;
    for v in &mut out {
        // قله‌ها به‌جای بریده شدن نرم خم می‌شوند.
        let loud = *v * gain;
        *v = if loud.abs() < 0.6 {
            loud
        } else {
            loud.signum() * (0.6 + 0.38 * ((loud.abs() - 0.6) / 0.38).tanh())
        };
    }
    let soft = (STEP / 2).min(out.len());
    let end = out.len();
    for i in 0..soft {
        let part = i as f32 / soft as f32;
        out[i] *= part;
        out[end - 1 - i] *= part;
    }
    out
}

/// تندتر کردن بدون زیر شدن صدا
pub fn squeeze(sound: &[f32], factor: f32) -> Vec<f32> {
    /// نصف پنجره، و جایی که دنبال موج هم‌شکل می‌گردد
    const HALF: usize = 480;
    const REACH: usize = 260;
    if factor <= 1.01 || sound.len() < 4 * HALF {
        return sound.to_vec();
    }
    let length = (sound.len() as f32 / factor) as usize;
    let mut out = vec![0.0f32; length + 2 * HALF];
    let window = |i: usize| {
        let turn = std::f32::consts::PI * (i as f32 + 0.5) / HALF as f32;
        0.5 - 0.5 * turn.cos()
    };
    let mut natural = 0;
    let mut at = 0;
    while at + 2 * HALF <= out.len() {
        let wanted = (at as f32 * factor) as usize;
        let most = sound.len().saturating_sub(2 * HALF);
        let start = if at == 0 {
            0
        } else {
            let from = wanted.saturating_sub(REACH).min(most);
            let to = (wanted + REACH).min(most);
            let model = &sound[natural.min(sound.len() - HALF)..][..HALF];
            let likeness = |s: usize| {
                let part = &sound[s..s + HALF];
                let same: f32 = part.iter().zip(model).step_by(3).map(|(a, b)| a * b).sum();
                let power: f32 = part.iter().step_by(3).map(|a| a * a).sum();
                same / (power + 1e-6).sqrt()
            };
            let better = |a: &usize, b: &usize| likeness(*a).total_cmp(&likeness(*b));
            let near = (from..=to).step_by(6).max_by(better).unwrap_or(from);
            let (from, to) = (near.saturating_sub(5).max(from), (near + 5).min(to));
            (from..=to).max_by(better).unwrap_or(near)
        };
        for i in 0..2 * HALF {
            // نیمهٔ اول تکهٔ اول تنهاست و کم‌رنگ نمی‌شود.
            let w = if at == 0 && i < HALF { 1.0 } else { window(i) };
            out[at + i] += sound[start + i] * w;
        }
        natural = start + HALF;
        at += HALF;
    }
    out.truncate(length.min(at));
    out
}

struct Clip {
    /// زمان خود جمله در فیلم
    turn: (f64, f64),
    sound: Vec<i16>,
    /// جایی که گفته می‌شود؛ شاید کمی دیرتر، چون جملهٔ قبل تمام نشده است.
    at: f64,
    text: String,
    /// دیر رسیده و فیلم وسط همین جمله است؛ از نیمه گفته نمی‌شود.
    late: bool,
}

impl Clip {
    fn end(&self) -> f64 {
        self.at + self.sound.len() as f64 / f64::from(RATE)
    }

    /// پخش‌کننده صدای همین لحظه را پیش‌تر برداشته است.
    fn is_missed(&self, now: f64) -> bool {
        /// پخش‌کننده تا این‌قدر جلوتر را از پیش می‌خواند.
        const TAKEN: f64 = 0.9;
        self.at < now + TAKEN && self.end() > now - 0.1
    }
}

/// همهٔ جمله‌های آماده روی خط زمان فیلم
#[derive(Default)]
pub struct Reel(BTreeMap<u64, Clip>);

/// کلید یک نوبت: شروعش به میلی‌ثانیه
pub fn key(start: f64) -> u64 {
    (start.max(0.0) * 1000.0).round() as u64
}

impl Reel {
    /// `next` شروع نوبت بعدی است؛ جمله‌ای که جا نمی‌شود کمی تندتر گفته می‌شود.
    /// `now` جای فیلم است؛ اگر وقت جمله گذشته باشد، برای بار بعد می‌ماند.
    pub fn add(&mut self, turn: &Turn, next: Option<f64>, sound: &[f32], now: f64) {
        let room = next.map_or(f64::INFINITY, |n| n - turn.start - GAP);
        let room = room.min(turn.end - turn.start + 2.5 * SPILL).max(0.4) as f32;
        let factor = (sound.len() as f32 / RATE as f32 / room).clamp(1.0, FASTEST);
        let sound = squeeze(sound, factor);
        let mut clip = Clip {
            turn: (turn.start, turn.end),
            sound: sound.iter().map(|v| (v * 32767.0) as i16).collect(),
            at: turn.start,
            text: turn.text.clone(),
            late: false,
        };
        clip.late = clip.is_missed(now);
        self.0.insert(key(turn.start), clip);
        self.settle(turn.start);
    }

    /// هر جمله بعد از تمام شدن جملهٔ قبل شروع می‌شود.
    fn settle(&mut self, from: f64) {
        let mut before = self.0.range(..key(from)).rev();
        let before = before.find(|(_, c)| !c.late);
        let mut free = before.map_or(0.0, |(_, c)| c.end() + GAP);
        let later = self.0.range_mut(key(from)..).map(|(_, c)| c);
        for clip in later.filter(|c| !c.late) {
            let at = clip.turn.0.max(free);
            // از این‌جا به بعد چیزی عوض نمی‌شود.
            if at == clip.at && clip.turn.0 > from {
                break;
            }
            clip.at = at;
            free = clip.end() + GAP;
        }
    }

    pub fn has(&self, turn: &Turn) -> bool {
        let clip = self.0.get(&key(turn.start));
        clip.is_some_and(|c| c.text == turn.text)
    }

    /// جملهٔ دیررسیده وقتی فیلم از آن دور شد به صف برمی‌گردد.
    pub fn wake(&mut self, now: f64) {
        let ready: Vec<f64> = self
            .0
            .values_mut()
            .filter(|c| c.late && !c.is_missed(now))
            .map(|c| {
                c.late = false;
                c.turn.0
            })
            .collect();
        for start in ready {
            self.settle(start);
        }
    }

    /// زیرنویس عوض شده است؛ فقط جمله‌هایی می‌مانند که هنوز همان‌ها هستند.
    pub fn follow(&mut self, turns: &[Turn]) {
        let same: BTreeMap<u64, &str> = turns.iter().map(|t| (key(t.start), &*t.text)).collect();
        self.0.retain(|k, c| same.get(k) == Some(&&*c.text));
    }

    /// جمله‌های بیرون از این بازه کنار می‌روند.
    pub fn keep(&mut self, from: f64, to: f64) {
        self.0.retain(|_, c| c.end() > from && c.turn.0 < to);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// آیا در این بازه حرفی گفته می‌شود؟
    pub fn speaks(&self, from: f64, to: f64) -> bool {
        self.near(to).any(|c| c.at < to && c.end() > from)
    }

    /// جمله‌هایی که پیش از `to` شروع شده‌اند، تازه‌ترین اول
    fn near(&self, to: f64) -> impl Iterator<Item = &Clip> {
        self.0
            .range(..=key(to))
            .rev()
            .map(|(_, c)| c)
            .filter(|c| !c.late)
            .take(6)
    }

    /// نمونه‌های دوبله از شمارهٔ `from`
    pub fn fill(&self, from: u64, out: &mut [i16]) {
        out.fill(0);
        let end = from + out.len() as u64;
        for clip in self.near(end as f64 / f64::from(RATE)) {
            let start = (clip.at * f64::from(RATE)) as u64;
            let stop = start + clip.sound.len() as u64;
            if start >= end || stop <= from {
                continue;
            }
            let (a, b) = (start.max(from), stop.min(end));
            let part = &clip.sound[(a - start) as usize..(b - start) as usize];
            out[(a - from) as usize..(b - from) as usize].copy_from_slice(part);
        }
    }
}

/// زیر و بمی صدای کسی که در `sound` حرف می‌زند، به هرتز؛ موسیقی و سکوت چیزی نمی‌گوید.
pub fn pitch(sound: &[i16], rate: u32) -> Option<f32> {
    let rate = rate as usize;
    let (short, long) = (rate / 340, rate / 75);
    let size = 2 * long;
    let mut found = Vec::new();
    let sound: Vec<f32> = sound.iter().map(|v| f32::from(*v) / 32768.0).collect();
    let loudest = sound
        .chunks(size)
        .map(|c| c.iter().map(|v| v * v).sum::<f32>());
    let quiet = (loudest.fold(0.0, f32::max) / size as f32 * 0.06).max(2e-7);
    let mut start = 0;
    while start + size + long < sound.len() {
        let part = &sound[start..start + size + long];
        start += rate / 50;
        let power = |from: usize| -> f32 { part[from..from + size].iter().map(|v| v * v).sum() };
        let own = power(0);
        // همهمهٔ زیر مکث‌ها هم زیر و بمی دارد، ولی مال گوینده نیست.
        if own / (size as f32) < quiet {
            continue;
        }
        let likeness: Vec<f32> = (short..=long)
            .map(|lag| {
                let other = &part[lag..lag + size];
                let same: f32 = part[..size].iter().zip(other).map(|(a, b)| a * b).sum();
                same / (own * power(lag)).sqrt().max(1e-9)
            })
            .collect();
        let best = likeness.iter().copied().fold(0.0, f32::max);
        if best < 0.75 {
            continue;
        }
        // دو برابر دورهٔ واقعی هم همین‌قدر شبیه است؛ اولین قله درست است.
        let first = (1..likeness.len() - 1).find(|i| {
            likeness[*i] > best * 0.88
                && likeness[*i] >= likeness[i - 1]
                && likeness[*i] >= likeness[i + 1]
        });
        found.extend(first.map(|i| rate as f32 / (short + i) as f32));
    }
    if found.len() < 8 {
        return None;
    }
    found.sort_by(f32::total_cmp);
    Some(found[found.len() / 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(start: f64, end: f64) -> Turn {
        Turn {
            start,
            end,
            text: String::new(),
        }
    }

    fn tone(hertz: f32, seconds: f32, rate: u32) -> Vec<f32> {
        let count = (seconds * rate as f32) as usize;
        let wave = |i: usize| {
            let turn = std::f32::consts::TAU * hertz * i as f32 / rate as f32;
            0.2 * (turn.sin() + 0.6 * (2.0 * turn).sin() + 0.4 * (3.0 * turn).sin())
        };
        (0..count).map(wave).collect()
    }

    #[test]
    fn unfinished_and_tiny_lines_are_said_together() {
        let lines = [
            (1.0, 3.0, "اگر زودتر به من می‌گفتی"),
            (3.1, 5.0, "می‌تونستم کمکت کنم."),
            (5.4, 6.0, "بله."),
            (9.0, 11.0, "این یکی خیلی دورتر از بقیه است."),
            (11.2, 13.0, "و این هم جملهٔ کامل دیگری است."),
        ];
        let turns = turns(lines);
        assert_eq!(turns.len(), 3);
        assert!(turns[0].text.ends_with("کمکت کنم. بله."));
        assert_eq!((turns[0].start, turns[0].end), (1.0, 6.0));
    }

    #[test]
    fn two_speakers_get_their_own_turns() {
        let turns = turns([(2.0, 4.0, "- کجا میری؟\n- خونه."), (4.1, 5.0, "♪ لا لا ♪")]);
        let texts: Vec<&str> = turns.iter().map(|t| &*t.text).collect();
        assert_eq!(texts, ["کجا میری؟", "خونه.", "لا لا"]);
        assert!(turns[0].end == turns[1].start && turns[1].start < 4.0);
        assert!(super::turns([(0.0, 1.0, "[صدای در]"), (1.0, 2.0, "Hello")]).is_empty());
    }

    #[test]
    fn a_late_sentence_waits_for_the_one_before() {
        let second = |v: f32, s: f32| vec![v; (s * RATE as f32) as usize];
        let mut reel = Reel::default();
        reel.add(&turn(4.0, 5.0), None, &second(0.5, 1.0), 0.0);
        // دو برابر جای خودش است و حتی تندتر هم جا نمی‌شود.
        reel.add(&turn(2.0, 4.0), Some(4.0), &second(0.25, 4.0), 0.0);
        let at = |t: f64| {
            let mut one = [0i16];
            reel.fill((t * f64::from(RATE)) as u64, &mut one);
            one[0]
        };
        assert_eq!(at(1.9), 0);
        assert!((at(4.5) - 8191).abs() < 400);
        assert!((at(5.2) - 16383).abs() < 2);
        assert!(reel.speaks(5.5, 5.6) && !reel.speaks(6.3, 9.0));
        reel.keep(4.95, 100.0);
        assert!(!reel.has(&turn(2.0, 4.0)) && reel.has(&turn(4.0, 5.0)));
    }

    #[test]
    fn a_sentence_that_missed_its_time_is_not_said_from_the_middle() {
        let mut reel = Reel::default();
        reel.add(&turn(10.0, 12.0), None, &vec![0.5; RATE as usize * 2], 10.4);
        assert!(!reel.speaks(10.0, 12.0) && reel.has(&turn(10.0, 12.0)));
        reel.wake(11.0);
        assert!(!reel.speaks(10.0, 12.0));
        reel.wake(5.0);
        assert!(reel.speaks(10.0, 12.0));
        reel.follow(&[Turn {
            text: "چیز دیگر".into(),
            ..turn(10.0, 12.0)
        }]);
        assert!(!reel.has(&turn(10.0, 12.0)));
    }

    #[test]
    fn faster_speech_keeps_its_pitch() {
        let sound = tone(150.0, 2.0, RATE);
        let fast = squeeze(&sound, 1.3);
        assert!((fast.len() as f32 / sound.len() as f32 - 1.0 / 1.3).abs() < 0.01);
        let small: Vec<i16> = fast
            .iter()
            .step_by(3)
            .map(|v| (v * 32767.0) as i16)
            .collect();
        let found = pitch(&small, RATE / 3).unwrap();
        assert!((found - 150.0).abs() < 4.0, "{found}");
    }

    #[test]
    fn silence_and_noise_have_no_pitch() {
        assert_eq!(pitch(&[0; 16_000], 8000), None);
        let mut state = 1u32;
        let noise = std::iter::repeat_with(|| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 18) as i16
        });
        let noise: Vec<i16> = noise.take(16_000).map(|v| v - 8192).collect();
        assert_eq!(pitch(&noise, 8000), None);
    }

    #[test]
    fn finished_sound_has_no_silent_ends() {
        let mut sound = vec![0.0; RATE as usize / 2];
        sound.extend(tone(200.0, 1.0, RATE));
        sound.resize(sound.len() + RATE as usize, 0.0);
        let done = finish(&sound);
        let seconds = done.len() as f32 / RATE as f32;
        assert!((1.0..1.1).contains(&seconds), "{seconds}");
        assert!(finish(&vec![0.0; 9000]).is_empty());
    }
}
