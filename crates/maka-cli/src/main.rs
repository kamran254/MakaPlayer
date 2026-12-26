//! ابزار خط فرمان `maka` — نمایش و تغییر تنظیمات، ساخت پلی‌لیست یک فایل و
//! شبیه‌سازی تصمیم‌های پنجره بدون نیاز به رابط گرافیکی.
//!
//! نمونه:
//! ```text
//! maka --set-auto-add-folder-videos on "D:\Series\ep 2.mp4"
//! maka --set-always-on-top playing --simulate-playback
//! maka --set-open-mode new-window "D:\Series\ep 2.mp4"
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use maka_core::{
    OpenDecision, OpenSource, PlaybackState, WindowContext, always_on_top, decide_open,
};
use maka_library::{BuiltPlaylist, build_playlist};
use maka_settings::{AlwaysOnTop, OpenMode, Settings, SettingsStore, default_settings_path};

const HELP: &str = "\
Maka Player — ابزار خط فرمان (فاز ۱)

استفاده:
  maka [گزینه‌ها] [فایل‌ها...]

گزینه‌ها:
  --settings <path>                    مسیر فایل تنظیمات (پیش‌فرض: %APPDATA%\\MakaPlayer\\settings.toml)
  --show-settings                      نمایش تنظیمات فعلی
  --set-always-on-top <value>          off | playing | always
  --set-open-mode <value>              replace | new-window
  --set-auto-add-folder-videos <value> on | off
  --simulate-playback                  نمایش اثر «فقط هنگام پخش» روی پنجره
  -h, --help                           همین راهنما

برای هر فایل داده‌شده، فهرست پخش ساخته‌شده (بر اساس تنظیم افزودن خودکار پوشه)
و تصمیم باز شدن پنجره چاپ می‌شود.
";

#[derive(Default)]
struct Cli {
    settings_path: Option<PathBuf>,
    changes: Vec<Change>,
    show_settings: bool,
    simulate_playback: bool,
    files: Vec<PathBuf>,
    help: bool,
}

enum Change {
    AlwaysOnTop(AlwaysOnTop),
    OpenMode(OpenMode),
    AutoAdd(bool),
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = match parse_args(&args) {
        Ok(cli) => cli,
        Err(message) => {
            eprintln!("خطا: {message}");
            eprintln!("برای راهنما: maka --help");
            return ExitCode::from(2);
        }
    };

    if cli.help {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }

    let path = cli
        .settings_path
        .clone()
        .unwrap_or_else(default_settings_path);
    let mut store = SettingsStore::open(&path);

    for change in &cli.changes {
        let result = store.update(|s| match change {
            Change::AlwaysOnTop(v) => s.always_on_top = *v,
            Change::OpenMode(v) => s.open_mode = *v,
            Change::AutoAdd(v) => s.auto_add_folder_videos = *v,
        });
        if let Err(err) = result {
            eprintln!("خطا: ذخیرهٔ تنظیمات در {} ناموفق بود: {err}", path.display());
            return ExitCode::from(1);
        }
    }

    let settings = store.get().clone();

    let nothing_requested = !cli.show_settings
        && !cli.simulate_playback
        && cli.files.is_empty()
        && cli.changes.is_empty();
    if nothing_requested {
        print_settings(&settings, &path);
        println!();
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }

    if cli.show_settings || !cli.changes.is_empty() {
        print_settings(&settings, &path);
    }

    if cli.simulate_playback {
        simulate_playback(settings.always_on_top);
    }

    let mut exit = ExitCode::SUCCESS;
    for file in &cli.files {
        if !file.is_file() {
            eprintln!("خطا: فایل پیدا نشد: {}", file.display());
            exit = ExitCode::from(1);
            continue;
        }
        let playlist = build_playlist(file, settings.auto_add_folder_videos);
        print_playlist(file, &playlist);
        print_open_decision(file, &settings);
    }

    exit
}

fn parse_args(args: &[String]) -> Result<Cli, String> {
    let mut cli = Cli::default();
    let mut i = 0;

    while i < args.len() {
        let arg = args[i].as_str();
        let mut next_value = |name: &str| -> Result<String, String> {
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("گزینهٔ {name} به یک مقدار نیاز دارد"))
        };

        match arg {
            "-h" | "--help" => cli.help = true,
            "--show-settings" => cli.show_settings = true,
            "--simulate-playback" => cli.simulate_playback = true,
            "--settings" => cli.settings_path = Some(PathBuf::from(next_value("--settings")?)),
            "--set-always-on-top" => {
                let value = next_value("--set-always-on-top")?;
                let mode = AlwaysOnTop::parse(&value).ok_or_else(|| {
                    format!("مقدار نامعتبر برای always-on-top: {value} (off | playing | always)")
                })?;
                cli.changes.push(Change::AlwaysOnTop(mode));
            }
            "--set-open-mode" => {
                let value = next_value("--set-open-mode")?;
                let mode = OpenMode::parse(&value).ok_or_else(|| {
                    format!("مقدار نامعتبر برای open-mode: {value} (replace | new-window)")
                })?;
                cli.changes.push(Change::OpenMode(mode));
            }
            "--set-auto-add-folder-videos" => {
                let value = next_value("--set-auto-add-folder-videos")?;
                let flag = match value.as_str() {
                    "on" | "true" | "1" => true,
                    "off" | "false" | "0" => false,
                    _ => {
                        return Err(format!(
                            "مقدار نامعتبر برای auto-add-folder-videos: {value} (on | off)"
                        ));
                    }
                };
                cli.changes.push(Change::AutoAdd(flag));
            }
            other if other.starts_with("--") => {
                return Err(format!("گزینهٔ ناشناخته: {other}"));
            }
            other => cli.files.push(PathBuf::from(other)),
        }
        i += 1;
    }

    Ok(cli)
}

fn print_settings(settings: &Settings, path: &Path) {
    println!("تنظیمات ({}):", path.display());
    println!(
        "  نمایش روی سایر پنجره‌ها: {}",
        settings.always_on_top.as_str()
    );
    println!("  باز کردن فایل جدید: {}", settings.open_mode.as_str());
    println!(
        "  افزودن خودکار ویدئوهای پوشه: {}",
        if settings.auto_add_folder_videos {
            "روشن"
        } else {
            "خاموش"
        }
    );
}

fn simulate_playback(mode: AlwaysOnTop) {
    println!();
    println!("شبیه‌سازی پنجره با تنظیم «{}»:", mode.as_str());
    let sequence = [
        (PlaybackState::Playing, "شروع پخش"),
        (PlaybackState::Paused, "مکث"),
        (PlaybackState::Playing, "ادامهٔ پخش"),
        (PlaybackState::Ended, "پایان پخش"),
    ];
    for (state, label) in sequence {
        let on_top = always_on_top(mode, state);
        println!(
            "  {label}: {}",
            if on_top {
                "روی سایر پنجره‌ها"
            } else {
                "حالت عادی"
            }
        );
    }
}

fn print_playlist(file: &Path, playlist: &BuiltPlaylist) {
    println!();
    println!(
        "فهرست پخش برای «{}» ({} آیتم، شروع از آیتم {}):",
        file.display(),
        playlist.items.len(),
        playlist.start_index + 1
    );
    for (index, item) in playlist.items.iter().enumerate() {
        let marker = if index == playlist.start_index {
            "▶"
        } else {
            " "
        };
        println!("  {marker} {}. {}", index + 1, item.name);
    }

    let prev = playlist
        .start_index
        .checked_sub(1)
        .and_then(|i| playlist.items.get(i));
    let next = playlist.items.get(playlist.start_index + 1);
    println!(
        "  قسمت قبلی: {} | قسمت بعدی: {}",
        prev.map(|i| i.name.as_str()).unwrap_or("—"),
        next.map(|i| i.name.as_str()).unwrap_or("—")
    );
}

fn print_open_decision(file: &Path, settings: &Settings) {
    let ctx = WindowContext {
        focused: Some(1),
        last_active: Some(1),
    };
    let from_window = decide_open(settings.open_mode, OpenSource::Window { sender: 1 }, ctx);
    let from_os = decide_open(settings.open_mode, OpenSource::Os, ctx);
    println!(
        "  باز کردن «{}» از داخل برنامه: {}",
        file.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        describe_decision(from_window)
    );
    println!(
        "  باز کردن «{}» از ویندوز (دابل‌کلیک): {}",
        file.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        describe_decision(from_os)
    );
}

fn describe_decision(decision: OpenDecision) -> String {
    match decision {
        OpenDecision::Replace { target } => format!("جایگزینی در پنجرهٔ {target}"),
        OpenDecision::NewWindow => "پنجرهٔ مستقل جدید".to_string(),
    }
}
