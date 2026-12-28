//! وزن‌های مدل روی دیسک، و جای هر کدام.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::matrix::Matrix;

static PLAN: &str = include_str!("../data/weights.txt");
const SERVER: &str = "https://huggingface.co/onnx-community/siglip2-base-patch32-256-ONNX/resolve/7efccb86b5b6601bfe9e14326e1c11b40b68d44c/onnx";

/// بخشی از یک فایل روی اینترنت که باید در `file` بنشیند
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub address: String,
    /// بایتی که بخش از آن شروع می‌شود
    pub from: u64,
    pub size: u64,
    pub sha256: &'static str,
    pub file: PathBuf,
}

impl Piece {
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

/// همهٔ بخش‌ها، چه گرفته شده باشند چه نه
pub fn pieces(folder: &Path) -> Vec<Piece> {
    let lines = PLAN.lines().take_while(|l| !l.is_empty()).enumerate();
    lines
        .filter_map(|(number, line)| {
            let mut words = line.split(' ');
            Some(Piece {
                address: format!("{SERVER}/{}", words.next()?),
                from: words.next()?.parse().ok()?,
                size: words.next()?.parse().ok()?,
                sha256: words.next()?,
                file: part(folder, number),
            })
        })
        .collect()
}

fn part(folder: &Path, number: usize) -> PathBuf {
    folder.join(format!("scene-{number}.bin"))
}

pub fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("broken model: {what}"))
}

pub fn read_part(folder: &Path, number: usize) -> io::Result<Vec<u8>> {
    fs::read(part(folder, number))
}

/// وزن‌های یکی از دو نیمهٔ مدل
pub struct Weights {
    data: Vec<u8>,
    /// از نام به نوع و جا؛ هر نام به ترتیب نوشته شدن
    places: HashMap<&'static str, Vec<(&'static str, usize, usize)>>,
}

impl Weights {
    pub fn read(folder: &Path, number: usize) -> io::Result<Self> {
        let mut places: HashMap<_, Vec<_>> = HashMap::new();
        for line in PLAN.lines().skip_while(|l| !l.is_empty()).skip(1) {
            let words: Vec<&'static str> = line.split(' ').collect();
            let &[part, name, kind, size, at] = words.as_slice() else {
                return Err(broken(line));
            };
            if part == number.to_string() {
                let number = |n: &str| n.parse().map_err(|_| broken(line));
                let place = (kind, number(size)?, number(at)?);
                places.entry(name).or_default().push(place);
            }
        }
        Ok(Self {
            data: read_part(folder, number)?,
            places,
        })
    }

    fn bytes(&self, name: &str, kind: &str, nth: usize) -> io::Result<&[u8]> {
        let places = self.places.get(name).ok_or_else(|| broken(name))?;
        let mut same = places.iter().filter(|p| p.0 == kind);
        let (_, size, at) = same.nth(nth).ok_or_else(|| broken(name))?;
        self.data.get(*at..at + size).ok_or_else(|| broken(name))
    }

    pub fn floats(&self, name: &str) -> io::Result<Vec<f32>> {
        self.bytes(name, "f16", 0).map(halves)
    }

    /// ماتریس `name` با بایاسی که در `bias` است
    pub fn matrix(&self, name: &str, bias: &str) -> io::Result<Matrix> {
        let packed = self.bytes(&format!("{name}_Q4"), "q4", 0)?;
        let scales = halves(self.bytes(&format!("{name}_Q4"), "scale", 0)?);
        Matrix::new(packed, scales, self.floats(bias)?).ok_or_else(|| broken(name))
    }

    /// ماتریسی که چهاربیتی نشده است و بایاسش کنار خودش آمده
    pub fn plain_matrix(&self, name: &str) -> io::Result<Matrix> {
        let bias = halves(self.bytes(name, "f16", 1)?);
        Matrix::from_floats(&self.floats(name)?, bias).ok_or_else(|| broken(name))
    }
}

fn halves(bytes: &[u8]) -> Vec<f32> {
    let pairs = bytes.as_chunks::<2>().0.iter();
    pairs.map(|b| half(u16::from_le_bytes(*b))).collect()
}

/// عدد اعشاری شانزده‌بیتی
fn half(bits: u16) -> f32 {
    let sign = if bits >> 15 == 1 { -1.0 } else { 1.0 };
    let (power, rest) = (i32::from(bits >> 10 & 31), f32::from(bits & 1023));
    sign * match power {
        0 => rest * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + rest / 1024.0) * 2f32.powi(power - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_are_read() {
        for (bits, value) in [
            (0x3c00, 1.0),
            (0xc000, -2.0),
            (0x3555, 0.333_251_95),
            (0, 0.0),
        ] {
            assert_eq!(half(bits), value);
        }
        assert_eq!(half(1), 2f32.powi(-24));
    }

    #[test]
    fn every_piece_has_a_place_and_no_weight_leaves_its_piece() {
        let pieces = pieces(Path::new("models"));
        assert_eq!(pieces.len(), 4);
        assert!(pieces.iter().all(|p| p.sha256.len() == 64));
        let weights = PLAN.lines().skip(5);
        for line in weights {
            let words: Vec<&str> = line.split(' ').collect();
            let number = |n: usize| words[n].parse::<u64>().unwrap();
            assert!(
                number(3) + number(4) <= pieces[number(0) as usize].size,
                "{line}"
            );
        }
    }
}
