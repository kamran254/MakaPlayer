//! از خلاصهٔ صدا به خود صدا، ۲۴ هزار نمونه در ثانیه.
//!
//! همهٔ سطرها یک لحظه از صدا هستند و هر لحظه فقط گذشتهٔ خودش را می‌بیند.

use std::io;

use maka_matrix::{Matrix, Rounded};

use crate::layers::{Layers, add};
use crate::speech::FRAME;
use crate::weights::{Weights, broken};

const SIZE: usize = 512;
/// هر قدم گفتار این همه لحظه می‌شود، پیش از بزرگ شدن‌های بعدی.
const SPREAD: usize = 16;

/// گرد کردن وزن‌ها در این بخش به گوش می‌رسد، پس هر ماتریس دو تاست.
struct Fine([Matrix; 2]);

impl Fine {
    fn new(weights: &[f32], bias: Vec<f32>) -> Option<Self> {
        Matrix::pair_from_floats(weights, bias).map(Self)
    }

    fn inputs(&self) -> usize {
        self.0[0].inputs()
    }

    #[inline(always)]
    fn apply(&self, x: &[f32]) -> Vec<f32> {
        let rows = Rounded::rows(x, self.inputs());
        let mut out = self.0[0].multiply(&rows);
        add(&mut out, &self.0[1].multiply(&rows));
        out
    }
}

/// هر لحظه را از چند لحظهٔ قبل از خودش می‌سازد.
struct Gather {
    matrix: Fine,
    inputs: usize,
}

impl Gather {
    fn read(
        weights: &Weights,
        name: &str,
        [inputs, outputs, reach]: [usize; 3],
    ) -> io::Result<Self> {
        let name = format!("mimi.{name}");
        let plain = weights.floats(&format!("{name}.weight"), inputs * outputs * reach)?;
        // در فایل لحظه‌ها درونی‌ترین‌اند و این‌جا بیرونی‌تر، تا پشت سر هم خوانده شوند.
        let mut turned = Vec::with_capacity(plain.len());
        for kernel in plain.chunks_exact(inputs * reach) {
            for at in 0..reach {
                turned.extend(kernel.iter().skip(at).step_by(reach));
            }
        }
        let bias = if name.ends_with("output_proj") {
            vec![0.0; outputs]
        } else {
            weights.floats(&format!("{name}.bias"), outputs)?
        };
        Ok(Self {
            matrix: Fine::new(&turned, bias).ok_or_else(|| broken(&name))?,
            inputs,
        })
    }

    #[inline(always)]
    fn apply(&self, x: &[f32]) -> Vec<f32> {
        let wide = self.matrix.inputs();
        let mut padded = vec![0.0; wide - self.inputs];
        padded.extend_from_slice(x);
        let mut windows = Vec::with_capacity(x.len() / self.inputs * wide);
        for window in padded.windows(wide).step_by(self.inputs) {
            windows.extend_from_slice(window);
        }
        self.matrix.apply(&windows)
    }
}

/// هر لحظه را به `step` لحظه باز می‌کند؛ هر کدام کمی روی بعدی می‌افتد.
struct Unfold {
    matrix: Fine,
    bias: Vec<f32>,
    step: usize,
}

impl Unfold {
    fn read(weights: &Weights, name: &str, inputs: usize, step: usize) -> io::Result<Self> {
        let (outputs, reach) = (inputs / 2, step * 2);
        let plain = weights.floats(&format!("mimi.{name}.weight"), inputs * outputs * reach)?;
        let mut turned = Vec::with_capacity(plain.len());
        for at in 0..reach {
            for output in 0..outputs {
                turned.extend(
                    plain
                        .iter()
                        .skip(output * reach + at)
                        .step_by(outputs * reach),
                );
            }
        }
        let matrix = Fine::new(&turned, vec![0.0; outputs * reach]);
        Ok(Self {
            matrix: matrix.ok_or_else(|| broken(name))?,
            bias: weights.floats(&format!("mimi.{name}.bias"), outputs)?,
            step,
        })
    }

    #[inline(always)]
    fn apply(&self, x: &[f32]) -> Vec<f32> {
        let wide = self.bias.len();
        let hop = self.step * wide;
        let opened = self.matrix.apply(x);
        let mut out = vec![0.0; x.len() / self.matrix.inputs() * hop + hop];
        for (n, piece) in opened.chunks_exact(2 * hop).enumerate() {
            add(&mut out[n * hop..], piece);
        }
        out.truncate(out.len() - hop);
        for row in out.chunks_exact_mut(wide) {
            add(row, &self.bias);
        }
        out
    }
}

struct Stage {
    unfold: Unfold,
    first: Gather,
    second: Gather,
}

pub struct Sound {
    open: Gather,
    spread: Vec<f32>,
    layers: Layers,
    first: Gather,
    stages: Vec<Stage>,
    last: Gather,
}

#[inline(always)]
fn elu(x: &mut [f32]) {
    for v in x {
        if *v < 0.0 {
            *v = v.exp_m1();
        }
    }
}

impl Sound {
    pub fn read(weights: &Weights) -> io::Result<Self> {
        let stage = |(n, step): (usize, usize)| {
            let wide = SIZE >> n;
            let at = 2 + 3 * n;
            let block = format!("decoder.model.{}.block", at + 1);
            Ok(Stage {
                unfold: Unfold::read(weights, &format!("decoder.model.{at}.convtr"), wide, step)?,
                first: Gather::read(weights, &format!("{block}.1.conv"), [wide / 2, wide / 4, 3])?,
                second: Gather::read(weights, &format!("{block}.3.conv"), [wide / 4, wide / 2, 1])?,
            })
        };
        Ok(Self {
            open: Gather::read(weights, "quantizer.output_proj", [FRAME, SIZE, 1])?,
            spread: weights.floats("mimi.upsample.convtr.convtr.weight", SIZE * SPREAD * 2)?,
            layers: Layers::read(
                weights,
                "mimi.decoder_transformer.transformer.layers",
                (SIZE, 2),
                Some(250),
            )?,
            first: Gather::read(weights, "decoder.model.0.conv", [SIZE, SIZE, 7])?,
            stages: [6, 5, 4]
                .into_iter()
                .enumerate()
                .map(stage)
                .collect::<io::Result<_>>()?,
            last: Gather::read(weights, "decoder.model.11.conv", [SIZE / 8, 1, 3])?,
        })
    }

    #[inline(always)]
    pub fn play(&self, frames: &[f32]) -> Vec<f32> {
        let opened = self.open.apply(frames);
        let mut x = vec![0.0; opened.len() * SPREAD + SPREAD * SIZE];
        for (n, row) in opened.as_chunks::<SIZE>().0.iter().enumerate() {
            for at in 0..SPREAD * 2 {
                let out = &mut x[(n * SPREAD + at) * SIZE..][..SIZE];
                for (c, (out, v)) in out.iter_mut().zip(row).enumerate() {
                    *out += v * self.spread[c * SPREAD * 2 + at];
                }
            }
        }
        x.truncate(opened.len() * SPREAD);
        self.layers.apply(&mut x, &mut self.layers.start());
        let mut x = self.first.apply(&x);
        for stage in &self.stages {
            elu(&mut x);
            x = stage.unfold.apply(&x);
            let mut more = x.clone();
            elu(&mut more);
            let mut more = stage.first.apply(&more);
            elu(&mut more);
            add(&mut x, &stage.second.apply(&more));
        }
        elu(&mut x);
        self.last.apply(&x)
    }
}
