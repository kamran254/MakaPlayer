//! هستهٔ سیاست‌های پنجره و پخش Maka Player.
//!
//! این crate منطق خالص و تست‌پذیر سه تنظیم REQUIREMENTS.md را نگه می‌دارد تا
//! لایهٔ رابط کاربری (Qt/QML) و موتور پخش (libmpv) فقط آن را اعمال کنند:
//!
//! 1. [`always_on_top`] — با تنظیم «نمایش روی سایر پنجره‌ها» و وضعیت پخش،
//!    تصمیم می‌گیرد پنجره روی سایر پنجره‌ها باشد یا نه.
//! 2. [`decide_open`] — با تنظیم «باز کردن فایل جدید» و منبع درخواست
//!    (از داخل برنامه یا از ویندوز)، تصمیم می‌گیرد فایل در پنجرهٔ موجود
//!    جایگزین شود یا پنجرهٔ مستقل باز شود.
//! 3. [`extract_file_args`] — مسیر فایل‌هایی را که ویندوز هنگام «Open with» /
//!    دابل‌کلیک / آرگومان خط فرمان پاس داده است، از `argv` بیرون می‌کشد.

use maka_settings::{AlwaysOnTop, OpenMode};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// شناسهٔ یک پنجرهٔ پخش.
pub type WindowId = u64;

/// وضعیت پخش یک پنجره.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackState {
    /// هنوز فایلی بارگذاری نشده یا در حال آماده‌سازی است.
    #[default]
    Idle,
    /// در حال پخش.
    Playing,
    /// مکث‌شده.
    Paused,
    /// پخش تا انتها رسیده است.
    Ended,
    /// پخش متوقف یا فایل قابل پخش نبوده است.
    Stopped,
}

/// آیا پنجره باید روی سایر پنجره‌ها قرار بگیرد؟
///
/// - `Off`: هرگز
/// - `Always`: همیشه
/// - `Playing`: فقط وقتی [`PlaybackState::Playing`] است؛ با مکث یا پایان پخش
///   به حالت عادی برمی‌گردد و با ادامهٔ پخش دوباره روی سایر پنجره‌ها می‌رود.
pub fn always_on_top(mode: AlwaysOnTop, state: PlaybackState) -> bool {
    match mode {
        AlwaysOnTop::Off => false,
        AlwaysOnTop::Always => true,
        AlwaysOnTop::Playing => state == PlaybackState::Playing,
    }
}

/// منبع درخواست «باز کردن فایل».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenSource {
    /// از داخل خود برنامه (دکمهٔ باز کردن، منو، رها کردن فایل روی پنجره)
    Window { sender: WindowId },
    /// از طرف ویندوز (دابل‌کلیک، Open with، آرگومان خط فرمان)
    Os,
}

/// پنجره‌هایی که در حال حاضر باز هستند.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WindowContext {
    /// پنجره‌ای که همین حالا فوکوس دارد.
    pub focused: Option<WindowId>,
    /// آخرین پنجره‌ای که فوکوس داشته است.
    pub last_active: Option<WindowId>,
}

/// نتیجهٔ تصمیم «فایل کجا باز شود».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenDecision {
    /// جایگزینی فایل در همین پنجره.
    Replace { target: WindowId },
    /// ساخت پنجرهٔ مستقل؛ پنجره‌های قبلی دست نمی‌خورند.
    NewWindow,
}

/// تصمیم‌گیری برای باز کردن یک فایل جدید.
///
/// - حالت `NewWindow`: همیشه پنجرهٔ مستقل.
/// - حالت `Replace`:
///   - درخواست از داخل پنجره → همان پنجره جایگزین می‌شود.
///   - درخواست از طرف ویندوز → پنجرهٔ فعال، و اگر پنجره‌ای فعال نیست آخرین
///     پنجرهٔ فعال جایگزین می‌شود؛ اگر هیچ پنجره‌ای باز نیست پنجرهٔ جدید ساخته می‌شود.
pub fn decide_open(mode: OpenMode, source: OpenSource, ctx: WindowContext) -> OpenDecision {
    if mode == OpenMode::NewWindow {
        return OpenDecision::NewWindow;
    }

    match source {
        OpenSource::Window { sender } => OpenDecision::Replace { target: sender },
        OpenSource::Os => match ctx.focused.or(ctx.last_active) {
            Some(target) => OpenDecision::Replace { target },
            None => OpenDecision::NewWindow,
        },
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// استخراج مسیر فایل‌هایی که ویندوز هنگام «Open with» / دابل‌کلیک / اجرای
/// برنامه با آرگومان به برنامه پاس داده است.
///
/// `argv[0]` مسیر خود فایل اجرایی است و نادیده گرفته می‌شود. آرگومان‌های
/// سوییچ‌مانند (با `-` شروع شوند)، مسیر خود برنامه (`app_path`)، مسیرهای
/// ناموجود و پوشه‌ها هم حذف می‌شوند.
pub fn extract_file_args<I, S>(argv: I, app_path: Option<&Path>, cwd: &Path) -> Vec<PathBuf>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut result = Vec::new();

    for (index, raw) in argv.into_iter().enumerate() {
        if index == 0 {
            continue; // argv[0] = مسیر فایل اجرایی
        }
        let arg: OsString = raw.into();
        let Some(arg_str) = arg.to_str() else {
            continue;
        };
        if arg_str.is_empty() || arg_str.starts_with('-') {
            continue;
        }

        let path = Path::new(arg_str);
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd.join(path)
        };

        if let Some(app) = app_path {
            let app_abs = if app.is_absolute() {
                app.to_path_buf()
            } else {
                cwd.join(app)
            };
            if same_path(&resolved, &app_abs) {
                continue;
            }
        }

        if resolved.is_file() {
            result.push(resolved);
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_mode_is_never_on_top() {
        for state in [
            PlaybackState::Idle,
            PlaybackState::Playing,
            PlaybackState::Paused,
            PlaybackState::Ended,
            PlaybackState::Stopped,
        ] {
            assert!(!always_on_top(AlwaysOnTop::Off, state));
        }
    }

    #[test]
    fn always_mode_is_always_on_top() {
        for state in [
            PlaybackState::Idle,
            PlaybackState::Playing,
            PlaybackState::Paused,
            PlaybackState::Ended,
            PlaybackState::Stopped,
        ] {
            assert!(always_on_top(AlwaysOnTop::Always, state));
        }
    }

    #[test]
    fn playing_mode_only_on_top_while_playing() {
        assert!(always_on_top(AlwaysOnTop::Playing, PlaybackState::Playing));
        assert!(!always_on_top(AlwaysOnTop::Playing, PlaybackState::Paused));
        assert!(!always_on_top(AlwaysOnTop::Playing, PlaybackState::Ended));
        assert!(!always_on_top(AlwaysOnTop::Playing, PlaybackState::Idle));
        assert!(!always_on_top(AlwaysOnTop::Playing, PlaybackState::Stopped));
    }

    #[test]
    fn playing_mode_sequence_pause_then_resume() {
        // پخش → روی سایر پنجره‌ها
        assert!(always_on_top(AlwaysOnTop::Playing, PlaybackState::Playing));
        // مکث → حالت عادی
        assert!(!always_on_top(AlwaysOnTop::Playing, PlaybackState::Paused));
        // ادامهٔ پخش → دوباره روی سایر پنجره‌ها
        assert!(always_on_top(AlwaysOnTop::Playing, PlaybackState::Playing));
        // پایان پخش → حالت عادی
        assert!(!always_on_top(AlwaysOnTop::Playing, PlaybackState::Ended));
    }

    #[test]
    fn new_window_mode_always_opens_independent_window() {
        let ctx = WindowContext {
            focused: Some(1),
            last_active: Some(1),
        };
        assert_eq!(
            decide_open(OpenMode::NewWindow, OpenSource::Window { sender: 1 }, ctx),
            OpenDecision::NewWindow
        );
        assert_eq!(
            decide_open(OpenMode::NewWindow, OpenSource::Os, ctx),
            OpenDecision::NewWindow
        );
        assert_eq!(
            decide_open(
                OpenMode::NewWindow,
                OpenSource::Os,
                WindowContext::default()
            ),
            OpenDecision::NewWindow
        );
    }

    #[test]
    fn replace_mode_from_window_replaces_in_sender_window() {
        let ctx = WindowContext {
            focused: Some(7),
            last_active: Some(3),
        };
        assert_eq!(
            decide_open(OpenMode::Replace, OpenSource::Window { sender: 4 }, ctx),
            OpenDecision::Replace { target: 4 }
        );
    }

    #[test]
    fn replace_mode_from_os_targets_focused_window() {
        let ctx = WindowContext {
            focused: Some(2),
            last_active: Some(5),
        };
        assert_eq!(
            decide_open(OpenMode::Replace, OpenSource::Os, ctx),
            OpenDecision::Replace { target: 2 }
        );
    }

    #[test]
    fn replace_mode_from_os_falls_back_to_last_active_window() {
        let ctx = WindowContext {
            focused: None,
            last_active: Some(5),
        };
        assert_eq!(
            decide_open(OpenMode::Replace, OpenSource::Os, ctx),
            OpenDecision::Replace { target: 5 }
        );
    }

    #[test]
    fn replace_mode_from_os_with_no_windows_creates_one() {
        assert_eq!(
            decide_open(OpenMode::Replace, OpenSource::Os, WindowContext::default()),
            OpenDecision::NewWindow
        );
    }

    #[test]
    fn extract_file_args_skips_exe_flags_and_app_path() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("maka.exe");
        let video = dir.path().join("ep 1.mp4");
        std::fs::write(&app, b"x").unwrap();
        std::fs::write(&video, b"x").unwrap();

        let argv = vec![
            app.to_string_lossy().into_owned(),
            "--enable-logging".to_string(),
            "-v".to_string(),
            app.to_string_lossy().into_owned(),
            video.to_string_lossy().into_owned(),
        ];
        let files = extract_file_args(argv, Some(&app), dir.path());
        assert_eq!(files, vec![video]);
    }

    #[test]
    fn extract_file_args_resolves_relative_paths_against_cwd() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("movie.mkv"), b"x").unwrap();

        let argv = vec!["maka.exe".to_string(), "movie.mkv".to_string()];
        let files = extract_file_args(argv, None, dir.path());
        assert_eq!(files, vec![dir.path().join("movie.mkv")]);
    }

    #[test]
    fn extract_file_args_ignores_missing_paths_and_directories() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("folder");
        std::fs::create_dir(&sub).unwrap();

        let argv = vec![
            "maka.exe".to_string(),
            dir.path()
                .join("missing.mp4")
                .to_string_lossy()
                .into_owned(),
            sub.to_string_lossy().into_owned(),
        ];
        let files = extract_file_args(argv, None, dir.path());
        assert!(files.is_empty());
    }

    #[test]
    fn extract_file_args_keeps_multiple_files_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.mp4");
        let b = dir.path().join("b.mp4");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();

        let argv = vec![
            "maka.exe".to_string(),
            b.to_string_lossy().into_owned(),
            a.to_string_lossy().into_owned(),
        ];
        let files = extract_file_args(argv, None, dir.path());
        assert_eq!(files, vec![b, a]);
    }

    #[test]
    fn extract_file_args_with_no_arguments_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let files = extract_file_args(vec!["maka.exe".to_string()], None, dir.path());
        assert!(files.is_empty());
    }
}
