//! اصلاح نور، رنگ و کیفیت تصویر روی پردازندهٔ گرافیک.
//!
//! این crate فقط عددها و برنامهٔ سایه‌زن را دارد؛ کشیدن با OpenGL کار رابط است.

pub mod motion;
pub mod scene;

/// خواستهٔ بیننده؛ صفر یعنی دست‌نخورده.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Look {
    /// روشن کردن جاهای تاریک بدون سوختن جاهای روشن، ۰ تا ۱
    pub dark: f32,
    /// زنده کردن رنگ‌های کم‌جان، ۰ تا ۱
    pub vivid: f32,
    /// کم کردن نویز، ۰ تا ۱
    pub noise: f32,
    /// واضح کردن لبه‌ها، ۰ تا ۱
    pub sharp: f32,
    /// منفی ۱ تا ۱
    pub bright: f32,
    pub contrast: f32,
    pub warm: f32,
    pub saturation: f32,
}

impl Look {
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// اصلاح صحنه روی خواستهٔ بیننده؛ خواستهٔ بیننده همیشه سر جایش می‌ماند.
    pub fn with(self, scene: Self) -> Self {
        let add = |a: f32, b: f32, lowest: f32| (a + b).clamp(lowest, 1.0);
        Self {
            dark: add(self.dark, scene.dark, 0.0),
            vivid: add(self.vivid, scene.vivid, 0.0),
            bright: add(self.bright, scene.bright, -1.0),
            contrast: add(self.contrast, scene.contrast, -1.0),
            warm: add(self.warm, scene.warm, -1.0),
            ..self
        }
    }

    /// نام و مقدار ورودی‌های [`FRAGMENT`].
    pub fn uniforms(&self) -> [(&'static str, f32); 8] {
        [
            ("dark", self.dark),
            ("vivid", self.vivid),
            ("noise", self.noise),
            ("sharp", self.sharp),
            ("bright", self.bright),
            ("contrast", self.contrast * 0.6),
            ("warm", self.warm),
            ("sat", self.saturation),
        ]
    }
}

pub const VERTEX: &str = "#version 100
attribute vec2 corner;
varying vec2 at;
void main() {
    at = corner * 0.5 + 0.5;
    gl_Position = vec4(corner, 0.0, 1.0);
}";

/// `split` مرز مقایسه است: سمت چپ آن تصویر اصلی می‌ماند.
/// `texel` اندازهٔ یک نقطهٔ فیلم روی تصویر نمایش است.
pub const FRAGMENT: &str = "#version 100
precision highp float;
varying vec2 at;
uniform sampler2D film;
uniform vec2 texel;
uniform float split, zoom;
uniform vec2 focus;
// چپ، بالا، راست و پایین خود فیلم؛ نوارهای سیاه و زیرنویس روی آن‌ها دست نمی‌خورد.
uniform vec4 frame;
uniform float dark, vivid, noise, sharp, bright, contrast, warm, sat;
const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);

void main() {
    vec2 p = focus + (at - focus) / zoom;
    vec3 c = texture2D(film, p).rgb;
    bool inside = all(greaterThanEqual(p, frame.xy)) && all(lessThanEqual(p, frame.zw));
    if (at.x >= split && inside) {
        if (noise > 0.01) {
            vec3 sum = c;
            float weight = 1.0;
            float tolerance = 1.0 / (0.0012 + noise * 0.012);
            for (int i = -2; i <= 2; i++) {
                for (int j = -2; j <= 2; j++) {
                    if (i == 0 && j == 0) continue;
                    vec3 near = texture2D(film, p + vec2(float(i), float(j)) * texel * 1.3).rgb;
                    vec3 d = near - c;
                    float w = exp(-dot(d, d) * tolerance - float(i * i + j * j) * 0.12);
                    sum += near * w;
                    weight += w;
                }
            }
            c = mix(c, sum / weight, min(1.0, noise * 1.6));
        }
        if (sharp > 0.01) {
            vec3 around = texture2D(film, p + vec2(texel.x, 0.0)).rgb
                + texture2D(film, p - vec2(texel.x, 0.0)).rgb
                + texture2D(film, p + vec2(0.0, texel.y)).rgb
                + texture2D(film, p - vec2(0.0, texel.y)).rgb;
            c = max(c + clamp((c - around * 0.25) * sharp * 2.2, -0.12, 0.12), 0.0);
        }
        float y = dot(c, LUMA);
        float lift = mix(1.0, min(pow(y + 0.02, -0.40), 3.2), dark * (1.0 - smoothstep(0.15, 0.75, y)));
        c *= lift;
        y = dot(c, LUMA);
        c = mix(vec3(y), c, 1.0 / (1.0 + (lift - 1.0) * 0.28));
        c *= exp2(bright);
        c = (c - 0.42) * (1.0 + contrast) + 0.42;
        c *= vec3(1.0 + warm * 0.16, 1.0, 1.0 - warm * 0.2);
        y = dot(c, LUMA);
        float s = max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
        c = mix(vec3(y), c, 1.0 + sat + vivid * pow(max(1.0 - s, 0.0), 3.0) * 0.9);
    }
    // کمتر از یک پله نویز، تا اصلاح نور آسمان و سایه را پله‌پله نکند.
    float grain = fract(52.9829189 * fract(dot(floor(gl_FragCoord.xy), vec2(0.06711056, 0.00583715))));
    c += (grain - 0.5) / 255.0;
    gl_FragColor = vec4(clamp(c, 0.0, 1.0), 1.0);
}";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_reaches_the_shader() {
        let look = Look {
            dark: 1.0,
            ..Look::default()
        };
        assert!(Look::default().is_plain() && !look.is_plain());
        let declared = FRAGMENT
            .lines()
            .find(|l| l.starts_with("uniform float dark"))
            .unwrap();
        for (name, _) in look.uniforms() {
            assert!(declared.contains(name), "{name}");
        }
    }
}
