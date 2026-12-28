//! بازسازی فیلم با هوش مصنوعی هنگام پخش، بدون کند شدن فیلم.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use std::{fs, io};

use maka_ai::{Finish, Governor, Level, Wish, second_pass};
use maka_player::Status;
use maka_settings::default_settings_path;
use slint::{Timer, TimerMode};

use crate::app::{change_settings, settings};
use crate::labels::persian;
use crate::window::{AiState, PlayerWindow};

/// فاصلهٔ عوض کردن سایه‌زن هنگام کشیدن لغزنده یا مرز مقایسه
const PAUSE: Duration = Duration::from_millis(60);

/// فرصت دیده شدن پیام پیش از مکث
const NOTICE: Duration = Duration::from_millis(150);

/// آنچه به موتور پخش داده شده است.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shaders {
    level: Level,
    /// درصد شدت و مرز؛ گرد شده تا فایل‌های تکراری ساخته نشود.
    strength: u32,
    split: u32,
}

/// شرایطی که بار کارت گرافیک به آن وابسته است.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Conditions {
    source: (f64, f64),
    width: u32,
    fps: f64,
    speed: f64,
}

pub struct Ai {
    governor: RefCell<Governor>,
    conditions: Cell<Option<Conditions>>,
    shaders: Cell<Option<Shaders>>,
    /// `None` تا وقتی کارت گرافیک شناخته نشده است.
    card: RefCell<Option<Card>>,
    timer: Timer,
    /// سطح‌هایی که در این اجرا یک بار آماده شده‌اند.
    prepared: RefCell<HashSet<&'static str>>,
}

pub struct Card {
    pub name: String,
    /// سایه‌زن محاسباتی دارد.
    pub able: bool,
}

impl Default for Ai {
    fn default() -> Self {
        Self {
            governor: RefCell::new(Governor::new(wish())),
            conditions: Cell::default(),
            shaders: Cell::default(),
            card: RefCell::default(),
            timer: Timer::default(),
            prepared: RefCell::default(),
        }
    }
}

impl Ai {
    pub fn set_card(&self, card: Card) {
        self.card.replace(Some(card));
    }

    fn is_able(&self) -> bool {
        self.card.borrow().as_ref().is_none_or(|c| c.able)
    }

    /// فیلم بزرگ‌تر از پنجره جزئیات کافی دارد و شبکه برای آن اجرا نمی‌شود.
    fn is_needed(&self) -> bool {
        self.conditions
            .get()
            .is_some_and(|c| f64::from(c.width) > c.source.0 * 0.95)
    }

    pub fn is_running(&self) -> bool {
        self.shaders.get().is_some() && self.is_needed()
    }

    /// خلاصه برای `MAKA_STATS`
    pub fn describe(&self) -> String {
        let governor = self.governor.borrow();
        let load = governor.load().map_or(0.0, |l| l.part);
        format!("{:?} load={load:.2}", self.shaders.get())
    }
}

fn wish() -> Wish {
    Level::from_key(&settings().ai_level).map_or(Wish::Auto, Wish::Fixed)
}

fn folder() -> PathBuf {
    default_settings_path().with_file_name("ai")
}

/// نوشتن فایل، یک بار در هر اجرای برنامه؛ mpv هم هر نام را یک بار می‌خواند.
fn file(name: &str, text: impl FnOnce() -> String) -> io::Result<PathBuf> {
    thread_local! {
        static WRITTEN: RefCell<HashSet<String>> = RefCell::default();
    }
    let path = folder().join(name);
    if WRITTEN.with_borrow(|w| w.contains(name)) {
        return Ok(path);
    }
    if WRITTEN.with_borrow(HashSet::is_empty) {
        // مرحله‌های آخر اجرای قبلی
        let _ = fs::remove_dir_all(folder());
        fs::create_dir_all(folder())?;
    }
    fs::write(&path, text())?;
    WRITTEN.with_borrow_mut(|w| w.insert(name.to_owned()));
    Ok(path)
}

/// گزارش خطاهای تصویر، کنار تنظیمات؛ فقط روی همین کامپیوتر می‌ماند.
fn write_log(text: &str) {
    let path = default_settings_path().with_file_name("picture.log");
    // خطای تکراری نباید فایل را بی‌اندازه بزرگ کند.
    let is_big = fs::metadata(&path).is_ok_and(|m| m.len() > 200_000);
    let file = fs::OpenOptions::new()
        .create(true)
        .append(!is_big)
        .write(true)
        .truncate(is_big)
        .open(path);
    if let Err(e) = file.and_then(|mut f| f.write_all(text.as_bytes())) {
        eprintln!("گزارش نوشته نشد: {e}");
    }
}

impl Shaders {
    fn files(self) -> io::Result<Vec<PathBuf>> {
        let Self {
            level,
            strength,
            split,
        } = self;
        let key = level.key();
        let finish = Finish {
            strength: strength as f32 / 100.0,
            split: split as f32 / 1000.0,
        };
        Ok(vec![
            file(&format!("{key}.glsl"), || level.network().to_owned())?,
            file(&format!("{key}-{strength}-{split}.glsl"), || {
                level.finish(finish)
            })?,
            file("second.glsl", second_pass)?,
        ])
    }
}

impl PlayerWindow {
    /// زمان کشیدن یک فریم فیلم روی کارت گرافیک، بر حسب ثانیه
    pub fn measured(self: &Rc<Self>, times: &[f64]) {
        let Some(conditions) = self.ai.conditions.get() else {
            return;
        };
        if !self.ai.is_running() || self.model().get_magnified() {
            return;
        }
        // ساختن فریم‌های میانی هم سهمی از کارت گرافیک می‌خواهد.
        let part = if self.wanted_smooth().is_some() {
            0.75
        } else {
            1.0
        };
        let budget = part / (conditions.fps * conditions.speed);
        let mut governor = self.ai.governor.borrow_mut();
        let mut changed = false;
        for time in times {
            changed |= governor.measure(*time, budget);
        }
        drop(governor);
        if changed {
            // وسط کشیدن فریم نمی‌شود سایه‌زن را عوض کرد.
            let weak = Rc::downgrade(self);
            Timer::single_shot(Duration::ZERO, move || {
                if let Some(this) = weak.upgrade() {
                    this.refresh_ai();
                }
            });
        }
    }

    /// هماهنگ کردن سنجش با فیلم و پنجرهٔ فعلی
    pub fn watch_ai(&self, status: &Status, film_width: f64) {
        if status.picture.0 <= 0.0 {
            return;
        }
        let conditions = Conditions {
            source: status.picture,
            width: film_width.round() as u32,
            fps: if status.fps > 1.0 { status.fps } else { 25.0 },
            speed: status.speed,
        };
        if self.ai.conditions.replace(Some(conditions)) != Some(conditions) {
            self.ai.governor.borrow_mut().conditions_changed();
        }
    }

    /// رساندن سطح، شدت و مرز مقایسه به موتور پخش
    pub fn refresh_ai(&self) {
        let settings = settings();
        self.ai.governor.borrow_mut().set_wish(wish());
        let on = settings.ai && self.ai.is_able();
        let level = self.ai.governor.borrow().level();
        let wanted = level.filter(|_| on).map(|level| Shaders {
            level,
            strength: settings.ai_strength,
            split: if self.is_holding() {
                1000
            } else if self.is_comparing() {
                (self.split_at() * 500.0).round() as u32 * 2
            } else {
                0
            },
        });
        // آماده شدن سطح سنگین در اولین بار کشیدن تصویر را چند ثانیه نگه می‌دارد؛ پیش از آن
        // یک فریم فرصت هست که دلیل مکث دیده شود.
        if let Some(Shaders { level, .. }) = wanted
            && level >= Level::Strong
            && !self.ai.timer.running()
            && self.ai.prepared.borrow_mut().insert(level.key())
        {
            self.notify(&format!(
                "بازسازی «{}» آماده می‌شود؛ بار اول چند ثانیه مکث دارد.",
                level.title()
            ));
            self.try_again(NOTICE);
        }
        if self.ai.shaders.get() != wanted && !self.ai.timer.running() {
            self.ai.shaders.set(wanted);
            let files = wanted.map_or_else(|| Ok(Vec::new()), Shaders::files);
            match files {
                Ok(files) => self.run(|p| p.set_shaders(&files)),
                Err(e) => self.notify(&format!("بازسازی آماده نشد: {e}")),
            }
            // تغییرهای پشت سر هم، مثل کشیدن مرز، با فاصله اعمال شوند.
            self.try_again(PAUSE);
        }
        self.show_ai();
    }

    fn try_again(&self, after: Duration) {
        let id = self.id();
        self.ai.timer.start(TimerMode::SingleShot, after, move || {
            if let Some(this) = crate::app::window(id) {
                this.refresh_ai();
            }
        });
    }

    pub fn show_ai(&self) {
        let settings = settings();
        let governor = self.ai.governor.borrow();
        let load = governor.load().filter(|_| self.ai.is_running());
        let name = |level: Level| format!("«{}»", level.title());
        let able = self.ai.is_able();
        let note = if !able {
            "کارت گرافیک این دستگاه از این کار پشتیبانی نمی‌کند.".to_owned()
        } else if !settings.ai {
            "لبه‌ها و جزئیات فیلم با شبکهٔ عصبی دوباره ساخته می‌شود.".to_owned()
        } else if self.is_empty() {
            "با باز شدن فیلم شروع می‌شود.".to_owned()
        } else if !self.ai.is_needed() {
            "فیلم از اندازهٔ پنجره بزرگ‌تر است و بازسازی لازم ندارد.".to_owned()
        } else {
            match (governor.wish(), governor.level()) {
                (_, Some(_)) if load.is_none() && !governor.is_lowered() => {
                    "در حال سنجش توان کارت گرافیک".to_owned()
                }
                (_, None) => {
                    "این فیلم برای کارت گرافیک سنگین است؛ بازسازی کنار رفت تا فیلم روان بماند."
                        .to_owned()
                }
                (Wish::Auto, Some(level)) => {
                    format!("اکنون {}، به اندازهٔ توان کارت گرافیک", name(level))
                }
                (Wish::Fixed(wish), Some(level)) if wish != level => format!(
                    "{} برای این فیلم سنگین است؛ برای روان ماندن، {} اجرا می‌شود.",
                    name(wish),
                    name(level)
                ),
                (Wish::Fixed(_), Some(_)) => "روان اجرا می‌شود.".to_owned(),
            }
        };
        let choice = match governor.wish() {
            Wish::Auto => 0,
            Wish::Fixed(level) => Level::ALL.iter().position(|l| *l == level).unwrap_or(0) + 1,
        };
        let card = self.ai.card.borrow();
        self.model().set_ai(AiState {
            able,
            on: settings.ai && able,
            choice: choice as i32,
            strength: settings.ai_strength as f32 / 100.0,
            note: note.into(),
            load: load.map_or(-1.0, |l| (l.part * 100.0).round() as f32 / 100.0),
            load_text: load
                .map(|l| persian(&format!("{:.0}٪", l.part * 100.0)))
                .unwrap_or_default()
                .into(),
            card: card
                .as_ref()
                .map(|c| c.name.clone())
                .unwrap_or_default()
                .into(),
        });
    }

    /// کارت گرافیک نتوانست تصویر را بکشد؛ بازسازی کنار می‌رود تا خود فیلم دیده شود.
    pub fn picture_failed(&self, errors: &[String]) {
        let shaders = self.ai.shaders.get();
        let card = self.ai.card.borrow();
        let card = card.as_ref().map_or("?", |c| c.name.as_str());
        write_log(&format!(
            "{} | {card} | {shaders:?}\n{}\n",
            env!("CARGO_PKG_VERSION"),
            errors.join("\n")
        ));
        if shaders.is_some() && settings().ai {
            change_settings(|s| s.ai = false);
            self.notify(
                "کارت گرافیک نتوانست بازسازی را اجرا کند. بازسازی خاموش شد و فیلم عادی پخش می‌شود.",
            );
        }
    }

    pub fn choose_ai(&self, choice: i32) {
        let level = usize::try_from(choice - 1).ok();
        let level = level.and_then(|i| Level::ALL.get(i));
        let key = level.map_or("auto", |l| l.key()).to_owned();
        change_settings(|s| s.ai_level = key);
    }

    /// خاموش، خودکار و سپس هر چهار سطح
    pub fn next_ai(&self) {
        if !self.ai.is_able() {
            self.osd("enhance", "کارت گرافیک پشتیبانی نمی‌کند", None);
            return;
        }
        let (on, title) = match (settings().ai, wish()) {
            (false, _) => {
                self.choose_ai(0);
                (true, "خودکار")
            }
            (true, Wish::Auto) => {
                self.choose_ai(1);
                (true, Level::ALL[0].title())
            }
            (true, Wish::Fixed(level)) => match Level::ALL.iter().position(|l| *l > level) {
                Some(next) => {
                    self.choose_ai(next as i32 + 1);
                    (true, Level::ALL[next].title())
                }
                None => (false, "خاموش"),
            },
        };
        change_settings(|s| s.ai = on);
        self.osd("enhance", &format!("بازسازی: {title}"), None);
    }
}
