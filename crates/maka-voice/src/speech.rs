//! از متن به خلاصهٔ صدا: هر قدم ۸۰ میلی‌ثانیه از گفتار را در ۳۲ عدد می‌سازد.

use std::io;

use maka_matrix::Matrix;

use crate::chance::Chance;
use crate::layers::{Layers, Memory, Norm, add, level};
use crate::weights::Weights;

const SIZE: usize = 1024;
const INNER: usize = 512;
const BLOCKS: usize = 6;
/// شمار تکه‌های متنی که مدل می‌شناسد، با یک جای خالی
const WORDS: usize = 4001;
/// هر چه بیشتر باشد مدل دیرتر حرف را تمام می‌کند.
const ENOUGH: f32 = -2.0;
/// پیش از شروع حرف، نشانهٔ پایان به حساب نمی‌آید.
const LEAST: usize = 6;

/// اندازهٔ هر قدم از صدا
pub const FRAME: usize = 32;
/// شمار قدم‌ها در یک ثانیه
pub const PACE: f32 = 12.5;

struct Block {
    norm: Norm,
    first: Matrix,
    second: Matrix,
    change: Matrix,
}

/// بخشی که از حال مدل و کمی اتفاق، قدم بعدی را می‌سازد
struct Flow {
    from_state: Matrix,
    from_noise: Matrix,
    /// اثر زمان؛ چون همیشه در یک گام از اول به آخر می‌رویم، ثابت است.
    time: Vec<f32>,
    blocks: Vec<Block>,
    last_change: Matrix,
    last: Matrix,
}

#[inline(always)]
fn silu(x: &mut [f32]) {
    for v in x {
        *v /= 1.0 + (-*v).exp();
    }
}

impl Flow {
    fn read(weights: &Weights) -> io::Result<Self> {
        let matrix = |name: &str, inputs, outputs| {
            weights.matrix(&format!("flow_lm.flow_net.{name}"), inputs, outputs)
        };
        let mut time = vec![0.0; INNER];
        for (n, at) in [0.0f32, 1.0].into_iter().enumerate() {
            let name = format!("flow_lm.flow_net.time_embed.{n}");
            let speeds = weights.floats(&format!("{name}.freqs"), 128)?;
            let waves = speeds.iter().map(|s| (at * s).cos());
            let waves: Vec<f32> = waves.chain(speeds.iter().map(|s| (at * s).sin())).collect();
            let mut x = weights
                .matrix(&format!("{name}.mlp.0"), 256, INNER)?
                .apply(&waves);
            silu(&mut x);
            let x = weights
                .matrix(&format!("{name}.mlp.2"), INNER, INNER)?
                .apply(&x);
            let mean = x.iter().sum::<f32>() / INNER as f32;
            let spread = x.iter().map(|v| (v - mean).powi(2)).sum::<f32>();
            let scale = 0.5 / (1e-5 + spread / (INNER - 1) as f32).sqrt();
            let alpha = weights.floats(&format!("{name}.mlp.3.alpha"), INNER)?;
            for ((time, x), alpha) in time.iter_mut().zip(x).zip(alpha) {
                *time += x * alpha * scale;
            }
        }
        let block = |n: usize| {
            let name = format!("res_blocks.{n}");
            Ok(Block {
                norm: Norm::read(
                    weights,
                    &format!("flow_lm.flow_net.{name}.in_ln"),
                    INNER,
                    1e-6,
                )?,
                first: matrix(&format!("{name}.mlp.0"), INNER, INNER)?,
                second: matrix(&format!("{name}.mlp.2"), INNER, INNER)?,
                change: matrix(&format!("{name}.adaLN_modulation.1"), INNER, INNER * 3)?,
            })
        };
        Ok(Self {
            from_state: matrix("cond_embed", SIZE, INNER)?,
            from_noise: matrix("input_proj", FRAME, INNER)?,
            time,
            blocks: (0..BLOCKS).map(block).collect::<io::Result<_>>()?,
            last_change: matrix("final_layer.adaLN_modulation.1", INNER, INNER * 2)?,
            last: matrix("final_layer.linear", INNER, FRAME)?,
        })
    }

    #[inline(always)]
    fn next(&self, state: &[f32], noise: Vec<f32>) -> Vec<f32> {
        let mut x = self.from_noise.apply(&noise);
        let mut guide = self.from_state.apply(state);
        add(&mut guide, &self.time);
        silu(&mut guide);
        for block in &self.blocks {
            let change = block.change.apply(&guide);
            let (shift, rest) = change.split_at(INNER);
            let (scale, gate) = rest.split_at(INNER);
            let mut more = block.norm.apply(&x);
            for ((v, scale), shift) in more.iter_mut().zip(scale).zip(shift) {
                *v = *v * (1.0 + scale) + shift;
            }
            let mut more = block.first.apply(&more);
            silu(&mut more);
            for ((x, more), gate) in x.iter_mut().zip(block.second.apply(&more)).zip(gate) {
                *x += more * gate;
            }
        }
        let change = self.last_change.apply(&guide);
        let (shift, scale) = change.split_at(INNER);
        level(&mut x, 1e-6);
        for ((v, scale), shift) in x.iter_mut().zip(scale).zip(shift) {
            *v = *v * (1.0 + scale) + shift;
        }
        let mut frame = noise;
        add(&mut frame, &self.last.apply(&x));
        frame
    }
}

pub struct Speech {
    words: Vec<f32>,
    before_voice: Vec<f32>,
    from_voice: Matrix,
    from_frame: Matrix,
    first_frame: Vec<f32>,
    layers: Layers,
    norm: Norm,
    end: Matrix,
    flow: Flow,
    mean: Vec<f32>,
    spread: Vec<f32>,
}

/// گفتاری که ساخته شد
pub struct Said {
    pub frames: Vec<f32>,
    /// مدل خودش حرف را تمام کرد و به سقف نخورد.
    pub is_finished: bool,
}

impl Speech {
    pub fn read(weights: &Weights) -> io::Result<Self> {
        let floats = |name: &str, count| weights.floats(&format!("flow_lm.{name}"), count);
        let voice = floats("speaker_proj_weight", FRAME * SIZE)?;
        Ok(Self {
            words: floats("conditioner.embed.weight", WORDS * SIZE)?,
            before_voice: floats("bos_before_voice", SIZE)?,
            from_voice: Matrix::from_floats(&voice, vec![0.0; SIZE])
                .ok_or_else(|| crate::weights::broken("speaker"))?,
            from_frame: weights.matrix("flow_lm.input_linear", FRAME, SIZE)?,
            first_frame: floats("bos_emb", FRAME)?,
            layers: Layers::read(weights, "flow_lm.transformer.layers", (SIZE, 6), None)?,
            norm: Norm::read(weights, "flow_lm.out_norm", SIZE, 1e-5)?,
            end: weights.matrix("flow_lm.out_eos", SIZE, 1)?,
            flow: Flow::read(weights)?,
            mean: floats("emb_mean", FRAME)?,
            spread: floats("emb_std", FRAME)?,
        })
    }

    /// صدای نمونه را به یاد می‌سپارد تا حرف‌ها با همان صدا گفته شود.
    #[inline(always)]
    pub fn hear(&self, voice: &[f32]) -> Vec<Memory> {
        let mut memory = self.layers.start();
        let mut x = self.before_voice.clone();
        x.extend(self.from_voice.apply(voice));
        self.layers.apply(&mut x, &mut memory);
        memory
    }

    /// `heat` صفر همیشه یک جور می‌گوید و هر چه بیشتر باشد گفتار متنوع‌تر است.
    ///
    /// `given` قدم‌هایی است که اول متن را از پیش گفته‌اند؛ فقط بقیه ساخته می‌شود.
    #[inline(always)]
    pub fn say(
        &self,
        voice: &[Memory],
        words: &[u32],
        given: &[f32],
        most: usize,
        heat: f32,
        chance: &mut Chance,
    ) -> Said {
        let mut memory = voice.to_vec();
        let mut x: Vec<f32> = Vec::with_capacity(words.len() * SIZE);
        for word in words {
            x.extend_from_slice(&self.words[*word as usize * SIZE..][..SIZE]);
        }
        self.layers.apply(&mut x, &mut memory);
        let mut frames = Vec::new();
        let mut last = self.first_frame.clone();
        for frame in given.as_chunks::<FRAME>().0 {
            let scales = self.spread.iter().zip(&self.mean);
            let raw = frame.iter().zip(scales).map(|(v, (s, m))| (v - m) / s);
            last.extend(raw);
        }
        for step in 0..most {
            let mut x = self.from_frame.apply(&last);
            self.layers.apply(&mut x, &mut memory);
            // از قدم‌های داده‌شده فقط آخری حرف بعدی را می‌سازد.
            let state = self.norm.apply(&x[x.len() - SIZE..]);
            if step >= LEAST && self.end.apply(&state)[0] > ENOUGH {
                return self.finish(frames, true);
            }
            let noise = (0..FRAME).map(|_| chance.normal() * heat.sqrt()).collect();
            last = self.flow.next(&state, noise);
            frames.extend_from_slice(&last);
        }
        self.finish(frames, false)
    }

    fn finish(&self, mut frames: Vec<f32>, is_finished: bool) -> Said {
        for frame in frames.as_chunks_mut::<FRAME>().0 {
            for ((v, spread), mean) in frame.iter_mut().zip(&self.spread).zip(&self.mean) {
                *v = *v * spread + mean;
            }
        }
        Said {
            frames,
            is_finished,
        }
    }
}

/// بیشترین قدمی که گفتن این همه تکه لازم دارد
pub fn longest(words: usize) -> usize {
    ((words as f32 / 3.0 + 2.0) * PACE).ceil() as usize
}
