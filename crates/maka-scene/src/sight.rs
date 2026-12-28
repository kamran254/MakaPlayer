//! آنچه از یک فیلم دیده شده است: بردار هر تصویر و زمانش، که برای دفعهٔ بعد هم می‌ماند.

use std::fs;
use std::io;
use std::path::Path;

use crate::weights::broken;

const MARK: &[u8; 8] = b"MAKASEE1";
/// دو جواب نزدیک‌تر از این، بر حسب ثانیه، یک صحنه‌اند.
const APART: f64 = 8.0;

/// یک تصویر دیده‌شده
struct Frame {
    time: f32,
    /// ضریبی که عددهای یک‌بایتی را به اندازهٔ واقعی برمی‌گرداند
    scale: f32,
    values: Vec<i8>,
}

/// صحنهٔ پیدا شده
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scene {
    pub time: f64,
    /// شباهت به توصیف؛ یک یعنی یکی بودن، ولی جواب‌های خوب هم معمولاً حدود ۰٫۱ است.
    pub likeness: f32,
}

/// `visited` می‌گوید کدام یک از زمان‌های برنامه‌ریزی‌شده دیده شده است.
#[derive(Default)]
pub struct Sight {
    visited: Vec<bool>,
    frames: Vec<Frame>,
}

impl Sight {
    pub fn new(count: usize) -> Self {
        Self {
            visited: vec![false; count],
            frames: Vec::new(),
        }
    }

    pub fn count(&self) -> usize {
        self.visited.len()
    }

    pub fn is_visited(&self, index: usize) -> bool {
        self.visited.get(index).copied().unwrap_or(true)
    }

    /// از ۰ تا ۱
    pub fn progress(&self) -> f64 {
        let seen = self.visited.iter().filter(|v| **v).count();
        seen as f64 / self.visited.len().max(1) as f64
    }

    /// تصویر این لحظه پیش‌تر دیده شده است.
    pub fn knows(&self, time: f64) -> bool {
        self.frames.iter().any(|f| f.time == time as f32)
    }

    /// `seen` زمان تصویر و بردار آن است؛ `None` یعنی چیز تازه‌ای دیده نشد.
    pub fn learn(&mut self, index: usize, seen: Option<(f64, &[f32])>) {
        if let Some(visited) = self.visited.get_mut(index) {
            *visited = true;
        }
        let Some((time, vector)) = seen else { return };
        let most = vector.iter().fold(0f32, |most, v| most.max(v.abs()));
        let scale = most.max(f32::MIN_POSITIVE) / 127.0;
        self.frames.push(Frame {
            time: time as f32,
            scale,
            values: vector.iter().map(|v| (v / scale).round() as i8).collect(),
        });
    }

    /// صحنه‌های شبیه به توصیف، از شبیه‌ترین؛ هر صحنه یک بار
    pub fn find(&self, wanted: &[f32], most: usize) -> Vec<Scene> {
        let likeness = |frame: &Frame| {
            let pairs = frame.values.iter().zip(wanted);
            pairs.map(|(a, b)| f32::from(*a) * b).sum::<f32>() * frame.scale
        };
        let mut all: Vec<Scene> = self
            .frames
            .iter()
            .map(|frame| Scene {
                time: f64::from(frame.time),
                likeness: likeness(frame),
            })
            .collect();
        all.sort_by(|a, b| b.likeness.total_cmp(&a.likeness));
        let mut found: Vec<Scene> = Vec::new();
        for scene in all {
            if found.len() == most {
                break;
            }
            if found.iter().all(|f| (f.time - scene.time).abs() > APART) {
                found.push(scene);
            }
        }
        found
    }

    pub fn write(&self, file: &Path) -> io::Result<()> {
        let size = self.frames.first().map_or(0, |f| f.values.len());
        let mut data = MARK.to_vec();
        for number in [self.visited.len(), self.frames.len(), size] {
            data.extend((number as u32).to_le_bytes());
        }
        data.extend(self.visited.iter().map(|v| u8::from(*v)));
        for frame in &self.frames {
            data.extend(frame.time.to_le_bytes());
            data.extend(frame.scale.to_le_bytes());
            data.extend(frame.values.iter().map(|v| v.cast_unsigned()));
        }
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let part = file.with_extension("part");
        fs::write(&part, data)?;
        fs::rename(&part, file)
    }

    pub fn read(file: &Path) -> io::Result<Self> {
        let data = fs::read(file)?;
        Self::parse(&data).ok_or_else(|| broken("sight"))
    }

    fn parse(data: &[u8]) -> Option<Self> {
        let (head, rest) = data.strip_prefix(MARK)?.split_at_checked(12)?;
        let number = |at: usize| Some(u32::from_le_bytes(*head[at..].first_chunk()?) as usize);
        let (count, frames, size) = (number(0)?, number(4)?, number(8)?);
        let (visited, rest) = rest.split_at_checked(count)?;
        if rest.len() != frames.checked_mul(size + 8)? {
            return None;
        }
        let frame = |row: &[u8]| {
            Some(Frame {
                time: f32::from_le_bytes(*row.first_chunk()?),
                scale: f32::from_le_bytes(*row[4..].first_chunk()?),
                values: row[8..].iter().map(|v| v.cast_signed()).collect(),
            })
        };
        Some(Self {
            visited: visited.iter().map(|v| *v != 0).collect(),
            frames: rest
                .chunks_exact(size + 8)
                .map(frame)
                .collect::<Option<_>>()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sight() -> Sight {
        let mut sight = Sight::new(5);
        sight.learn(0, Some((10.0, &[1.0, 0.0])));
        sight.learn(1, Some((14.0, &[0.9, 0.1])));
        sight.learn(2, Some((40.0, &[0.6, 0.8])));
        sight.learn(3, None);
        sight
    }

    #[test]
    fn the_nearest_scene_comes_first_and_each_scene_once() {
        let found = sight().find(&[1.0, 0.0], 9);
        let times: Vec<f64> = found.iter().map(|s| s.time).collect();
        assert_eq!(times, [10.0, 40.0]);
        assert!((found[1].likeness - 0.6).abs() < 0.01);
        assert_eq!(sight().find(&[0.0, 1.0], 1)[0].time, 40.0);
    }

    #[test]
    fn what_was_seen_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("scenes/film.bin");
        sight().write(&file).unwrap();
        let again = Sight::read(&file).unwrap();
        assert_eq!(again.find(&[0.3, 0.7], 9), sight().find(&[0.3, 0.7], 9));
        assert_eq!((again.count(), again.progress()), (5, 0.8));
        assert!(again.knows(14.0) && !again.knows(15.0));
        assert!(again.is_visited(3) && !again.is_visited(4) && again.is_visited(5));
        let data = fs::read(&file).unwrap();
        fs::write(&file, &data[..data.len() - 1]).unwrap();
        assert!(Sight::read(&file).is_err());
        assert!(Sight::parse(b"MAKASEE1").is_none());
    }
}
