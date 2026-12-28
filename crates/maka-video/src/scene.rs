//! نور و رنگ مناسب هر صحنه، از روی نمونهٔ کوچکی از همان تصویر.
//!
//! صحنهٔ تاریک باید تاریک بماند و صحنهٔ سرد، سرد؛ فقط آنچه دیدن را سخت می‌کند کمی اصلاح
//! می‌شود. با عوض شدن صحنه اندازه‌ها هم همان لحظه عوض می‌شوند و در طول صحنه آرام پیش می‌روند.

use crate::Look;

/// طول و عرض نمونه
pub const SAMPLE: (usize, usize) = (32, 18);
/// تغییرهای داخل یک صحنه در این مدت (ثانیه) جا می‌افتند.
const SLOWNESS: f64 = 1.6;
const SHADES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Light {
    /// تیره‌ترین، میانه و روشن‌ترین بخش‌ها، بین ۰ و ۱
    low: f32,
    middle: f32,
    high: f32,
    /// جان رنگ‌ها، ۰ تا ۱
    color: f32,
    /// سرخ منهای آبی، نسبت به روشنی
    warmth: f32,
}

/// دنبال کردن صحنه‌های یک فیلم
#[derive(Debug, Default)]
pub struct Scenes {
    shades: Option<[f32; SHADES]>,
    look: Look,
    at: f64,
}

impl Scenes {
    /// نمونهٔ تازه در لحظهٔ `now` (ثانیه)؛ `true` یعنی صحنه عوض شده است.
    ///
    /// `rgba` چهار بایت برای هر نقطه دارد.
    pub fn see(&mut self, rgba: &[u8], now: f64) -> bool {
        let Some((light, shades)) = measure(rgba) else {
            return false;
        };
        let wanted = advise(light);
        let changed = self.shades.replace(shades).is_none_or(|old| {
            let moved: f32 = old.iter().zip(shades).map(|(a, b)| (a - b).abs()).sum();
            moved > 0.55
        });
        let passed = (now - self.at).clamp(0.0, 0.5);
        self.at = now;
        let part = if changed {
            1.0
        } else {
            (1.0 - (-passed / SLOWNESS).exp()) as f32
        };
        self.look = mix(self.look, wanted, part);
        changed
    }

    pub fn look(&self) -> Look {
        self.look
    }

    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

fn measure(rgba: &[u8]) -> Option<(Light, [f32; SHADES])> {
    let dots = rgba.as_chunks::<4>().0;
    if dots.is_empty() {
        return None;
    }
    let count = dots.len() as f32;
    let (mut lights, mut shades) = (Vec::with_capacity(dots.len()), [0.0; SHADES]);
    let (mut color, mut red, mut blue, mut sum) = (0.0, 0.0, 0.0, 0.0);
    for [r, g, b, _] in dots {
        let [r, g, b] = [r, g, b].map(|v| f32::from(*v) / 255.0);
        let light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        lights.push(light);
        shades[((light * SHADES as f32) as usize).min(SHADES - 1)] += 1.0 / count;
        color += (r.max(g).max(b) - r.min(g).min(b)) / count;
        red += r;
        blue += b;
        sum += light;
    }
    lights.sort_by(f32::total_cmp);
    let at = |part: f32| lights[((lights.len() - 1) as f32 * part) as usize];
    let light = Light {
        low: at(0.03),
        middle: at(0.5),
        high: at(0.97),
        color,
        warmth: (red - blue) / sum.max(count * 0.02),
    };
    Some((light, shades))
}

/// `0` تا `from` صفر، از `to` به بعد یک
fn rise(from: f32, to: f32, x: f32) -> f32 {
    let x = ((x - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn advise(light: Light) -> Look {
    // صحنه‌ای که کلاً سیاه است (محو شدن، تیتراژ) چیزی برای روشن کردن ندارد.
    let alive = rise(0.05, 0.16, light.high);
    let gloom = 1.0 - rise(0.07, 0.26, light.middle);
    let glare = rise(0.72, 0.9, light.middle);
    // تصویر مه‌گرفته: نه سیاهی دارد و نه سفیدی.
    let flat = 1.0 - rise(0.38, 0.72, light.high - light.low);
    let flat = flat * rise(0.15, 0.4, light.high);
    // فیلم سیاه‌وسفید بی‌رنگ می‌ماند و رنگ‌های تند تندتر نمی‌شوند.
    let faded = rise(0.02, 0.06, light.color) * (1.0 - rise(0.10, 0.24, light.color));
    let cast = light.warmth.abs();
    let cast = (rise(0.5, 1.1, cast) * 0.16).copysign(light.warmth);
    Look {
        dark: alive * gloom * 0.55,
        bright: -glare * 0.14,
        contrast: alive * (flat * 0.34 + (1.0 - flat) * 0.03),
        vivid: alive * faded * 0.45,
        warm: -cast * alive * rise(0.02, 0.06, light.color),
        ..Look::default()
    }
}

fn mix(a: Look, b: Look, part: f32) -> Look {
    let mix = |a: f32, b: f32| a + (b - a) * part;
    Look {
        dark: mix(a.dark, b.dark),
        vivid: mix(a.vivid, b.vivid),
        bright: mix(a.bright, b.bright),
        contrast: mix(a.contrast, b.contrast),
        warm: mix(a.warm, b.warm),
        ..Look::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// نمونه‌ای که روشنی‌اش از `low` تا `high` پخش است
    fn picture(low: u8, high: u8, tint: [f32; 3]) -> Vec<u8> {
        let count = SAMPLE.0 * SAMPLE.1;
        (0..count)
            .flat_map(|i| {
                let v = f32::from(low) + f32::from(high - low) * i as f32 / count as f32;
                let [r, g, b] = tint.map(|t| (v * t).min(255.0) as u8);
                [r, g, b, 255]
            })
            .collect()
    }

    fn look(rgba: &[u8]) -> Look {
        let mut scenes = Scenes::default();
        assert!(scenes.see(rgba, 1.0));
        scenes.look()
    }

    #[test]
    fn a_good_picture_is_left_almost_alone() {
        // سیاهی و سفیدی کامل، و رنگی که خودش جان دارد
        let look = look(&picture(5, 250, [1.0, 0.72, 0.55]));
        for (name, value) in look.uniforms() {
            assert!(value.abs() < 0.08, "{name} {value}");
        }
    }

    #[test]
    fn dark_scenes_open_up_but_black_ones_stay_black() {
        assert!(look(&picture(0, 60, [1.0; 3])).dark > 0.3);
        assert_eq!(look(&picture(0, 6, [1.0; 3])).dark, 0.0);
    }

    #[test]
    fn a_foggy_picture_gets_contrast_and_a_grey_one_gets_no_color() {
        let foggy = look(&picture(110, 160, [1.0; 3]));
        assert!(foggy.contrast > 0.2, "{foggy:?}");
        assert_eq!((foggy.vivid, foggy.warm), (0.0, 0.0));
        assert!(look(&picture(20, 220, [1.0, 0.95, 0.9])).vivid > 0.1);
    }

    #[test]
    fn a_new_scene_is_corrected_at_once_and_the_same_one_slowly() {
        let mut scenes = Scenes::default();
        let (day, dim, night) = (
            picture(5, 250, [1.0; 3]),
            picture(4, 236, [1.0; 3]),
            picture(0, 60, [1.0; 3]),
        );
        scenes.see(&day, 0.0);
        let before = scenes.look();
        assert!(!scenes.see(&dim, 0.04));
        assert!((scenes.look().dark - before.dark).abs() < 0.02);
        assert!(scenes.see(&night, 0.08));
        assert!(scenes.look().dark > 0.3);
        assert!(!scenes.see(&[], 0.1));
    }
}
