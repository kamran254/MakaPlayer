//! پخش از وب: لینک مستقیم، پخش زنده با انتخاب کیفیت، وصل شدن دوباره و افزونهٔ سایت‌ها.

use std::cell::{Cell, RefCell};
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use maka_core::PlaybackState;
use maka_player::Status;
use maka_settings::default_settings_path;
use maka_stream::Quality;
use slint::{ModelRc, Timer, TimerMode, VecModel};

use crate::app::{self, change_settings, settings};
use crate::labels::persian;
use crate::window::{PlayerWindow, TrackEntry};

/// پس از این همه تلاش پشت سر هم، اینترنت واقعاً قطع است.
const RETRIES: u32 = 6;
/// پخش این‌قدر که جلو برود، ارتباط دوباره سالم حساب می‌شود.
const HEALTHY: f64 = 8.0;
/// فیلمی که این‌قدر مانده به آخر تمام شود، واقعاً تمام شده است.
const REAL_END: f64 = 5.0;

/// فیلم وبی که اکنون باز است.
#[derive(Default)]
pub struct Web {
    /// نشانی‌ای که به موتور پخش داده شده؛ خالی یعنی فیلم از وب نیست یا هنوز باز نشده.
    opened: RefCell<String>,
    qualities: RefCell<Vec<Quality>>,
    quality: Cell<usize>,
    live: Cell<bool>,
    position: Cell<f64>,
    duration: Cell<f64>,
    /// جایی که پس از آخرین قطع شدن از آن ادامه داده شد.
    resumed: Cell<f64>,
    tries: Cell<u32>,
    waiting: Timer,
}

impl Web {
    pub fn leave(&self) {
        self.opened.borrow_mut().clear();
        self.qualities.borrow_mut().clear();
        self.position.set(0.0);
        self.duration.set(0.0);
        self.tries.set(0);
        self.live.set(false);
        self.waiting.stop();
    }

    /// پخش زنده آخر ندارد و «ادامهٔ تماشا» برای آن بی‌معنی است.
    pub fn is_live(&self) -> bool {
        self.live.get()
    }

    pub fn playing(&self, status: &Status) {
        if self.opened.borrow().is_empty()
            || self.waiting.running()
            || status.state != PlaybackState::Playing
            || status.position <= 0.0
        {
            return;
        }
        self.position.set(status.position);
        self.duration.set(status.duration);
        if status.position > self.resumed.get() + HEALTHY {
            self.tries.set(0);
        }
    }

    fn cut_off(&self, status: &Status) -> bool {
        if self.position.get() <= 0.0 {
            // هیچ‌وقت پخش نشده است؛ نشانی ایراد دارد نه ارتباط.
            return false;
        }
        let early = self.position.get() + REAL_END < self.duration.get();
        status.error.is_some() || status.state == PlaybackState::Ended && (early || self.live.get())
    }
}

impl PlayerWindow {
    pub fn open_web(&self, text: &str) {
        let address = text.trim();
        const KINDS: [&str; 7] = [
            "http://", "https://", "rtsp://", "rtsps://", "rtmp://", "rtmps://", "srt://",
        ];
        let lower = address.to_ascii_lowercase();
        let known = KINDS
            .iter()
            .any(|k| lower.starts_with(k) && lower.len() > k.len() + 3);
        if !known || address.contains(char::is_whitespace) {
            self.model()
                .set_web_note("نشانی کامل را بچسبانید؛ با https:// یا rtsp:// شروع می‌شود.".into());
            return;
        }
        self.model().set_web_note("".into());
        self.open_address(address);
    }

    /// باز کردن نشانی؛ در پخش چندکیفیتی اول فهرست کیفیت‌ها خوانده می‌شود.
    pub fn open_from_web(&self, address: &str, start: f64) {
        self.web.leave();
        self.show_qualities();
        if !maka_stream::is_playlist(address) {
            self.web.live.set(!address.starts_with("http"));
            self.open_stream(address, start);
            return;
        }
        self.run(|p| p.stop());
        self.notify("در حال گرفتن فیلم از وب");
        let (id, generation) = (self.id(), self.generation.get());
        let address = address.to_owned();
        std::thread::spawn(move || {
            // اگر فهرست خوانده نشد، خود mpv شانسش را امتحان می‌کند و علت خطا را می‌گوید.
            let found = maka_stream::read_playlist(&address).unwrap_or_default();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(this) = app::window(id) else { return };
                if this.generation.get() != generation {
                    return;
                }
                let first = maka_stream::starting_quality(&found.qualities);
                let opened = found
                    .qualities
                    .get(first)
                    .map_or(address, |q| q.address.clone());
                this.web.quality.set(first);
                this.web.live.set(found.live);
                this.web.qualities.replace(found.qualities);
                this.show_qualities();
                this.open_stream(&opened, start);
            });
        });
    }

    fn open_stream(&self, address: &str, start: f64) {
        address.clone_into(&mut self.web.opened.borrow_mut());
        let start = if self.web.live.get() { 0.0 } else { start };
        self.web.resumed.set(start);
        self.run(|p| p.open_address(address, start));
    }

    pub fn show_qualities(&self) {
        let qualities = self.web.qualities.borrow();
        let entries: Vec<_> = qualities
            .iter()
            .enumerate()
            .map(|(i, quality)| TrackEntry {
                note: "".into(),
                id: i as i32,
                label: quality_label(quality).into(),
                selected: i == self.web.quality.get(),
            })
            .collect();
        self.model()
            .set_qualities(ModelRc::new(VecModel::from(entries)));
    }

    pub fn choose_quality(&self, index: i32) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let address = self
            .web
            .qualities
            .borrow()
            .get(index)
            .map(|q| q.address.clone());
        if let Some(address) = address
            && self.web.quality.replace(index) != index
        {
            self.show_qualities();
            self.open_stream(&address, self.web.position.get());
        }
    }

    /// اگر فیلم وب وسط راه قطع شد، کمی بعد از همان‌جا ادامه می‌دهد.
    pub fn reconnect(&self, status: &Status) -> bool {
        if self.web.waiting.running() {
            return true;
        }
        if self.web.opened.borrow().is_empty() || !self.web.cut_off(status) {
            return false;
        }
        let tries = self.web.tries.get();
        if tries >= RETRIES {
            return false;
        }
        self.web.tries.set(tries + 1);
        self.notify("ارتباط قطع شد؛ دوباره وصل می‌شود");
        let id = self.id();
        self.web.waiting.start(
            TimerMode::SingleShot,
            Duration::from_secs(1 << tries.min(4)),
            move || {
                if let Some(this) = app::window(id) {
                    let address = this.web.opened.borrow().clone();
                    this.open_stream(&address, this.web.position.get());
                }
            },
        );
        true
    }

    // --- افزونهٔ سایت‌ها ---

    pub fn show_sites(&self, on: bool) {
        let model = self.model();
        let progress = PROGRESS.with(Cell::get);
        let ready = Tools::ready();
        model.set_sites(on);
        model.set_sites_ready(on && ready.is_some() && progress.is_none());
        let note = if let Some(done) = progress {
            persian(&format!("در حال دریافت افزونه، {:.0}٪", done * 100.0))
        } else if !on {
            "با افزونهٔ رایگان yt-dlp که حدود ۲۵ مگابایت دانلود می‌شود. رعایت شرایط هر سایت با شماست."
                .into()
        } else if let Some(problem) = PROBLEM.with_borrow(Clone::clone) {
            problem
        } else if ready.is_some() {
            "آماده است. نشانی صفحهٔ ویدئو را در «پخش از وب» بچسبانید. اگر سایتی باز نشد، افزونه را به‌روز کنید."
                .into()
        } else {
            "افزونه هنوز دریافت نشده است. یک بار خاموش و روشن کنید.".into()
        };
        model.set_sites_note(note.into());
        let tools = ready.filter(|_| on);
        self.run(|p| {
            p.set_sites(
                tools
                    .as_ref()
                    .map(|t| (t.finder.as_path(), t.runner.as_path())),
            )
        });
    }
}

fn quality_label(quality: &Quality) -> String {
    let rate = persian(&format!("{:.1}", quality.bandwidth as f64 / 1e6)).replace('.', "٫");
    match quality.height {
        Some(height) => persian(&format!("{height}، {rate} مگابیت")),
        None => format!("{rate} مگابیت"),
    }
}

thread_local! {
    /// پیشرفت دریافت افزونه، از ۰ تا ۱؛ فقط در نخ رابط.
    static PROGRESS: Cell<Option<f32>> = const { Cell::new(None) };
    static PROBLEM: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// yt-dlp نشانی ویدئو را پیدا می‌کند و QuickJS اسکریپت سایت را برای آن اجرا می‌کند.
struct Tools {
    finder: PathBuf,
    runner: PathBuf,
}

#[cfg(windows)]
const SOURCES: [&str; 2] = [
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
    "https://github.com/quickjs-ng/quickjs/releases/latest/download/qjs-windows-x86_64.exe",
];
#[cfg(not(windows))]
const SOURCES: [&str; 2] = [
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux",
    "https://github.com/quickjs-ng/quickjs/releases/latest/download/qjs-linux-x86_64",
];

impl Tools {
    fn place() -> Self {
        let folder = default_settings_path().with_file_name("sites");
        let name = |name| {
            folder
                .join(name)
                .with_extension(std::env::consts::EXE_EXTENSION)
        };
        Self {
            finder: name("yt-dlp"),
            runner: name("qjs"),
        }
    }

    fn ready() -> Option<Self> {
        let tools = Self::place();
        (tools.finder.is_file() && tools.runner.is_file()).then_some(tools)
    }

    fn get(&self, progress: impl Fn(f32)) -> io::Result<()> {
        if let Some(folder) = self.finder.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // دومی خیلی کوچک‌تر است؛ سهمش از پیشرفت هم کم است.
        for (source, file, from, share) in [
            (SOURCES[0], &self.finder, 0.0, 0.92),
            (SOURCES[1], &self.runner, 0.92, 0.08),
        ] {
            maka_stream::download(source, file, |p| progress(from + p * share))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))?;
            }
        }
        Ok(())
    }
}

pub fn toggle_sites() {
    let on = !settings().sites;
    change_settings(|s| s.sites = on);
    if on && Tools::ready().is_none() {
        get_sites();
    }
}

/// دریافت یا به‌روز کردن افزونه؛ سایت‌ها زود عوض می‌شوند و نسخهٔ کهنه از کار می‌افتد.
pub fn get_sites() {
    if PROGRESS.with(Cell::get).is_some() {
        return;
    }
    set_progress(Some(0.0));
    std::thread::spawn(|| {
        let shown = Cell::new(0);
        let result = Tools::place().get(|progress| {
            let percent = (progress * 100.0) as u32;
            if shown.replace(percent) != percent {
                let _ = slint::invoke_from_event_loop(move || set_progress(Some(progress)));
            }
        });
        let _ = slint::invoke_from_event_loop(move || {
            PROBLEM.set(result.err().map(|e| {
                eprintln!("sites: {e}");
                "دریافت نشد. اینترنت را بررسی کنید و دوباره خاموش و روشن کنید.".to_owned()
            }));
            set_progress(None);
        });
    });
}

fn set_progress(progress: Option<f32>) {
    PROGRESS.set(progress);
    let sites = settings().sites;
    for window in app::windows() {
        window.show_sites(sites);
    }
}

pub fn is_web(address: &str) -> bool {
    address.contains("://")
}

/// علت پخش نشدن، با زبانی که بیننده بتواند کاری برایش بکند.
pub fn playback_error(reason: &str, address: &str) -> String {
    let web = is_web(address);
    let page = address.starts_with("http");
    match reason {
        "loading failed" | "unrecognized file format" if page && !settings().sites => {
            "این نشانی باز نشد. اگر صفحهٔ سایتی مثل یوتیوب است، «یوتیوب و سایت‌های مشابه» را در تنظیمات روشن کنید؛ وگرنه اینترنت و نشانی را بررسی کنید."
                .into()
        }
        "loading failed" if web => {
            "این نشانی باز نشد. اینترنت و درستی نشانی را بررسی کنید.".into()
        }
        "unrecognized file format" if web => "در این نشانی ویدئویی پیدا نشد.".into(),
        "unrecognized file format" => "این فایل ویدئو نیست یا قالب آن شناخته نشد.".into(),
        "no audio or video data played" => "در این فایل صدا یا تصویر قابل پخشی پیدا نشد.".into(),
        "loading failed" => "این فایل باز نشد. شاید جابه‌جا یا حذف شده باشد.".into(),
        other => format!("این فایل پخش نشد: {other}"),
    }
}
