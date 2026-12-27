//! بازسازی تصویر با شبکهٔ عصبی، روی کارت گرافیک.
//!
//! هر سطح یک شبکهٔ آموزش‌دیده است که mpv آن را به شکل سایه‌زن اجرا می‌کند. خود شبکه
//! ثابت می‌ماند و فقط مرحلهٔ آخر آن ([`Level::finish`]) با شدت و مرز مقایسه عوض می‌شود،
//! تا تغییر آن‌ها نیازی به آماده کردن دوبارهٔ شبکه نداشته باشد.

mod governor;

pub use governor::{Governor, Load, Wish};

/// سطح شبکه؛ هر سطح دقیق‌تر و سنگین‌تر از قبلی است.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    Light,
    Balanced,
    Strong,
    Most,
}

impl Level {
    pub const ALL: [Self; 4] = [Self::Light, Self::Balanced, Self::Strong, Self::Most];

    /// نام ثابت برای ذخیره و نام فایل
    pub fn key(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Balanced => "balanced",
            Self::Strong => "strong",
            Self::Most => "most",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.key() == key)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Light => "سبک",
            Self::Balanced => "متعادل",
            Self::Strong => "قوی",
            Self::Most => "حداکثر",
        }
    }

    fn step(self, by: isize) -> Option<Self> {
        let at = Self::ALL.iter().position(|l| *l == self)?;
        Self::ALL.get(at.checked_add_signed(by)?).copied()
    }

    /// کار تقریبی نسبت به سطح سبک، از شمار ضرب‌های هر شبکه
    fn cost(self) -> f64 {
        match self {
            Self::Light => 1.0,
            Self::Balanced => 2.2,
            Self::Strong => 6.0,
            Self::Most => 22.0,
        }
    }

    fn model(self) -> &'static str {
        match self {
            Self::Light => include_str!("../models/CuNNy-faster-DS.glsl"),
            Self::Balanced => include_str!("../models/CuNNy-3x12-DS.glsl"),
            Self::Strong => include_str!("../models/ArtCNN_C4F16_DS.glsl"),
            Self::Most => include_str!("../models/ArtCNN_C4F32_DS.glsl"),
        }
    }

    fn parts(self) -> (&'static str, &'static str) {
        let model = self.model();
        model.split_at(model.rfind("//!DESC").unwrap_or(model.len()))
    }

    /// همهٔ مرحله‌های شبکه جز آخری
    pub fn network(self) -> &'static str {
        self.parts().0
    }

    /// مرحلهٔ آخر: آمیختن حاصل شبکه با تصویر اصلی.
    pub fn finish(self, finish: Finish) -> String {
        let last = self.parts().1;
        let mix = finish.mix();
        match self {
            Self::Light | Self::Balanced => {
                let last = last.replacen("void hook()", &format!("{mix}\nvoid hook()"), 1);
                // هر خروجی CuNNy تفاوت با تصویر اصلی است، برای چهار نقطهٔ کنار هم.
                let start = last.find("\timageStore(").unwrap_or(last.len());
                let mut text = last[..start].to_owned();
                for (part, x, y) in [("x", 0, 0), ("y", 1, 0), ("z", 0, 1), ("w", 1, 1)] {
                    text += &format!(
                        "\t{{ vec2 at = fpos + vec2({x}.0, {y}.0) * opt; \
                         imageStore(out_image, opos + ivec2({x}, {y}), \
                         vec4(maka_mix(at, r0.{part} + LUMA_tex(at).r), 0.0, 0.0, 1.0)); }}\n"
                    );
                }
                text + "}\n"
            }
            Self::Strong | Self::Most => last
                .replacen("//!HOOK LUMA\n", "//!HOOK LUMA\n//!BIND LUMA\n", 1)
                .replacen("void hook()", &format!("{mix}\nvoid hook()"), 1)
                .replacen(
                    "clamp(result, 0.0, 1.0)",
                    "vec4(maka_mix(LUMA_pos, result.x), 0.0, 0.0, 1.0)",
                    1,
                ),
        }
    }
}

/// گذر دوم و سبک، برای فیلمی که بیش از ۲٫۶ برابر بزرگ می‌شود.
pub fn second_pass() -> String {
    Level::Light
        .model()
        .replace("/ 0.95 >", "/ 1.3 >")
        .replace("CuNNy-faster-DS", "second")
}

/// تنظیم مرحلهٔ آخر
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Finish {
    /// از ۰ تا ۱
    pub strength: f32,
    /// سمت چپ این مرز تصویر اصلی می‌ماند؛ ۰ یعنی مرزی نیست.
    pub split: f32,
}

impl Finish {
    fn mix(self) -> String {
        // یک‌سوم محور شدت خود شبکه است؛ بالاتر از آن جزئیات ساخته‌شده پررنگ‌تر می‌شود.
        let strength = 3.0 * self.strength.clamp(0.0, 1.0);
        let split = self.split.clamp(0.0, 1.0);
        // `same`: در اندازهٔ واقعی، نقطه‌های خود فیلم بدون نرم شدن دیده شود.
        // این توضیح داخل متن سایه‌زن نیاید؛ درایورهای واقعی نویسهٔ غیر انگلیسی را نمی‌پذیرند.
        format!(
            "float maka_mix(vec2 at, float net) {{
    float soft = LUMA_tex(at).r;
    if (at.x < {split:.4}) {{
        bool same = target_size.x < LUMA_size.x * 1.2;
        return same ? LUMA_tex((floor(at * LUMA_size) + 0.5) * LUMA_pt).r : soft;
    }}
    return clamp(soft + {strength:.3} * (net - soft), 0.0, 1.0);
}}"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_level_has_a_network_and_an_adjustable_finish() {
        for level in Level::ALL {
            assert_eq!(Level::from_key(level.key()), Some(level));
            assert!(level.network().contains("//!SAVE"), "{level:?}");
            assert!(!level.network().contains("/ 1.3 >"), "{level:?}");
            let finish = level.finish(Finish {
                strength: 0.5,
                split: 0.5,
            });
            assert_eq!(finish.matches("//!DESC").count(), 1, "{level:?}");
            assert_eq!(finish.matches("//!BIND LUMA\n").count(), 1, "{level:?}");
            assert!(finish.contains("soft + 1.500 *"), "{level:?}");
            assert!(finish.is_ascii() && level.network().is_ascii(), "{level:?}");
            assert!(finish.contains("at.x < 0.5000"), "{level:?}");
            assert!(finish.contains("maka_mix("), "{level:?}");
            assert_eq!(
                finish.matches('{').count(),
                finish.matches('}').count(),
                "{level:?}"
            );
        }
    }

    #[test]
    fn second_pass_waits_for_a_large_enlargement() {
        let second = second_pass();
        assert!(second.contains("/ 1.3 >"));
        assert!(!second.contains("0.95"));
    }
}
