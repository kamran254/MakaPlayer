//! نگه داشتن شناخت هر فیلم (تصویر صحنه‌ها، بلندی صدا و جای گفتار)، تا بار بعد نقشه همان
//! لحظه آماده باشد و پردازنده دوباره خرج آن نشود.
//!
//! کار نیمه‌تمام هم نگه داشته می‌شود: صحنه‌های دیده‌شده دوباره دیده نمی‌شوند.

use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::SystemTime;

use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, ImageFormat, ImageReader};
use maka_player::{Analysis, Finding, Known, Thumbnail};
use maka_settings::default_settings_path;
use slint::{Rgba8Pixel, SharedPixelBuffer};

use crate::app;
use crate::film::SCENES;
use crate::web::is_web;
use crate::window::PlayerWindow;

const MAGIC: &[u8; 8] = b"MAKAST01";
/// حدود صد فیلم؛ بعد از آن، فیلمی که از همه دیرتر باز شده کنار می‌رود.
const LARGEST: u64 = 250_000_000;
const QUALITY: u8 = 78;

pub fn folder() -> PathBuf {
    default_settings_path().with_file_name("studies")
}

/// آنچه از یک فیلم روی دیسک می‌رود
#[derive(Default)]
struct Study {
    count: usize,
    pictures: Vec<(usize, SharedPixelBuffer<Rgba8Pixel>)>,
    /// دسی‌بل و فاصلهٔ زمانی عددها
    loudness: Vec<f32>,
    step: f64,
    /// احتمال گفتار
    speech: Vec<f32>,
    speech_step: f64,
    /// صدا تا آخر شنیده شده است؛ شنیدن نیمه‌تمام از اول شروع می‌شود و نوشته نمی‌شود.
    heard: bool,
}

impl Study {
    fn write(&self) -> io::Result<Vec<u8>> {
        let mut data = MAGIC.to_vec();
        let number = |data: &mut Vec<u8>, n: usize| data.extend((n as u32).to_le_bytes());
        number(&mut data, self.count);
        number(&mut data, self.pictures.len());
        for (index, picture) in &self.pictures {
            let pixels: Vec<u8> = picture
                .as_slice()
                .iter()
                .flat_map(|p| [p.r, p.g, p.b])
                .collect();
            let mut jpeg = Vec::new();
            JpegEncoder::new_with_quality(&mut jpeg, QUALITY)
                .encode(
                    &pixels,
                    picture.width(),
                    picture.height(),
                    ExtendedColorType::Rgb8,
                )
                .map_err(io::Error::other)?;
            number(&mut data, *index);
            number(&mut data, jpeg.len());
            data.extend(jpeg);
        }
        data.push(u8::from(self.heard));
        if self.heard {
            data.extend(self.step.to_le_bytes());
            number(&mut data, self.loudness.len());
            let level = |d: &f32| (d * 100.0).clamp(-32000.0, 32000.0) as i16;
            data.extend(self.loudness.iter().flat_map(|d| level(d).to_le_bytes()));
            data.extend(self.speech_step.to_le_bytes());
            number(&mut data, self.speech.len());
            data.extend(self.speech.iter().map(|c| (c * 255.0).round() as u8));
        }
        Ok(data)
    }
}

/// خواندن تکه‌تکهٔ فایل؛ فایل بریده یا خراب `None` می‌دهد، نه خطا.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, size: usize) -> Option<&'a [u8]> {
        let (part, rest) = self.0.split_at_checked(size)?;
        self.0 = rest;
        Some(part)
    }

    fn number(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }

    fn float(&mut self) -> Option<f64> {
        let value = f64::from_le_bytes(self.take(8)?.try_into().ok()?);
        (value > 0.0 && value.is_finite()).then_some(value)
    }
}

fn picture(jpeg: &[u8]) -> Option<Thumbnail> {
    let reader = ImageReader::with_format(Cursor::new(jpeg), ImageFormat::Jpeg);
    let image = reader.decode().ok()?.into_rgba8();
    (image.width() <= 1000 && image.height() <= 1000).then(|| Thumbnail {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

/// یافته‌های نگه‌داشته، به همان شکلی که تحلیل می‌گوید؛ خروجی، آن چیزی است که دیگر لازم نیست.
fn read(data: &[u8], count: usize, mut tell: impl FnMut(Finding)) -> Option<Known> {
    let mut known = Known::default();
    let mut data = Bytes(data);
    if data.take(MAGIC.len())? != MAGIC || data.number()? != count {
        return None;
    }
    for _ in 0..data.number()? {
        let index = data.number()?;
        let size = data.number()?;
        let image = picture(data.take(size)?)?;
        if index < count && known.frames.insert(index) {
            tell(Finding::Frame {
                index,
                count,
                image,
            });
        }
    }
    if data.take(1)? == [1] {
        let step = data.float()?;
        let size = data.number()?;
        let levels = data.take(size.checked_mul(2)?)?.as_chunks::<2>().0;
        let decibels: Vec<f32> = levels
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 100.0)
            .collect();
        let speech_step = data.float()?;
        let size = data.number()?;
        let chances = data.take(size)?.iter().map(|c| f32::from(*c) / 255.0);
        let chances: Vec<f32> = chances.collect();
        known.sound = true;
        if !decibels.is_empty() {
            tell(Finding::Loudness {
                from: 0.0,
                step,
                decibels,
            });
        }
        if !chances.is_empty() {
            tell(Finding::Speech {
                step: speech_step,
                chances,
            });
        }
        tell(Finding::AllHeard);
    }
    Some(known)
}

/// نوشتن در فایل موقت و بعد جابه‌جایی، تا بسته شدن برنامه وسط کار چیزی را خراب نکند.
fn store(file: &Path, study: &Study) -> io::Result<()> {
    let folder = file.parent().unwrap_or(Path::new(""));
    fs::create_dir_all(folder)?;
    let part = file.with_extension("part");
    fs::write(&part, study.write()?)?;
    fs::rename(&part, file)?;
    make_room(folder, LARGEST)
}

fn make_room(folder: &Path, largest: u64) -> io::Result<()> {
    let mut files: Vec<(SystemTime, u64, PathBuf)> = fs::read_dir(folder)?
        .flatten()
        .filter_map(|f| {
            let about = f.metadata().ok()?;
            Some((about.modified().ok()?, about.len(), f.path()))
        })
        .collect();
    files.sort();
    let mut all: u64 = files.iter().map(|f| f.1).sum();
    for (_, size, path) in files {
        if all <= largest {
            break;
        }
        fs::remove_file(path)?;
        all -= size;
    }
    Ok(())
}

/// کارهای ذخیرهٔ نیمه‌تمام؛ برنامه پیش از بسته شدن منتظرشان می‌ماند.
static WRITERS: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

pub fn finish_writing() {
    let writers = WRITERS.lock().map(|mut w| std::mem::take(&mut *w));
    for writer in writers.unwrap_or_default() {
        let _ = writer.join();
    }
}

impl PlayerWindow {
    fn study_file(&self) -> Option<PathBuf> {
        let mark = app::mark(&self.address.borrow());
        (!mark.is_empty()).then(|| folder().join(format!("{mark}.bin")))
    }

    /// فیلم روی دیسک در پس‌زمینه دیده و شنیده می‌شود؛ فیلم وب دوباره دانلود نمی‌شود.
    pub fn study(&self) {
        let address = self.address.borrow().clone();
        if is_web(&address) || self.studied.replace(true) {
            return;
        }
        let (id, generation) = (self.id, self.generation.get());
        let file = self.study_file();
        // باز کردن سیصد تصویر کوچک هم کار نخ رابط نیست.
        std::thread::spawn(move || {
            let tell = move |fresh: bool| {
                move |finding: Finding| {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(this) = app::window(id)
                            && this.generation.get() == generation
                        {
                            this.learn(finding, fresh);
                        }
                    });
                }
            };
            let known = file.and_then(|file| {
                let data = fs::read(&file).ok()?;
                let known = read(&data, SCENES, tell(false))?;
                // برای این که فیلم‌های تازه‌دیده آخر از همه کنار بروند
                if let Ok(file) = fs::OpenOptions::new().append(true).open(&file) {
                    let _ = file.set_modified(SystemTime::now());
                }
                Some(known)
            });
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(this) = app::window(id)
                    && this.generation.get() == generation
                {
                    let known = known.unwrap_or_default();
                    let analysis = Analysis::start(Path::new(&address), SCENES, known, tell(true));
                    this.analysis.replace(Some(analysis));
                }
            });
        });
    }

    fn learn(&self, finding: Finding, fresh: bool) {
        // صدای نیمه‌شنیده ذخیره نمی‌شود، پس خبرش هم ذخیره لازم ندارد.
        let worth = matches!(finding, Finding::Frame { .. } | Finding::AllHeard);
        if fresh && worth {
            self.unsaved.set(true);
        }
        match finding {
            Finding::Speech { step, chances } => self.learn_speech(step, chances),
            Finding::AllHeard => self.all_heard(),
            other => self.film.borrow_mut().learn(other),
        }
        self.redraw_map();
    }

    /// در هر تیک؛ همین که کار تمام شد نوشته می‌شود.
    pub fn watch_study(&self) {
        let finished = self
            .analysis
            .borrow()
            .as_ref()
            .is_some_and(Analysis::is_finished);
        if finished {
            self.keep_study();
        }
    }

    pub fn keep_study(&self) {
        if !self.unsaved.replace(false) {
            return;
        }
        let Some(file) = self.study_file() else {
            return;
        };
        let study = {
            let film = self.film.borrow();
            let (loudness, step) = film.loudness();
            self.with_speech(|speech, speech_step| Study {
                count: SCENES,
                pictures: film.pictures(),
                loudness: loudness.to_vec(),
                step: step.max(0.001),
                speech: speech.to_vec(),
                speech_step: speech_step.max(0.001),
                heard: self.has_heard_all(),
            })
        };
        let writer = std::thread::spawn(move || {
            if let Err(e) = store(&file, &study) {
                eprintln!("study: {e}");
            }
        });
        if let Ok(mut writers) = WRITERS.lock() {
            writers.retain(|w| !w.is_finished());
            writers.push(writer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn study() -> Study {
        let mut picture = SharedPixelBuffer::<Rgba8Pixel>::new(240, 135);
        for (i, p) in picture.make_mut_slice().iter_mut().enumerate() {
            *p = Rgba8Pixel::new((i % 240) as u8, 90, 40, 255);
        }
        Study {
            count: 4,
            pictures: vec![(0, picture.clone()), (2, picture)],
            loudness: vec![-12.5, -40.0, -90.0],
            step: 0.5,
            speech: vec![0.0, 1.0, 0.5],
            speech_step: 0.032,
            heard: true,
        }
    }

    fn findings(data: &[u8]) -> (Option<Known>, Vec<Finding>) {
        let mut all = Vec::new();
        let known = read(data, 4, |f| all.push(f));
        (known, all)
    }

    #[test]
    fn what_was_learned_comes_back() {
        let (known, all) = findings(&study().write().unwrap());
        let known = known.unwrap();
        assert!(known.sound && known.frames.iter().eq(&[0, 2]));
        let Finding::Frame { image, index, .. } = &all[1] else {
            panic!("{all:?}")
        };
        assert_eq!((*index, image.width, image.height), (2, 240, 135));
        let pixel = &image.rgba[(60 * 240 + 100) * 4..][..4];
        for (seen, real) in pixel.iter().zip([100, 90, 40, 255]) {
            assert!(seen.abs_diff(real) < 8, "{pixel:?}");
        }
        let Finding::Loudness { decibels, step, .. } = &all[2] else {
            panic!("{all:?}")
        };
        assert_eq!(
            (decibels.as_slice(), *step),
            (&[-12.5, -40.0, -90.0][..], 0.5)
        );
        assert_eq!(all.last(), Some(&Finding::AllHeard));
    }

    #[test]
    fn unfinished_sound_is_heard_again() {
        let half = Study {
            heard: false,
            ..study()
        };
        let (known, all) = findings(&half.write().unwrap());
        assert!(!known.unwrap().sound);
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn a_broken_file_is_refused() {
        let data = study().write().unwrap();
        for size in [0, 5, 13, 40, data.len() - 1] {
            assert!(findings(&data[..size]).0.is_none(), "{size}");
        }
        assert!(read(&data, 5, |_| ()).is_none());
    }

    #[test]
    fn the_oldest_films_make_room() {
        let folder = tempfile::tempdir().unwrap();
        for (i, name) in ["old", "middle", "new"].iter().enumerate() {
            let path = folder.path().join(name);
            fs::write(&path, [0; 100]).unwrap();
            let time = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1000 + i as u64);
            let file = fs::OpenOptions::new().append(true).open(path).unwrap();
            file.set_modified(time).unwrap();
        }
        make_room(folder.path(), 210).unwrap();
        assert!(!folder.path().join("old").exists() && folder.path().join("middle").exists());
    }
}
