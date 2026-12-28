//! نوشتن زیرنویس از روی صدای فیلم، بدون اینترنت.
//!
//! تشخیص گفتار سنگین است و در برنامه‌ای جدا با اولویت کم اجرا می‌شود ([`helper`])، تا نه
//! پخش را کند کند و نه خراب شدنش پخش را ببندد. ترتیب کار با [`Draft`] است: اول جایی که
//! بیننده تماشا می‌کند، بعد بقیهٔ فیلم.

mod draft;
pub mod helper;
mod split;
mod tidy;

pub use draft::{Draft, Stage, write};
pub use helper::Helper;

/// نمونه در ثانیه، تک‌کاناله
pub const RATE: usize = 16_000;

/// این پردازنده دستورهای لازم را دارد؛ همهٔ پردازنده‌های اینتل از ۲۰۱۳ و AMD از ۲۰۱۵ دارند.
pub fn is_possible() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::is_x86_feature_detected as has;
        has!("avx2") && has!("fma") && has!("f16c") && has!("bmi2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    true
}

/// مدل‌های تشخیص گفتار؛ بیننده یکی را انتخاب می‌کند و همان یک بار دانلود می‌شود.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Quick,
    Careful,
}

impl Model {
    pub fn from_key(key: &str) -> Self {
        if key == Self::Careful.key() {
            Self::Careful
        } else {
            Self::Quick
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Careful => "careful",
        }
    }

    pub fn file_name(self) -> &'static str {
        match self {
            Self::Quick => "ggml-small-q5_1.bin",
            Self::Careful => "ggml-large-v3-turbo-q5_0.bin",
        }
    }

    pub fn address(self) -> String {
        format!(
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{}",
            self.file_name()
        )
    }

    /// اندازهٔ دقیق فایل، به بایت
    pub fn size(self) -> u64 {
        match self {
            Self::Quick => 190_085_487,
            Self::Careful => 574_041_195,
        }
    }
}
