//! خواندن کل فیلم در پس‌زمینه برای «نقشهٔ فیلم»: تصویر کوچک و بلندی صدای هر بخش.
//!
//! دو نمونهٔ جدا از mpv بی‌صدا و بی‌پنجره کار می‌کنند تا پخش اصلی معطل نماند:
//! یکی روی فریم‌های کلیدی می‌پرد، دیگری صدا را با کیفیت پایین در فایلی موقت می‌نویسد.

use std::collections::BTreeSet;
use std::ffi::{CString, c_char, c_int};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Once};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use maka_speech::{Lift, Listener};

use crate::sys::{self, Api};

/// صدا فقط برای اندازه‌گیری بلندی و پیدا کردن گفتار خوانده می‌شود.
const RATE: usize = maka_speech::RATE;
/// هر عدد بلندی، نیم ثانیه از فیلم است.
const LOUDNESS_STEP: f64 = 0.5;
const THUMB_WIDTH: usize = 240;
const PATIENCE: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    /// چهار بایت برای هر پیکسل؛ بایت چهارم همیشه ۲۵۵ است.
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Finding {
    /// تصویر بخش `index` از `count` بخش هم‌اندازهٔ فیلم.
    Frame {
        index: usize,
        count: usize,
        image: Thumbnail,
    },
    /// بلندی صدا به دسی‌بل، از ثانیهٔ `from`، هر `step` ثانیه یک عدد.
    Loudness {
        from: f64,
        step: f64,
        decibels: Vec<f32>,
    },
    /// احتمال گفتار، ادامهٔ خبر قبلی از همین نوع؛ هر `step` ثانیه یک عدد.
    Speech { step: f64, chances: Vec<f32> },
    /// صدا تا آخر شنیده شد، یا دیگر چیزی از آن شنیده نمی‌شود.
    AllHeard,
}

/// آنچه از یک بار دیگر مانده و دوباره لازم نیست
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    /// شمارهٔ بخش‌هایی که دیده شده‌اند
    pub frames: BTreeSet<usize>,
    /// صدا تا آخر شنیده شده است.
    pub sound: bool,
}

/// تحلیل در حال اجرا؛ با حذف شدن متوقف می‌شود.
pub struct Analysis {
    cancel: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
}

impl Analysis {
    /// `found` از نخ‌های پس‌زمینه صدا زده می‌شود.
    pub fn start(
        file: &Path,
        segments: usize,
        known: Known,
        found: impl Fn(Finding) + Send + Sync + 'static,
    ) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let found: Arc<dyn Fn(Finding) + Send + Sync> = Arc::new(found);
        let spawn = |name: &str, work: Box<dyn FnOnce() -> Result<(), String> + Send>| {
            let label = name.to_owned();
            thread::Builder::new()
                .name(label.clone())
                .spawn(move || {
                    // نقشه بدون یکی از این دو هم قابل استفاده است.
                    if let Err(reason) = work() {
                        eprintln!("{label}: {reason}");
                    }
                })
                .ok()
        };
        let (path, stop, tell) = (file.to_path_buf(), cancel.clone(), found.clone());
        let mut order = coarse_to_fine(segments);
        order.retain(|index| !known.frames.contains(index));
        let frames = (!order.is_empty()).then(|| {
            spawn(
                "film-frames",
                Box::new(move || read_frames(&path, segments, &order, &stop, &*tell)),
            )
        });
        let (path, stop) = (file.to_path_buf(), cancel.clone());
        let loudness = (!known.sound).then(|| {
            spawn(
                "film-loudness",
                Box::new(move || {
                    let heard = read_sound(&path, &stop, &*found);
                    found(Finding::AllHeard);
                    heard
                }),
            )
        });
        Self {
            cancel,
            workers: [frames, loudness].into_iter().flatten().flatten().collect(),
        }
    }

    pub fn is_finished(&self) -> bool {
        self.workers.iter().all(JoinHandle::is_finished)
    }
}

impl Drop for Analysis {
    fn drop(&mut self) {
        // نخ‌ها خودشان ظرف چند ده میلی‌ثانیه تمام می‌شوند؛ رابط منتظرشان نمی‌ماند.
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// نمونهٔ کوچک و هم‌زمان mpv که فقط در نخ خودش استفاده می‌شود.
pub(crate) struct Reader {
    api: Api,
    raw: *mut sys::MpvHandle,
}

impl Drop for Reader {
    fn drop(&mut self) {
        unsafe { (self.api.terminate_destroy)(self.raw) }
    }
}

pub(crate) enum Heard {
    Nothing,
    Loaded,
    Shown,
    Ended,
    Failed(String),
}

impl Reader {
    pub(crate) fn new(options: &[(&str, &str)]) -> Result<Self, String> {
        let api = Api::load()?;
        let raw = unsafe { (api.create)() };
        if raw.is_null() {
            return Err("mpv_create".into());
        }
        let reader = Self { api, raw };
        const COMMON: &[(&str, &str)] = &[
            ("config", "no"),
            ("load-scripts", "no"),
            ("ytdl", "no"),
            ("osc", "no"),
            ("terminal", "no"),
            ("sid", "no"),
            ("sub-auto", "no"),
            ("audio-file-auto", "no"),
            ("audio-display", "no"),
            ("hwdec", "no"),
            // پخش اصلی باید همیشه پردازندهٔ آزاد داشته باشد.
            ("vd-lavc-threads", "2"),
            ("demuxer-max-bytes", "16MiB"),
            ("demuxer-max-back-bytes", "0"),
        ];
        for (name, value) in COMMON.iter().chain(options) {
            let (name, value) = (text(name)?, text(value)?);
            unsafe { (reader.api.set_option_string)(raw, name.as_ptr(), value.as_ptr()) };
        }
        reader.check(unsafe { (reader.api.initialize)(raw) })?;
        Ok(reader)
    }

    fn check(&self, code: c_int) -> Result<(), String> {
        if code >= 0 {
            return Ok(());
        }
        let message = unsafe { std::ffi::CStr::from_ptr((self.api.error_string)(code)) };
        Err(message.to_string_lossy().into_owned())
    }

    pub(crate) fn command(&self, args: &[&str]) -> Result<(), String> {
        let args = args
            .iter()
            .map(|a| text(a))
            .collect::<Result<Vec<_>, _>>()?;
        let mut pointers: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
        pointers.push(ptr::null());
        self.check(unsafe { (self.api.command_async)(self.raw, 0, pointers.as_ptr()) })
    }

    pub(crate) fn open(&self, file: &Path) -> Result<(), String> {
        let file = file.to_str().ok_or("path is not UTF-8")?;
        self.command(&["loadfile", file, "replace"])
    }

    /// تغییرهای این عدد در [`Self::listen`] گفته می‌شود؛ هر خواننده فقط یک عدد را دنبال می‌کند.
    pub(crate) fn observe(&self, name: &std::ffi::CStr) -> Result<(), String> {
        self.check(unsafe {
            (self.api.observe_property)(self.raw, 0, name.as_ptr(), sys::FORMAT_DOUBLE)
        })
    }

    /// نشانی‌های `protocol://` را خود برنامه می‌خواند. `data` باید تا بسته شدن این خواننده بماند.
    pub(crate) fn serve(
        &self,
        protocol: &std::ffi::CStr,
        open: sys::OpenStream,
        data: *const std::ffi::c_void,
    ) -> Result<(), String> {
        self.check(unsafe {
            (self.api.stream_cb_add_ro)(self.raw, protocol.as_ptr(), data.cast_mut(), open)
        })
    }

    pub(crate) fn number(&self, name: &std::ffi::CStr) -> Option<f64> {
        let mut value = 0.0f64;
        let code = unsafe {
            let place = (&raw mut value).cast();
            (self.api.get_property)(self.raw, name.as_ptr(), sys::FORMAT_DOUBLE, place)
        };
        (code >= 0).then_some(value)
    }

    /// انتظار کوتاه برای رویداد بعدی.
    pub(crate) fn listen(&self, seconds: f64, number: &mut f64) -> Heard {
        let event = unsafe { &*(self.api.wait_event)(self.raw, seconds) };
        match event.event_id {
            sys::EVENT_FILE_LOADED => Heard::Loaded,
            sys::EVENT_PLAYBACK_RESTART => Heard::Shown,
            sys::EVENT_COMMAND_REPLY => match self.check(event.error) {
                Ok(()) => Heard::Nothing,
                Err(reason) => Heard::Failed(reason),
            },
            sys::EVENT_END_FILE => {
                let end = unsafe { &*event.data.cast::<sys::MpvEventEndFile>() };
                if end.reason == sys::END_FILE_ERROR {
                    let reason = self.check(end.error).err().unwrap_or_default();
                    Heard::Failed(reason)
                } else {
                    Heard::Ended
                }
            }
            sys::EVENT_PROPERTY_CHANGE => {
                let property = unsafe { &*event.data.cast::<sys::MpvEventProperty>() };
                if property.format == sys::FORMAT_DOUBLE {
                    *number = unsafe { *property.data.cast::<f64>() };
                }
                Heard::Nothing
            }
            _ => Heard::Nothing,
        }
    }
}

/// رندر نرم‌افزاری فریم جاری در حافظه.
struct Painter<'a> {
    reader: &'a Reader,
    raw: *mut sys::MpvRenderContext,
}

impl<'a> Painter<'a> {
    fn new(reader: &'a Reader) -> Result<Self, String> {
        let mut raw = ptr::null_mut();
        let mut params = [
            crate::param(sys::RENDER_PARAM_API_TYPE, c"sw".as_ptr().cast_mut().cast()),
            crate::param(sys::RENDER_PARAM_INVALID, ptr::null_mut()),
        ];
        reader.check(unsafe {
            (reader.api.render_context_create)(&mut raw, reader.raw, params.as_mut_ptr())
        })?;
        Ok(Self { reader, raw })
    }

    /// فریم بعدی، همین که آماده شد؛ `None` یعنی کار لغو شده است.
    ///
    /// mpv تا کشیده شدن فریم منتظر می‌ماند، پس فریم باید پیش از رویداد پایان جابه‌جایی کشیده شود.
    fn next_frame(
        &self,
        size: (usize, usize),
        duration: &mut f64,
        cancel: &AtomicBool,
    ) -> Result<Option<Thumbnail>, String> {
        const FRAME: u64 = 1;
        let deadline = Instant::now() + PATIENCE;
        let mut image = None;
        while !cancel.load(Ordering::Relaxed) {
            if unsafe { (self.reader.api.render_context_update)(self.raw) } & FRAME != 0 {
                image = Some(self.paint(size.0, size.1)?);
            }
            match self.reader.listen(0.002, duration) {
                Heard::Shown if image.is_some() => return Ok(image),
                Heard::Failed(reason) => return Err(reason),
                Heard::Ended => return Err("ended early".into()),
                _ if Instant::now() > deadline => return Err("no frame".into()),
                _ => {}
            }
        }
        Ok(None)
    }

    fn paint(&self, width: usize, height: usize) -> Result<Thumbnail, String> {
        let stride = width * 4;
        // mpv برای نوشتن سریع به نشانی و گام هم‌تراز ۶۴ بایتی نیاز دارد.
        let aligned = stride.next_multiple_of(64);
        let mut buffer = vec![0u8; aligned * height + 64];
        let offset = buffer.as_ptr().align_offset(64);
        let mut size = [width as c_int, height as c_int];
        let mut row = aligned;
        let mut block: c_int = 0;
        unsafe {
            let mut params = [
                crate::param(sys::RENDER_PARAM_SW_SIZE, size.as_mut_ptr().cast()),
                crate::param(
                    sys::RENDER_PARAM_SW_FORMAT,
                    c"rgb0".as_ptr().cast_mut().cast(),
                ),
                crate::param(sys::RENDER_PARAM_SW_STRIDE, (&raw mut row).cast()),
                crate::param(
                    sys::RENDER_PARAM_SW_POINTER,
                    buffer.as_mut_ptr().add(offset).cast(),
                ),
                crate::param(
                    sys::RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                    (&raw mut block).cast(),
                ),
                crate::param(sys::RENDER_PARAM_INVALID, ptr::null_mut()),
            ];
            self.reader.check((self.reader.api.render_context_render)(
                self.raw,
                params.as_mut_ptr(),
            ))?;
        }
        let mut rgba = Vec::with_capacity(stride * height);
        for line in 0..height {
            let start = offset + line * aligned;
            rgba.extend_from_slice(&buffer[start..start + stride]);
        }
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        Ok(Thumbnail {
            width: width as u32,
            height: height as u32,
            rgba,
        })
    }
}

impl Drop for Painter<'_> {
    fn drop(&mut self) {
        unsafe { (self.reader.api.render_context_free)(self.raw) }
    }
}

/// ترتیب از درشت به ریز، تا نقشه از همان ثانیهٔ اول کل فیلم را نشان دهد.
pub fn coarse_to_fine(count: usize) -> Vec<usize> {
    let mut order = Vec::with_capacity(count);
    let mut step = count.next_power_of_two().max(1);
    let mut seen = vec![false; count];
    while step > 0 {
        for index in (0..count).step_by(step) {
            if !std::mem::replace(&mut seen[index], true) {
                order.push(index);
            }
        }
        step /= 2;
    }
    order
}

/// نمونه‌ای از mpv که فقط روی فریم‌های کلیدی می‌پرد.
fn frame_reader(options: &[(&str, &str)]) -> Result<Reader, String> {
    const COMMON: &[(&str, &str)] = &[
        ("vo", "libmpv"),
        ("aid", "no"),
        ("pause", "yes"),
        ("keep-open", "yes"),
        ("hr-seek", "no"),
        ("vd-lavc-skiploopfilter", "all"),
        ("video-timing-offset", "0"),
    ];
    Reader::new(&[COMMON, options].concat())
}

fn read_frames(
    file: &Path,
    count: usize,
    order: &[usize],
    cancel: &AtomicBool,
    found: &dyn Fn(Finding),
) -> Result<(), String> {
    let reader = frame_reader(&[("sws-fast", "yes")])?;
    let painter = Painter::new(&reader)?;
    reader.observe(c"duration")?;
    reader.open(file)?;
    let mut duration = 0.0;
    let size = (THUMB_WIDTH, THUMB_WIDTH * 9 / 16);
    if painter.next_frame(size, &mut duration, cancel)?.is_none() || duration <= 0.0 {
        return Ok(());
    }
    for &index in order {
        let time = (index as f64 + 0.5) / count as f64 * duration;
        reader.command(&["seek", &time.to_string(), "absolute+keyframes"])?;
        let Some(image) = painter.next_frame(size, &mut duration, cancel)? else {
            return Ok(());
        };
        found(Finding::Frame {
            index,
            count,
            image,
        });
    }
    Ok(())
}

/// تصویر نزدیک‌ترین فریم کلیدی به هر یک از `times`، همراه با زمان واقعی آن.
///
/// تصویر همهٔ اندازهٔ خواسته‌شده را پر می‌کند: با `stretch` کشیده می‌شود و بی آن، کناره‌هایش
/// بریده می‌شود. `tell` شمارهٔ زمان را هم
/// می‌گیرد؛ با `None` همان فریمی است که دفعهٔ قبل داده شد.
pub fn glimpses(
    file: &Path,
    size: (usize, usize),
    stretch: bool,
    times: impl IntoIterator<Item = (usize, f64)>,
    cancel: &AtomicBool,
    mut tell: impl FnMut(usize, Option<(f64, Thumbnail)>),
) -> Result<(), String> {
    let reader = frame_reader(&[
        ("keepaspect", if stretch { "no" } else { "yes" }),
        ("panscan", "1.0"),
    ])?;
    let painter = Painter::new(&reader)?;
    reader.open(file)?;
    if painter.next_frame(size, &mut 0.0, cancel)?.is_none() {
        return Ok(());
    }
    let mut last = None;
    for (index, time) in times {
        reader.command(&["seek", &time.to_string(), "absolute+keyframes"])?;
        let Some(image) = painter.next_frame(size, &mut 0.0, cancel)? else {
            return Ok(());
        };
        let at = reader.number(c"time-pos").unwrap_or(time);
        let same = last.replace(at) == Some(at);
        tell(index, (!same).then_some((at, image)));
    }
    Ok(())
}

/// فایل موقتی که در هر حالتی پاک می‌شود.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        static SWEPT: Once = Once::new();
        SWEPT.call_once(sweep);
        let name = format!(
            "maka-{}-{}.pcm",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        Self(std::env::temp_dir().join(name))
    }
}

/// پاک کردن فایل‌هایی که از اجرای نیمه‌کارهٔ روزهای قبل مانده‌اند.
fn sweep() {
    let files = std::fs::read_dir(std::env::temp_dir());
    for file in files.into_iter().flatten().flatten() {
        let name = file.file_name();
        let ours = name
            .to_str()
            .is_some_and(|n| n.starts_with("maka-") && n.ends_with(".pcm"));
        let written = file.metadata().and_then(|m| m.modified()).ok();
        let old = written.and_then(|w| w.elapsed().ok()) > Some(Duration::from_secs(24 * 3600));
        if ours && old {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn read_sound(file: &Path, cancel: &AtomicBool, found: &dyn Fn(Finding)) -> Result<(), String> {
    let scratch = Scratch::new();
    let target = scratch.0.to_str().ok_or("temp path is not UTF-8")?;
    let reader = Reader::new(&[
        ("vid", "no"),
        ("ao", "pcm"),
        ("ao-pcm-file", target),
        ("ao-pcm-waveheader", "no"),
        ("audio-channels", "mono"),
        ("audio-samplerate", "8000"),
        ("audio-format", "s16"),
        ("untimed", "yes"),
    ])?;
    reader.open(file)?;
    let mut meter = Meter::default();
    let mut samples = Samples::default();
    let mut listener = Listener::new();
    let mut lift = Lift::default();
    let mut source = None;
    let mut ended = false;
    while !cancel.load(Ordering::Relaxed) {
        match reader.listen(0.05, &mut 0.0) {
            Heard::Ended => ended = true,
            Heard::Failed(reason) => return Err(reason),
            _ => {}
        }
        if source.is_none() {
            source = File::open(&scratch.0).ok();
        }
        if let Some(source) = &mut source {
            let mut bytes = Vec::new();
            source.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            let from = meter.position();
            let samples = samples.read(&bytes);
            let decibels = meter.feed(&samples);
            let chances = listener.feed(lift.feed(&samples));
            if !chances.is_empty() {
                found(Finding::Speech {
                    step: maka_speech::STEP,
                    chances,
                });
            }
            if !decibels.is_empty() {
                found(Finding::Loudness {
                    from,
                    step: LOUDNESS_STEP,
                    decibels,
                });
            }
        }
        if ended {
            return Ok(());
        }
    }
    Ok(())
}

/// صدای بخشی از یک فایل، تک‌کاناله با ۸۰۰۰ نمونه در ثانیه.
pub fn hear(
    file: &Path,
    start: f64,
    seconds: f64,
    cancel: &AtomicBool,
) -> Result<Vec<i16>, String> {
    hear_voice(file, None, RATE, start, seconds, cancel)
}

/// مثل [`hear`]، با انتخاب شمارهٔ صدا و تعداد نمونه در ثانیه.
///
/// با `cancel` کار نیمه‌تمام رها می‌شود و آنچه شنیده شده برمی‌گردد.
pub fn hear_voice(
    file: &Path,
    voice: Option<i64>,
    rate: usize,
    start: f64,
    seconds: f64,
    cancel: &AtomicBool,
) -> Result<Vec<i16>, String> {
    let voice = voice.map_or_else(|| "auto".to_owned(), |v| v.to_string());
    let scratch = Scratch::new();
    let target = scratch.0.to_str().ok_or("temp path is not UTF-8")?;
    let reader = Reader::new(&[
        ("vid", "no"),
        ("aid", &voice),
        ("ao", "pcm"),
        ("ao-pcm-file", target),
        ("ao-pcm-waveheader", "no"),
        ("audio-channels", "mono"),
        ("audio-samplerate", &rate.to_string()),
        ("audio-format", "s16"),
        ("untimed", "yes"),
        ("gapless-audio", "no"),
        ("hr-seek", "yes"),
        ("start", &start.to_string()),
        ("length", &seconds.to_string()),
    ])?;
    reader.open(file)?;
    while !cancel.load(Ordering::Relaxed) {
        match reader.listen(0.05, &mut 0.0) {
            Heard::Ended => break,
            Heard::Failed(reason) => return Err(reason),
            _ => {}
        }
    }
    drop(reader);
    let bytes = std::fs::read(&scratch.0).map_err(|e| e.to_string())?;
    Ok(Samples::default().read(&bytes))
}

/// نمونه‌های ۱۶ بیتی از تکه‌های فایلی که هنوز نوشته می‌شود.
#[derive(Default)]
struct Samples {
    half: Option<u8>,
}

impl Samples {
    fn read(&mut self, bytes: &[u8]) -> Vec<i16> {
        let mut samples = Vec::with_capacity(bytes.len() / 2 + 1);
        for &byte in bytes {
            match self.half.take() {
                Some(low) => samples.push(i16::from_le_bytes([low, byte])),
                None => self.half = Some(byte),
            }
        }
        samples
    }
}

/// بلندی مؤثر (RMS) در پنجره‌های نیم‌ثانیه‌ای.
#[derive(Default)]
struct Meter {
    sum: f64,
    samples: usize,
    windows: usize,
}

impl Meter {
    const WINDOW: usize = (RATE as f64 * LOUDNESS_STEP) as usize;

    fn position(&self) -> f64 {
        self.windows as f64 * LOUDNESS_STEP
    }

    fn feed(&mut self, samples: &[i16]) -> Vec<f32> {
        let mut out = Vec::new();
        for &sample in samples {
            let sample = f64::from(sample) / 32768.0;
            self.sum += sample * sample;
            self.samples += 1;
            if self.samples == Self::WINDOW {
                let power = self.sum / Self::WINDOW as f64;
                out.push((10.0 * (power + 1e-10).log10()) as f32);
                (self.sum, self.samples) = (0.0, 0);
                self.windows += 1;
            }
        }
        out
    }
}

fn text(value: &str) -> Result<CString, String> {
    CString::new(value).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_is_visited_once_starting_with_an_overview() {
        let order = coarse_to_fine(10);
        assert_eq!(&order[..3], &[0, 8, 4]);
        let mut sorted = order;
        sorted.sort_unstable();
        assert_eq!(sorted, (0..10).collect::<Vec<_>>());
        assert!(coarse_to_fine(0).is_empty());
    }

    #[test]
    fn loudness_does_not_depend_on_how_bytes_arrive() {
        let loud: Vec<u8> = (0..Meter::WINDOW)
            .flat_map(|i| if i % 2 == 0 { 16384i16 } else { -16384 }.to_le_bytes())
            .collect();
        let whole = Meter::default().feed(&Samples::default().read(&loud));
        assert!((whole[0] + 6.02).abs() < 0.1, "{whole:?}");
        let mut meter = Meter::default();
        let mut samples = Samples::default();
        let pieces: Vec<f32> = loud
            .chunks(777)
            .flat_map(|c| meter.feed(&samples.read(c)))
            .collect();
        assert_eq!(whole, pieces);
        assert_eq!(meter.position(), 0.5);
        assert!(Meter::default().feed(&vec![0; Meter::WINDOW * 2])[0] <= -99.0);
    }
}
