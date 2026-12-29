//! عددهای اتفاقی که با یک شروع، همیشه یکی درمی‌آیند.

pub struct Chance(u64);

impl Chance {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// میان صفر و یک، بدون خود صفر
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (((z ^ (z >> 31)) >> 40) as f32 + 1.0) / (1u32 << 24) as f32
    }

    /// با میانگین صفر و پراکندگی یک
    pub fn normal(&mut self) -> f32 {
        let (a, b) = (self.next(), self.next());
        (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_spread_around_zero() {
        let mut chance = Chance::new(3);
        let all: Vec<f32> = (0..20_000).map(|_| chance.normal()).collect();
        let mean = all.iter().sum::<f32>() / 20_000.0;
        let spread = all.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / 20_000.0;
        assert!(mean.abs() < 0.03, "{mean}");
        assert!((spread - 1.0).abs() < 0.05, "{spread}");
    }
}
