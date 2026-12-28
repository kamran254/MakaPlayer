//! پیدا کردن گفتار در صدا: برای هر ۳۲ میلی‌ثانیه، احتمال اینکه کسی حرف می‌زند.
//!
//! شبکه همان Silero VAD است (نسخهٔ ۸ کیلوهرتز) که این‌جا مستقیم حساب می‌شود، تا برنامه
//! به کتابخانهٔ اجرای مدل نیاز نداشته باشد. منبع و مجوز وزن‌ها در `model/README.md` است.

mod lift;

pub use lift::Lift;

use std::f32::consts::PI;

/// نرخ صدای ورودی، تک‌کاناله.
pub const RATE: usize = 8_000;
/// فاصلهٔ دو عدد خروجی به ثانیه.
pub const STEP: f64 = FRAME as f64 / RATE as f64;

const FRAME: usize = 256;
/// چند نمونه از قاب قبلی که همراه هر قاب دیده می‌شود.
const CONTEXT: usize = 32;
/// ادامهٔ قاب با بازتاب خودش، تا آخرین پنجره کامل باشد.
const MIRROR: usize = 32;
const WINDOW: usize = 128;
const HOP: usize = 64;
const BINS: usize = WINDOW / 2 + 1;
const WINDOWS: usize = (CONTEXT + FRAME + MIRROR - WINDOW) / HOP + 1;
const HIDDEN: usize = 128;

/// عددهای ۱۶ بیتی اعشاری، به ترتیبی که [`Listener::new`] می‌خواند.
static WEIGHTS: &[u8] = include_bytes!("../model/silero-vad-8k.f16");

/// شبکه و حافظهٔ آن برای یک رشته صدای پیوسته.
pub struct Listener {
    /// `[bin][sample]`، بخش کسینوسی و سینوسی
    fourier: Vec<([f32; WINDOW], [f32; WINDOW])>,
    layers: [Conv; 4],
    from_input: Dense,
    from_memory: Dense,
    output: Vec<f32>,
    output_bias: f32,
    hidden: Vec<f32>,
    cell: Vec<f32>,
    context: [f32; CONTEXT],
    waiting: Vec<f32>,
}

impl Default for Listener {
    fn default() -> Self {
        Self::new()
    }
}

impl Listener {
    pub fn new() -> Self {
        let mut weights = Weights(WEIGHTS.as_chunks::<2>().0.iter());
        let layers = [
            Conv::read(&mut weights, BINS, 128, 1),
            Conv::read(&mut weights, 128, 64, 2),
            Conv::read(&mut weights, 64, 64, 2),
            Conv::read(&mut weights, 64, 128, 1),
        ];
        let from_input = weights.take(4 * HIDDEN * HIDDEN);
        let from_memory = weights.take(4 * HIDDEN * HIDDEN);
        let (input_bias, memory_bias) = (weights.take(4 * HIDDEN), weights.take(4 * HIDDEN));
        let output = weights.take(HIDDEN);
        let output_bias = weights.take(1)[0];
        let fourier = (0..BINS)
            .map(|bin| {
                let part = |wave: fn(f32) -> f32| {
                    std::array::from_fn(|n| {
                        let turn = 2.0 * PI / WINDOW as f32;
                        let hann = 0.5 - 0.5 * (turn * n as f32).cos();
                        // ضرب پیش از تبدیل به اعشاری کوتاه می‌شود تا زاویه دقیق بماند.
                        hann * wave(turn * ((bin * n) % WINDOW) as f32)
                    })
                };
                (part(f32::cos), part(f32::sin))
            })
            .collect();
        Self {
            fourier,
            layers,
            from_input: Dense::new(&from_input, input_bias, HIDDEN),
            from_memory: Dense::new(&from_memory, memory_bias, HIDDEN),
            output,
            output_bias,
            hidden: vec![0.0; HIDDEN],
            cell: vec![0.0; HIDDEN],
            context: [0.0; CONTEXT],
            waiting: Vec::new(),
        }
    }

    /// احتمال گفتار برای قاب‌هایی که با این نمونه‌ها کامل شدند.
    pub fn feed(&mut self, samples: impl IntoIterator<Item = i16>) -> Vec<f32> {
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.extend(samples.into_iter().map(|s| f32::from(s) / 32768.0));
        let (frames, rest) = waiting.as_chunks::<FRAME>();
        let heard = frames.iter().map(|frame| self.hear(frame)).collect();
        self.waiting = rest.to_vec();
        heard
    }

    fn hear(&mut self, frame: &[f32; FRAME]) -> f32 {
        let mut sound = [0.0; CONTEXT + FRAME + MIRROR];
        sound[..CONTEXT].copy_from_slice(&self.context);
        sound[CONTEXT..CONTEXT + FRAME].copy_from_slice(frame);
        let last = CONTEXT + FRAME - 1;
        for i in 1..=MIRROR {
            sound[last + i] = sound[last - i];
        }
        self.context.copy_from_slice(&frame[FRAME - CONTEXT..]);

        let mut picture = Vec::with_capacity(WINDOWS * BINS);
        for window in sound.windows(WINDOW).step_by(HOP) {
            picture.extend(self.fourier.iter().map(|(cos, sin)| {
                let (a, b) = (dot(window, cos), dot(window, sin));
                (a * a + b * b).sqrt()
            }));
        }
        for layer in &self.layers {
            picture = layer.run(&picture);
        }
        self.remember(&picture);
        let sum: f32 = self
            .hidden
            .iter()
            .zip(&self.output)
            .map(|(h, w)| h.max(0.0) * w)
            .sum();
        sigmoid(sum + self.output_bias)
    }

    /// یک گام LSTM.
    fn remember(&mut self, input: &[f32]) {
        let mut gates = vec![0.0; 4 * HIDDEN];
        self.from_input.add(input, &mut gates);
        self.from_memory.add(&self.hidden, &mut gates);
        let gate = |k: usize, i: usize| gates[k * HIDDEN + i];
        for i in 0..HIDDEN {
            self.cell[i] =
                sigmoid(gate(1, i)) * self.cell[i] + sigmoid(gate(0, i)) * gate(2, i).tanh();
            self.hidden[i] = sigmoid(gate(3, i)) * self.cell[i].tanh();
        }
    }
}

struct Weights<'a>(std::slice::Iter<'a, [u8; 2]>);

impl Weights<'_> {
    fn take(&mut self, count: usize) -> Vec<f32> {
        self.0
            .by_ref()
            .take(count)
            .map(|b| half(u16::from_le_bytes(*b)))
            .collect()
    }
}

/// عدد اعشاری ۱۶ بیتی به ۳۲ بیتی؛ بی‌نهایت و NaN در وزن‌ها نیست.
fn half(bits: u16) -> f32 {
    let sign = if bits >> 15 == 1 { -1.0 } else { 1.0 };
    let exponent = i32::from(bits >> 10 & 31);
    let part = f32::from(bits & 1023) / 1024.0;
    let size = match exponent {
        0 => part * 2f32.powi(-14),
        e => (1.0 + part) * 2f32.powi(e - 15),
    };
    sign * size
}

/// ضرب ماتریس؛ وزن‌ها ستونی چیده می‌شوند تا پردازنده چند خروجی را با هم حساب کند.
struct Dense {
    columns: Vec<f32>,
    bias: Vec<f32>,
}

impl Dense {
    fn new(rows: &[f32], bias: Vec<f32>, inputs: usize) -> Self {
        let columns = (0..inputs)
            .flat_map(|i| rows.iter().skip(i).step_by(inputs).copied())
            .collect();
        Self { columns, bias }
    }

    fn add(&self, input: &[f32], out: &mut [f32]) {
        for (out, bias) in out.iter_mut().zip(&self.bias) {
            *out += bias;
        }
        add_columns(&self.columns, input, out);
    }
}

fn add_columns(columns: &[f32], input: &[f32], out: &mut [f32]) {
    for (&x, column) in input.iter().zip(columns.chunks_exact(out.len())) {
        if x != 0.0 {
            for (out, w) in out.iter_mut().zip(column) {
                *out += x * w;
            }
        }
    }
}

/// کانولوشن با هستهٔ ۳تایی، یک خانه حاشیه در دو سر، و ReLU.
struct Conv {
    inputs: usize,
    stride: usize,
    /// برای هر خانهٔ هسته یک ماتریس ستونی
    kernel: [Vec<f32>; 3],
    bias: Vec<f32>,
}

impl Conv {
    fn read(weights: &mut Weights, inputs: usize, outputs: usize, stride: usize) -> Self {
        let all = weights.take(outputs * inputs * 3);
        let kernel = std::array::from_fn(|k| {
            (0..inputs)
                .flat_map(|i| all.iter().skip(i * 3 + k).step_by(inputs * 3).copied())
                .collect()
        });
        Self {
            inputs,
            stride,
            kernel,
            bias: weights.take(outputs),
        }
    }

    /// ورودی و خروجی: همهٔ ویژگی‌های یک لحظه پشت سر هم.
    fn run(&self, input: &[f32]) -> Vec<f32> {
        let moments: Vec<_> = input.chunks_exact(self.inputs).collect();
        let mut all = Vec::new();
        for center in (0..moments.len()).step_by(self.stride) {
            let mut out = self.bias.clone();
            for (k, columns) in self.kernel.iter().enumerate() {
                if let Some(moment) = (center + k).checked_sub(1).and_then(|i| moments.get(i)) {
                    add_columns(columns, moment, &mut out);
                }
            }
            all.extend(out.into_iter().map(|v| v.max(0.0)));
        }
        all
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let (a, a_rest) = a.as_chunks::<8>();
    let (b, b_rest) = b.as_chunks::<8>();
    let mut sums = [0f32; 8];
    for (a, b) in a.iter().zip(b) {
        for i in 0..8 {
            sums[i] += a[i] * b[i];
        }
    }
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    sums.iter().sum::<f32>() + rest
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_weight_is_used_once() {
        let mut weights = Weights(WEIGHTS.as_chunks::<2>().0.iter());
        for (inputs, outputs) in [(BINS, 128), (128, 64), (64, 64), (64, 128)] {
            Conv::read(&mut weights, inputs, outputs, 1);
        }
        assert_eq!(
            weights.take(8 * HIDDEN * HIDDEN + 9 * HIDDEN + 1).len(),
            8 * 128 * 128 + 9 * 128 + 1
        );
        assert_eq!(weights.0.len(), 0);
    }

    #[test]
    fn half_floats_are_read() {
        for (bits, value) in [
            (0x3c00, 1.0),
            (0xc000, -2.0),
            (0x3555, 0.33325195),
            (0x0001, 5.9604645e-8),
            (0, 0.0),
        ] {
            assert_eq!(half(bits), value);
        }
    }

    #[test]
    fn silence_and_a_plain_tone_are_not_speech() {
        let mut listener = Listener::new();
        let quiet = listener.feed(vec![0; RATE * 2]);
        assert_eq!(quiet.len(), RATE * 2 / FRAME);
        assert!(quiet.iter().all(|p| *p < 0.5), "{quiet:?}");
        let tone = (0..RATE * 2).map(|i| ((i as f32 * 0.6).sin() * 9000.0) as i16);
        let tone = Listener::new().feed(tone);
        assert!(tone[10..].iter().all(|p| *p < 0.5), "{tone:?}");
    }

    #[test]
    fn pieces_of_any_size_give_the_same_answer() {
        let sound: Vec<i16> = (0..5000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 18) as i16)
            .collect();
        let whole = Listener::new().feed(sound.iter().copied());
        let mut listener = Listener::new();
        let pieces: Vec<f32> = sound
            .chunks(333)
            .flat_map(|c| listener.feed(c.iter().copied()))
            .collect();
        assert_eq!(whole, pieces);
    }
}
