//! موتور پخش Maka Player مبتنی بر libmpv و FFmpeg.
//!
//! - [`Player`] فایل را باز می‌کند، فرمان می‌فرستد و رویدادها را به [`Status`] تبدیل می‌کند.
//! - [`VideoRenderer`] فریم‌ها را در یک FBO می‌کشد و باید در نخ OpenGL استفاده شود.
//!
//! همهٔ فرمان‌ها ناهمگام‌اند تا نخ رابط کاربری هیچ‌وقت منتظر mpv نماند.

mod analysis;
mod convert;
mod earphones;
mod overdub;
mod reels;
mod sys;
mod tracks;

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fmt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

pub use analysis::{
    Analysis, Finding, Known, Thumbnail, coarse_to_fine, glimpses, hear, hear_voice,
};
pub use convert::{Conversion, Order, Side};
pub use earphones::{Earphones, SOUND_RATE, Voice};
use maka_core::PlaybackState;
pub use overdub::Overdub;
pub use reels::{Reels, Scene};
use sys::Api;
pub use tracks::{Chapter, Track, TrackKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerError {
    /// libmpv پیدا یا بارگذاری نشد.
    LibraryMissing(String),
    /// خود mpv خطا داد.
    Mpv(String),
    /// مسیر فایل به UTF-8 تبدیل نمی‌شود.
    InvalidPath,
}

impl fmt::Display for PlayerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlayerError::LibraryMissing(_) if cfg!(windows) => write!(
                f,
                "موتور پخش پیدا نشد. فایل \u{2066}libmpv-2.dll\u{2069} باید کنار برنامه باشد."
            ),
            PlayerError::LibraryMissing(_) => {
                write!(f, "موتور پخش پیدا نشد. کتابخانهٔ libmpv را نصب کنید.")
            }
            PlayerError::Mpv(e) => write!(f, "خطای موتور پخش: {e}"),
            PlayerError::InvalidPath => write!(f, "نام این فایل قابل خواندن نیست"),
        }
    }
}

impl std::error::Error for PlayerError {}

type Notify = Box<dyn Fn() + Send + Sync>;

unsafe extern "C" fn call_notify(ctx: *mut c_void) {
    // ctx همان Notify جعبه‌شده است و پس از بسته شدن mpv آزاد می‌شود.
    unsafe { (*ctx.cast::<Notify>())() }
}

/// مالک mpv_handle؛ با آخرین `Arc` بسته می‌شود.
struct Handle {
    api: Api,
    raw: *mut sys::MpvHandle,
    wakeup: *mut Notify,
}

// mpv_handle طبق مستندات mpv از چند نخ قابل استفاده است.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            (self.api.terminate_destroy)(self.raw);
            drop(Box::from_raw(self.wakeup));
        }
    }
}

impl Handle {
    fn check(&self, code: c_int) -> Result<(), PlayerError> {
        if code >= 0 {
            Ok(())
        } else {
            Err(PlayerError::Mpv(self.error_text(code)))
        }
    }

    fn error_text(&self, code: c_int) -> String {
        unsafe { CStr::from_ptr((self.api.error_string)(code)) }
            .to_string_lossy()
            .into_owned()
    }
}

/// آنچه متن زیرنویس را از تصویر جدا می‌کند.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Outline,
    Shadow,
    Box,
}

impl Edge {
    /// ضخامت خط، فاصلهٔ سایه، رنگ سایه یا کادر، و نام شیوه در mpv
    fn values(self) -> (f64, f64, &'static str, &'static str) {
        match self {
            Edge::Outline => (2.2, 1.0, "#80000000", "outline-and-shadow"),
            Edge::Shadow => (0.6, 3.0, "#D9000000", "outline-and-shadow"),
            Edge::Box => (0.0, 6.0, "#B8000000", "background-box"),
        }
    }
}

/// ظاهر زیرنویس برای جایی بیرون از پخش اصلی
#[derive(Debug, Clone)]
pub struct Look<'a> {
    pub fonts: &'a Path,
    pub font: &'a str,
    /// `#rrggbb`
    pub color: &'a str,
    pub edge: Edge,
    pub percent: f64,
    pub restyle: bool,
}

impl Look<'_> {
    /// همان گزینه‌هایی که پخش اصلی با فرمان‌های جدا می‌گیرد
    pub fn options(&self) -> Vec<(String, String)> {
        let (border, shadow, back, style) = self.edge.values();
        let own = |name| OPTIONS.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
        [
            (
                "sub-fonts-dir",
                self.fonts.to_str().unwrap_or("").to_owned(),
            ),
            ("sub-font", self.font.to_owned()),
            ("sub-color", self.color.to_owned()),
            ("sub-border-size", border.to_string()),
            ("sub-shadow-offset", shadow.to_string()),
            ("sub-shadow-color", back.to_owned()),
            ("sub-border-style", style.to_owned()),
            ("sub-scale", (self.percent / 100.0).to_string()),
            (
                "sub-ass-override",
                if self.restyle { "force" } else { "scale" }.to_owned(),
            ),
        ]
        .into_iter()
        .chain(
            ["sub-codepage", "sub-ass-force-style", "sub-font-size"]
                .map(|name| (name, own(name).unwrap_or_default().to_owned())),
        )
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
    }
}

/// کدهای زبان فارسی در فایل‌های ویدئو.
const PERSIAN: &str = "fa,fas,per,pes";

const OPTIONS: &[(&str, &str)] = &[
    ("vo", "libmpv"),
    ("hwdec", "auto-safe"),
    // مقیاس‌گذاری سبک؛ کیفیت بالاتر در فاز «بهبود تصویر» قابل انتخاب می‌شود.
    ("profile", "fast"),
    // نمای «سبک» این دو را هم خاموش می‌کند: بی اولی آسمان و سایه در فیلم ۱۰ بیتی پله‌پله
    // می‌شود، و بی دومی روشنی HDR از روی برچسب فایل حدس زده می‌شود، نه از خود تصویر.
    ("dither", "fruit"),
    ("dither-depth", "8"),
    ("hdr-compute-peak", "auto"),
    // زمان نمایش را رابط تعیین می‌کند؛ mpv نباید نخ رابط را معطل کند.
    ("video-timing-offset", "0"),
    ("keep-open", "yes"),
    // «شبیه بودن» کافی نیست: زیرنویس «قسمت 10» نباید روی «قسمت 1» بیفتد.
    ("sub-auto", "exact"),
    // زیرنویس‌های قدیمی فارسی یونیکد نیستند؛ فایل UTF-8 همچنان همان UTF-8 خوانده می‌شود.
    ("sub-codepage", "cp1256"),
    // جهت هر جمله از خود متن شناخته شود، تا نقطهٔ پایان فارسی به آخر جمله برود.
    ("sub-ass-force-style", "Encoding=-1"),
    ("sub-font-size", "44"),
    ("sub-border-size", "2.2"),
    ("sub-shadow-offset", "1"),
    ("sub-shadow-color", "#80000000"),
    ("slang", PERSIAN),
    ("volume-max", "100"),
    // بدون دستگاه صدا هم ویدئو پخش شود و ترک صدا انتخاب‌شده بماند.
    ("audio-fallback-to-null", "yes"),
    // رفتار برنامه نباید به تنظیمات یا اسکریپت‌های mpv نصب‌شده وابسته باشد.
    ("config", "no"),
    ("load-scripts", "no"),
    ("ytdl", "no"),
    ("osc", "no"),
    ("terminal", "no"),
    ("input-default-bindings", "no"),
    ("input-vo-keyboard", "no"),
];

const OBSERVED: &[(&CStr, c_int)] = &[
    (c"pause", sys::FORMAT_FLAG),
    (c"eof-reached", sys::FORMAT_FLAG),
    (c"mute", sys::FORMAT_FLAG),
    (c"time-pos", sys::FORMAT_DOUBLE),
    (c"duration", sys::FORMAT_DOUBLE),
    (c"volume", sys::FORMAT_DOUBLE),
    (c"frame-drop-count", sys::FORMAT_DOUBLE),
    (c"sub-delay", sys::FORMAT_DOUBLE),
    (c"audio-delay", sys::FORMAT_DOUBLE),
    (c"speed", sys::FORMAT_DOUBLE),
    (c"dwidth", sys::FORMAT_DOUBLE),
    (c"dheight", sys::FORMAT_DOUBLE),
    (c"container-fps", sys::FORMAT_DOUBLE),
    (c"paused-for-cache", sys::FORMAT_FLAG),
    (c"seekable", sys::FORMAT_FLAG),
    (c"partially-seekable", sys::FORMAT_FLAG),
    (c"video-format", sys::FORMAT_STRING),
    (c"video-params/pixelformat", sys::FORMAT_STRING),
    (c"track-list", sys::FORMAT_NODE),
    (c"chapter-list", sys::FORMAT_NODE),
    (c"hwdec-current", sys::FORMAT_STRING),
    (c"video-params/w", sys::FORMAT_STRING),
    (c"video-params/h", sys::FORMAT_STRING),
    (c"video-params/gamma", sys::FORMAT_STRING),
    (c"audio-codec-name", sys::FORMAT_STRING),
    (c"audio-params/samplerate", sys::FORMAT_STRING),
    (c"audio-params/channel-count", sys::FORMAT_STRING),
    (c"audio-out-params/channel-count", sys::FORMAT_STRING),
    (c"decoder-frame-drop-count", sys::FORMAT_STRING),
];

/// مسیری که فیلم در موتور پخش می‌رود، برای صفحهٔ «وضعیت پخش». خالی یا صفر یعنی معلوم نیست.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Route {
    pub codec: String,
    /// بیشتر از ۸ بیت برای هر رنگ
    pub deep: bool,
    /// اندازهٔ واقعی فریم‌ها در فایل
    pub size: (u32, u32),
    /// راه باز کردن فیلم با کارت گرافیک، مثل `d3d11va-copy`؛ خالی یعنی با پردازنده.
    pub card: String,
    /// منحنی روشنایی در فایل؛ `pq` و `hlg` یعنی HDR.
    pub gamma: String,
    pub sound: String,
    pub rate: u32,
    /// کانال‌های صدای فیلم و آنچه به دستگاه صدا می‌رسد
    pub channels: (u32, u32),
    /// فریم‌هایی که پردازنده یا کارت گرافیک به باز کردنشان نرسیده است
    pub skipped: u64,
}

impl Route {
    pub fn is_hdr(&self) -> bool {
        matches!(self.gamma.as_str(), "pq" | "hlg")
    }

    fn learn(&mut self, name: &str, value: &str) {
        let number = || value.parse().unwrap_or(0);
        match name {
            "hwdec-current" => {
                self.card = if value == "no" { "" } else { value }.to_owned();
            }
            "video-params/w" => self.size.0 = number(),
            "video-params/h" => self.size.1 = number(),
            "video-params/gamma" => value.clone_into(&mut self.gamma),
            "audio-codec-name" => value.clone_into(&mut self.sound),
            "audio-params/samplerate" => self.rate = number(),
            "audio-params/channel-count" => self.channels.0 = number(),
            "audio-out-params/channel-count" => self.channels.1 = number(),
            "decoder-frame-drop-count" => self.skipped = u64::from(number()),
            _ => {}
        }
    }
}

/// آخرین وضعیت شناخته‌شدهٔ پخش.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Status {
    pub state: PlaybackState,
    pub position: f64,
    pub duration: f64,
    pub volume: f64,
    pub muted: bool,
    pub dropped_frames: u64,
    pub speed: f64,
    /// اندازهٔ نمایش تصویر؛ تا پیش از اولین فریم صفر است.
    pub picture: (f64, f64),
    /// فریم در ثانیه، از روی خود فایل؛ صفر یعنی معلوم نیست.
    pub fps: f64,
    /// پخش از وب منتظر رسیدن داده است.
    pub buffering: bool,
    /// سرور فقط از اول تا آخر می‌فرستد؛ ترک دیگری را وسط پخش نمی‌شود از آن گرفت.
    pub one_way: bool,
    /// ثانیه؛ عدد مثبت یعنی دیرتر از تصویر.
    pub subtitle_delay: f64,
    pub audio_delay: f64,
    /// علت پخش نشدن فایل، اگر `state` برابر `Stopped` باشد.
    pub error: Option<String>,
}

/// وضعیت خام که از رویدادهای mpv ساخته می‌شود.
#[derive(Debug, Clone, PartialEq)]
struct Model {
    loaded: bool,
    /// از باز شدن فایل تا نمایش اولین فریم؛ mpv در این مدت مکث است.
    starting: bool,
    /// کاربر پخش می‌خواهد (در زمان `starting` با مکث واقعی mpv فرق دارد).
    wants_play: bool,
    paused: bool,
    ended: bool,
    position: f64,
    duration: f64,
    volume: f64,
    muted: bool,
    dropped: f64,
    fps: f64,
    speed: f64,
    width: f64,
    height: f64,
    buffering: bool,
    seekable: bool,
    /// فقط در حافظهٔ خود mpv می‌شود جابه‌جا شد.
    partial: bool,
    route: Route,
    subtitle_delay: f64,
    audio_delay: f64,
    codec: String,
    pixels: String,
    tracks: Vec<Track>,
    chapters: Vec<Chapter>,
    /// کاربر زیرنویس را خاموش کرده است؛ در فایل بعدی هم خاموش می‌ماند.
    subtitles_off: bool,
    error: Option<String>,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            loaded: false,
            starting: false,
            wants_play: false,
            paused: false,
            ended: false,
            position: 0.0,
            duration: 0.0,
            volume: 100.0,
            muted: false,
            dropped: 0.0,
            fps: 0.0,
            speed: 1.0,
            width: 0.0,
            height: 0.0,
            buffering: false,
            seekable: true,
            partial: false,
            subtitle_delay: 0.0,
            audio_delay: 0.0,
            codec: String::new(),
            pixels: String::new(),
            route: Route::default(),
            tracks: Vec::new(),
            chapters: Vec::new(),
            subtitles_off: false,
            error: None,
        }
    }
}

impl Model {
    fn opening(&mut self) {
        *self = Self {
            starting: true,
            wants_play: true,
            volume: self.volume,
            muted: self.muted,
            speed: self.speed,
            subtitles_off: self.subtitles_off,
            // اگر فیلم بعد همین‌ها را داشته باشد، mpv دوباره خبر نمی‌دهد.
            route: std::mem::take(&mut self.route),
            ..Self::default()
        };
    }

    fn state(&self) -> PlaybackState {
        if self.error.is_some() {
            PlaybackState::Stopped
        } else if self.starting {
            if self.wants_play {
                PlaybackState::Playing
            } else {
                PlaybackState::Paused
            }
        } else if !self.loaded {
            PlaybackState::Idle
        } else if self.ended {
            PlaybackState::Ended
        } else if self.paused {
            PlaybackState::Paused
        } else {
            PlaybackState::Playing
        }
    }

    fn flag(&mut self, name: &str, value: Option<bool>) {
        match name {
            "pause" => self.paused = value.unwrap_or(self.paused),
            "eof-reached" => self.ended = value.unwrap_or(false),
            "mute" => self.muted = value.unwrap_or(self.muted),
            "seekable" => self.seekable = value.unwrap_or(false),
            "partially-seekable" => self.partial = value.unwrap_or(false),
            "paused-for-cache" => self.buffering = value.unwrap_or(false),
            _ => {}
        }
    }

    fn text(&mut self, name: &str, value: Option<&str>) {
        let value = value.unwrap_or_default().to_owned();
        match name {
            "video-format" => self.codec = value,
            "video-params/pixelformat" => self.pixels = value,
            name => self.route.learn(name, &value),
        }
    }

    fn number(&mut self, name: &str, value: Option<f64>) {
        match name {
            "time-pos" => self.position = value.unwrap_or(0.0),
            "duration" => self.duration = value.unwrap_or(0.0),
            "volume" => self.volume = value.unwrap_or(self.volume),
            "speed" => self.speed = value.unwrap_or(self.speed),
            "dwidth" => self.width = value.unwrap_or(0.0),
            "dheight" => self.height = value.unwrap_or(0.0),
            "container-fps" => self.fps = value.unwrap_or(0.0),
            "sub-delay" => self.subtitle_delay = value.unwrap_or(0.0),
            "audio-delay" => self.audio_delay = value.unwrap_or(0.0),
            "frame-drop-count" => self.dropped = value.unwrap_or(0.0),
            _ => {}
        }
    }
}

/// آیا نام قالب پیکسل، مثل `yuv420p10` یا `p010`، بیشتر از ۸ بیت برای هر رنگ دارد؟
fn is_deep(pixels: &str) -> bool {
    let digits = |from: usize| pixels.get(from..).unwrap_or_default();
    match pixels.find("p0") {
        Some(0) => true,
        _ => ["p9", "p10", "p12", "p14", "p16"]
            .iter()
            .any(|bits| digits(4).contains(bits)),
    }
}

/// بخشی از mpv که تصویر را می‌کشد؛ مثل `vo/libmpv/opengl` یا `libmpv_render`.
fn is_picture_part(prefix: &str) -> bool {
    prefix.starts_with("vo") || prefix.starts_with("libmpv_render")
}

/// آنچه لایهٔ رابط باید پس از [`Player::poll`] انجام دهد.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Poll {
    /// فایل آمادهٔ نمایش است؛ پس از کشیدن اولین فریم [`Player::begin`] صدا زده شود.
    pub ready: bool,
    /// فایلی که با [`Player::add_track`] داده شد زیرنویس یا صدای قابل استفاده‌ای نداشت.
    pub track_rejected: bool,
    /// خطاهای کشیدن تصویر؛ تا وقتی سایه‌زن خراب کنار نرود، mpv به‌جای فیلم صفحهٔ آبی می‌کشد.
    pub picture_errors: Vec<String>,
    /// جواب [`Player::ask_picture`]؛ `Some(None)` یعنی تصویری نبود.
    pub picture: Option<Option<Thumbnail>>,
}

/// مقصد آخرین پرش، تا وقتی معلوم شود فیلم واقعاً همان‌جا رسیده است.
///
/// اگر ترکی درست پیش از پرش عوض شود، mpv گاهی به‌جای مقصد به فریم کلیدی بعدی می‌رود
/// و چند ثانیه از فیلم جا می‌افتد. در آن صورت پرش یک بار دیگر انجام می‌شود.
#[derive(Debug, Clone, Copy)]
struct Aim {
    target: f64,
    since: Instant,
    /// وقتی mpv گفت پرش تمام شده است
    arrived: Option<Instant>,
    tries: u8,
}

impl Aim {
    const WATCH: Duration = Duration::from_millis(1500);
    const TRIES: u8 = 3;
    /// پرشی که mpv نپذیرفته، بیشتر از این منتظر نمی‌ماند.
    const PATIENCE: Duration = Duration::from_secs(3);
    /// پیشرفت عادی پخش از این بیشتر جلو نمی‌افتد.
    const SLACK: f64 = 0.4;

    fn new(target: f64, tries: u8) -> Self {
        Self {
            target,
            since: Instant::now(),
            arrived: None,
            tries,
        }
    }

    /// `after` ثانیه پس از رسیدن، فیلم خیلی جلوتر از جایی است که باید باشد.
    fn missed(&self, position: f64, speed: f64, after: f64) -> bool {
        self.tries < Self::TRIES && position > self.target + after * speed + Self::SLACK
    }
}

/// نام زنجیرهٔ صدا در mpv.
const SOUND: &str = "maka";

/// نشانهٔ پاسخ [`Player::add_track`] در رویدادهای mpv.
const ADD_TRACK: u64 = 1;
const PICTURE: u64 = 2;

/// یک پخش‌کنندهٔ مستقل؛ هر پنجره یکی دارد.
pub struct Player {
    handle: Arc<Handle>,
    model: RefCell<Model>,
    aim: Cell<Option<Aim>>,
}

impl Player {
    /// `wakeup` از نخ mpv صدا زده می‌شود و فقط باید نخ رابط را برای [`Player::poll`] بیدار کند.
    pub fn new(wakeup: impl Fn() + Send + Sync + 'static) -> Result<Self, PlayerError> {
        let api = Api::load().map_err(|reason| {
            eprintln!("libmpv: {reason}");
            PlayerError::LibraryMissing(reason)
        })?;
        let raw = unsafe { (api.create)() };
        if raw.is_null() {
            return Err(PlayerError::Mpv("mpv_create".into()));
        }
        let wakeup: Notify = Box::new(wakeup);
        let handle = Arc::new(Handle {
            api,
            raw,
            wakeup: Box::into_raw(Box::new(wakeup)),
        });
        for (name, value) in OPTIONS {
            let (name, value) = (c_string(name)?, c_string(value)?);
            let code =
                unsafe { (handle.api.set_option_string)(raw, name.as_ptr(), value.as_ptr()) };
            // نسخه‌های libmpv ممکن است بدون بعضی قابلیت‌ها (مثل Lua) ساخته شده باشند.
            if code < 0 && name.as_c_str() == c"vo" {
                handle.check(code)?;
            }
        }
        unsafe {
            handle.check((handle.api.initialize)(raw))?;
            handle.check((handle.api.request_log_messages)(raw, c"error".as_ptr()))?;
            for (name, format) in OBSERVED {
                handle.check((handle.api.observe_property)(
                    raw,
                    0,
                    name.as_ptr(),
                    *format,
                ))?;
            }
            (handle.api.set_wakeup_callback)(raw, Some(call_notify), handle.wakeup.cast());
        }
        Ok(Self {
            handle,
            model: RefCell::default(),
            aim: Cell::default(),
        })
    }

    /// باز کردن فایل و شروع پخش پس از آماده شدن اولین فریم.
    ///
    /// باید پس از ساخت [`VideoRenderer`] صدا زده شود، وگرنه mpv تصویر را کنار می‌گذارد.
    pub fn open(&self, file: &Path) -> Result<(), PlayerError> {
        self.open_address(file.to_str().ok_or(PlayerError::InvalidPath)?, 0.0)
    }

    /// مثل [`Player::open`]، برای نشانی وب یا ادامه از ثانیهٔ `start`.
    pub fn open_address(&self, address: &str, start: f64) -> Result<(), PlayerError> {
        self.aim.set(None);
        self.model.borrow_mut().opening();
        // با مکث باز می‌شود تا آماده شدن پردازندهٔ گرافیک فریم‌های اول را نیندازد.
        self.set_flag("pause", true)?;
        // انتخاب و تأخیر فایل قبلی به این فایل ربطی ندارد؛ زبان ترجیحی می‌ماند.
        let subtitles = if self.model.borrow().subtitles_off {
            "no"
        } else {
            "auto"
        };
        self.set_text("sid", subtitles)?;
        self.set_text("aid", "auto")?;
        self.set_subtitle_timing(1.0, 0.0)?;
        self.set_audio_delay(0.0)?;
        self.set_text("start", &format!("{:.3}", start.max(0.0)))?;
        self.command(&["loadfile", address, "replace"])
    }

    /// بستن فیلم باز، تا وقتی نشانی فیلم بعدی آماده شود.
    pub fn stop(&self) -> Result<(), PlayerError> {
        self.aim.set(None);
        self.model.borrow_mut().opening();
        self.command(&["stop"])
    }

    /// روشن یا خاموش کردن پخش از سایت‌ها با برنامهٔ yt-dlp؛ `script_runner` موتور
    /// جاوااسکریپتی است که yt-dlp برای یوتیوب لازم دارد.
    pub fn set_sites(&self, tool: Option<(&Path, &Path)>) -> Result<(), PlayerError> {
        if let Some((tool, script_runner)) = tool {
            // %n% یعنی n بایت بعدی عیناً مقدار است، حتی اگر ویرگول داشته باشد.
            let quoted = |text: String| format!("%{}%{text}", text.len());
            let text = |path: &Path| {
                path.to_str()
                    .map(str::to_owned)
                    .ok_or(PlayerError::InvalidPath)
            };
            self.set_text(
                "script-opts",
                &format!("ytdl_hook-ytdl_path={}", quoted(text(tool)?)),
            )?;
            let runner = quoted(format!("quickjs:{}", text(script_runner)?));
            self.set_text("ytdl-raw-options", &format!("js-runtimes={runner}"))?;
            self.set_text("ytdl-format", "bestvideo[height<=?1080]+bestaudio/best")?;
        }
        self.set_flag("ytdl", tool.is_some())
    }

    /// شروع واقعی پخش پس از نمایش اولین فریم.
    pub fn begin(&self) -> Result<(), PlayerError> {
        let play = {
            let mut model = self.model.borrow_mut();
            if !model.starting {
                return Ok(());
            }
            model.starting = false;
            model.paused = !model.wants_play;
            model.wants_play
        };
        self.set_flag("pause", !play)
    }

    pub fn toggle_pause(&self) -> Result<(), PlayerError> {
        let state = self.status().state;
        match state {
            PlaybackState::Idle | PlaybackState::Stopped => Ok(()),
            PlaybackState::Ended => {
                self.seek_to(0.0)?;
                self.set_flag("pause", false)
            }
            PlaybackState::Playing | PlaybackState::Paused => {
                let pause = state == PlaybackState::Playing;
                let starting = {
                    let mut model = self.model.borrow_mut();
                    model.wants_play = !pause;
                    model.starting
                };
                if starting {
                    Ok(())
                } else {
                    self.set_flag("pause", pause)
                }
            }
        }
    }

    pub fn seek_to(&self, seconds: f64) -> Result<(), PlayerError> {
        if !self.model.borrow().loaded {
            return Ok(());
        }
        let target = seconds.max(0.0);
        self.aim.set(Some(Aim::new(target, 0)));
        self.command(&["seek", &target.to_string(), "absolute"])
    }

    pub fn seek_by(&self, seconds: f64) -> Result<(), PlayerError> {
        if !self.model.borrow().loaded {
            return Ok(());
        }
        self.aim.set(None);
        self.command(&["seek", &seconds.to_string(), "relative+exact"])
    }

    /// پرش دقیق به یک لحظه، برای شروع یک جمله؛ کمی کندتر از [`Player::seek_to`].
    pub fn seek_exactly(&self, seconds: f64) -> Result<(), PlayerError> {
        if !self.model.borrow().loaded {
            return Ok(());
        }
        let target = seconds.max(0.0);
        self.aim.set(Some(Aim::new(target, 0)));
        self.command(&["seek", &target.to_string(), "absolute+exact"])
    }

    /// پرش هنوز تمام نشده و جای فیلم در [`Player::status`] شاید مال پیش از آن باشد.
    pub fn is_jumping(&self) -> bool {
        let aim = self.aim.get();
        aim.is_some_and(|a| a.arrived.is_none() && a.since.elapsed() < Aim::PATIENCE)
    }

    /// با هر جای تازهٔ فیلم صدا زده می‌شود.
    fn check_aim(&self, position: f64, speed: f64) {
        let Some(aim) = self.aim.get() else { return };
        let Some(after) = aim.arrived.map(|t| t.elapsed()) else {
            return;
        };
        if aim.missed(position, speed, after.as_secs_f64()) {
            self.aim.set(Some(Aim::new(aim.target, aim.tries + 1)));
            if let Err(e) = self.command(&["seek", &aim.target.to_string(), "absolute+exact"]) {
                eprintln!("mpv: {e}");
            }
        } else if after > Aim::WATCH {
            self.aim.set(None);
        }
    }

    pub fn play(&self) -> Result<(), PlayerError> {
        match self.status().state {
            PlaybackState::Paused | PlaybackState::Ended => self.toggle_pause(),
            _ => Ok(()),
        }
    }

    /// سرعت پخش؛ زیر و بمی صدا عوض نمی‌شود.
    pub fn set_speed(&self, speed: f64) -> Result<(), PlayerError> {
        self.set_number("speed", speed.clamp(0.25, 4.0))
    }

    /// زنجیرهٔ فیلتر صدا به زبان FFmpeg؛ بعد با [`Player::tune_sound`] زنده تنظیم می‌شود.
    pub fn set_sound_graph(&self, graph: &str) -> Result<(), PlayerError> {
        self.set_text("af", &format!("@{SOUND}:lavfi=[{graph}]"))
    }

    /// عوض کردن یک عدد در فیلتر `filter` (مثل `volume@main`) بدون قطع شدن صدا.
    pub fn tune_sound(&self, filter: &str, name: &str, value: f32) -> Result<(), PlayerError> {
        self.command(&["af-command", SOUND, name, &value.to_string(), filter])
    }

    /// بزرگ‌نمایی دقیق‌تر با کار بیشتر برای پردازندهٔ گرافیک.
    pub fn set_fine_scaling(&self, on: bool) -> Result<(), PlayerError> {
        let (scale, chroma) = if on {
            ("ewa_lanczossharp", "ewa_lanczossoft")
        } else {
            ("bilinear", "bilinear")
        };
        self.set_text("scale", scale)?;
        self.set_text("cscale", chroma)?;
        self.set_flag("sigmoid-upscaling", on)
    }

    /// صاف کردن پله‌های رنگ در آسمان و سایه‌ها.
    pub fn set_debanding(&self, on: bool) -> Result<(), PlayerError> {
        self.set_flag("deband", on)
    }

    /// سایه‌زن‌های mpv به ترتیب اجرا؛ فهرست خالی همه را کنار می‌گذارد.
    pub fn set_shaders(&self, files: &[PathBuf]) -> Result<(), PlayerError> {
        let files: Option<Vec<_>> = files.iter().map(|f| f.to_str()).collect();
        let separator = if cfg!(windows) { ";" } else { ":" };
        let files = files.ok_or(PlayerError::InvalidPath)?.join(separator);
        self.set_text("glsl-shaders", &files)
    }

    /// جای نگه داشتن سایه‌زن‌های آماده‌شده، تا بار بعد فوری اجرا شوند.
    pub fn set_shader_cache(&self, folder: &Path) -> Result<(), PlayerError> {
        let folder = folder.to_str().ok_or(PlayerError::InvalidPath)?;
        self.set_text("gpu-shader-cache-dir", folder)
    }

    pub fn set_volume(&self, volume: f64) -> Result<(), PlayerError> {
        self.set_number("volume", volume.clamp(0.0, 100.0))
    }

    pub fn set_muted(&self, muted: bool) -> Result<(), PlayerError> {
        self.set_flag("mute", muted)
    }

    /// جای عمودی زیرنویس بر حسب درصد ارتفاع تصویر؛ ۱۰۰ پایین‌ترین جاست.
    pub fn set_subtitle_position(&self, percent: f64) -> Result<(), PlayerError> {
        self.set_number("sub-pos", percent.clamp(0.0, 100.0).round())
    }

    /// اندازهٔ متن زیرنویس بر حسب درصد اندازهٔ عادی.
    pub fn set_subtitle_size(&self, percent: f64) -> Result<(), PlayerError> {
        self.set_number("sub-scale", percent.clamp(10.0, 1000.0) / 100.0)
    }

    /// پوشهٔ قلم‌هایی که روی کامپیوتر نصب نیستند.
    pub fn set_font_folder(&self, folder: &Path) -> Result<(), PlayerError> {
        let folder = folder.to_str().ok_or(PlayerError::InvalidPath)?;
        self.set_text("sub-fonts-dir", folder)
    }

    /// قلم زیرنویس‌هایی که خودشان قلم ندارند.
    pub fn set_subtitle_font(&self, family: &str) -> Result<(), PlayerError> {
        self.set_text("sub-font", family)
    }

    /// رنگ متن و آنچه آن را از تصویر جدا می‌کند. رنگ به شکل `#rrggbb` است.
    pub fn set_subtitle_look(&self, color: &str, edge: Edge) -> Result<(), PlayerError> {
        self.set_text("sub-color", color)?;
        let (border, shadow, back, style) = edge.values();
        self.set_number("sub-border-size", border)?;
        self.set_number("sub-shadow-offset", shadow)?;
        self.set_text("sub-shadow-color", back)?;
        // libmpv قدیمی این گزینه را ندارد و با رنگ پشت متن کادر می‌کشد.
        self.set_text("sub-border-style", style).or_else(|_| {
            let back = if edge == Edge::Box { back } else { "#00000000" };
            self.set_text("sub-back-color", back)
        })
    }

    /// با `true` زیرنویس‌هایی که قلم و رنگ خودشان را دارند هم با ظاهر انتخابی دیده می‌شوند.
    pub fn restyle_subtitles(&self, on: bool) -> Result<(), PlayerError> {
        self.set_text("sub-ass-override", if on { "force" } else { "scale" })
    }

    pub fn set_subtitle_delay(&self, seconds: f64) -> Result<(), PlayerError> {
        self.set_number("sub-delay", seconds)
    }

    /// زمان هر جمله: `زمان × speed + delay`.
    pub fn set_subtitle_timing(&self, speed: f64, delay: f64) -> Result<(), PlayerError> {
        self.set_number("sub-speed", speed)?;
        self.set_subtitle_delay(delay)
    }

    /// نشان دادن موقت یک زیرنویس، بی‌آنکه انتخاب بیننده برای فیلم بعد عوض شود.
    pub fn peek_subtitle(&self, id: Option<i64>) -> Result<(), PlayerError> {
        match id {
            Some(id) => self.set_text("sid", &id.to_string()),
            None => self.set_text("sid", "no"),
        }
    }

    /// زیرنویس دومی که بالای تصویر هم‌زمان دیده می‌شود.
    pub fn set_second_subtitle(&self, id: Option<i64>) -> Result<(), PlayerError> {
        match id {
            Some(id) => self.set_text("secondary-sid", &id.to_string()),
            None => self.set_text("secondary-sid", "no"),
        }
    }

    pub fn set_audio_delay(&self, seconds: f64) -> Result<(), PlayerError> {
        self.set_number("audio-delay", seconds)
    }

    /// هر فریم این‌قدر زودتر از زمان نمایشش داده شود؛ ثانیه.
    pub fn set_lead(&self, seconds: f64) -> Result<(), PlayerError> {
        self.set_number("video-timing-offset", seconds)
    }

    /// ساعت صدای همین فیلم، برای نخ‌های دیگر.
    pub fn clock(&self) -> SoundClock {
        SoundClock(Arc::downgrade(&self.handle))
    }

    /// قالب تصویر به نام ffmpeg، و این‌که بیشتر از ۸ بیت برای هر رنگ دارد.
    pub fn picture_format(&self) -> (String, bool) {
        let model = self.model.borrow();
        (model.codec.clone(), is_deep(&model.pixels))
    }

    pub fn route(&self) -> Route {
        let model = self.model.borrow();
        Route {
            codec: model.codec.clone(),
            deep: is_deep(&model.pixels),
            ..model.route.clone()
        }
    }

    pub fn chapters(&self) -> Vec<Chapter> {
        self.model.borrow().chapters.clone()
    }

    pub fn tracks(&self) -> Vec<Track> {
        self.model.borrow().tracks.clone()
    }

    /// انتخاب یک ترک؛ `None` فقط زیرنویس را خاموش می‌کند.
    ///
    /// زبان ترک انتخاب‌شده برای فایل‌های بعدی هم ترجیح داده می‌شود.
    /// زبانی که در باز شدن فایل بعدی، یا دوبارهٔ همین فایل، مقدم است.
    pub fn prefer(&self, kind: TrackKind, language: &str) -> Result<(), PlayerError> {
        match kind {
            TrackKind::Audio => self.set_text(kind.language_option(), language),
            TrackKind::Subtitle => {
                self.model.borrow_mut().subtitles_off = false;
                self.set_text(kind.language_option(), &format!("{language},{PERSIAN}"))
            }
        }
    }

    pub fn select_track(&self, kind: TrackKind, id: Option<i64>) -> Result<(), PlayerError> {
        let Some(id) = id else {
            if kind == TrackKind::Subtitle {
                self.model.borrow_mut().subtitles_off = true;
                self.set_text("sid", "no")?;
            }
            return Ok(());
        };
        let language = {
            let mut model = self.model.borrow_mut();
            if kind == TrackKind::Subtitle {
                model.subtitles_off = false;
            }
            model
                .tracks
                .iter()
                .find(|t| t.kind == kind && t.id == id)
                .and_then(|t| t.language.clone())
        };
        if let Some(language) = language {
            self.prefer(kind, &language)?;
        }
        self.set_text(kind.selection_property(), &id.to_string())
    }

    /// صدای دیگری برای چند لحظه، بی‌آنکه زبانش برای فیلم‌های بعدی به یاد بماند.
    pub fn peek_audio(&self, id: i64) -> Result<(), PlayerError> {
        self.set_text("aid", &id.to_string())
    }

    /// افزودن فایل زیرنویس یا دوبله به ویدئوی باز و انتخاب آن.
    pub fn add_track(&self, kind: TrackKind, file: &Path) -> Result<(), PlayerError> {
        if !self.model.borrow().loaded {
            return Ok(());
        }
        let file = file.to_str().ok_or(PlayerError::InvalidPath)?;
        if kind == TrackKind::Subtitle {
            self.model.borrow_mut().subtitles_off = false;
        }
        self.request(ADD_TRACK, &[kind.add_command(), file, "select"])
    }

    /// زیرنویسی که خود برنامه ساخته است؛ `show` یعنی همان لحظه روشن شود.
    pub fn add_own_subtitle(
        &self,
        file: &Path,
        title: &str,
        language: &str,
        show: bool,
    ) -> Result<(), PlayerError> {
        let file = file.to_str().ok_or(PlayerError::InvalidPath)?;
        let how = if show { "select" } else { "auto" };
        self.command(&["sub-add", file, how, title, language])
    }

    /// فریم همین لحظه، بدون زیرنویس و تنظیم‌های تصویر؛ جواب با [`Player::poll`] می‌رسد.
    pub fn ask_picture(&self) -> Result<(), PlayerError> {
        self.request(PICTURE, &["screenshot-raw", "video"])
    }

    pub fn remove_subtitle(&self, id: i64) -> Result<(), PlayerError> {
        self.command(&["sub-remove", &id.to_string()])
    }

    pub fn status(&self) -> Status {
        let model = self.model.borrow();
        Status {
            state: model.state(),
            position: model.position,
            duration: model.duration,
            volume: model.volume,
            muted: model.muted,
            dropped_frames: model.dropped as u64,
            speed: model.speed,
            picture: (model.width, model.height),
            fps: model.fps,
            buffering: model.buffering,
            // پخش زنده مدت ندارد و خودش جای تازه را می‌گیرد.
            one_way: model.duration > 0.0 && (model.partial || !model.seekable),
            subtitle_delay: model.subtitle_delay,
            audio_delay: model.audio_delay,
            error: model.error.clone(),
        }
    }

    /// خواندن همهٔ رویدادهای منتظر؛ هرگز معطل نمی‌ماند.
    pub fn poll(&self) -> Poll {
        let mut poll = Poll::default();
        let mut model = self.model.borrow_mut();
        loop {
            // رویداد تا فراخوانی بعدی wait_event معتبر است.
            let event = unsafe { &*(self.handle.api.wait_event)(self.handle.raw, 0.0) };
            match event.event_id {
                sys::EVENT_NONE => return poll,
                sys::EVENT_START_FILE => model.error = None,
                sys::EVENT_FILE_LOADED => model.loaded = true,
                sys::EVENT_PLAYBACK_RESTART => {
                    poll.ready |= model.starting;
                    if let Some(mut aim) = self.aim.get() {
                        aim.arrived = Some(Instant::now());
                        self.aim.set(Some(aim));
                    }
                }
                sys::EVENT_END_FILE => {
                    let end = unsafe { &*event.data.cast::<sys::MpvEventEndFile>() };
                    if end.reason == sys::END_FILE_ERROR {
                        model.loaded = false;
                        model.starting = false;
                        model.error = Some(self.handle.error_text(end.error));
                    }
                }
                sys::EVENT_COMMAND_REPLY if event.error < 0 => {
                    // مثلاً seek در فایلی که قابل جابه‌جایی نیست؛ پخش ادامه دارد.
                    eprintln!("mpv: {}", self.handle.error_text(event.error));
                    poll.track_rejected |= event.reply_userdata == ADD_TRACK;
                    if event.reply_userdata == PICTURE {
                        poll.picture = Some(None);
                    }
                }
                sys::EVENT_COMMAND_REPLY if event.reply_userdata == PICTURE => {
                    let node = unsafe { event.data.cast::<sys::MpvNode>().as_ref() };
                    let picture = node.and_then(|n| unsafe { tracks::read_picture(n) });
                    poll.picture = Some(picture);
                }
                sys::EVENT_LOG_MESSAGE => {
                    let message = unsafe { &*event.data.cast::<sys::MpvEventLogMessage>() };
                    let text = |t| unsafe { CStr::from_ptr(t) }.to_string_lossy();
                    let line = text(message.text).trim_end().to_owned();
                    let prefix = text(message.prefix);
                    if is_picture_part(&prefix) {
                        poll.picture_errors.push(line);
                    } else {
                        eprintln!("mpv: {prefix}: {line}");
                    }
                }
                sys::EVENT_PROPERTY_CHANGE => {
                    let property = unsafe { &*event.data.cast::<sys::MpvEventProperty>() };
                    let name = unsafe { CStr::from_ptr(property.name) }.to_string_lossy();
                    // format وقتی مقدار در دسترس نیست NONE است و data خالی می‌ماند.
                    match property.format {
                        sys::FORMAT_FLAG => {
                            let value = unsafe { *property.data.cast::<c_int>() } != 0;
                            model.flag(&name, Some(value));
                        }
                        sys::FORMAT_DOUBLE => {
                            let value = unsafe { *property.data.cast::<f64>() };
                            model.number(&name, Some(value));
                            if name == "time-pos" {
                                self.check_aim(value, model.speed);
                            }
                        }
                        sys::FORMAT_STRING => {
                            let text = unsafe { *property.data.cast::<*const c_char>() };
                            let text = unsafe { CStr::from_ptr(text) }.to_string_lossy();
                            model.text(&name, Some(&text));
                        }
                        sys::FORMAT_NODE => {
                            let node = unsafe { &*property.data.cast::<sys::MpvNode>() };
                            if name == "chapter-list" {
                                model.chapters = unsafe { tracks::read_chapters(node) };
                            } else {
                                model.tracks = unsafe { tracks::read_tracks(node) };
                            }
                        }
                        _ => {
                            model.flag(&name, None);
                            model.text(&name, None);
                            model.number(&name, None);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn command(&self, args: &[&str]) -> Result<(), PlayerError> {
        self.request(0, args)
    }

    fn request(&self, reply: u64, args: &[&str]) -> Result<(), PlayerError> {
        let args = args
            .iter()
            .map(|a| c_string(a))
            .collect::<Result<Vec<_>, _>>()?;
        let mut pointers: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
        pointers.push(ptr::null());
        // mpv آرگومان‌ها را پیش از برگشت کپی می‌کند.
        let code =
            unsafe { (self.handle.api.command_async)(self.handle.raw, reply, pointers.as_ptr()) };
        self.handle.check(code)
    }

    fn set_flag(&self, name: &str, value: bool) -> Result<(), PlayerError> {
        let mut value = c_int::from(value);
        self.set_property(name, sys::FORMAT_FLAG, (&raw mut value).cast())
    }

    fn set_number(&self, name: &str, mut value: f64) -> Result<(), PlayerError> {
        self.set_property(name, sys::FORMAT_DOUBLE, (&raw mut value).cast())
    }

    fn set_text(&self, name: &str, value: &str) -> Result<(), PlayerError> {
        let value = c_string(value)?;
        let mut pointer = value.as_ptr();
        self.set_property(name, sys::FORMAT_STRING, (&raw mut pointer).cast())
    }

    fn set_property(
        &self,
        name: &str,
        format: c_int,
        data: *mut c_void,
    ) -> Result<(), PlayerError> {
        let name = c_string(name)?;
        // mpv مقدار را پیش از برگشت کپی می‌کند.
        let code = unsafe {
            (self.handle.api.set_property_async)(self.handle.raw, 0, name.as_ptr(), format, data)
        };
        self.handle.check(code)
    }
}

fn c_string(text: &str) -> Result<CString, PlayerError> {
    CString::new(text).map_err(|_| PlayerError::InvalidPath)
}

type Loader<'a> = &'a dyn Fn(&CStr) -> *const c_void;

/// می‌گوید همین لحظه کجای فیلم شنیده می‌شود؛ از هر نخی قابل پرسیدن است.
#[derive(Clone)]
pub struct SoundClock(Weak<Handle>);

impl SoundClock {
    /// ثانیهٔ فیلم و سرعت گذشتن آن؛ سرعت صفر یعنی فیلم ایستاده است.
    ///
    /// صدای قطع‌شده هم جلو می‌رود. وسط جابه‌جایی یا بعد از بسته شدن فیلم `None` است.
    pub fn now(&self) -> Option<(f64, f64)> {
        let handle = self.0.upgrade()?;
        let mut idle: c_int = 0;
        let mut speed = 0.0f64;
        let mut at = 0.0f64;
        let read = |name: &CStr, format, value: *mut c_void| {
            let code =
                unsafe { (handle.api.get_property)(handle.raw, name.as_ptr(), format, value) };
            code >= 0
        };
        let known = read(c"core-idle", sys::FORMAT_FLAG, (&raw mut idle).cast())
            && read(c"speed", sys::FORMAT_DOUBLE, (&raw mut speed).cast())
            // فیلم بی‌صدا فقط جای تصویر را دارد.
            && (read(c"audio-pts", sys::FORMAT_DOUBLE, (&raw mut at).cast())
                || read(c"time-pos", sys::FORMAT_DOUBLE, (&raw mut at).cast()));
        (known && at.is_finite()).then_some((at, if idle == 0 { speed } else { 0.0 }))
    }

    /// بلندی صدا به درصد؛ صدای قطع‌شده صفر است.
    pub(crate) fn loudness(&self) -> f64 {
        let Some(handle) = self.0.upgrade() else {
            return 0.0;
        };
        let (mut volume, mut muted) = (0.0f64, 0 as c_int);
        let read = |name: &CStr, format, value: *mut c_void| unsafe {
            (handle.api.get_property)(handle.raw, name.as_ptr(), format, value)
        };
        read(c"volume", sys::FORMAT_DOUBLE, (&raw mut volume).cast());
        read(c"mute", sys::FORMAT_FLAG, (&raw mut muted).cast());
        if muted == 0 { volume } else { 0.0 }
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.0.strong_count() == 0
    }
}

unsafe extern "C" fn load_gl(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    // ctx فقط در طول render_context_create استفاده می‌شود و تا آن زمان زنده است.
    unsafe { (*ctx.cast::<Loader>())(CStr::from_ptr(name)).cast_mut() }
}

/// کشیدن ویدئو با OpenGL. ساخت، استفاده و حذف آن باید با همان زمینهٔ OpenGL فعال باشد.
pub struct VideoRenderer {
    raw: *mut sys::MpvRenderContext,
    on_frame: *mut Notify,
    handle: Arc<Handle>,
}

impl VideoRenderer {
    /// `on_frame` از نخ mpv صدا زده می‌شود و فقط باید درخواست بازترسیم بفرستد.
    ///
    /// # Safety
    /// زمینهٔ OpenGL باید در نخ جاری فعال باشد و `loader` نشانی تابع‌های همان زمینه را بدهد.
    pub unsafe fn new(
        player: &Player,
        loader: &dyn Fn(&CStr) -> *const c_void,
        on_frame: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, PlayerError> {
        let handle = player.handle.clone();
        let mut loader: Loader = loader;
        let mut gl = sys::MpvOpenGLInitParams {
            get_proc_address: load_gl,
            get_proc_address_ctx: (&raw mut loader).cast(),
        };
        let mut params = [
            param(
                sys::RENDER_PARAM_API_TYPE,
                c"opengl".as_ptr().cast_mut().cast(),
            ),
            param(sys::RENDER_PARAM_OPENGL_INIT_PARAMS, (&raw mut gl).cast()),
            param(sys::RENDER_PARAM_INVALID, ptr::null_mut()),
        ];
        let mut raw = ptr::null_mut();
        unsafe {
            handle.check((handle.api.render_context_create)(
                &mut raw,
                handle.raw,
                params.as_mut_ptr(),
            ))?;
            let on_frame: Notify = Box::new(on_frame);
            let on_frame = Box::into_raw(Box::new(on_frame));
            (handle.api.render_context_set_update_callback)(
                raw,
                Some(call_notify),
                on_frame.cast(),
            );
            Ok(Self {
                raw,
                on_frame,
                handle,
            })
        }
    }

    /// آیا فریم تازه‌ای برای کشیدن هست؟
    pub fn has_new_frame(&self) -> bool {
        const FRAME: u64 = 1;
        unsafe { (self.handle.api.render_context_update)(self.raw) & FRAME != 0 }
    }

    /// زمان نمایش فریمی که کشیده می‌شود، با ساعت [`Self::now`]. `None` یعنی همان فریم قبلی دوباره
    /// کشیده می‌شود. باید بین [`Self::has_new_frame`] و [`Self::render`] صدا زده شود.
    pub fn next_frame_time(&self) -> Option<i64> {
        const PRESENT: u64 = 1;
        const REDRAW: u64 = 2;
        let mut info = sys::MpvRenderFrameInfo::default();
        let ask = param(sys::RENDER_PARAM_NEXT_FRAME_INFO, (&raw mut info).cast());
        let code = unsafe { (self.handle.api.render_context_get_info)(self.raw, ask) };
        // بعضی نسخه‌های mpv برخلاف سندشان این زمان را به نانوثانیه می‌دهند.
        let is_nano = info.target_time / 100 > self.now().max(1_000_000);
        let time = info.target_time / if is_nano { 1000 } else { 1 };
        (code >= 0 && info.flags & PRESENT != 0 && info.flags & REDRAW == 0).then_some(time)
    }

    /// ساعت mpv، میکروثانیه
    pub fn now(&self) -> i64 {
        unsafe { (self.handle.api.get_time_us)(self.handle.raw) }
    }

    /// کشیدن فریم جاری در FBO. حالت OpenGL (از جمله FBO و viewport) تغییر می‌کند.
    pub fn render(&self, fbo: u32, width: u32, height: u32) -> Result<(), PlayerError> {
        let mut fbo = sys::MpvOpenGLFbo {
            fbo: fbo as c_int,
            w: width as c_int,
            h: height as c_int,
            internal_format: 0,
        };
        let mut flip: c_int = 0;
        // با فریم‌های میانی، mpv هر فریم را کمی زودتر می‌دهد و نباید منتظر زمانش بماند.
        let mut block: c_int = 0;
        let mut params = [
            param(
                sys::RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                (&raw mut block).cast(),
            ),
            param(sys::RENDER_PARAM_OPENGL_FBO, (&raw mut fbo).cast()),
            param(sys::RENDER_PARAM_FLIP_Y, (&raw mut flip).cast()),
            param(sys::RENDER_PARAM_INVALID, ptr::null_mut()),
        ];
        let code =
            unsafe { (self.handle.api.render_context_render)(self.raw, params.as_mut_ptr()) };
        self.handle.check(code)
    }

    /// خبر دادن نمایش فریم به mpv برای زمان‌بندی دقیق‌تر.
    pub fn report_swap(&self) {
        unsafe { (self.handle.api.render_context_report_swap)(self.raw) }
    }
}

impl Drop for VideoRenderer {
    fn drop(&mut self) {
        unsafe {
            (self.handle.api.render_context_free)(self.raw);
            drop(Box::from_raw(self.on_frame));
        }
    }
}

fn param(kind: c_int, data: *mut c_void) -> sys::MpvRenderParam {
    sys::MpvRenderParam { kind, data }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing() -> Model {
        let mut m = Model::default();
        m.opening();
        m.loaded = true;
        m.starting = false;
        m
    }

    #[test]
    fn a_jump_that_lands_past_its_target_is_noticed() {
        let aim = Aim::new(96.2, 0);
        assert!(aim.missed(104.2, 1.0, 0.3));
        // پخش عادی پس از رسیدن
        assert!(!aim.missed(96.3, 1.0, 0.1));
        assert!(!aim.missed(98.2, 2.0, 1.0));
        // بعد از چند بار، هر جا که رسید همان است.
        assert!(!Aim::new(96.2, Aim::TRIES).missed(104.2, 1.0, 0.3));
    }

    #[test]
    fn deep_pictures_are_known_by_their_pixels() {
        for deep in ["yuv420p10", "p010", "yuv444p12", "yuv420p10le"] {
            assert!(is_deep(deep), "{deep}");
        }
        for usual in ["yuv420p", "nv12", "", "yuv444p", "bgr0"] {
            assert!(!is_deep(usual), "{usual}");
        }
    }

    #[test]
    fn nothing_loaded_is_idle() {
        assert_eq!(Model::default().state(), PlaybackState::Idle);
    }

    #[test]
    fn opening_counts_as_playing_even_though_mpv_is_paused() {
        let mut m = Model::default();
        m.opening();
        m.flag("pause", Some(true));
        assert_eq!(m.state(), PlaybackState::Playing);
        m.wants_play = false;
        assert_eq!(m.state(), PlaybackState::Paused);
    }

    #[test]
    fn pause_resume_and_end_are_reported() {
        let mut m = playing();
        assert_eq!(m.state(), PlaybackState::Playing);
        m.flag("pause", Some(true));
        assert_eq!(m.state(), PlaybackState::Paused);
        // در پایان فایل، keep-open هم‌زمان مکث را هم روشن می‌کند.
        m.flag("eof-reached", Some(true));
        assert_eq!(m.state(), PlaybackState::Ended);
        m.flag("eof-reached", Some(false));
        m.flag("pause", Some(false));
        assert_eq!(m.state(), PlaybackState::Playing);
    }

    #[test]
    fn a_failed_file_is_stopped_and_the_next_one_clears_the_error() {
        let mut m = playing();
        m.error = Some("bad file".into());
        assert_eq!(m.state(), PlaybackState::Stopped);
        m.opening();
        assert_eq!(m.state(), PlaybackState::Playing);
        assert_eq!(m.error, None);
    }

    #[test]
    fn opening_another_file_keeps_volume_and_mute() {
        let mut m = playing();
        m.number("volume", Some(35.0));
        m.flag("mute", Some(true));
        m.number("time-pos", Some(12.0));
        m.opening();
        assert_eq!((m.volume, m.muted, m.position), (35.0, true, 0.0));
    }

    #[test]
    fn opening_another_file_forgets_tracks_but_not_that_subtitles_are_off() {
        let mut m = playing();
        m.subtitles_off = true;
        m.number("sub-delay", Some(0.5));
        m.tracks.push(Track {
            kind: TrackKind::Subtitle,
            id: 1,
            title: None,
            language: None,
            external_file: None,
            channels: None,
            codec: String::new(),
            forced: false,
            selected: true,
        });
        m.opening();
        assert!(m.subtitles_off && m.tracks.is_empty());
        assert_eq!(m.subtitle_delay, 0.0);
    }

    #[test]
    fn unavailable_values_reset_time_but_not_volume() {
        let mut m = playing();
        m.number("time-pos", Some(12.0));
        m.number("volume", Some(40.0));
        m.number("time-pos", None);
        m.number("volume", None);
        assert_eq!((m.position, m.volume), (0.0, 40.0));
    }

    /// صدای بم با فرمان زنده بلندتر می‌شود، بدون ساخت دوبارهٔ زنجیره.
    #[test]
    fn sound_filters_are_tuned_while_the_file_is_open() {
        use std::time::{Duration, Instant};

        let folder = tempfile::tempdir().unwrap();
        let (input, output) = (folder.path().join("in.wav"), folder.path().join("out.wav"));
        let rate = 48_000u32;
        let samples: Vec<u8> = (0..rate * 2)
            .map(|i| f64::from(i) * 60.0 * std::f64::consts::TAU / f64::from(rate))
            .flat_map(|angle| ((angle.sin() * 3000.0) as i16).to_le_bytes())
            .collect();
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + samples.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 2).to_le_bytes());
        wav.extend(b"\x02\0\x10\0data");
        wav.extend((samples.len() as u32).to_le_bytes());
        wav.extend(samples);
        std::fs::write(&input, wav).unwrap();

        let Ok(player) = Player::new(|| {}) else {
            eprintln!("libmpv is not installed; skipped");
            return;
        };
        player.set_text("ao", "pcm").unwrap();
        player
            .set_text("ao-pcm-file", output.to_str().unwrap())
            .unwrap();
        player.set_text("audio-format", "s16").unwrap();
        player
            .set_sound_graph("lowshelf@bass=f=95:g=0,equalizer@high=f=3000:g=0")
            .unwrap();
        player.open(&input).unwrap();
        let until = |done: &dyn Fn() -> bool| {
            let began = Instant::now();
            while !done() {
                player.poll();
                assert!(began.elapsed() < Duration::from_secs(10), "too slow");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        until(&|| player.model.borrow().loaded);
        std::thread::sleep(Duration::from_millis(200));
        player.tune_sound("lowshelf@bass", "g", 12.0).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        player.begin().unwrap();
        until(&|| player.status().state == PlaybackState::Ended);
        drop(player);

        let heard = std::fs::read(&output).unwrap();
        let peak = heard[(heard.len() * 9 / 10) & !1..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b).unsigned_abs())
            .max()
            .unwrap();
        assert!(peak > 7000, "peak {peak}");
    }
}
