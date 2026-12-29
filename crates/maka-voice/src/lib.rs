//! خواندن متن فارسی با صدا، بدون اینترنت.
//!
//! مدل Pocket TTS فارسی با مجوز MIT است. متن اول به خلاصه‌ای از صدا می‌رسد و خلاصه به خود صدا.

mod chance;
mod layers;
mod plan;
mod sound;
mod speech;
mod text;
mod weights;

use std::io;
use std::path::Path;

use chance::Chance;
use layers::Memory;
pub use maka_matrix::is_fast;
pub use plan::{Reel, Turn, finish, key, pitch, turns};
use sound::Sound;
use speech::{Said, Speech};
use text::Words;
use weights::Weights;
pub use weights::{Piece, pieces};

/// نمونه در هر ثانیه از صدای ساخته‌شده
pub const RATE: u32 = 24_000;
/// بلندتر از این را مدل گاهی تمام نمی‌کند.
const MOST: usize = 18;
/// تنوع گفتار
const HEAT: f32 = 0.3;
/// نمونه در هر قدم گفتار
const STEP: usize = 1920;
/// سکوت میان دو تکه از یک متن، به ثانیه
const PAUSE: f32 = 0.12;

/// متن تا این تعداد تکه بدون آغاز آماده درست گفته نمی‌شود.
const BRIEF: usize = 10;
/// جمله‌ای که از پیش گفته شده است؛ حرف کوتاه دنبال آن می‌آید و مدل وسط حرف زدن است.
const LEAD: &str = "من فقط می‌خوام حقیقت رو بدونم.";

/// گوینده
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Speaker {
    #[default]
    Man,
    Woman,
}

impl Speaker {
    /// خلاصهٔ چند ثانیه گفتار ساختگی که صدای گوینده از آن می‌آید
    fn sample(self) -> &'static [u8] {
        match self {
            Self::Man => include_bytes!("../data/man.f32"),
            Self::Woman => include_bytes!("../data/woman.f32"),
        }
    }

    /// قدم‌های گفتن [`LEAD`] با همین صدا، که یک بار از خود مدل گرفته شده است
    fn lead(self) -> &'static [u8] {
        match self {
            Self::Man => include_bytes!("../data/man-lead.f32"),
            Self::Woman => include_bytes!("../data/woman-lead.f32"),
        }
    }
}

pub struct Voice {
    words: Words,
    speech: Speech,
    sound: Sound,
    man: Vec<Memory>,
    woman: Vec<Memory>,
}

impl Voice {
    pub fn load(folder: &Path) -> io::Result<Self> {
        let weights = Weights::read(folder)?;
        let speech = Speech::read(&weights)?;
        let hear = |who: Speaker| fast(|| speech.hear(&weights::numbers(who.sample())));
        Ok(Self {
            words: Words::new(),
            man: hear(Speaker::Man),
            woman: hear(Speaker::Woman),
            sound: Sound::read(&weights)?,
            speech,
        })
    }

    /// `text` را می‌خواند؛ متنی که حرف فارسی ندارد صدایی هم ندارد.
    pub fn say(&self, text: &str, who: Speaker) -> Vec<f32> {
        let mut out: Vec<f32> = Vec::new();
        for part in text::chunks(&self.words, &text::tidy(text), MOST) {
            if !out.is_empty() {
                out.resize(out.len() + (PAUSE * RATE as f32) as usize, 0.0);
            }
            out.extend(self.sentence(&text::end(&part), who, 0));
        }
        out
    }

    /// گاهی مدل حرفش را تمام نمی‌کند؛ بار دیگر می‌گوید و اگر باز نشد نصف‌نصف.
    fn sentence(&self, text: &str, who: Speaker, depth: u32) -> Vec<f32> {
        const TRIES: u64 = 3;
        let mut words = self.words.split(text);
        let most = speech::longest(words.len());
        let lead = if words.len() <= BRIEF {
            words = self.words.split(&format!("{LEAD} {text}"));
            weights::numbers(who.lead())
        } else {
            Vec::new()
        };
        let mut best: Option<Said> = None;
        for seed in 0..TRIES {
            let said = self.try_once(&words, &lead, most, who, HEAT, seed);
            if best
                .as_ref()
                .is_none_or(|b| said.frames.len() < b.frames.len())
                || said.is_finished
            {
                best = Some(said);
            }
            if best.as_ref().is_some_and(|b| b.is_finished) {
                break;
            }
        }
        let Some(best) = best else { return Vec::new() };
        let halves: Vec<&str> = text.split(' ').collect();
        if !best.is_finished && depth < 2 && halves.len() > 3 {
            let (a, b) = halves.split_at(halves.len() / 2);
            let mut out = self.sentence(&text::end(&a.join(" ")), who, depth + 1);
            out.extend(self.sentence(&b.join(" "), who, depth + 1));
            return out;
        }
        // کمی از آغاز آماده هم خوانده می‌شود تا صدا از وسط راه بیفتد، نه از سکوت.
        const RUN: usize = 5 * speech::FRAME;
        let near = &lead[lead.len().saturating_sub(RUN)..];
        self.play(&[near, &best.frames].concat(), near.len() / speech::FRAME)
    }

    fn try_once(
        &self,
        words: &[u32],
        given: &[f32],
        most: usize,
        who: Speaker,
        heat: f32,
        seed: u64,
    ) -> Said {
        let memory = match who {
            Speaker::Man => &self.man,
            Speaker::Woman => &self.woman,
        };
        fast(|| {
            self.speech
                .say(memory, words, given, most, heat, &mut Chance::new(seed + 1))
        })
    }

    /// `skip` قدم اول شنیده نمی‌شود.
    fn play(&self, frames: &[f32], skip: usize) -> Vec<f32> {
        /// چند نمونهٔ اول با یک تق کوتاه شروع می‌شود.
        const SOFT: usize = RATE as usize / 200;
        let mut sound = fast(|| self.sound.play(frames));
        sound.drain(..(skip * STEP).min(sound.len()));
        for (i, v) in sound.iter_mut().take(SOFT).enumerate() {
            *v *= i as f32 / SOFT as f32;
        }
        sound
    }
}

/// `work` را با دستورهای تازهٔ پردازنده می‌سازد، اگر آن‌ها را بشناسد.
#[inline(always)]
fn fast<T>(work: impl FnOnce() -> T) -> T {
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx2,fma")]
        fn new<T>(work: impl FnOnce() -> T) -> T {
            work()
        }
        if maka_matrix::is_fast() {
            // SAFETY: همین حالا دیدیم که پردازنده این دستورها را دارد.
            return unsafe { new(work) };
        }
    }
    work()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// همان عددهایی که برنامهٔ اصلی مدل می‌سازد. مدل بزرگ است و کنار کد نیست.
    #[test]
    #[ignore = "به پوشهٔ مدل در MAKA_VOICE و خروجی برنامهٔ اصلی در MAKA_VOICE_REF نیاز دارد"]
    fn sounds_like_the_original() {
        let folder = |name| std::env::var_os(name).map(std::path::PathBuf::from);
        let (model, wanted) = (folder("MAKA_VOICE"), folder("MAKA_VOICE_REF"));
        let (model, wanted) = (model.unwrap(), wanted.unwrap());
        let read = |name| weights::numbers(&std::fs::read(wanted.join(name)).unwrap());
        let voice = Voice::load(&model).unwrap();
        let words = voice.words.split("سلام، حالت چطوره؟ خیلی وقته ندیدمت.");
        let said = voice.try_once(&words, &[], 200, Speaker::Man, 0.0, 0);
        let clean = |a: &[f32], b: &[f32]| {
            let off: f32 = a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum();
            10.0 * (b.iter().map(|v| v * v).sum::<f32>() / off).log10()
        };
        let frames = read("latents.f32");
        println!("{} {}", said.frames.len(), frames.len());
        println!("frames {:?}", clean(&said.frames[..64], &frames[..64]));
        let start = std::time::Instant::now();
        let sound = voice.play(&frames, 0);
        println!("play {:?}", start.elapsed());
        let start = std::time::Instant::now();
        voice.try_once(&words, &[], 200, Speaker::Man, 0.0, 0);
        println!("think {:?}", start.elapsed());
        let real = read("audio.f32");
        println!("sound {}", clean(&sound, &real));
        assert_eq!(sound.len(), real.len());
        assert!(clean(&sound, &real) > 30.0);
        assert!(clean(&said.frames[..64], &frames[..64]) > 30.0);
    }
}
