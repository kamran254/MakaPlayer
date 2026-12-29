//! صدای دومی که کنار فیلم پخش می‌شود و همیشه با آن هم‌زمان می‌ماند؛ برای دوبله.
//!
//! صدا از حافظهٔ برنامه خوانده می‌شود، نه از فایل: هر تکه درست پیش از شنیده شدن از
//! [`Fill`] پرسیده می‌شود، پس تکه‌ای که تازه آماده شده هم به موقع شنیده می‌شود.

use std::ffi::{c_char, c_int, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::analysis::{Heard, Reader};
use crate::{SoundClock, sys};

/// نمونه‌ها را از شمارهٔ داده‌شده می‌نویسد؛ جای خالی باید صفر شود.
pub type Fill = dyn Fn(u64, &mut [i16]) + Send + Sync;

/// این‌قدر جابه‌جایی به گوش نمی‌آید.
const CLOSE: f64 = 0.07;
/// بعد از پرش این‌قدر صبر می‌شود تا ساعت صدا آرام بگیرد.
const SETTLE: Duration = Duration::from_millis(350);
const TICK: Duration = Duration::from_millis(40);
const BYTES: u64 = 2;

struct Source {
    fill: Box<Fill>,
    /// تعداد نمونه‌ها
    length: u64,
    rate: u32,
}

/// تا وقتی زنده است، کنار فیلم پخش می‌شود.
pub struct Overdub {
    stop: Arc<AtomicBool>,
    volume: Arc<AtomicU64>,
    off: Arc<AtomicU64>,
    worker: Option<JoinHandle<()>>,
}

impl Overdub {
    /// `clock` ساعت فیلم است و `seconds` طول آن. صدا تک‌کاناله با `rate` نمونه در ثانیه است.
    pub fn start(clock: SoundClock, seconds: f64, rate: u32, fill: Box<Fill>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let volume = Arc::new(AtomicU64::new(1f64.to_bits()));
        let off = Arc::new(AtomicU64::new(f64::NAN.to_bits()));
        let source = Box::new(Source {
            fill,
            length: (seconds.max(0.0) * f64::from(rate)) as u64,
            rate,
        });
        let (stopped, loudness, measured) = (stop.clone(), volume.clone(), off.clone());
        let worker = thread::spawn(move || {
            if let Err(e) = follow(&clock, &source, &stopped, &loudness, &measured) {
                eprintln!("overdub: {e}");
            }
        });
        Self {
            stop,
            volume,
            off,
            worker: Some(worker),
        }
    }

    /// بلندی نسبت به بلندی خود فیلم؛ ۱ یعنی هم‌اندازه.
    pub fn set_level(&self, level: f64) {
        self.volume.store(level.to_bits(), Ordering::Relaxed);
    }

    /// آخرین فاصلهٔ سنجیده با صدای فیلم، به ثانیه
    pub fn offset(&self) -> Option<f64> {
        let off = f64::from_bits(self.off.load(Ordering::Relaxed));
        off.is_finite().then_some(off)
    }

    pub fn is_running(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }
}

impl Drop for Overdub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // اگر برنامه وسط بسته شدن دستگاه صدا تمام شود، libmpv از کار می‌افتد.
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn follow(
    film: &SoundClock,
    source: &Source,
    stop: &AtomicBool,
    level: &AtomicU64,
    measured: &AtomicU64,
) -> Result<(), String> {
    let rate = source.rate.to_string();
    let reader = Reader::new(&[
        ("vid", "no"),
        ("demuxer", "rawaudio"),
        ("demuxer-rawaudio-rate", &rate),
        ("demuxer-rawaudio-channels", "1"),
        ("demuxer-rawaudio-format", "s16le"),
        // هر چه کمتر جلوتر بخواند، جملهٔ تازه‌رسیده زودتر به گوش می‌رسد.
        ("cache", "no"),
        ("demuxer-readahead-secs", "0"),
        ("stream-buffer-size", "4KiB"),
        ("audio-buffer", "0.15"),
        ("audio-fallback-to-null", "yes"),
        ("volume-max", "200"),
        ("keep-open", "always"),
        ("hr-seek", "yes"),
        ("pause", "yes"),
    ])?;
    reader.serve(c"maka", open_source, std::ptr::from_ref(source).cast())?;
    reader.command(&["loadfile", "maka://dub", "replace"])?;
    let mut loaded = false;
    let mut playing = false;
    let mut speed = 1.0;
    let mut loudness = -1.0;
    let mut jumped = Instant::now();
    // فاصلهٔ فرمان پرش تا شنیده شدن صدا، که از پرش‌های قبلی یاد گرفته می‌شود.
    let mut lead = 0.1f64;
    let mut fresh = true;
    let mut far = 0;
    while !stop.load(Ordering::Relaxed) {
        match reader.listen(TICK.as_secs_f64(), &mut 0.0) {
            Heard::Loaded => loaded = true,
            Heard::Failed(reason) if !loaded => return Err(reason),
            _ => {}
        }
        if !loaded {
            continue;
        }
        let wanted = film.loudness() * f64::from_bits(level.load(Ordering::Relaxed));
        if (wanted - loudness).abs() > 0.1 {
            loudness = wanted;
            reader.command(&["set", "volume", &format!("{wanted:.1}")])?;
        }
        let Some((at, pace)) = film.now().filter(|(_, pace)| *pace > 0.0) else {
            if playing {
                playing = false;
                reader.command(&["set", "pause", "yes"])?;
            }
            if film.is_closed() {
                break;
            }
            continue;
        };
        if (pace - speed).abs() > 1e-3 {
            speed = pace;
            reader.command(&["set", "speed", &format!("{pace:.4}")])?;
        }
        if !playing {
            playing = true;
            far = 0;
            // پیش از شروع، جای صدا با فیلم یکی می‌شود.
            jumped = jump(&reader, at + lead * pace)?;
            fresh = true;
            reader.command(&["set", "pause", "no"])?;
            continue;
        }
        if jumped.elapsed() < SETTLE {
            continue;
        }
        let Some(here) = reader.number(c"audio-pts") else {
            continue;
        };
        let off = (here - at) / pace;
        measured.store(off.to_bits(), Ordering::Relaxed);
        if fresh && off.abs() < 0.5 {
            fresh = false;
            lead = (lead - off).clamp(0.0, 0.6);
        }
        // یک عدد پرت، مثلاً وسط پرش خود فیلم، دلیل جابه‌جا شدن نیست.
        far = if off.abs() > CLOSE { far + 1 } else { 0 };
        if far > 2 || off.abs() > 1.0 {
            far = 0;
            jumped = jump(&reader, at + lead * pace)?;
            fresh = true;
        }
    }
    Ok(())
}

fn jump(reader: &Reader, to: f64) -> Result<Instant, String> {
    reader.command(&["seek", &format!("{to:.3}"), "absolute+exact"])?;
    Ok(Instant::now())
}

/// جای خواندن mpv در صدا
struct Cursor {
    source: *const Source,
    at: u64,
}

unsafe extern "C" fn open_source(
    source: *mut c_void,
    _address: *mut c_char,
    info: *mut sys::MpvStreamInfo,
) -> c_int {
    let cursor = Box::new(Cursor {
        source: source.cast_const().cast(),
        at: 0,
    });
    // SAFETY: mpv جای معتبری برای نوشتن می‌دهد.
    unsafe {
        *info = sys::MpvStreamInfo {
            cookie: Box::into_raw(cursor).cast(),
            read: Some(read),
            seek: Some(seek),
            size: Some(size),
            close: Some(close),
            cancel: None,
        };
    }
    0
}

/// SAFETY: `cookie` همان است که `open_source` ساخت و منبع تا بسته شدن mpv زنده است.
unsafe fn cursor<'a>(cookie: *mut c_void) -> (&'a mut Cursor, &'a Source) {
    unsafe {
        let cursor = &mut *cookie.cast::<Cursor>();
        let source = &*cursor.source;
        (cursor, source)
    }
}

unsafe extern "C" fn read(cookie: *mut c_void, to: *mut c_char, size: u64) -> i64 {
    let (cursor, source) = unsafe { cursor(cookie) };
    let left = source.length.saturating_sub(cursor.at);
    let count = (size / BYTES).min(left).min(4096);
    if count == 0 {
        return 0;
    }
    let mut sound = vec![0i16; count as usize];
    (source.fill)(cursor.at, &mut sound);
    cursor.at += count;
    let bytes: Vec<u8> = sound.iter().flat_map(|v| v.to_le_bytes()).collect();
    // SAFETY: `to` دست‌کم `size` بایت جا دارد و `bytes` بلندتر از آن نیست.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), to.cast(), bytes.len()) };
    bytes.len() as i64
}

unsafe extern "C" fn seek(cookie: *mut c_void, to: i64) -> i64 {
    let (cursor, source) = unsafe { cursor(cookie) };
    cursor.at = (to.max(0) as u64 / BYTES).min(source.length);
    (cursor.at * BYTES) as i64
}

unsafe extern "C" fn size(cookie: *mut c_void) -> i64 {
    let (_, source) = unsafe { cursor(cookie) };
    (source.length * BYTES) as i64
}

unsafe extern "C" fn close(cookie: *mut c_void) {
    // SAFETY: mpv هر جریان را یک بار می‌بندد.
    drop(unsafe { Box::from_raw(cookie.cast::<Cursor>()) });
}
