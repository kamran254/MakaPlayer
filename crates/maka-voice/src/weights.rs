//! وزن‌های مدل روی دیسک، و جای هر کدام.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use maka_matrix::Matrix;

const ADDRESS: &str = "https://huggingface.co/mehdi-hf/pocket-tts-farsi/resolve/9a6600f1c5125431ebb1a6d0adbaab18bf1f3eaa/model.safetensors";

/// دو بخش لازم فایل. میانشان بخشی است که صدای تازه را می‌شنود و این‌جا به کار نمی‌آید.
const PARTS: [(u64, u64, &str); 2] = [
    (
        0,
        398_906_144,
        "d99c9fd3b56394096ac79d72de7d26b422eda017fd400207f127934b3a98c257",
    ),
    (
        437_902_240,
        131_072,
        "1a70075beb96841bb447924ff766f68574b8476dfe323c00876cec24177b6cc4",
    ),
];

/// بخشی از یک فایل روی اینترنت که باید در `file` بنشیند
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub address: &'static str,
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
    let numbered = PARTS.iter().enumerate();
    numbered
        .map(|(number, (from, size, sha256))| Piece {
            address: ADDRESS,
            from: *from,
            size: *size,
            sha256,
            file: folder.join(format!("voice-{number}.bin")),
        })
        .collect()
}

pub fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("broken voice: {what}"))
}

/// نوشتهٔ کوتاه اول فایل که جای هر وزن را می‌گوید، از نام به شروع و پایان.
fn places(head: &str) -> Option<HashMap<String, (usize, usize)>> {
    let mut places = HashMap::new();
    for item in head.split("},").filter(|i| i.contains("\"data_offsets\"")) {
        let name = item.trim_start_matches(['{', ' ', ',']).split('"').nth(1)?;
        let (_, rest) = item.split_once("\"data_offsets\"")?;
        let numbers = rest.split_once('[')?.1.split_once(']')?.0;
        let (from, to) = numbers.split_once(',')?;
        places.insert(
            name.to_owned(),
            (from.trim().parse().ok()?, to.trim().parse().ok()?),
        );
    }
    Some(places)
}

pub struct Weights {
    parts: Vec<(usize, Vec<u8>)>,
    places: HashMap<String, (usize, usize)>,
    body: usize,
}

impl Weights {
    pub fn read(folder: &Path) -> io::Result<Self> {
        let mut parts = Vec::new();
        for piece in pieces(folder) {
            let from = usize::try_from(piece.from).map_err(io::Error::other)?;
            parts.push((from, fs::read(piece.file)?));
        }
        let first: &[u8] = &parts[0].1;
        let (size, rest) = first
            .split_first_chunk::<8>()
            .ok_or_else(|| broken("size"))?;
        let size = usize::try_from(u64::from_le_bytes(*size)).map_err(io::Error::other)?;
        let head = rest.get(..size).ok_or_else(|| broken("head"))?;
        let head = std::str::from_utf8(head).map_err(|_| broken("head"))?;
        let places = places(head).ok_or_else(|| broken("head"))?;
        Ok(Self {
            parts,
            places,
            body: 8 + size,
        })
    }

    /// عددهای `name`؛ اگر شمارشان `count` نباشد فایل خراب است.
    pub fn floats(&self, name: &str, count: usize) -> io::Result<Vec<f32>> {
        let (from, to) = self.places.get(name).ok_or_else(|| broken(name))?;
        let (from, to) = (self.body + from, self.body + to);
        let bytes = self.parts.iter().find_map(|(start, data)| {
            let from = from.checked_sub(*start)?;
            data.get(from..to.checked_sub(*start)?)
        });
        let bytes = bytes.filter(|b| b.len() == count * 4);
        let bytes = bytes.ok_or_else(|| broken(name))?;
        Ok(numbers(bytes))
    }

    /// ماتریسی که `inputs` عدد می‌گیرد و `outputs` عدد می‌دهد
    pub fn matrix(&self, name: &str, inputs: usize, outputs: usize) -> io::Result<Matrix> {
        let bias = format!("{name}.bias");
        let bias = if self.places.contains_key(&bias) {
            self.floats(&bias, outputs)?
        } else {
            vec![0.0; outputs]
        };
        let weights = self.floats(&format!("{name}.weight"), inputs * outputs)?;
        Matrix::from_floats(&weights, bias).ok_or_else(|| broken(name))
    }
}

pub fn numbers(bytes: &[u8]) -> Vec<f32> {
    let fours = bytes.as_chunks::<4>().0.iter();
    fours.map(|b| f32::from_le_bytes(*b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_head_of_the_file_tells_where_each_weight_is() {
        let head = r#"{"__metadata__":{"format":"pt"},"a.weight":{"dtype":"F32","shape":[2,3],"data_offsets":[0,24]},"b":{"dtype":"F32","shape":[1],"data_offsets":[24,28]}}"#;
        let places = places(head).unwrap();
        assert_eq!(places["a.weight"], (0, 24));
        assert_eq!(places["b"], (24, 28));
        assert_eq!(places.len(), 2);
    }

    #[test]
    fn a_half_downloaded_piece_only_misses_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let piece = &pieces(folder.path())[1];
        assert_eq!(piece.missing(), piece.size);
        fs::write(piece.file.with_extension("part"), [0; 100]).unwrap();
        assert_eq!(piece.missing(), piece.size - 100);
    }
}
