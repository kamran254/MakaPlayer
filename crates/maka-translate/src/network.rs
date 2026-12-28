//! شبکهٔ ترجمه: رمزگذار ترنسفورمر و رمزگشای SSRU، از روی فایل‌های باینری Marian.
//!
//! ساختار همهٔ مدل‌ها یکی است و فقط اندازه و تعداد لایه‌ها فرق دارد.

use std::collections::HashMap;
use std::io;

const HEADS: usize = 8;
const MAGIC_INT8: u64 = 0x4101;
const MAGIC_FLOAT: u64 = 0x0404;

/// ماتریس وزن؛ هر سطر وزن‌های یک خروجی است.
struct Weights {
    inputs: usize,
    values: Vec<f32>,
}

struct Linear {
    weights: Weights,
    bias: Vec<f32>,
}

struct Norm {
    scale: Vec<f32>,
    bias: Vec<f32>,
}

struct Attention {
    query: Linear,
    key: Linear,
    value: Linear,
    out: Linear,
    norm: Norm,
}

struct Feed {
    first: Linear,
    second: Linear,
    norm: Norm,
}

struct Encoder {
    attention: Attention,
    feed: Feed,
}

struct Decoder {
    forget: Linear,
    input: Linear,
    norm: Norm,
    context: Attention,
    feed: Feed,
}

pub struct Network {
    size: usize,
    words: Weights,
    word_bias: Vec<f32>,
    encoders: Vec<Encoder>,
    decoders: Vec<Decoder>,
}

/// کلید و مقدار هر سر توجه برای جملهٔ مبدأ
struct Memory {
    keys: Vec<f32>,
    values: Vec<f32>,
}

/// جملهٔ خوانده‌شده، آمادهٔ ترجمه
pub struct Source {
    memories: Vec<Memory>,
}

/// حالت یک ترجمهٔ نیمه‌تمام
#[derive(Clone)]
pub struct State {
    cells: Vec<Vec<f32>>,
    length: usize,
}

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("broken model: {what}"))
}

struct Tensor<'a> {
    rows: usize,
    columns: usize,
    kind: u64,
    data: &'a [u8],
}

fn tensors(data: &[u8]) -> Option<HashMap<&str, Tensor<'_>>> {
    let mut rest = data;
    let mut take = |n: usize| {
        let (head, tail) = rest.split_at_checked(n)?;
        rest = tail;
        Some(head)
    };
    let long = |b: &[u8]| b.try_into().ok().map(u64::from_le_bytes);
    let size = |b: &[u8]| usize::try_from(long(b)?).ok();
    if long(take(8)?)? != 1 {
        return None;
    }
    let count = size(take(8)?)?;
    let mut headers = Vec::new();
    for _ in 0..count {
        let name = size(take(8)?)?;
        let kind = long(take(8)?)?;
        headers.push((name, kind, size(take(8)?)?, size(take(8)?)?));
    }
    let mut names = Vec::new();
    for (length, ..) in &headers {
        let name = std::str::from_utf8(take(*length)?).ok()?;
        names.push(name.trim_end_matches('\0'));
    }
    let mut shapes = Vec::new();
    for (_, _, dimensions, _) in &headers {
        let shape = take(dimensions.checked_mul(4)?)?.as_chunks::<4>().0;
        let shape: Vec<usize> = shape
            .iter()
            .map(|b| usize::try_from(i32::from_le_bytes(*b)).ok())
            .collect::<Option<_>>()?;
        shapes.push(shape);
    }
    let padding = size(take(8)?)?;
    take(padding)?;
    let mut all = HashMap::new();
    for (((_, kind, _, length), name), shape) in headers.into_iter().zip(names).zip(shapes) {
        let columns = shape.last().copied().unwrap_or(1);
        let rows = shape.iter().rev().skip(1).product();
        let data = take(length)?;
        all.insert(
            name,
            Tensor {
                rows,
                columns,
                kind,
                data,
            },
        );
    }
    Some(all)
}

struct Parts<'a>(HashMap<&'a str, Tensor<'a>>);

impl Parts<'_> {
    fn floats(&self, name: &str) -> io::Result<Vec<f32>> {
        let tensor = self.0.get(name).ok_or_else(|| broken(name))?;
        let count = tensor.rows.checked_mul(tensor.columns);
        let count = count.ok_or_else(|| broken(name))?;
        match tensor.kind {
            MAGIC_FLOAT => {
                let values = tensor.data.as_chunks::<4>().0;
                let values = values.get(..count).ok_or_else(|| broken(name))?;
                Ok(values.iter().map(|b| f32::from_le_bytes(*b)).collect())
            }
            MAGIC_INT8 => {
                // عددها هشت‌بیتی‌اند و ضریبشان بعد از آن‌ها آمده است.
                let (values, rest) = tensor
                    .data
                    .split_at_checked(count)
                    .ok_or_else(|| broken(name))?;
                let scale = rest.first_chunk().ok_or_else(|| broken(name))?;
                let scale = f32::from_le_bytes(*scale);
                let values = values.iter().map(|b| f32::from(b.cast_signed()) / scale);
                Ok(values.collect())
            }
            _ => Err(broken(name)),
        }
    }

    fn weights(&self, name: &str) -> io::Result<Weights> {
        let tensor = self.0.get(name).ok_or_else(|| broken(name))?;
        let (inputs, whole) = (tensor.rows, tensor.kind == MAGIC_INT8);
        if inputs == 0 || !whole {
            return Err(broken(name));
        }
        // ماتریس‌های هشت‌بیتی از پیش ترانهاده ذخیره شده‌اند.
        let values = self.floats(name)?;
        Ok(Weights { inputs, values })
    }

    fn linear(&self, weights: &str, bias: &str) -> io::Result<Linear> {
        let linear = Linear {
            weights: self.weights(weights)?,
            bias: self.floats(bias)?,
        };
        if linear.weights.values.len() != linear.weights.inputs * linear.bias.len() {
            return Err(broken(weights));
        }
        Ok(linear)
    }

    fn norm(&self, name: &str) -> io::Result<Norm> {
        Ok(Norm {
            scale: self.floats(&format!("{name}_ln_scale"))?,
            bias: self.floats(&format!("{name}_ln_bias"))?,
        })
    }

    fn attention(&self, name: &str) -> io::Result<Attention> {
        let part = |p: &str| self.linear(&format!("{name}_W{p}"), &format!("{name}_b{p}"));
        Ok(Attention {
            query: part("q")?,
            key: part("k")?,
            value: part("v")?,
            out: part("o")?,
            norm: self.norm(&format!("{name}_Wo"))?,
        })
    }

    fn feed(&self, name: &str) -> io::Result<Feed> {
        let part = |p: &str| self.linear(&format!("{name}_W{p}"), &format!("{name}_b{p}"));
        Ok(Feed {
            first: part("1")?,
            second: part("2")?,
            norm: self.norm(&format!("{name}_ffn"))?,
        })
    }

    fn layers(&self, side: &str, part: &str) -> usize {
        (1..)
            .take_while(|l| self.0.contains_key(&*format!("{side}_l{l}_{part}")))
            .count()
    }
}

fn dot_plain(a: &[f32], b: &[f32]) -> f32 {
    const LANES: usize = 16;
    let (a, a_rest) = a.as_chunks::<LANES>();
    let (b, b_rest) = b.as_chunks::<LANES>();
    let mut sums = [0.0f32; LANES];
    for (a, b) in a.iter().zip(b) {
        for i in 0..LANES {
            sums[i] += a[i] * b[i];
        }
    }
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    sums.iter().sum::<f32>() + rest
}

fn multiply_plain(x: &[f32], weights: &[f32], bias: &[f32], out: &mut [f32]) {
    for ((row, bias), out) in weights.chunks_exact(x.len()).zip(bias).zip(out) {
        *out = dot_plain(x, row) + bias;
    }
}

/// همان ضرب، با دستورهای هشت‌تایی پردازنده.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn multiply_fast(x: &[f32], weights: &[f32], bias: &[f32], out: &mut [f32]) {
    const LANES: usize = 32;
    let (x_whole, x_rest) = x.as_chunks::<LANES>();
    for ((row, bias), out) in weights.chunks_exact(x.len()).zip(bias).zip(out) {
        let (row, row_rest) = row.as_chunks::<LANES>();
        let mut sums = [0.0f32; LANES];
        for (a, b) in x_whole.iter().zip(row) {
            for i in 0..LANES {
                sums[i] = a[i].mul_add(b[i], sums[i]);
            }
        }
        let rest: f32 = x_rest.iter().zip(row_rest).map(|(a, b)| a * b).sum();
        *out = sums.iter().sum::<f32>() + rest + bias;
    }
}

fn multiply(x: &[f32], weights: &Weights, bias: &[f32], out: &mut [f32]) {
    debug_assert_eq!(x.len(), weights.inputs);
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        // SAFETY: همین حالا دیدیم که پردازنده این دستورها را دارد.
        return unsafe { multiply_fast(x, &weights.values, bias, out) };
    }
    multiply_plain(x, &weights.values, bias, out);
}

impl Linear {
    /// هر سطر `x` جدا
    fn apply(&self, x: &[f32]) -> Vec<f32> {
        let rows = x.len() / self.weights.inputs;
        let mut out = vec![0.0; rows * self.bias.len()];
        let rows = x.chunks_exact(self.weights.inputs);
        for (x, out) in rows.zip(out.chunks_exact_mut(self.bias.len())) {
            multiply(x, &self.weights, &self.bias, out);
        }
        out
    }
}

impl Norm {
    /// جمع با ورودی لایه و یکدست کردن
    fn add(&self, before: &[f32], mut x: Vec<f32>) -> Vec<f32> {
        for (x, before) in x.iter_mut().zip(before) {
            *x += before;
        }
        let size = self.scale.len();
        for row in x.chunks_exact_mut(size) {
            let mean = row.iter().sum::<f32>() / size as f32;
            let spread = row.iter().map(|v| (v - mean).powi(2)).sum::<f32>();
            let spread = (spread / size as f32 + 1e-9).sqrt();
            for ((v, scale), bias) in row.iter_mut().zip(&self.scale).zip(&self.bias) {
                *v = (*v - mean) / spread * scale + bias;
            }
        }
        x
    }
}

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

impl Attention {
    fn remember(&self, x: &[f32]) -> Memory {
        Memory {
            keys: self.key.apply(x),
            values: self.value.apply(x),
        }
    }

    fn apply(&self, x: &[f32], memory: &Memory) -> Vec<f32> {
        let size = self.norm.scale.len();
        let head = size / HEADS;
        let queries = self.query.apply(x);
        let mut mixed = vec![0.0; x.len()];
        let places = memory.keys.len() / size;
        let mut weights = vec![0.0; places];
        for (query, mixed) in queries.chunks_exact(size).zip(mixed.chunks_exact_mut(size)) {
            for h in 0..HEADS {
                let part = h * head..(h + 1) * head;
                for (weight, key) in weights.iter_mut().zip(memory.keys.chunks_exact(size)) {
                    *weight =
                        dot_plain(&query[part.clone()], &key[part.clone()]) / (head as f32).sqrt();
                }
                softmax(&mut weights);
                for (weight, value) in weights.iter().zip(memory.values.chunks_exact(size)) {
                    let mixed = mixed[part.clone()].iter_mut();
                    for (m, v) in mixed.zip(&value[part.clone()]) {
                        *m += weight * v;
                    }
                }
            }
        }
        self.norm.add(x, self.out.apply(&mixed))
    }
}

fn rectify(x: &mut [f32]) {
    for v in x {
        *v = v.max(0.0);
    }
}

impl Feed {
    fn apply(&self, x: &[f32]) -> Vec<f32> {
        let mut inner = self.first.apply(x);
        rectify(&mut inner);
        self.norm.add(x, self.second.apply(&inner))
    }
}

impl Network {
    pub fn read(data: &[u8]) -> io::Result<Self> {
        let parts = Parts(tensors(data).ok_or_else(|| broken("header"))?);
        let table = parts.0.get("Wemb").ok_or_else(|| broken("Wemb"))?;
        let size = table.columns;
        let encoders = (1..=parts.layers("encoder", "self_Wq")).map(|l| {
            Ok(Encoder {
                attention: parts.attention(&format!("encoder_l{l}_self"))?,
                feed: parts.feed(&format!("encoder_l{l}_ffn"))?,
            })
        });
        let decoders = (1..=parts.layers("decoder", "rnn_W")).map(|l| {
            let name = format!("decoder_l{l}");
            Ok(Decoder {
                forget: parts.linear(&format!("{name}_rnn_Wf"), &format!("{name}_rnn_bf"))?,
                input: Linear {
                    weights: parts.weights(&format!("{name}_rnn_W"))?,
                    bias: vec![0.0; size],
                },
                norm: parts.norm(&format!("{name}_rnn_ffn"))?,
                context: parts.attention(&format!("{name}_context"))?,
                feed: parts.feed(&format!("{name}_ffn"))?,
            })
        });
        let network = Self {
            size,
            words: Weights {
                inputs: size,
                values: parts.floats("Wemb")?,
            },
            word_bias: parts.floats("decoder_ff_logit_out_b")?,
            encoders: encoders.collect::<io::Result<_>>()?,
            decoders: decoders.collect::<io::Result<_>>()?,
        };
        let whole = network.words.values.len() == size * network.word_bias.len()
            && size.is_multiple_of(HEADS)
            && size > 0
            && !network.encoders.is_empty()
            && !network.decoders.is_empty()
            && network.fits();
        whole.then_some(network).ok_or_else(|| broken("shape"))
    }

    /// اندازهٔ لایه‌ها با هم جور است.
    fn fits(&self) -> bool {
        let size = self.size;
        let square = |l: &Linear| l.weights.inputs == size && l.bias.len() == size;
        let norm = |n: &Norm| n.scale.len() == size && n.bias.len() == size;
        let attention = |a: &Attention| {
            [&a.query, &a.key, &a.value, &a.out].into_iter().all(square) && norm(&a.norm)
        };
        let feed = |f: &Feed| {
            f.first.weights.inputs == size
                && f.first.bias.len() == f.second.weights.inputs
                && f.second.bias.len() == size
                && norm(&f.norm)
        };
        self.encoders
            .iter()
            .all(|e| attention(&e.attention) && feed(&e.feed))
            && self.decoders.iter().all(|d| {
                square(&d.forget)
                    && square(&d.input)
                    && norm(&d.norm)
                    && attention(&d.context)
                    && feed(&d.feed)
            })
    }

    pub fn vocabulary(&self) -> usize {
        self.word_bias.len()
    }

    /// واژه به‌اضافهٔ جای آن در جمله؛ `None` شروع جمله است.
    fn embed(&self, word: Option<u32>, place: usize) -> Vec<f32> {
        let half = self.size / 2;
        let step = 10_000f32.ln() / (half as f32 - 1.0);
        let angle = |i: usize| place as f32 * (-step * i as f32).exp();
        let mut x: Vec<f32> = (0..half)
            .map(|i| angle(i).sin())
            .chain((0..half).map(|i| angle(i).cos()))
            .collect();
        if let Some(word) = word {
            let from = word as usize * self.size;
            let scale = (self.size as f32).sqrt();
            for (x, w) in x.iter_mut().zip(&self.words.values[from..]) {
                *x += w * scale;
            }
        }
        x
    }

    pub fn read_source(&self, words: &[u32]) -> Source {
        let places = words.iter().enumerate();
        let mut x: Vec<f32> = places.flat_map(|(i, w)| self.embed(Some(*w), i)).collect();
        for layer in &self.encoders {
            x = layer.attention.apply(&x, &layer.attention.remember(&x));
            x = layer.feed.apply(&x);
        }
        Source {
            memories: self
                .decoders
                .iter()
                .map(|d| d.context.remember(&x))
                .collect(),
        }
    }

    pub fn start(&self) -> State {
        State {
            cells: vec![vec![0.0; self.size]; self.decoders.len()],
            length: 0,
        }
    }

    /// لگاریتم احتمال هر واژه بعد از `last`
    pub fn step(&self, source: &Source, state: &mut State, last: Option<u32>) -> Vec<f32> {
        let mut x = self.embed(last, state.length);
        state.length += 1;
        let layers = self.decoders.iter().zip(&source.memories);
        for ((layer, memory), cell) in layers.zip(&mut state.cells) {
            let forget = layer.forget.apply(&x);
            let input = layer.input.apply(&x);
            for ((cell, forget), input) in cell.iter_mut().zip(forget).zip(input) {
                let keep = 1.0 / (1.0 + (-forget).exp());
                *cell = keep * *cell + (1.0 - keep) * input;
            }
            let mut out = cell.clone();
            rectify(&mut out);
            x = layer.norm.add(&x, out);
            x = layer.context.apply(&x, memory);
            x = layer.feed.apply(&x);
        }
        let mut scores = vec![0.0; self.word_bias.len()];
        multiply(&x, &self.words, &self.word_bias, &mut scores);
        let top = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let sum: f32 = scores.iter().map(|s| (s - top).exp()).sum();
        let whole = top + sum.ln();
        for s in &mut scores {
            *s -= whole;
        }
        scores
    }
}
