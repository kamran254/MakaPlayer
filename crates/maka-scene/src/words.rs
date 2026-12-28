//! شکستن توصیف انگلیسی به واژه‌های مدل.

use std::collections::HashMap;
use std::io;
use std::path::Path;

use crate::network::{Reader, SIZE};
use crate::weights::{broken, read_part};

/// واژه‌های پرکاربرد و شمارهٔ هر کدام، ساختهٔ `tools/build.py`
static WORDS: &[u8] = include_bytes!("../data/words.txt.z");
const END: u32 = 1;
const UNKNOWN: u32 = 3;
const NOTHING: u32 = 0;
/// بخش‌هایی از جدول واژه‌ها که گرفته می‌شود: شمارهٔ بخش، و اولین واژه‌اش
const TABLES: [(usize, u32); 2] = [(2, 0), (3, 235_240)];
/// جدول واژه‌ها با این ضریب و این صفر هشت‌بیتی شده است.
const STEP: f32 = 0.061_708_11;
const ZERO: f32 = 136.0;

pub struct Words {
    numbers: HashMap<&'static str, u32>,
    tables: [Vec<u8>; 2],
}

fn list() -> HashMap<&'static str, u32> {
    let text = miniz_oxide::inflate::decompress_to_vec_zlib(WORDS).unwrap_or_default();
    let text: &'static str = String::from_utf8(text).unwrap_or_default().leak();
    text.lines()
        .filter_map(|l| l.rsplit_once(' '))
        .filter_map(|(word, number)| Some((word, number.parse().ok()?)))
        .collect()
}

/// حرف‌ها دو به دو به هم می‌چسبند؛ جفتی که شمارهٔ کوچک‌تری دارد اول.
fn split(numbers: &HashMap<&'static str, u32>, text: &str) -> Vec<u32> {
    let text = text.trim().to_lowercase().replace(char::is_whitespace, "▁");
    let mut pieces: Vec<&str> = text.split_inclusive(|_| true).collect();
    let mut starts: Vec<usize> = Vec::with_capacity(pieces.len() + 1);
    starts.push(0);
    starts.extend(pieces.iter().scan(0, |at, p| {
        *at += p.len();
        Some(*at)
    }));
    loop {
        let pairs = starts.windows(3).enumerate();
        let known = pairs.filter_map(|(i, w)| Some((*numbers.get(&text[w[0]..w[2]])?, i)));
        let Some((_, first)) = known.min() else { break };
        starts.remove(first + 1);
    }
    pieces.clear();
    pieces.extend(starts.windows(2).map(|w| &text[w[0]..w[1]]));
    let numbers = pieces.iter().map(|p| *numbers.get(p).unwrap_or(&UNKNOWN));
    numbers.collect()
}

impl Words {
    pub fn read(folder: &Path) -> io::Result<Self> {
        let [first, second] = TABLES.map(|(part, _)| read_part(folder, part));
        Ok(Self {
            numbers: list(),
            tables: [first?, second?],
        })
    }

    /// بردار واژه‌های `text`، تا طولی که مدل می‌خواهد
    pub fn vectors(&self, text: &str) -> io::Result<Vec<f32>> {
        let mut words = split(&self.numbers, text);
        words.truncate(Reader::LENGTH - 1);
        words.push(END);
        words.resize(Reader::LENGTH, NOTHING);
        let mut all = Vec::with_capacity(Reader::LENGTH * SIZE);
        for word in words {
            let mut tables = self.tables.iter().zip(TABLES);
            let row = tables.find_map(|(table, (_, first))| {
                let at = word.checked_sub(first)? as usize * SIZE;
                table.get(at..at + SIZE)
            });
            let row = row.ok_or_else(|| broken("words"))?;
            all.extend(row.iter().map(|b| (f32::from(*b) - ZERO) * STEP));
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_match_the_original_tokenizer() {
        let numbers = list();
        assert!(numbers.len() > 60_000);
        // پاسخ توکنایزر خود مدل برای همین جمله‌ها
        for (text, expected) in [
            ("a dragon", &[235_250, 17_219][..]),
            ("Red Car in the Rain", &[854, 1226, 575, 573, 8980]),
            (
                "two people at the dinner table",
                &[9721, 1461, 696, 573, 12279, 3037],
            ),
            ("", &[]),
        ] {
            assert_eq!(split(&numbers, text), expected, "{text}");
        }
    }
}
