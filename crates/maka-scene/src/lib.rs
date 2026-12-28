//! پیدا کردن صحنهٔ فیلم از روی توصیف، بدون اینترنت.
//!
//! تصویر و جمله هر کدام به یک بردار می‌رسند و هر چه تصویر به جمله نزدیک‌تر باشد، دو بردار
//! به هم نزدیک‌ترند. مدل SigLIP 2 گوگل با مجوز Apache 2.0 است و توصیف باید انگلیسی باشد.

mod matrix;
mod network;
mod sight;
mod weights;
mod words;

use std::io;
use std::path::Path;

use network::{Reader, Viewer};
pub use sight::{Scene, Sight};
use weights::Weights;
pub use weights::{Piece, pieces};
use words::Words;

/// تصویر باید همین اندازه باشد، در هر دو جهت.
pub const SIDE: usize = Viewer::SIDE;

/// بخشی که تصویر را می‌فهمد
pub struct Eye(Viewer);

impl Eye {
    pub fn load(folder: &Path) -> io::Result<Self> {
        Viewer::read(&Weights::read(folder, 0)?).map(Self)
    }

    /// `rgba` چهار بایت برای هر پیکسل دارد؛ اندازهٔ دیگری `None` می‌دهد.
    pub fn look(&self, rgba: &[u8]) -> Option<Vec<f32>> {
        (rgba.len() == SIDE * SIDE * 4).then(|| self.0.look(rgba))
    }
}

/// بخشی که توصیف را می‌فهمد
pub struct Describer {
    words: Words,
    reader: Reader,
}

impl Describer {
    pub fn load(folder: &Path) -> io::Result<Self> {
        Ok(Self {
            words: Words::read(folder)?,
            reader: Reader::read(&Weights::read(folder, 1)?)?,
        })
    }

    pub fn understand(&self, english: &str) -> io::Result<Vec<f32>> {
        Ok(self.reader.understand(self.words.vectors(english)?))
    }
}
