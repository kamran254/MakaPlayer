//! دستی روی ولوم: گفت‌وگو همیشه به یک بلندی شنیده می‌شود و انفجار از آن جلو نمی‌زند.
//!
//! چون کل فیلم از قبل شنیده شده است، صدا پیش از رسیدن انفجار کم می‌شود، نه بعد از آن.
//! صدای هر بخش یکدست بالا و پایین می‌رود، پس مثل فشرده‌ساز معمولی نفس نمی‌زند.

/// ثانیه بین دو عدد [`Ride`]
pub const STEP: f64 = 0.1;
/// چنین بخشی گفت‌وگوست.
const SPOKEN: f32 = 0.5;
const MOST_UP: f32 = 9.0;
const MOST_DOWN: f32 = -16.0;
/// موسیقی و سروصدا تا این اندازه بلندتر از حرف‌ها می‌ماند تا فیلم جان داشته باشد.
const ROOM: f32 = 3.0;
/// دسی‌بل در ثانیه
const RISE: f32 = 6.0;
const FALL: f32 = 14.0;
/// ثانیه از هر طرف؛ حرف آرام تکه‌تکه تشخیص داده می‌شود، پس همسایه‌ها هم به حساب می‌آیند.
const NEAR: f64 = 1.2;
/// این سهم از همسایه‌ها گفت‌وگو باشد، این‌جا وسط گفت‌وگوست.
const TALKING: f32 = 0.3;
/// دست‌کم این‌قدر گفت‌وگو لازم است تا بلندی حرف‌های فیلم معلوم شود.
const ENOUGH: usize = 20;

/// دسی‌بلی که در هر لحظه به صدا اضافه می‌شود.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ride(Vec<f32>);

impl Ride {
    /// `loudness` هر `step` ثانیه یک عدد دسی‌بل، `speech` هر `speech_step` ثانیه یک احتمال.
    pub fn plan(loudness: &[f32], step: f64, speech: &[f32], speech_step: f64) -> Self {
        if step <= 0.0 || speech_step <= 0.0 {
            return Self::default();
        }
        let spoken: Vec<f32> = (0..loudness.len())
            .map(|i| {
                let index = |t: f64| (t / speech_step) as usize;
                let from = index(i as f64 * step);
                let to = index((i + 1) as f64 * step).min(speech.len());
                let part = speech.get(from..to).unwrap_or_default();
                part.iter().sum::<f32>() / part.len().max(1) as f32
            })
            .collect();
        let mut voices: Vec<f32> = (0..loudness.len())
            .filter(|i| spoken[*i] >= SPOKEN && loudness[*i] > -60.0)
            .map(|i| loudness[i])
            .collect();
        if voices.len() < ENOUGH {
            return Self::default();
        }
        voices.sort_by(f32::total_cmp);
        // کمی بالاتر از میانه: حرف‌های آرام به حرف‌های معمولی می‌رسند.
        let target = voices[voices.len() * 3 / 5];
        let reach = (NEAR / step).round() as usize;
        let wanted: Vec<f32> = (0..loudness.len())
            .map(|i| {
                let loud = loudness[i];
                let near = i.saturating_sub(reach)..(i + reach + 1).min(loudness.len());
                let talking = near.clone().filter(|i| spoken[*i] >= SPOKEN).count() as f32;
                if talking >= TALKING * near.len() as f32 {
                    // مکث بین دو جمله صدا را بالا و پایین نمی‌برد، ولی فریاد همان لحظه مهار می‌شود.
                    let power: f32 = near
                        .clone()
                        .map(|i| 10f32.powf(loudness[i] / 10.0))
                        .sum::<f32>();
                    let loud = loud.max(10.0 * (power / near.len() as f32).log10());
                    (target - loud).clamp(MOST_DOWN, MOST_UP)
                } else {
                    // سکوت و صدای محیط بلند نمی‌شود، فقط سروصدا مهار می‌شود.
                    (target + ROOM - loud).clamp(MOST_DOWN, 0.0)
                }
            })
            .collect();
        let count = (loudness.len() as f64 * step / STEP) as usize;
        let mut gains: Vec<f32> = (0..count)
            .map(|i| {
                let i = i as f64 * STEP / step;
                // کمترین مقدار دو طرف مرز، تا اول انفجار هم مهار شده باشد.
                let at = |i: f64| wanted.get(i as usize).copied().unwrap_or(0.0);
                at(i).min(at(i + 0.4)).min(at((i - 0.4).max(0.0)))
            })
            .collect();
        // از آخر به اول، پایین آمدن زودتر شروع می‌شود؛ از اول به آخر، بالا رفتن آرام است.
        for i in (1..gains.len()).rev() {
            gains[i - 1] = gains[i - 1].min(gains[i] + FALL * STEP as f32);
        }
        for i in 1..gains.len() {
            gains[i] = gains[i].min(gains[i - 1] + RISE * STEP as f32);
        }
        Self(gains)
    }

    /// دسی‌بل لحظهٔ `at`؛ بخشی که هنوز شنیده نشده دست نمی‌خورد.
    pub fn at(&self, at: f64) -> f32 {
        let place = (at / STEP).max(0.0);
        let get = |i: usize| self.0.get(i).copied().unwrap_or(0.0);
        let (i, part) = (place as usize, place.fract() as f32);
        get(i) * (1.0 - part) + get(i + 1) * part
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEECH_STEP: f64 = 0.032;

    /// هر بخش: ثانیه، دسی‌بل، گفت‌وگو هست یا نه
    fn plan(parts: &[(usize, f32, bool)]) -> Ride {
        let mut loudness = Vec::new();
        let mut speech = Vec::new();
        let mut end = 0;
        for (seconds, decibels, spoken) in parts {
            loudness.extend(vec![*decibels; seconds * 2]);
            end += seconds;
            speech.resize(
                (end as f64 / SPEECH_STEP) as usize,
                if *spoken { 0.95 } else { 0.05 },
            );
        }
        Ride::plan(&loudness, 0.5, &speech, SPEECH_STEP)
    }

    #[test]
    fn whispers_rise_and_explosions_are_held_before_they_arrive() {
        let ride = plan(&[
            (40, -28.0, true),
            (10, -38.0, true),
            (10, -8.0, false),
            (20, -28.0, true),
            (10, -50.0, false),
        ]);
        assert!(ride.at(20.0).abs() < 0.1);
        assert!((8.0..=9.0).contains(&ride.at(45.0)), "{}", ride.at(45.0));
        // ۲۵ دسی‌بل فاصله هست و از لحظهٔ اول انفجار کم شده است.
        for at in [50.05, 55.0, 59.9] {
            assert!(ride.at(at) < -15.0, "{at}: {}", ride.at(at));
        }
        assert!(ride.at(70.0).abs() < 0.1);
        assert_eq!(ride.at(85.0), 0.0);
        assert_eq!(ride.at(500.0), 0.0);
    }

    #[test]
    fn a_whisper_heard_in_pieces_is_raised_as_one() {
        let mut loudness = vec![-28.0; 80];
        loudness.extend([-40.0; 40]);
        let mut speech = vec![0.95; (40.0 / SPEECH_STEP) as usize];
        // فقط نیمی از زمزمه تشخیص داده می‌شود.
        speech.extend((0..(20.0 / SPEECH_STEP) as usize).map(|i| {
            let piece = (i as f64 * SPEECH_STEP) as usize;
            if piece % 2 == 0 { 0.9 } else { 0.1 }
        }));
        let ride = Ride::plan(&loudness, 0.5, &speech, SPEECH_STEP);
        for at in 44..58 {
            assert!(
                ride.at(f64::from(at)) > 8.0,
                "{at}: {}",
                ride.at(f64::from(at))
            );
        }
    }

    #[test]
    fn the_hand_moves_smoothly() {
        let ride = plan(&[
            (30, -25.0, true),
            (5, -5.0, false),
            (5, -40.0, true),
            (5, -5.0, false),
            (10, -25.0, true),
        ]);
        for i in 0..540 {
            let (a, b) = (
                ride.at(f64::from(i) * STEP),
                ride.at(f64::from(i + 1) * STEP),
            );
            assert!(
                b - a <= RISE * 0.1 + 0.01 && a - b <= FALL * 0.1 + 0.01,
                "{i}"
            );
        }
    }

    #[test]
    fn a_film_without_talk_is_left_alone() {
        assert!(plan(&[(60, -10.0, false)]).is_empty());
        assert!(Ride::plan(&[], 0.0, &[], 0.0).is_empty());
    }
}
