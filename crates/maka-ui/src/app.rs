//! وضعیت مشترک پنجره‌ها: تنظیمات، یادِ فیلم‌ها و تصمیم باز شدن فایل.
//!
//! هر پنجره موتور پخش و فهرست خودش را دارد. وضعیت مشترک فقط در نخ رابط و در
//! [`APP`] نگه‌داری می‌شود.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use maka_core::{OpenDecision, OpenSource, WindowContext, WindowId, decide_open};
use maka_library::Playlist;
use maka_settings::{Film, History, Settings, SettingsStore};
use slint::PlatformError;

use crate::window::PlayerWindow;

struct App {
    settings: SettingsStore,
    history: History,
    windows: BTreeMap<WindowId, Rc<PlayerWindow>>,
    context: WindowContext,
    next_id: WindowId,
    /// آخرین پنجره بسته شده و برنامه در حال پایان است.
    quitting: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// دسترسی کوتاه به وضعیت مشترک؛ درون `f` نباید تابع دیگری از این ماژول صدا زده شود.
fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> T {
    APP.with_borrow_mut(|app| f(app.as_mut().expect("app::init runs first")))
}

pub fn init(settings: SettingsStore, history: History) {
    APP.set(Some(App {
        settings,
        history,
        windows: BTreeMap::new(),
        context: WindowContext::default(),
        next_id: 1,
        quitting: false,
    }));
}

/// بستن همهٔ پنجره‌ها و موتورهای پخش، پس از پایان حلقهٔ رویداد.
///
/// اگر این کار به پاک‌سازی خودکار پایان نخ سپرده شود، mpv زیر قفل بارگذار ویندوز
/// منتظر پایان نخ‌های خودش می‌ماند و برنامه گاهی بسته نمی‌شود.
pub fn shut_down() {
    crate::phone::stop();
    crate::tv::stop();
    let app = APP.take();
    if std::env::var_os("MAKA_STATS").is_some() {
        let open = app.as_ref().map_or(0, |app| app.windows.len());
        println!("shut_down: {open} open");
    }
    drop(app);
    crate::study::finish_writing();
}

pub fn settings() -> Settings {
    with_app(|app| app.settings.get().clone())
}

pub fn window(id: WindowId) -> Option<Rc<PlayerWindow>> {
    with_app(|app| app.windows.get(&id).cloned())
}

/// پنجره‌ای که بیننده آخرین بار با آن کار کرده است.
pub fn active() -> Option<Rc<PlayerWindow>> {
    with_app(|app| {
        let last = app.context.last_active.and_then(|id| app.windows.get(&id));
        last.or_else(|| app.windows.values().next_back()).cloned()
    })
}

pub fn windows() -> Vec<Rc<PlayerWindow>> {
    with_app(|app| app.windows.values().cloned().collect())
}

/// برنامه در حال پایان است و فایل تازه را باید نسخهٔ بعدی باز کند.
pub fn is_quitting() -> bool {
    with_app(|app| app.quitting)
}

/// درخواست از طرف ویندوز؛ بدون فایل، پنجرهٔ موجود جلو می‌آید یا پنجرهٔ خالی باز می‌شود.
pub fn open_from_os(files: &[PathBuf]) -> Result<(), PlatformError> {
    open(files, OpenSource::Os)
}

pub fn open(files: &[PathBuf], source: OpenSource) -> Result<(), PlatformError> {
    let decision = with_app(|app| {
        let mode = app.settings.get().open_mode;
        decide_open(mode, source, app.context)
    });
    let existing = match decision {
        OpenDecision::Replace { target } => window(target),
        // پنجره‌ای که هنوز فایلی ندارد بی‌دلیل خالی نماند.
        OpenDecision::NewWindow => match source {
            OpenSource::Window { sender } => window(sender).filter(|w| w.is_empty()),
            OpenSource::Os => with_app(|app| app.windows.values().find(|w| w.is_empty()).cloned()),
        },
    };
    let target = match existing {
        Some(window) => {
            window.bring_to_front();
            window
        }
        None => PlayerWindow::create()?,
    };
    if !files.is_empty() {
        target.load(Playlist::open(files, settings().auto_add_folder_videos));
    }
    Ok(())
}

/// ثبت پنجرهٔ تازه و گرفتن شمارهٔ آن.
pub fn next_id() -> WindowId {
    with_app(|app| {
        let id = app.next_id;
        app.next_id += 1;
        id
    })
}

pub fn register(id: WindowId, window: Rc<PlayerWindow>) {
    with_app(|app| {
        app.windows.insert(id, window);
        app.context.last_active = Some(id);
    });
    crate::phone::show();
    crate::tv::show();
}

pub fn focus_changed(id: WindowId, focused: bool) {
    with_app(|app| {
        if focused {
            app.context.focused = Some(id);
            app.context.last_active = Some(id);
        } else if app.context.focused == Some(id) {
            app.context.focused = None;
        }
    });
}

pub fn films() -> Vec<Film> {
    with_app(|app| app.history.films().to_vec())
}

/// آنچه از این فیلم به یاد مانده، حتی اگر نام یا پوشه‌اش عوض شده باشد.
pub fn film(address: &str) -> Option<Film> {
    with_app(|app| app.history.find(address).cloned()).or_else(|| {
        let mark = mark(address);
        with_app(|app| app.history.find_moved(address, &mark))
    })
}

/// نشان محتوای فایل؛ برای وب و فایل ناخوانا خالی است. آخرین نشان می‌ماند، چون یک فیلم
/// چند بار پشت سر هم پرسیده می‌شود.
pub fn mark(address: &str) -> String {
    thread_local! {
        static LAST: RefCell<(String, u64, String)> = RefCell::default();
    }
    if crate::web::is_web(address) {
        return String::new();
    }
    let size = std::fs::metadata(address).map_or(0, |m| m.len());
    let known = LAST.with_borrow(|(a, s, m)| (a == address && *s == size).then(|| m.clone()));
    known.unwrap_or_else(|| {
        let mark = maka_settings::mark(std::path::Path::new(address)).unwrap_or_default();
        LAST.set((address.to_owned(), size, mark.clone()));
        mark
    })
}

/// شکست در ذخیرهٔ یادِ فیلم نباید پخش را به هم بزند.
pub fn remember(film: Film) {
    if let Err(e) = with_app(|app| app.history.remember(film)) {
        eprintln!("history: {e}");
    }
}

pub fn clear_history() -> std::io::Result<()> {
    with_app(|app| app.history.clear())
}

/// تغییر بی‌صدای یک تنظیم که در رابط دیده نمی‌شود.
pub fn save_quietly(change: impl FnOnce(&mut Settings)) {
    if let Err(e) = with_app(|app| app.settings.update(change)) {
        eprintln!("settings: {e}");
    }
}

pub fn change_settings(change: impl FnOnce(&mut Settings)) {
    let (saved, windows) = with_app(|app| {
        let saved = app.settings.update(change);
        (saved, app.windows.values().cloned().collect::<Vec<_>>())
    });
    for window in windows {
        window.show_settings();
        if let Err(e) = &saved {
            window.notify(&format!("تنظیمات ذخیره نشد: {e}"));
        }
    }
    crate::phone::refresh();
    crate::tv::show();
}

/// بیرون آوردن پنجرهٔ بسته‌شده از فهرست. با آزاد شدن نتیجه، موتور پخش آن بسته می‌شود؛
/// این کار باید بیرون از `with_app` باشد، چون بستن موتور ممکن است رویداد بفرستد.
#[must_use]
pub fn forget(id: WindowId) -> Option<Rc<PlayerWindow>> {
    with_app(|app| {
        if app.context.focused == Some(id) {
            app.context.focused = None;
        }
        let closed = app.windows.remove(&id);
        if app.context.last_active == Some(id) {
            app.context.last_active = app.windows.keys().next_back().copied();
        }
        closed
    })
}

pub fn quit_after_last_window() {
    let last = with_app(|app| {
        app.quitting = app.windows.is_empty();
        app.quitting
    });
    if last && let Err(e) = slint::quit_event_loop() {
        eprintln!("quit: {e}");
    }
}
