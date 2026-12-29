//! لایه‌های توجه، که هم سازندهٔ گفتار از آن‌ها ساخته شده است و هم سازندهٔ صدا.

use std::io;

use maka_matrix::Matrix;

use crate::weights::{Weights, broken};

/// اندازهٔ هر سرِ توجه؛ در هر دو بخش مدل یکی است.
const HEAD: usize = 64;

#[inline(always)]
pub fn add(x: &mut [f32], more: &[f32]) {
    for (x, more) in x.iter_mut().zip(more) {
        *x += more;
    }
}

#[inline(always)]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    const LANES: usize = 16;
    let mut sums = [0.0f32; LANES];
    let pairs = a
        .as_chunks::<LANES>()
        .0
        .iter()
        .zip(b.as_chunks::<LANES>().0);
    for (a, b) in pairs {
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

pub struct Norm {
    scale: Vec<f32>,
    shift: Vec<f32>,
    tiny: f32,
}

impl Norm {
    pub fn read(weights: &Weights, name: &str, size: usize, tiny: f32) -> io::Result<Self> {
        Ok(Self {
            scale: weights.floats(&format!("{name}.weight"), size)?,
            shift: weights.floats(&format!("{name}.bias"), size)?,
            tiny,
        })
    }

    #[inline(always)]
    pub fn apply(&self, x: &[f32]) -> Vec<f32> {
        let mut out = x.to_vec();
        for row in out.chunks_exact_mut(self.scale.len()) {
            level(row, self.tiny);
            for ((v, scale), shift) in row.iter_mut().zip(&self.scale).zip(&self.shift) {
                *v = *v * scale + shift;
            }
        }
        out
    }
}

/// میانگین را صفر و پراکندگی را یک می‌کند.
#[inline(always)]
pub fn level(row: &mut [f32], tiny: f32) {
    let count = row.len() as f32;
    let mean = row.iter().sum::<f32>() / count;
    let spread = row.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / count;
    let scale = 1.0 / (spread + tiny).sqrt();
    for v in row {
        *v = (*v - mean) * scale;
    }
}

struct Layer {
    before_mix: Norm,
    before_feed: Norm,
    mix: Matrix,
    out: Matrix,
    first: Matrix,
    second: Matrix,
    /// ضریب‌های دو قدم، اگر مدل دارد
    scales: Option<[Vec<f32>; 2]>,
}

/// آن‌چه یک لایه از قبل به یاد دارد
#[derive(Clone, Default)]
pub struct Memory {
    keys: Vec<f32>,
    values: Vec<f32>,
}

pub struct Layers {
    size: usize,
    /// چند خانهٔ آخر دیده می‌شود
    context: usize,
    layers: Vec<Layer>,
}

/// جای هر خانه را با چرخاندن جفت‌ها در آن می‌نویسد.
#[inline(always)]
fn turn(row: &mut [f32], place: usize) {
    const HALF: usize = HEAD / 2;
    let turns: [(f32, f32); HALF] = std::array::from_fn(|i| {
        let speed = (-(10_000f32.ln()) * 2.0 / HEAD as f32 * i as f32).exp();
        (speed * place as f32).sin_cos()
    });
    for head in row.as_chunks_mut::<HEAD>().0 {
        for (pair, (sin, cos)) in head.as_chunks_mut::<2>().0.iter_mut().zip(turns) {
            let [a, b] = *pair;
            *pair = [a * cos - b * sin, a * sin + b * cos];
        }
    }
}

impl Layer {
    fn read(weights: &Weights, name: &str, size: usize, has_scales: bool) -> io::Result<Self> {
        let norm = |n: &str| Norm::read(weights, &format!("{name}.{n}"), size, 1e-5);
        let matrix = |n: &str, inputs, outputs| {
            let matrix = weights.matrix(&format!("{name}.{n}"), inputs, outputs);
            matrix.map_err(|_| broken(name))
        };
        let scale = |n: u8| weights.floats(&format!("{name}.layer_scale_{n}.scale"), size);
        Ok(Self {
            before_mix: norm("norm1")?,
            before_feed: norm("norm2")?,
            mix: matrix("self_attn.in_proj", size, size * 3)?,
            out: matrix("self_attn.out_proj", size, size)?,
            first: matrix("linear1", size, size * 4)?,
            second: matrix("linear2", size * 4, size)?,
            scales: has_scales
                .then(|| Ok::<_, io::Error>([scale(1)?, scale(2)?]))
                .transpose()?,
        })
    }

    #[inline(always)]
    fn scale(&self, step: usize, x: &mut [f32]) {
        if let Some(scales) = &self.scales {
            for row in x.chunks_exact_mut(scales[step].len()) {
                for (v, scale) in row.iter_mut().zip(&scales[step]) {
                    *v *= scale;
                }
            }
        }
    }

    #[inline(always)]
    fn apply(&self, x: &mut [f32], memory: &mut Memory, size: usize, context: usize) {
        let past = memory.keys.len() / size;
        let mut queries = Vec::with_capacity(x.len());
        for (i, row) in self
            .mix
            .apply(&self.before_mix.apply(x))
            .chunks_exact(3 * size)
            .enumerate()
        {
            let at = queries.len();
            queries.extend_from_slice(&row[..size]);
            turn(&mut queries[at..], past + i);
            let at = memory.keys.len();
            memory.keys.extend_from_slice(&row[size..2 * size]);
            turn(&mut memory.keys[at..], past + i);
            memory.values.extend_from_slice(&row[2 * size..]);
        }
        let mut mixed = vec![0.0; x.len()];
        let mut shares = Vec::new();
        let rows = queries.chunks_exact(size).zip(mixed.chunks_exact_mut(size));
        for (i, (query, mixed)) in rows.enumerate() {
            let last = past + i + 1;
            let seen = last.saturating_sub(context) * size..last * size;
            for head in (0..size).step_by(HEAD) {
                let part = head..head + HEAD;
                shares.clear();
                let keys = memory.keys[seen.clone()].chunks_exact(size);
                let scale = 1.0 / (HEAD as f32).sqrt();
                shares.extend(keys.map(|k| dot(&query[part.clone()], &k[part.clone()]) * scale));
                softmax(&mut shares);
                let values = memory.values[seen.clone()].chunks_exact(size);
                for (share, value) in shares.iter().zip(values) {
                    for (m, v) in mixed[part.clone()].iter_mut().zip(&value[part.clone()]) {
                        *m += share * v;
                    }
                }
            }
        }
        let mut more = self.out.apply(&mixed);
        self.scale(0, &mut more);
        add(x, &more);
        let mut inner = self.first.apply(&self.before_feed.apply(x));
        for v in &mut inner {
            *v *= 0.5 * (1.0 + (0.797_884_6 * (*v + 0.044_715 * v.powi(3))).tanh());
        }
        let mut more = self.second.apply(&inner);
        self.scale(1, &mut more);
        add(x, &more);
    }
}

impl Layers {
    pub fn read(
        weights: &Weights,
        name: &str,
        (size, count): (usize, usize),
        context: Option<usize>,
    ) -> io::Result<Self> {
        let layer = |n| Layer::read(weights, &format!("{name}.{n}"), size, context.is_some());
        Ok(Self {
            size,
            context: context.unwrap_or(usize::MAX),
            layers: (0..count).map(layer).collect::<Result<_, _>>()?,
        })
    }

    pub fn start(&self) -> Vec<Memory> {
        vec![Memory::default(); self.layers.len()]
    }

    /// سطرهای `x` را دنبالهٔ آن‌چه در `memory` است می‌خواند.
    #[inline(always)]
    pub fn apply(&self, x: &mut [f32], memory: &mut [Memory]) {
        for (layer, memory) in self.layers.iter().zip(memory) {
            layer.apply(x, memory, self.size, self.context);
        }
    }
}
