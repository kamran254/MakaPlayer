//! شناختن چهره با SFace: هر چهره ۱۲۸ عدد می‌شود و دو تصویر یک نفر به هم نزدیک‌اند.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::layers::{Dense, Map, Window};
use crate::{Face, Picture};

static PLAN: &str = include_str!("../data/weights.txt");
const ADDRESS: &str = "https://huggingface.co/opencv/face_recognition_sface/resolve/3d7082438a6e4551e840c9b2bb60b71e8da4b524/face_recognition_sface_2021dec_int8bq.onnx";
const SIZE: u64 = 10_667_852;
const SHA256: &str = "fb143eea07838aa532d1c95df5f69899974ea0140e1fba05e94204be13ed74ee";

const SIDE: usize = 112;
/// جای چشم‌ها، بینی و گوشه‌های لب در تصویری که مدل با آن یاد گرفته است
const PLACES: [(f32, f32); 5] = [
    (38.2946, 51.6963),
    (73.5318, 51.5014),
    (56.0252, 71.7366),
    (41.5493, 92.3655),
    (70.7299, 92.2041),
];
/// قدم لایه‌های پنجره‌ای، به ترتیب
const STEPS: [usize; 13] = [1, 2, 1, 2, 1, 2, 1, 1, 1, 1, 1, 2, 1];
/// آخرین نقشه ۷×۷ است.
const LAST: usize = 7;

/// فایل مدل روی اینترنت و روی دیسک
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub address: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    pub file: PathBuf,
}

impl Model {
    /// بایت‌هایی که هنوز گرفته نشده است
    pub fn missing(&self) -> u64 {
        let length = |file: &Path| fs::metadata(file).map(|m| m.len()).ok();
        if length(&self.file) == Some(self.size) {
            return 0;
        }
        let part = length(&self.file.with_extension("part")).unwrap_or(0);
        self.size.saturating_sub(part)
    }
}

pub fn model(folder: &Path) -> Model {
    Model {
        address: ADDRESS,
        size: SIZE,
        sha256: SHA256,
        file: folder.join("faces.onnx"),
    }
}

/// چهرهٔ یک نفر، به اندازهٔ یک
pub type Print = Vec<f32>;

/// از منفی یک تا یک؛ بالاتر یعنی شبیه‌تر.
pub fn likeness(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

struct Layer<T> {
    work: T,
    slopes: Vec<f32>,
}

pub struct Knower {
    first: Layer<Dense>,
    pairs: Vec<(Layer<Window>, Layer<Dense>)>,
    last: Dense,
}

struct Weights {
    data: Vec<u8>,
    places: HashMap<&'static str, (usize, usize)>,
}

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("broken model: {what}"))
}

impl Weights {
    fn read(file: &Path) -> io::Result<Self> {
        let mut places = HashMap::new();
        for line in PLAN.lines() {
            let mut words = line.split(' ');
            let name = words.next().unwrap_or_default();
            let mut number = || words.next()?.parse().ok();
            let place = (number)().zip((number)()).ok_or_else(|| broken(line))?;
            places.insert(name, place);
        }
        Ok(Self {
            data: fs::read(file)?,
            places,
        })
    }

    fn bytes(&self, name: &str) -> io::Result<&[u8]> {
        let (size, at) = self.places.get(name).ok_or_else(|| broken(name))?;
        self.data.get(*at..at + size).ok_or_else(|| broken(name))
    }

    fn floats(&self, name: &str) -> io::Result<Vec<f32>> {
        let bytes = self.bytes(name)?.as_chunks().0.iter();
        Ok(bytes.map(|b| f32::from_le_bytes(*b)).collect())
    }

    /// وزن‌های هشت‌بیتی، که هر تکه‌شان ضریب و صفر خودش را دارد
    fn packed(&self, name: &str) -> io::Result<Vec<f32>> {
        let scales = self.floats(&format!("{name}_scales"))?;
        let zeros = self.bytes(&format!("{name}_zero_point"))?;
        let values = self.bytes(&format!("{name}_quantized"))?;
        let block = values.len().div_ceil(scales.len().max(1)).max(1);
        if zeros.len() != scales.len() || values.len() != block * scales.len() {
            return Err(broken(name));
        }
        let real = |(values, (scale, zero)): (&[u8], (&f32, &u8))| {
            let (scale, zero) = (*scale, f32::from(zero.cast_signed()));
            let values = values.iter();
            values
                .map(move |v| (f32::from(v.cast_signed()) - zero) * scale)
                .collect::<Vec<_>>()
        };
        let blocks = values.chunks_exact(block).zip(scales.iter().zip(zeros));
        Ok(blocks.flat_map(real).collect())
    }

    /// ضریب و جمع یک لایهٔ یکنواخت‌کننده
    fn norm(&self, name: &str, least: f32) -> io::Result<Vec<(f32, f32)>> {
        let part = |what: &str| self.floats(&format!("{name}_{what}"));
        let (gamma, beta) = (part("gamma")?, part("beta")?);
        let (mean, spread) = (part("moving_mean")?, part("moving_var")?);
        let marks = gamma.iter().zip(&beta).zip(mean.iter().zip(&spread));
        let line = |((gamma, beta), (mean, spread)): ((&f32, &f32), (&f32, &f32))| {
            let scale = gamma / (spread + least).sqrt();
            (scale, beta - mean * scale)
        };
        Ok(marks.map(line).collect())
    }

    /// وزن‌ها و بایاس لایه‌ای که یکنواخت‌کننده‌اش در آن جمع شده است، و شیب منفی‌هایش
    fn layer(&self, name: &str) -> io::Result<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let mut weights = self.packed(&format!("{name}_conv2d_weight"))?;
        let norm = self.norm(&format!("{name}_batchnorm"), 1e-3)?;
        let slopes = self.floats(&format!("{name}_relu_gamma"))?;
        let each = weights.len().checked_div(norm.len()).unwrap_or(0);
        if each == 0 || slopes.len() != norm.len() {
            return Err(broken(name));
        }
        for (weights, (scale, _)) in weights.chunks_mut(each).zip(&norm) {
            for w in weights {
                *w *= scale;
            }
        }
        Ok((weights, norm.into_iter().map(|n| n.1).collect(), slopes))
    }

    fn dense(&self, name: &str) -> io::Result<Layer<Dense>> {
        let (weights, bias, slopes) = self.layer(name)?;
        let work = Dense::new(&weights, bias).ok_or_else(|| broken(name))?;
        Ok(Layer { work, slopes })
    }

    fn window(&self, name: &str, step: usize) -> io::Result<Layer<Window>> {
        let (weights, bias, slopes) = self.layer(name)?;
        let work = Window::new(&weights, bias, step).ok_or_else(|| broken(name))?;
        Ok(Layer { work, slopes })
    }

    /// لایهٔ آخر، با یکنواخت‌کننده‌های قبل و بعدش
    fn last(&self) -> io::Result<Dense> {
        let weights = self.packed("pre_fc1_weight")?;
        let before = self.norm("bn1", 2e-5)?;
        let after = self.norm("fc1", 2e-5)?;
        let inputs = before.len() * LAST * LAST;
        if inputs == 0 || weights.len() != inputs * after.len() {
            return Err(broken("fc1"));
        }
        let mut turned = Vec::with_capacity(weights.len());
        let mut bias = Vec::with_capacity(after.len());
        for (weights, (scale, add)) in weights.chunks_exact(inputs).zip(after) {
            let mut sum = 0.0;
            for place in 0..LAST * LAST {
                let same = weights.iter().skip(place).step_by(LAST * LAST);
                for (w, (before, more)) in same.zip(&before) {
                    turned.push(w * before * scale);
                    sum += w * more;
                }
            }
            bias.push(sum * scale + add);
        }
        Dense::new(&turned, bias).ok_or_else(|| broken("fc1"))
    }
}

impl Knower {
    pub fn load(folder: &Path) -> io::Result<Self> {
        let weights = Weights::read(&model(folder).file)?;
        let pair = |(n, step): (usize, &usize)| {
            let name = format!("conv_{}", n + 2);
            let window = weights.window(&format!("{name}_dw"), *step)?;
            Ok((window, weights.dense(&name)?))
        };
        let knower = Self {
            first: weights.dense("conv_1")?,
            pairs: STEPS
                .iter()
                .enumerate()
                .map(pair)
                .collect::<io::Result<_>>()?,
            last: weights.last()?,
        };
        Ok(knower)
    }

    /// چهره‌ای که [`crate::Finder`] پیدا کرده است
    pub fn know(&self, picture: &Picture, face: &Face) -> Print {
        self.print(&aligned(picture, face))
    }

    fn print(&self, image: &Map) -> Print {
        let first = self.first.work.around(image, 1);
        let mut map = first.leaky(&self.first.slopes);
        for (window, dense) in &self.pairs {
            map = window.work.apply(&map).leaky(&window.slopes);
            map = dense.work.each(&map).leaky(&dense.slopes);
        }
        debug_assert_eq!(map.values.len(), self.last.inputs());
        let mut print = self.last.apply(&map.values);
        let size = print.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
        for v in &mut print {
            *v /= size;
        }
        print
    }
}

/// چهره، صاف و به اندازه‌ای که مدل می‌شناسد
fn aligned(picture: &Picture, face: &Face) -> Map {
    let ((a, b), (left, top)) = turn(&PLACES, &face.marks);
    let scale = a.hypot(b);
    let mut values = Vec::with_capacity(SIDE * SIDE * 3);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (x, y) = (x as f32, y as f32);
            let from = (a * x - b * y + left + 0.5, b * x + a * y + top + 0.5);
            let color = picture.around(from.0, from.1, scale);
            values.extend(color.map(|c| (c - 127.5) / 128.0));
        }
    }
    Map {
        width: SIDE,
        height: SIDE,
        depth: 3,
        values,
    }
}

/// چرخش و بزرگ‌نمایی و جابه‌جایی‌ای که `from` را از همه نزدیک‌تر به `to` می‌برد
fn turn(from: &[(f32, f32); 5], to: &[(f32, f32); 5]) -> ((f32, f32), (f32, f32)) {
    let middle = |points: &[(f32, f32); 5]| {
        let sum = points
            .iter()
            .fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
        (sum.0 / 5.0, sum.1 / 5.0)
    };
    let (m, n) = (middle(from), middle(to));
    let (mut a, mut b, mut size) = (0.0, 0.0, 0.0);
    for (p, q) in from.iter().zip(to) {
        let (p, q) = ((p.0 - m.0, p.1 - m.1), (q.0 - n.0, q.1 - n.1));
        a += p.0 * q.0 + p.1 * q.1;
        b += p.0 * q.1 - p.1 * q.0;
        size += p.0 * p.0 + p.1 * p.1;
    }
    let (a, b) = (a / size, b / size);
    ((a, b), (n.0 - a * m.0 + b * m.1, n.1 - b * m.0 - a * m.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_face_is_put_straight() {
        let to = PLACES.map(|(x, y)| (x * 2.0 - y + 7.0, x + y * 2.0 - 3.0));
        let ((a, b), (left, top)) = turn(&PLACES, &to);
        for (got, want) in [(a, 2.0), (b, 1.0), (left, 7.0), (top, -3.0)] {
            assert!((got - want).abs() < 1e-3, "{got} {want}");
        }
    }

    #[test]
    fn every_weight_is_inside_the_file() {
        for line in PLAN.lines() {
            let words: Vec<_> = line.split(' ').collect();
            let end = words[1].parse::<u64>().unwrap() + words[2].parse::<u64>().unwrap();
            assert!(end <= SIZE, "{line}");
        }
    }
}
