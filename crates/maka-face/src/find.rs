//! پیدا کردن چهره‌ها با YuNet، که وزن‌هایش همراه برنامه است.

use crate::Picture;
use crate::layers::{Dense, Map, Window};

static WEIGHTS: &[u8] = include_bytes!("../data/finder.bin");
/// تصویر به این اندازه کوچک می‌شود؛ چهره‌های خیلی کوچک را نه می‌بیند و نه می‌شود شناخت.
const LONGEST: usize = 640;
const SURE: f32 = 0.7;
/// دو کادر که بیشتر از این روی هم‌اند یک چهره‌اند.
const SAME: f32 = 0.3;

/// چهره‌ای در تصویر، با واحد پیکسل
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Face {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// چشم‌ها، نوک بینی و دو گوشهٔ لب، هر جفت از چپ تصویر
    pub marks: [(f32, f32); 5],
    pub score: f32,
}

/// یک لایهٔ نقطه‌ای و یک لایهٔ پنجره‌ای پشت سر هم
struct Pair(Dense, Window);

impl Pair {
    fn read(weights: &mut Floats, inputs: usize, outputs: usize) -> Self {
        Self(weights.dense(inputs, outputs), weights.window(outputs))
    }

    fn apply(&self, map: &Map) -> Map {
        self.1.apply(&self.0.each(map))
    }
}

struct Floats(std::slice::Iter<'static, [u8; 4]>);

impl Floats {
    fn take(&mut self, count: usize) -> Vec<f32> {
        let some = self.0.by_ref().take(count);
        some.map(|b| f32::from_le_bytes(*b)).collect()
    }

    fn dense(&mut self, inputs: usize, outputs: usize) -> Dense {
        let bias = self.take(outputs);
        Dense::new(&self.take(inputs * outputs), bias).expect("the weights ship with the program")
    }

    fn window(&mut self, depth: usize) -> Window {
        let bias = self.take(depth);
        Window::new(&self.take(depth * 9), bias, 1).expect("the weights ship with the program")
    }
}

pub struct Finder {
    first: Dense,
    second: Pair,
    /// هر دو تا یک طبقه است و طبقهٔ بعد نصف آن.
    levels: Vec<[Pair; 2]>,
    /// از کوچک‌ترین نقشه به بزرگ‌ترین
    joins: [Pair; 3],
    /// برای هر نقشه، از بزرگ‌ترین: چهره بودن، کادر، پیدا بودن و نشانه‌ها
    heads: [[Pair; 3]; 4],
}

impl Default for Finder {
    fn default() -> Self {
        let w = &mut Floats(WEIGHTS.as_chunks().0.iter());
        let first = w.dense(27, 16);
        let second = Pair::read(w, 16, 16);
        let sizes = [[16, 16, 32], [32, 32, 64], [64; 3], [64; 3], [64; 3]];
        let levels = sizes.map(|[a, b, c]| [Pair::read(w, a, b), Pair::read(w, b, c)]);
        let joins = [0; 3].map(|_| Pair::read(w, 64, 64));
        let heads = [1, 4, 1, 10].map(|out| [0; 3].map(|_| Pair::read(w, 64, out)));
        debug_assert!(w.0.next().is_none());
        Self {
            first,
            second,
            levels: levels.into(),
            joins,
            heads,
        }
    }
}

impl Finder {
    /// چهره‌ها، مطمئن‌ترین اول
    pub fn find(&self, picture: &Picture) -> Vec<Face> {
        let longest = picture.width.max(picture.height);
        if longest == 0 {
            return Vec::new();
        }
        let scale = (longest as f32 / LONGEST as f32).max(1.0);
        let maps = self.look(&shrunk(picture, scale));
        let mut found = Vec::new();
        for (level, [face, frame, there, marks]) in maps.iter().enumerate() {
            let step = (8 << level) as f32;
            for (i, frame) in frame.values.as_chunks::<4>().0.iter().enumerate() {
                let score = (sigmoid(face.values[i]) * sigmoid(there.values[i])).sqrt();
                if score < SURE {
                    continue;
                }
                let (x, y) = ((i % face.width) as f32, (i / face.width) as f32);
                let step = step * scale;
                let (width, height) = (frame[2].exp() * step, frame[3].exp() * step);
                let marks = &marks.values[i * 10..][..10];
                found.push(Face {
                    x: (x + frame[0]) * step - width / 2.0,
                    y: (y + frame[1]) * step - height / 2.0,
                    width,
                    height,
                    marks: std::array::from_fn(|m| {
                        ((x + marks[m * 2]) * step, (y + marks[m * 2 + 1]) * step)
                    }),
                    score,
                });
            }
        }
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut kept: Vec<Face> = Vec::new();
        for face in found {
            if kept.iter().all(|k| overlap(k, &face) < SAME) {
                kept.push(face);
            }
        }
        kept
    }

    fn look(&self, image: &Map) -> [[Map; 4]; 3] {
        let first = self.first.around(image, 2).positive();
        let mut map = self.second.apply(&first).positive();
        let mut seen = Vec::new();
        for (level, [one, two]) in self.levels.iter().enumerate() {
            // بین طبقهٔ اول و دوم نصف نمی‌شود.
            if level != 1 {
                map = map.halved();
            }
            map = two.apply(&one.apply(&map).positive()).positive();
            seen.push(map.clone());
        }
        let small = self.joins[0].apply(&map).positive();
        let middle = seen[3].clone().with_doubled(&small);
        let middle = self.joins[1].apply(&middle).positive();
        let large = seen[2].clone().with_doubled(&middle);
        let large = self.joins[2].apply(&large).positive();
        let maps = [large, middle, small];
        std::array::from_fn(|level| {
            std::array::from_fn(|head| self.heads[head][level].apply(&maps[level]))
        })
    }
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

fn overlap(a: &Face, b: &Face) -> f32 {
    let width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    let shared = width.max(0.0) * height.max(0.0);
    shared / (a.width * a.height + b.width * b.height - shared)
}

/// تصویر کوچک‌شده با رنگ‌های آبی، سبز و قرمز؛ مدل اندازه‌ای می‌خواهد که بر ۳۲ بخش شود.
fn shrunk(picture: &Picture, scale: f32) -> Map {
    let size = |full: usize| ((full as f32 / scale) as usize).max(1);
    let (own_width, own_height) = (size(picture.width), size(picture.height));
    let width = own_width.next_multiple_of(32);
    let height = own_height.next_multiple_of(32);
    let mut values = vec![0.0; width * height * 3];
    for y in 0..own_height {
        for x in 0..own_width {
            let middle = (x as f32 + 0.5, y as f32 + 0.5);
            let [r, g, b] = picture.around(middle.0 * scale, middle.1 * scale, scale);
            values[(y * width + x) * 3..][..3].copy_from_slice(&[b, g, r]);
        }
    }
    Map {
        width,
        height,
        depth: 3,
        values,
    }
}
