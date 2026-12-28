//! چند لایهٔ سادهٔ شبکهٔ کانولوشنی. هر تصویر سطر به سطر است و همهٔ کانال‌های یک نقطه کنار هم.

/// نقشه‌ای با `depth` عدد برای هر نقطه
#[derive(Debug, Clone, PartialEq)]
pub struct Map {
    pub width: usize,
    pub height: usize,
    pub depth: usize,
    pub values: Vec<f32>,
}

/// هر خروجی، جمع وزن‌دار همهٔ ورودی‌هاست.
pub struct Dense {
    inputs: usize,
    /// وزن‌های هر ورودی برای همهٔ خروجی‌ها کنار هم
    weights: Vec<f32>,
    bias: Vec<f32>,
}

/// هر کانال با پنجرهٔ ۳×۳ خودش
pub struct Window {
    step: usize,
    /// نه وزن از هر کانال؛ اول وزن خانهٔ اول برای همهٔ کانال‌ها
    weights: Vec<f32>,
    bias: Vec<f32>,
}

/// تابع را با دستورهای هشت‌تایی پردازنده هم می‌سازد و هر جا بشود همان را اجرا می‌کند.
macro_rules! quick {
    ($name:ident, $slow:ident($($arg:ident: $kind:ty),*)) => {
        fn $name($($arg: $kind),*) {
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2,fma")]
                fn wide($($arg: $kind),*) {
                    $slow::<true>($($arg),*);
                }
                if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
                    // SAFETY: همین حالا دیدیم که پردازنده این دستورها را دارد.
                    return unsafe { wide($($arg),*) };
                }
            }
            $slow::<false>($($arg),*);
        }
    };
}

/// بدون دستور خودش، ضرب و جمع یک‌جا خیلی کند است.
#[inline(always)]
fn join<const WIDE: bool>(sum: f32, a: f32, b: f32) -> f32 {
    if WIDE { a.mul_add(b, sum) } else { sum + a * b }
}

quick!(mix, mix_plain(x: &[f32], weights: &[f32], out: &mut [f32]));

/// `out` با ورودی‌های `x` جمع می‌شود، چهار ورودی با هم.
#[inline(always)]
fn mix_plain<const WIDE: bool>(x: &[f32], weights: &[f32], out: &mut [f32]) {
    let size = out.len();
    let (fours, rest) = x.as_chunks::<4>();
    let (many, few) = weights.split_at(fours.len() * 4 * size);
    for (x, w) in fours.iter().zip(many.chunks_exact(4 * size)) {
        let (a, w) = w.split_at(size);
        let (b, w) = w.split_at(size);
        let (c, d) = w.split_at(size);
        for ((((out, a), b), c), d) in out.iter_mut().zip(a).zip(b).zip(c).zip(d) {
            let sum = join::<WIDE>(join::<WIDE>(*out, x[0], *a), x[1], *b);
            *out = join::<WIDE>(join::<WIDE>(sum, x[2], *c), x[3], *d);
        }
    }
    for (x, w) in rest.iter().zip(few.chunks_exact(size)) {
        for (out, w) in out.iter_mut().zip(w) {
            *out = join::<WIDE>(*out, *x, *w);
        }
    }
}

quick!(
    gather,
    gather_plain(x: &[f32], weights: &[f32], out: &mut [f32])
);

/// هر کانال جدا ضرب می‌شود.
#[inline(always)]
fn gather_plain<const WIDE: bool>(x: &[f32], weights: &[f32], out: &mut [f32]) {
    for ((out, x), w) in out.iter_mut().zip(x).zip(weights) {
        *out = join::<WIDE>(*out, *x, *w);
    }
}

impl Dense {
    /// `weights` همهٔ وزن‌های خروجی اول، بعد دوم، و همین‌طور تا آخر است.
    pub fn new(weights: &[f32], bias: Vec<f32>) -> Option<Self> {
        let inputs = weights.len().checked_div(bias.len())?;
        if inputs == 0 || inputs * bias.len() != weights.len() {
            return None;
        }
        let mut turned = Vec::with_capacity(weights.len());
        for input in 0..inputs {
            turned.extend(weights.iter().skip(input).step_by(inputs));
        }
        Some(Self {
            inputs,
            weights: turned,
            bias,
        })
    }

    pub fn inputs(&self) -> usize {
        self.inputs
    }

    pub fn apply(&self, x: &[f32]) -> Vec<f32> {
        let mut out = self.bias.clone();
        mix(x, &self.weights, &mut out);
        out
    }

    /// روی هر نقطه جدا
    pub fn each(&self, map: &Map) -> Map {
        let values = map.values.chunks_exact(self.inputs);
        self.shaped(map.width, map.height, values.flat_map(|x| self.apply(x)))
    }

    /// روی پنجرهٔ ۳×۳ دور هر نقطه، با قدم `step`. وزن‌ها کانال به کانال مرتب‌اند.
    pub fn around(&self, map: &Map, step: usize) -> Map {
        let (width, height) = (map.width.div_ceil(step), map.height.div_ceil(step));
        let mut seen = vec![0.0; self.inputs];
        let mut values = Vec::with_capacity(width * height * self.bias.len());
        for y in 0..height {
            for x in 0..width {
                for place in 0..9 {
                    let near = map.near(x * step, y * step, place);
                    for channel in 0..map.depth {
                        seen[channel * 9 + place] = near.map_or(0.0, |n| n[channel]);
                    }
                }
                values.extend(self.apply(&seen));
            }
        }
        self.shaped(width, height, values)
    }

    fn shaped(&self, width: usize, height: usize, values: impl IntoIterator<Item = f32>) -> Map {
        Map {
            width,
            height,
            depth: self.bias.len(),
            values: values.into_iter().collect(),
        }
    }
}

impl Window {
    /// `weights` نه وزن کانال اول، بعد کانال دوم، و همین‌طور تا آخر است.
    pub fn new(weights: &[f32], bias: Vec<f32>, step: usize) -> Option<Self> {
        if weights.len() != bias.len() * 9 {
            return None;
        }
        let places = (0..9).flat_map(|place| weights.iter().skip(place).step_by(9).copied());
        Some(Self {
            step,
            weights: places.collect(),
            bias,
        })
    }

    pub fn apply(&self, map: &Map) -> Map {
        let depth = self.bias.len();
        let (width, height) = (
            map.width.div_ceil(self.step),
            map.height.div_ceil(self.step),
        );
        let mut values = Vec::with_capacity(width * height * depth);
        for y in 0..height {
            for x in 0..width {
                let from = values.len();
                values.extend_from_slice(&self.bias);
                for (place, weights) in self.weights.chunks_exact(depth).enumerate() {
                    if let Some(near) = map.near(x * self.step, y * self.step, place) {
                        gather(near, weights, &mut values[from..]);
                    }
                }
            }
        }
        Map {
            width,
            height,
            depth,
            values,
        }
    }
}

impl Map {
    pub fn at(&self, x: usize, y: usize) -> &[f32] {
        &self.values[(y * self.width + x) * self.depth..][..self.depth]
    }

    /// یکی از نه خانهٔ دور یک نقطه؛ بیرون تصویر صفر حساب می‌شود.
    fn near(&self, x: usize, y: usize, place: usize) -> Option<&[f32]> {
        let x = (x + place % 3).checked_sub(1)?;
        let y = (y + place / 3).checked_sub(1)?;
        (x < self.width && y < self.height).then(|| self.at(x, y))
    }

    /// منفی‌ها صفر می‌شوند.
    pub fn positive(mut self) -> Self {
        for v in &mut self.values {
            *v = v.max(0.0);
        }
        self
    }

    /// منفی‌ها در ضریب کانال خودشان ضرب می‌شوند.
    pub fn leaky(mut self, slopes: &[f32]) -> Self {
        for point in self.values.chunks_exact_mut(self.depth) {
            for (v, slope) in point.iter_mut().zip(slopes) {
                if *v < 0.0 {
                    *v *= slope;
                }
            }
        }
        self
    }

    /// بزرگ‌ترین عدد هر چهار نقطه
    pub fn halved(&self) -> Self {
        let (width, height) = (self.width / 2, self.height / 2);
        let mut values = Vec::with_capacity(width * height * self.depth);
        for y in 0..height {
            for x in 0..width {
                let corner = |dx: usize, dy: usize| self.at(x * 2 + dx, y * 2 + dy);
                let (a, b, c, d) = (corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1));
                values.extend((0..self.depth).map(|i| a[i].max(b[i]).max(c[i]).max(d[i])));
            }
        }
        Self {
            width,
            height,
            depth: self.depth,
            values,
        }
    }

    /// جمع با نقشه‌ای که نصف این است، هر نقطه‌اش برای چهار نقطهٔ این
    pub fn with_doubled(mut self, half: &Self) -> Self {
        for (i, point) in self.values.chunks_exact_mut(self.depth).enumerate() {
            let (x, y) = (i % self.width / 2, i / self.width / 2);
            for (v, more) in point.iter_mut().zip(half.at(x, y)) {
                *v += more;
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_match_a_hand_calculation() {
        let map = Map {
            width: 2,
            height: 2,
            depth: 1,
            values: vec![1.0, 2.0, 3.0, 4.0],
        };
        let ones = Window::new(&[1.0; 9], vec![0.5], 1).unwrap();
        assert_eq!(ones.apply(&map).values, [10.5; 4]);
        let whole = Dense::new(&[1.0; 9], vec![0.0]).unwrap();
        assert_eq!(whole.around(&map, 2).values, [10.0]);
        assert_eq!(map.halved().values, [4.0]);
        assert_eq!(
            map.clone().with_doubled(&map.halved()).values,
            [5.0, 6.0, 7.0, 8.0]
        );
        let five = Dense::new(
            &[1.0, 2.0, 3.0, 4.0, 5.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            vec![1.0, 0.0],
        );
        assert_eq!(five.unwrap().apply(&[1.0, 1.0, 1.0, 1.0, 2.0]), [21.0, 2.0]);
        assert!(Dense::new(&[1.0; 5], vec![0.0; 2]).is_none());
        assert!(Window::new(&[1.0; 5], vec![0.0], 1).is_none());
    }
}
