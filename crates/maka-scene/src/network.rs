//! ترنسفورمر SigLIP 2: یک نیمه برای تصویر و یک نیمه برای متن، هر دو با یک ساختار.

use std::io;

use crate::matrix::{Matrix, Rounded, is_fast};
use crate::weights::{Weights, broken};

pub const SIZE: usize = 768;
const HEADS: usize = 12;
const LAYERS: usize = 12;

struct Norm {
    scale: Vec<f32>,
    bias: Vec<f32>,
}

impl Norm {
    fn read(weights: &Weights, name: &str) -> io::Result<Self> {
        let norm = Self {
            scale: weights.floats(&format!("{name}/Mul"))?,
            bias: weights.floats(&format!("{name}/Add_1"))?,
        };
        let whole = norm.scale.len() == SIZE && norm.bias.len() == SIZE;
        whole.then_some(norm).ok_or_else(|| broken(name))
    }

    #[inline(always)]
    fn apply(&self, x: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity(x.len());
        for row in x.as_chunks::<SIZE>().0 {
            let mean = row.iter().sum::<f32>() / SIZE as f32;
            let spread = row.iter().map(|v| (v - mean).powi(2)).sum::<f32>();
            let spread = (spread / SIZE as f32 + 1e-6).sqrt();
            let marks = self.scale.iter().zip(&self.bias);
            out.extend(
                row.iter()
                    .zip(marks)
                    .map(|(v, (s, b))| (v - mean) / spread * s + b),
            );
        }
        out
    }
}

struct Feed {
    first: Matrix,
    second: Matrix,
}

impl Feed {
    fn read(weights: &Weights, name: &str) -> io::Result<Self> {
        let part = |n: u8| {
            let name = format!("{name}/mlp/fc{n}");
            weights.matrix(&format!("{name}/MatMul"), &format!("{name}/Add"))
        };
        let feed = Self {
            first: part(1)?,
            second: part(2)?,
        };
        let whole = feed.first.inputs() == SIZE
            && feed.first.outputs() == feed.second.inputs()
            && feed.second.outputs() == SIZE;
        whole.then_some(feed).ok_or_else(|| broken(name))
    }

    #[inline(always)]
    fn apply(&self, x: &[f32]) -> Vec<f32> {
        let mut inner = self.first.apply(x);
        for v in &mut inner {
            // همان GELU با tanh که مدل با آن آموزش دیده است
            *v *= 0.5 * (1.0 + tanh(0.797_884_6 * (*v + 0.044_715 * v.powi(3))));
        }
        self.second.apply(&inner)
    }
}

/// تقریبی که پردازنده چند تا چند تا حساب می‌کند؛ خطایش از یک ده‌هزارم کمتر است.
#[inline(always)]
fn tanh(x: f32) -> f32 {
    let x = x.clamp(-4.97, 4.97);
    let s = x * x;
    let top = x * (135_135.0 + s * (17_325.0 + s * (378.0 + s)));
    top / (135_135.0 + s * (62_370.0 + s * (3_150.0 + s * 28.0)))
}

#[inline(always)]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    const LANES: usize = 16;
    let (a, b) = (a.as_chunks::<LANES>().0, b.as_chunks::<LANES>().0);
    let mut sums = [0.0f32; LANES];
    for (a, b) in a.iter().zip(b) {
        for i in 0..LANES {
            sums[i] += a[i] * b[i];
        }
    }
    sums.iter().sum()
}

#[inline(always)]
fn softmax(row: &mut [f32]) {
    let top = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for v in row.iter_mut() {
        *v = (*v - top).exp();
        sum += *v;
    }
    for v in row {
        *v /= sum;
    }
}

/// هر سطر `queries` از سطرهای `values` به اندازهٔ نزدیکی‌اش به `keys` برمی‌دارد.
#[inline(always)]
fn attend(queries: &[f32], keys: &[f32], values: &[f32]) -> Vec<f32> {
    const HEAD: usize = SIZE / HEADS;
    let mut mixed = vec![0.0; queries.len()];
    let mut weights = vec![0.0; keys.len() / SIZE];
    let rows = mixed.as_chunks_mut::<SIZE>().0;
    for (query, mixed) in queries.as_chunks::<SIZE>().0.iter().zip(rows) {
        for h in 0..HEADS {
            let part = h * HEAD..(h + 1) * HEAD;
            for (weight, key) in weights.iter_mut().zip(keys.as_chunks::<SIZE>().0) {
                *weight = dot(&query[part.clone()], &key[part.clone()]) / (HEAD as f32).sqrt();
            }
            softmax(&mut weights);
            for (weight, value) in weights.iter().zip(values.as_chunks::<SIZE>().0) {
                for (m, v) in mixed[part.clone()].iter_mut().zip(&value[part.clone()]) {
                    *m += weight * v;
                }
            }
        }
    }
    mixed
}

#[inline(always)]
fn add(x: &mut [f32], more: &[f32]) {
    for (x, more) in x.iter_mut().zip(more) {
        *x += more;
    }
}

struct Layer {
    before: Norm,
    query: Matrix,
    key: Matrix,
    value: Matrix,
    out: Matrix,
    between: Norm,
    feed: Feed,
}

impl Layer {
    fn read(weights: &Weights, number: usize) -> io::Result<Self> {
        let name = format!("layers.{number}");
        let square = |part: &str| {
            let part = format!("{name}/self_attn/{part}_proj");
            let matrix = weights.matrix(&format!("{part}/MatMul"), &format!("{part}/Add"))?;
            let whole = matrix.inputs() == SIZE && matrix.outputs() == SIZE;
            whole.then_some(matrix).ok_or_else(|| broken(&part))
        };
        Ok(Self {
            before: Norm::read(weights, &format!("{name}/layer_norm1"))?,
            query: square("q")?,
            key: square("k")?,
            value: square("v")?,
            out: square("out")?,
            between: Norm::read(weights, &format!("{name}/layer_norm2"))?,
            feed: Feed::read(weights, &name)?,
        })
    }

    #[inline(always)]
    fn apply(&self, x: &mut [f32]) {
        let calm = self.before.apply(x);
        let calm = Rounded::rows(&calm, SIZE);
        let mixed = attend(
            &self.query.multiply(&calm),
            &self.key.multiply(&calm),
            &self.value.multiply(&calm),
        );
        add(x, &self.out.apply(&mixed));
        let more = self.feed.apply(&self.between.apply(x));
        add(x, &more);
    }
}

fn layers(weights: &Weights) -> io::Result<Vec<Layer>> {
    (0..LAYERS).map(|n| Layer::read(weights, n)).collect()
}

fn sized(values: Vec<f32>, size: usize, name: &str) -> io::Result<Vec<f32>> {
    (values.len() == size)
        .then_some(values)
        .ok_or_else(|| broken(name))
}

/// بردار یک‌واحدی؛ نزدیکی دو بردار ضرب داخلی آن‌هاست.
fn unit(mut x: Vec<f32>) -> Vec<f32> {
    let long = x.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    for v in &mut x {
        *v /= long;
    }
    x
}

/// نیمهٔ متن
pub struct Reader {
    places: Vec<f32>,
    layers: Vec<Layer>,
    last: Norm,
    head: Matrix,
}

impl Reader {
    /// طول هر جمله با واژهٔ خالی به همین اندازه می‌رسد.
    pub const LENGTH: usize = 64;

    pub fn read(weights: &Weights) -> io::Result<Self> {
        let places = weights.floats("embeddings/position_embedding/Gather")?;
        Ok(Self {
            places: sized(places, Self::LENGTH * SIZE, "places")?,
            layers: layers(weights)?,
            last: Norm::read(weights, "final_layer_norm")?,
            head: weights.plain_matrix("head/Gemm")?,
        })
    }

    /// `x` بردار واژه‌هاست، پشت سر هم.
    pub fn understand(&self, x: Vec<f32>) -> Vec<f32> {
        #[cfg(target_arch = "x86_64")]
        if is_fast() {
            // SAFETY: همین حالا دیدیم که پردازنده این دستورها را دارد.
            return unsafe { self.understand_fast(x) };
        }
        self.understand_any(x)
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    fn understand_fast(&self, x: Vec<f32>) -> Vec<f32> {
        self.understand_any(x)
    }

    #[inline(always)]
    fn understand_any(&self, mut x: Vec<f32>) -> Vec<f32> {
        add(&mut x, &self.places);
        for layer in &self.layers {
            layer.apply(&mut x);
        }
        let last = &x[(Self::LENGTH - 1) * SIZE..];
        unit(self.head.apply(&self.last.apply(last)))
    }
}

/// نیمهٔ تصویر
pub struct Viewer {
    /// رنگ‌های هر خانهٔ تصویر به یک بردار می‌رسد.
    patches: Matrix,
    places: Vec<f32>,
    layers: Vec<Layer>,
    last: Norm,
    /// پرسش ثابتی که کل تصویر را در یک بردار جمع می‌کند
    question: Vec<f32>,
    keys_and_values: Matrix,
    out: Matrix,
    norm: Norm,
    feed: Feed,
}

impl Viewer {
    /// طول و عرض تصویر به پیکسل
    pub const SIDE: usize = 256;
    const PATCH: usize = 32;
    const ACROSS: usize = Self::SIDE / Self::PATCH;

    pub fn read(weights: &Weights) -> io::Result<Self> {
        let probe = weights.floats("head/Tile")?;
        let query = weights.matrix("head/attention/MatMul", "head/attention/Add_4")?;
        let places = weights.floats("embeddings/Add")?;
        Ok(Self {
            patches: weights.plain_matrix("embeddings/patch_embedding/Conv")?,
            places: sized(places, Self::ACROSS * Self::ACROSS * SIZE, "places")?,
            layers: layers(weights)?,
            last: Norm::read(weights, "post_layernorm")?,
            question: query.apply(&sized(probe, SIZE, "probe")?),
            keys_and_values: weights.matrix("head/attention/MatMul_1", "head/attention/Add_5")?,
            out: weights.plain_matrix("head/attention/Gemm")?,
            norm: Norm::read(weights, "head/layernorm")?,
            feed: Feed::read(weights, "head")?,
        })
    }

    /// `rgba` چهار بایت برای هر پیکسل تصویری [`Self::SIDE`] در [`Self::SIDE`] است.
    pub fn look(&self, rgba: &[u8]) -> Vec<f32> {
        #[cfg(target_arch = "x86_64")]
        if is_fast() {
            // SAFETY: همین حالا دیدیم که پردازنده این دستورها را دارد.
            return unsafe { self.look_fast(rgba) };
        }
        self.look_any(rgba)
    }

    /// همان محاسبه که مترجم آن را با دستورهای تازهٔ پردازنده می‌سازد.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    fn look_fast(&self, rgba: &[u8]) -> Vec<f32> {
        self.look_any(rgba)
    }

    #[inline(always)]
    fn look_any(&self, rgba: &[u8]) -> Vec<f32> {
        const PIXELS: usize = Viewer::PATCH * Viewer::PATCH;
        let mut cells = Vec::with_capacity(rgba.len() / 4 * 3);
        for cell in 0..Self::ACROSS * Self::ACROSS {
            let (top, left) = (cell / Self::ACROSS, cell % Self::ACROSS);
            for color in 0..3 {
                cells.extend((0..PIXELS).map(|p| {
                    let y = top * Self::PATCH + p / Self::PATCH;
                    let x = left * Self::PATCH + p % Self::PATCH;
                    f32::from(rgba[(y * Self::SIDE + x) * 4 + color]) / 127.5 - 1.0
                }));
            }
        }
        let mut x = self.patches.apply(&cells);
        add(&mut x, &self.places);
        for layer in &self.layers {
            layer.apply(&mut x);
        }
        let x = self.keys_and_values.apply(&self.last.apply(&x));
        let half = |second: usize| -> Vec<f32> {
            let rows = x.as_chunks::<{ 2 * SIZE }>().0.iter();
            rows.flat_map(|r| &r[second * SIZE..][..SIZE])
                .copied()
                .collect()
        };
        let mut whole = self.out.apply(&attend(&self.question, &half(0), &half(1)));
        let more = self.feed.apply(&self.norm.apply(&whole));
        add(&mut whole, &more);
        unit(whole)
    }
}
