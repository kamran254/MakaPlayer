//! آماده کردن صدای آرام برای تشخیص گفتار.

use crate::RATE;

/// حرف‌های آرام را پیش از رسیدن به تشخیص‌دهندهٔ گفتار بلندتر می‌کند.
///
/// بدون آن بیشترِ یک گفت‌وگوی زمزمه‌وار شنیده نمی‌شود. فقط برای تشخیص است، نه پخش.
pub struct Lift {
    waiting: Vec<i16>,
    level: f32,
    gain: f32,
}

impl Default for Lift {
    fn default() -> Self {
        Self {
            waiting: Vec::new(),
            level: -90.0,
            gain: 0.0,
        }
    }
}

impl Lift {
    const BLOCK: usize = 256;
    const GOAL: f32 = -26.0;
    const MOST: f32 = 18.0;
    /// از این آرام‌تر سکوت است، نه حرف.
    const SILENCE: f32 = -60.0;
    /// دسی‌بلی که بلندی به‌خاطرمانده در هر بلوک فراموش می‌شود.
    const FORGET: f32 = 5.0 * Self::BLOCK as f32 / RATE as f32;

    pub fn feed(&mut self, samples: &[i16]) -> Vec<i16> {
        self.waiting.extend_from_slice(samples);
        let waiting = std::mem::take(&mut self.waiting);
        let (blocks, rest) = waiting.as_chunks::<{ Self::BLOCK }>();
        self.waiting = rest.to_vec();
        blocks.iter().flat_map(|block| self.raise(block)).collect()
    }

    fn raise(&mut self, block: &[i16; Self::BLOCK]) -> [i16; Self::BLOCK] {
        let power: f32 = block
            .iter()
            .map(|s| (f32::from(*s) / 32768.0).powi(2))
            .sum();
        let loud = 10.0 * (power / Self::BLOCK as f32 + 1e-10).log10();
        self.level = loud.max(self.level - Self::FORGET);
        let gain = if self.level > Self::SILENCE {
            (Self::GOAL - self.level).clamp(0.0, Self::MOST)
        } else {
            0.0
        };
        // بالا رفتن آرام است، ولی صدای بلند همان لحظه رها می‌شود.
        let from = self.gain.min(gain);
        self.gain = gain;
        std::array::from_fn(|i| {
            let part = i as f32 / Self::BLOCK as f32;
            let factor = 10f32.powf((from + (gain - from) * part) / 20.0);
            (f32::from(block[i]) * factor) as i16
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_quiet_sound_is_raised_for_the_listener() {
        let tone = |height: f32| -> Vec<i16> {
            (0..RATE)
                .map(|i| (height * (i as f32 * 0.3).sin()) as i16)
                .collect()
        };
        let height = |samples: &[i16]| samples.iter().skip(4000).copied().max().unwrap();
        let quiet = height(&Lift::default().feed(&tone(300.0)));
        assert!((2000..2500).contains(&quiet), "{quiet}");
        assert_eq!(height(&Lift::default().feed(&tone(9000.0))), 8999);
        assert!(height(&Lift::default().feed(&tone(20.0))) <= 20);
        // صدای بلندِ پس از سکوت بریده نمی‌شود.
        let mut lift = Lift::default();
        lift.feed(&tone(300.0));
        assert!(height(&lift.feed(&tone(30000.0))) <= 30000);
    }
}
