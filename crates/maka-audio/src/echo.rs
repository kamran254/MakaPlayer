//! پیدا کردن آهنگی که بین دو قسمت یک سریال تکرار می‌شود، مثل تیتراژ.
//!
//! از هر ۳۲ هزارم ثانیه صدا یک عدد ۳۲ بیتی ساخته می‌شود که فقط به شکل طیف بستگی دارد،
//! نه بلندی یا فشرده‌سازی (روش Haitsma و Kalker). دو قسمت روی هم لغزانده می‌شوند تا
//! بلندترین تکه‌ای که بیت‌هایش یکی است پیدا شود.

use std::collections::HashMap;
use std::ops::Range;

/// نمونه در ثانیهٔ صدای ورودی، تک‌کاناله
pub const RATE: usize = 8000;
const WINDOW: usize = 2048;
const HOP: usize = 256;
/// ثانیه بین دو اثر پشت سر هم
pub const STEP: f64 = HOP as f64 / RATE as f64;
const BANDS: usize = 33;
const LOWEST: f32 = 300.0;
const HIGHEST: f32 = 3000.0;
/// آرام‌تر از این سکوت است و شباهت دو سکوت چیزی را نشان نمی‌دهد.
const SILENCE: f32 = 30.0;
/// شباهت در پنجره‌ای به این طول سنجیده می‌شود.
const SMOOTH: usize = 96;
/// دو صدای بی‌ربط نیمی از بیت‌ها را یکی دارند؛ یک آهنگ با دو فشرده‌سازی خیلی کمتر اختلاف دارد.
const DIFFERENT: f32 = 0.35;
const SHORTEST: f64 = 12.0;
const LONGEST: f64 = 240.0;
const TRIES: usize = 6;

/// اثر هر لحظه؛ `None` یعنی سکوت.
pub type Print = Vec<Option<u32>>;

/// اثر انگشت صدا
pub fn print(samples: &[i16]) -> Print {
    let fourier = Fourier::new();
    let edges: Vec<usize> = (0..=BANDS)
        .map(|i| {
            let part = i as f32 / BANDS as f32;
            let hertz = LOWEST * (HIGHEST / LOWEST).powf(part);
            (hertz * WINDOW as f32 / RATE as f32).round() as usize
        })
        .collect();
    let mut before: Option<[f32; BANDS]> = None;
    let windows = samples.windows(WINDOW).step_by(HOP);
    windows
        .map(|window| {
            let power = window.iter().map(|s| f32::from(*s).powi(2)).sum::<f32>();
            let loud = (power / WINDOW as f32).sqrt() > SILENCE;
            let spectrum = fourier.power(window);
            let bands = std::array::from_fn(|i| {
                let band = &spectrum[edges[i]..edges[i + 1].max(edges[i] + 1)];
                (band.iter().sum::<f32>() / band.len() as f32 + 1.0).ln()
            });
            let before = before.replace(bands)?;
            let slope = |b: &[f32; BANDS], i: usize| b[i] - b[i + 1];
            let bits = (0..BANDS - 1).fold(0u32, |bits, i| {
                bits << 1 | u32::from(slope(&bands, i) > slope(&before, i))
            });
            loud.then_some(bits)
        })
        .collect()
}

/// بلندترین تکهٔ مشترک، بر حسب ثانیه از اول هر صدا.
pub fn shared(a: &Print, b: &Print) -> Option<(Range<f64>, Range<f64>)> {
    let mut places: HashMap<u32, Vec<usize>> = HashMap::new();
    for (at, bits) in b.iter().enumerate() {
        if let Some(bits) = bits {
            places.entry(*bits).or_default().push(at);
        }
    }
    // هر دو لحظهٔ یکسان به یک فاصله رأی می‌دهند.
    let mut votes = vec![0u32; a.len() + b.len() + 2];
    for (at, bits) in a.iter().enumerate() {
        let Some(found) = bits.and_then(|bits| places.get(&bits)) else {
            continue;
        };
        // اثری که همه‌جا هست، جایی را نشان نمی‌دهد.
        if found.len() < 40 {
            for other in found {
                votes[other + a.len() - at] += 1;
            }
        }
    }
    let mut lags: Vec<usize> = (0..votes.len()).filter(|i| votes[*i] >= 4).collect();
    lags.sort_unstable_by_key(|i| std::cmp::Reverse(votes[*i]));
    let longest = lags
        .into_iter()
        .take(TRIES)
        .filter_map(|lag| {
            let lag = lag as isize - a.len() as isize;
            Some((alike(a, b, lag)?, lag))
        })
        .max_by_key(|(range, _)| range.len())?;
    let (range, lag) = longest;
    let seconds = |i: isize| i as f64 * STEP;
    let length = seconds(range.len() as isize);
    if !(SHORTEST..=LONGEST).contains(&length) {
        return None;
    }
    let (from, to) = (range.start as isize, range.end as isize);
    Some((
        seconds(from)..seconds(to),
        seconds(from + lag)..seconds(to + lag),
    ))
}

/// بلندترین بازه از `a` که با `b`، جابه‌جا شده به اندازهٔ `lag`، یکی است.
fn alike(a: &Print, b: &Print, lag: isize) -> Option<Range<usize>> {
    let from = (-lag).max(0) as usize;
    let to = a.len().min((b.len() as isize - lag).max(0) as usize);
    if to < from + SMOOTH {
        return None;
    }
    let errors: Vec<u32> = (from..to)
        .map(|i| match (a[i], b[(i as isize + lag) as usize]) {
            (Some(a), Some(b)) => (a ^ b).count_ones(),
            // سکوت مشترک وسط آهنگ عادی است، ولی خودش دلیل شباهت نیست.
            (None, None) => 11,
            _ => 16,
        })
        .collect();
    let limit = (DIFFERENT * 32.0 * SMOOTH as f32) as u32;
    let mut sum: u32 = errors[..SMOOTH].iter().sum();
    let mut best = 0..0;
    let mut start = None;
    for at in 0..=errors.len() - SMOOTH {
        if at > 0 {
            sum = sum + errors[at + SMOOTH - 1] - errors[at - 1];
        }
        if sum <= limit {
            let start = *start.get_or_insert(at);
            if at + SMOOTH - start > best.len() {
                best = start..at + SMOOTH;
            }
        } else {
            start = None;
        }
    }
    // لبه‌های بازه تا نیمهٔ پنجره روی صدای متفاوت می‌افتند.
    // سکوت پیش از آهنگ هم جزو آن نیست.
    let same = |i: &usize| errors[*i] < 11;
    let first = best
        .clone()
        .find(|i| (*i..(*i + 5).min(best.end)).all(|j| same(&j)))?;
    let last = best
        .clone()
        .rev()
        .find(|i| (i.saturating_sub(4)..=*i).all(|j| same(&j)))?;
    (first < last).then(|| from + first..from + last + 1)
}

/// تبدیل فوریهٔ سریع برای پنجره‌ای به طول ثابت
struct Fourier {
    window: Vec<f32>,
    turns: Vec<(f32, f32)>,
}

impl Fourier {
    fn new() -> Self {
        let angle = |i: usize| i as f32 / WINDOW as f32 * std::f32::consts::TAU;
        Self {
            window: (0..WINDOW).map(|i| 0.5 - 0.5 * angle(i).cos()).collect(),
            turns: (0..WINDOW / 2)
                .map(|i| (angle(i).cos(), -angle(i).sin()))
                .collect(),
        }
    }

    fn power(&self, samples: &[i16]) -> Vec<f32> {
        let shift = usize::BITS - WINDOW.trailing_zeros();
        let mut real = vec![0.0f32; WINDOW];
        let mut imaginary = vec![0.0f32; WINDOW];
        for (i, (sample, weight)) in samples.iter().zip(&self.window).enumerate() {
            real[i.reverse_bits() >> shift] = f32::from(*sample) * weight;
        }
        let mut half = 1;
        while half < WINDOW {
            let stride = WINDOW / 2 / half;
            for start in (0..WINDOW).step_by(half * 2) {
                for i in 0..half {
                    let (c, s) = self.turns[i * stride];
                    let (low, high) = (start + i, start + i + half);
                    let r = real[high] * c - imaginary[high] * s;
                    let m = real[high] * s + imaginary[high] * c;
                    (real[high], imaginary[high]) = (real[low] - r, imaginary[low] - m);
                    real[low] += r;
                    imaginary[low] += m;
                }
            }
            half *= 2;
        }
        let half = real.iter().zip(&imaginary).take(WINDOW / 2);
        half.map(|(r, i)| r * r + i * i).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// آهنگی از نت‌های تصادفی؛ هر `seed` آهنگ دیگری است.
    fn tune(seed: u64, seconds: f64) -> Vec<f32> {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1 << 24) as f32
        };
        let note = RATE / 5;
        let mut out = Vec::new();
        while out.len() < (seconds * RATE as f64) as usize {
            // ساز واقعی بیشتر باندها را پر می‌کند.
            let tones: Vec<(f32, f32)> = (0..30)
                .map(|i| (240.0 + 95.0 * (i as f32 + next()), next()))
                .collect();
            out.extend((0..note).map(|i| {
                let t = i as f32 / RATE as f32 * std::f32::consts::TAU;
                tones.iter().map(|(f, a)| (f * t).sin() * a).sum::<f32>() * 1200.0
            }));
        }
        out
    }

    fn episode(parts: &[Vec<f32>], volume: f32, noise: u64) -> Vec<i16> {
        let hiss = tune(noise, 1.0);
        parts
            .concat()
            .iter()
            .enumerate()
            .map(|(i, s)| (s * volume + hiss[i * 7 % hiss.len()] * 0.02) as i16)
            .collect()
    }

    #[test]
    fn the_same_theme_is_found_at_different_places() {
        let theme = tune(7, 40.0);
        let one = episode(&[tune(1, 31.0), theme.clone(), tune(2, 60.0)], 1.0, 50);
        let two = episode(&[tune(3, 75.37), theme, tune(4, 30.0)], 0.4, 51);
        let (a, b) = shared(&print(&one), &print(&two)).unwrap();
        for (found, wanted) in [
            (a.start, 31.0),
            (a.end, 71.0),
            (b.start, 75.4),
            (b.end, 115.4),
        ] {
            assert!((found - wanted).abs() < 0.6, "{found} {wanted}");
        }
    }

    #[test]
    fn different_films_share_nothing() {
        let one = episode(&[tune(1, 120.0)], 1.0, 50);
        let two = episode(&[tune(2, 120.0)], 1.0, 51);
        assert_eq!(shared(&print(&one), &print(&two)), None);
        let silence = print(&vec![0; RATE * 60]);
        assert_eq!(shared(&silence, &silence), None);
        assert_eq!(shared(&Vec::new(), &silence), None);
    }

    #[test]
    fn a_short_logo_is_not_a_title_sequence() {
        let logo = tune(7, 6.0);
        let one = episode(&[logo.clone(), tune(1, 60.0)], 1.0, 50);
        let two = episode(&[logo, tune(2, 60.0)], 1.0, 51);
        assert_eq!(shared(&print(&one), &print(&two)), None);
    }
}
