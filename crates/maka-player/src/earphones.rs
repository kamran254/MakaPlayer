//! صدای فیلم برای شنیدن در جای دیگر، مثلاً هدفون گوشی.
//!
//! پخش اصلی دست نمی‌خورد: برای هر صدایی که خواسته شود یک نمونهٔ جدا از mpv از همان
//! ثانیه شروع می‌کند، کمی جلوتر از شنونده می‌خواند و صبر می‌کند. به همین خاطر دو نفر
//! می‌توانند یک فیلم را هم‌زمان به دو زبان بشنوند.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::analysis::{Heard, Reader, Scratch};

/// نمونه در ثانیه
pub const SOUND_RATE: u32 = 48_000;
/// دو کانال، هر کدام دو بایت
const FRAME: u64 = 4;
const BYTES_PER_SECOND: f64 = SOUND_RATE as f64 * FRAME as f64;
/// خواننده بیش از این از شنونده جلو نمی‌افتد.
const AHEAD: f64 = 15.0;
/// درخواستی که از این دورتر است، از نو باز کردن فایل زودتر به آن می‌رسد.
const REACH: f64 = 5.0;
/// فایل موقت بزرگ‌تر از این نمی‌شود؛ ادامه‌اش را خوانندهٔ تازه‌ای می‌نویسد.
const LONGEST: f64 = 600.0;
const UNUSED: Duration = Duration::from_secs(20);
const PATIENCE: Duration = Duration::from_secs(3);
const MOST_READERS: usize = 4;

/// صدایی که خواسته شده است.
#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    /// خود فیلم، یا فایل صدای جدا
    pub file: String,
    pub track: i64,
    /// سرعت پخش؛ زیر و بمی صدا مثل پخش اصلی ثابت می‌ماند.
    pub speed: f64,
}

/// همهٔ خواننده‌های در حال کار؛ از هر نخی قابل استفاده است.
#[derive(Default)]
pub struct Earphones {
    readers: Mutex<Vec<Arc<Tap>>>,
}

struct Tap {
    voice: Voice,
    start: f64,
    scratch: Scratch,
    progress: Mutex<Progress>,
    stop: AtomicBool,
}

struct Progress {
    written: u64,
    /// دورترین بایتی که تا حالا خواسته شده است
    wanted: u64,
    used: Instant,
    ended: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Earphones {
    /// `seconds` ثانیه صدا که از ثانیهٔ `at` فیلم شروع می‌شود: ۱۶ بیتی، دو کانال، 48 kHz.
    ///
    /// تا آماده شدن صدا منتظر می‌ماند. بعد از پایان فیلم سکوت است و `None` یعنی صدا خوانده نشد.
    pub fn read(&self, voice: &Voice, at: f64, seconds: f64) -> Option<Vec<u8>> {
        let tap = self.tap(voice, at, seconds);
        let from = ((at - tap.start) / voice.speed * f64::from(SOUND_RATE)).round() as u64 * FRAME;
        let length = (seconds * f64::from(SOUND_RATE)).round() as u64 * FRAME;
        tap.read(from, length)
    }

    /// تمام کردن همهٔ خواننده‌ها؛ کمی منتظر می‌ماند تا فایل‌های موقت پاک شوند.
    pub fn close(&self) {
        let readers = std::mem::take(&mut *lock(&self.readers));
        for tap in &readers {
            tap.leave();
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        // نخ خواننده آخرین کسی است که جز این فهرست تکه را دارد.
        while readers.iter().any(|t| Arc::strong_count(t) > 1) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn tap(&self, voice: &Voice, at: f64, seconds: f64) -> Arc<Tap> {
        let mut readers = lock(&self.readers);
        readers.retain(|t| !t.stop.load(Ordering::Relaxed));
        let near = readers.iter().filter(|t| {
            t.voice == *voice && t.start <= at + 1e-6 && at <= t.reached() + REACH * voice.speed
        });
        // تازه‌ترین خواننده‌ای که این لحظه را دارد.
        let found = near.max_by(|a, b| a.start.total_cmp(&b.start)).cloned();
        let Some(found) = found else {
            if readers.len() >= MOST_READERS {
                let oldest = (0..readers.len()).min_by_key(|i| lock(&readers[*i].progress).used);
                readers.remove(oldest.unwrap_or(0)).leave();
            }
            let tap = Tap::start(voice.clone(), at);
            readers.push(tap.clone());
            return tap;
        };
        if (at - found.start) / voice.speed > LONGEST {
            // ادامه از همان جایی باز می‌شود که این تکه تمام می‌شود؛ شنونده وصله را نمی‌شنود.
            let next = at + seconds * voice.speed;
            if !readers
                .iter()
                .any(|t| t.voice == *voice && t.start > found.start)
            {
                readers.push(Tap::start(voice.clone(), next));
            }
        }
        found
    }
}

impl Drop for Earphones {
    fn drop(&mut self) {
        self.close();
    }
}

impl Tap {
    fn start(voice: Voice, start: f64) -> Arc<Self> {
        let tap = Arc::new(Self {
            voice,
            start,
            scratch: Scratch::new(),
            progress: Mutex::new(Progress {
                written: 0,
                wanted: 0,
                used: Instant::now(),
                ended: false,
            }),
            stop: AtomicBool::new(false),
        });
        let worker = tap.clone();
        thread::spawn(move || {
            if let Err(reason) = worker.work() {
                eprintln!("earphones: {reason}");
            }
            worker.leave();
        });
        tap
    }

    fn leave(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// ثانیه‌ای از فیلم که تا آن خوانده شده است
    fn reached(&self) -> f64 {
        let progress = lock(&self.progress);
        if progress.ended {
            return f64::INFINITY;
        }
        self.start + progress.written as f64 / BYTES_PER_SECOND * self.voice.speed
    }

    fn work(&self) -> Result<(), String> {
        let target = self.scratch.0.to_str().ok_or("temp path is not UTF-8")?;
        let (start, track, speed) = (
            self.start.to_string(),
            self.voice.track.to_string(),
            self.voice.speed.to_string(),
        );
        let reader = Reader::new(&[
            ("vid", "no"),
            ("ao", "pcm"),
            ("ao-pcm-file", target),
            ("ao-pcm-waveheader", "no"),
            ("audio-channels", "stereo"),
            ("audio-samplerate", "48000"),
            ("audio-format", "s16"),
            ("untimed", "yes"),
            // با پایان فیلم، آخر فایل هم نوشته شود.
            ("gapless-audio", "no"),
            ("hr-seek", "yes"),
            ("start", &start),
            ("aid", &track),
            ("speed", &speed),
        ])?;
        reader.open(Path::new(&self.voice.file))?;
        let ahead = (AHEAD * BYTES_PER_SECOND) as u64;
        let mut waiting = false;
        while !self.stop.load(Ordering::Relaxed) {
            let mut ended = false;
            match reader.listen(0.02, &mut 0.0) {
                Heard::Ended => ended = true,
                Heard::Failed(reason) => return Err(reason),
                _ => {}
            }
            let written = std::fs::metadata(&self.scratch.0).map_or(0, |m| m.len());
            let mut progress = lock(&self.progress);
            progress.written = written;
            progress.ended |= ended;
            if progress.used.elapsed() > UNUSED {
                return Ok(());
            }
            let enough = written > progress.wanted + ahead;
            drop(progress);
            if enough != waiting {
                waiting = enough;
                reader.command(&["set", "pause", if enough { "yes" } else { "no" }])?;
            }
        }
        Ok(())
    }

    fn read(&self, from: u64, length: u64) -> Option<Vec<u8>> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let mut progress = lock(&self.progress);
            progress.used = Instant::now();
            progress.wanted = progress.wanted.max(from + length);
            let (written, ended) = (progress.written, progress.ended);
            drop(progress);
            if written >= from + length || ended {
                break;
            }
            if self.stop.load(Ordering::Relaxed) || Instant::now() > deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let mut sound = Vec::with_capacity(length as usize);
        if let Ok(mut file) = File::open(&self.scratch.0) {
            file.seek(SeekFrom::Start(from)).ok()?;
            file.take(length).read_to_end(&mut sound).ok()?;
        }
        sound.resize(length as usize, 0);
        Some(sound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// هر نمونه شمارهٔ خودش است، پس جای هر تکه بی‌ابهام معلوم می‌شود.
    fn counting_film(folder: &Path, seconds: u32) -> String {
        let samples: Vec<u8> = (0..SOUND_RATE * seconds)
            .flat_map(|i| {
                let (low, high) = ((i % 30_000) as i16, (i / 30_000) as i16);
                [low.to_le_bytes(), high.to_le_bytes()].concat()
            })
            .collect();
        film(folder, &samples)
    }

    fn film(folder: &Path, samples: &[u8]) -> String {
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + samples.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        wav.extend(SOUND_RATE.to_le_bytes());
        wav.extend((SOUND_RATE * 4).to_le_bytes());
        wav.extend(b"\x04\0\x10\0data");
        wav.extend((samples.len() as u32).to_le_bytes());
        wav.extend(samples);
        let file = folder.join("count.wav");
        std::fs::write(&file, wav).unwrap();
        file.to_str().unwrap().to_owned()
    }

    fn first(sound: &[u8]) -> i64 {
        let part = |i| i64::from(i16::from_le_bytes([sound[i], sound[i + 1]]));
        part(0) + part(2) * 30_000
    }

    fn installed() -> bool {
        let found = crate::sys::Api::load().is_ok();
        if !found {
            eprintln!("libmpv is not installed; skipped");
        }
        found
    }

    #[test]
    fn pieces_come_from_the_exact_moment_and_join_without_a_gap() {
        if !installed() {
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let voice = Voice {
            file: counting_film(folder.path(), 60),
            track: 1,
            speed: 1.0,
        };
        let ears = Earphones::default();
        for (at, seconds) in [
            (20.5, 1.0),
            (21.5, 0.5),
            (22.0, 1.0),
            (40.0, 1.0),
            (3.25, 1.0),
        ] {
            let sound = ears.read(&voice, at, seconds).unwrap();
            assert_eq!(sound.len(), (seconds * BYTES_PER_SECOND) as usize);
            if (20.0..23.0).contains(&at) {
                // تکه‌های پشت سر هم از یک خواننده می‌آیند.
                assert_eq!(lock(&ears.readers).len(), 1);
            }
            let wanted = (at * f64::from(SOUND_RATE)) as i64;
            assert!(
                (first(&sound) - wanted).abs() <= 2,
                "{at}: {}",
                first(&sound)
            );
        }
        // پرش دور، بسته به سرعت دیسک، شاید همان خواننده را پیدا کند.
        assert!(lock(&ears.readers).len() <= 3);
        // بعد از پایان فیلم سکوت است، نه خطا.
        let end = ears.read(&voice, 59.5, 1.0).unwrap();
        assert!(end[end.len() - 1000..].iter().all(|b| *b == 0));
        assert!(end[..1000].iter().any(|b| *b != 0));
    }

    #[test]
    fn a_faster_film_is_read_faster() {
        if !installed() {
            return;
        }
        // هر ثانیه یک بوق کوتاه
        let samples: Vec<u8> = (0..SOUND_RATE * 30)
            .flat_map(|i| {
                let beep = i % SOUND_RATE < 2_400 && i % 48 < 24;
                [if beep { 12_000i16 } else { 0 }; 2].map(i16::to_le_bytes)
            })
            .flatten()
            .collect();
        let folder = tempfile::tempdir().unwrap();
        let voice = Voice {
            file: film(folder.path(), &samples),
            track: 1,
            speed: 1.5,
        };
        let sound = Earphones::default().read(&voice, 9.5, 4.0).unwrap();
        let loud = |at: f64| {
            let from = (at * BYTES_PER_SECOND) as usize / 4 * 4;
            let part = sound[from..from + 400].as_chunks::<2>().0;
            part.iter()
                .any(|b| i16::from_le_bytes(*b).unsigned_abs() > 3_000)
        };
        for second in 0..6 {
            let beep = (0.5 + f64::from(second)) / 1.5;
            assert!(!loud(beep - 0.04) && loud(beep + 0.015), "{second}");
        }
    }

    #[test]
    fn a_reader_waits_for_its_listener() {
        if !installed() {
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let voice = Voice {
            file: counting_film(folder.path(), 300),
            track: 1,
            speed: 1.0,
        };
        let ears = Earphones::default();
        ears.read(&voice, 0.0, 1.0).unwrap();
        thread::sleep(Duration::from_millis(600));
        let written = lock(&lock(&ears.readers)[0].progress).written as f64 / BYTES_PER_SECOND;
        assert!((15.0..120.0).contains(&written), "{written}");
        let file = lock(&ears.readers)[0].scratch.0.clone();
        assert!(file.exists());
        // و وقتی شنونده می‌رسد، ادامه می‌دهد.
        for at in 1..40 {
            let sound = ears.read(&voice, f64::from(at) * 5.0, 1.0).unwrap();
            assert!((first(&sound) - i64::from(at * 5) * 48_000).abs() <= 2);
        }
        ears.close();
        assert!(!file.exists());
    }

    #[test]
    fn a_broken_file_is_not_waited_for() {
        if !installed() {
            return;
        }
        let voice = Voice {
            file: "/nowhere/film.mkv".to_owned(),
            track: 1,
            speed: 1.0,
        };
        let began = Instant::now();
        assert!(Earphones::default().read(&voice, 0.0, 1.0).is_none());
        assert!(began.elapsed() < Duration::from_secs(2));
    }
}
