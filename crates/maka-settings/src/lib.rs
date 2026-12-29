//! مدل و ذخیره‌سازی پایدار تنظیمات Maka Player.
//!
//! سه تنظیم مستقل این crate اینجا تعریف و روی دیسک (TOML) نگه‌داری می‌شوند:
//!
//! 1. [`Settings::always_on_top`] — نمایش روی سایر پنجره‌ها: خاموش / فقط هنگام پخش / همیشه
//! 2. [`Settings::open_mode`] — باز کردن فایل جدید: جایگزینی در پنجرهٔ فعلی / پنجرهٔ مستقل
//! 3. [`Settings::auto_add_folder_videos`] — افزودن خودکار ویدئوهای همان پوشه به فهرست پخش
//!
//! مقادیر نامعتبر در فایل تنظیمات نادیده گرفته می‌شوند و فقط همان فیلد به
//! پیش‌فرض برمی‌گردد؛ بقیهٔ تنظیمات سالم می‌مانند.

mod history;

pub use history::{Film, History, mark};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// حالت «نمایش روی سایر پنجره‌ها».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum AlwaysOnTop {
    /// خاموش
    #[default]
    Off,
    /// فقط هنگام پخش؛ با مکث یا پایان پخش به حالت عادی برمی‌گردد.
    Playing,
    /// همیشه
    Always,
}

impl AlwaysOnTop {
    pub const ALL: [AlwaysOnTop; 3] = [AlwaysOnTop::Off, AlwaysOnTop::Playing, AlwaysOnTop::Always];

    pub fn as_str(self) -> &'static str {
        match self {
            AlwaysOnTop::Off => "off",
            AlwaysOnTop::Playing => "playing",
            AlwaysOnTop::Always => "always",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "off" => Some(AlwaysOnTop::Off),
            "playing" => Some(AlwaysOnTop::Playing),
            "always" => Some(AlwaysOnTop::Always),
            _ => None,
        }
    }
}

/// نحوهٔ باز شدن فایل جدید.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum OpenMode {
    /// جایگزینی فایل در پنجرهٔ فعلی
    #[default]
    Replace,
    /// باز کردن در پنجرهٔ مستقل
    NewWindow,
}

impl OpenMode {
    pub const ALL: [OpenMode; 2] = [OpenMode::Replace, OpenMode::NewWindow];

    pub fn as_str(self) -> &'static str {
        match self {
            OpenMode::Replace => "replace",
            OpenMode::NewWindow => "new-window",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "replace" => Some(OpenMode::Replace),
            "new-window" => Some(OpenMode::NewWindow),
            _ => None,
        }
    }
}

/// تنظیمات برنامه.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub always_on_top: AlwaysOnTop,
    pub open_mode: OpenMode,
    pub auto_add_folder_videos: bool,
    /// اندازهٔ متن زیرنویس، بر حسب درصد اندازهٔ عادی.
    pub subtitle_size: u32,
    /// نام خانوادهٔ قلم زیرنویس
    pub subtitle_font: String,
    /// رنگ متن زیرنویس، به شکل `#rrggbb`
    pub subtitle_color: String,
    pub subtitle_edge: SubtitleEdge,
    /// ظاهر انتخابی روی زیرنویس‌هایی که خودشان طراحی شده‌اند هم بنشیند.
    pub restyle_subtitles: bool,
    /// هماهنگ کردن خودکار زیرنویس با گفتار فیلم
    pub sync_subtitles: bool,
    /// رد شدن خودکار از تیتراژ سریال
    pub skip_titles: bool,
    /// بلندی گفت‌وگو ثابت بماند و سروصدا از آن جلو نزند
    pub clear_speech: bool,
    /// مدل ساختن زیرنویس از روی صدا: `quick` یا `careful`
    pub caption_model: String,
    /// زبانی که بیننده آخرین بار برای ترجمهٔ زیرنویس خواسته است؛ خالی یعنی بدون ترجمه.
    pub translate_to: String,
    /// گویندهٔ دوبله: `auto` از روی صدای اصلی، `man` یا `woman`
    pub dub_voice: String,
    /// بلندی صدای اصلی زیر دوبله، به درصد
    pub dub_original: u32,
    /// بلندی صدا، ۰ تا ۱۰۰؛ برای بار بعد به یاد می‌ماند.
    pub volume: u32,
    /// بزرگ‌نمایی باکیفیت تصویر
    pub fine_scaling: bool,
    /// صاف کردن پله‌های رنگ
    pub debanding: bool,
    /// ساختن فریم‌های میانی برای حرکت روان‌تر
    pub smooth: bool,
    /// حس سینمایی فیلم کمی بماند.
    pub smooth_gentle: bool,
    /// نور و رنگ هر صحنه خودکار تنظیم شود.
    pub scene_light: bool,
    /// بازسازی تصویر با هوش مصنوعی
    pub ai: bool,
    /// `auto` یا نام یکی از سطح‌های `maka_ai::Level`
    pub ai_level: String,
    /// درصد، ۰ تا ۱۰۰
    pub ai_strength: u32,
    /// پخش از سایت‌هایی مثل یوتیوب با افزونهٔ yt-dlp
    pub sites: bool,
    /// کنترل فیلم با گوشی، در شبکهٔ خانه
    pub phone: bool,
    /// کلید داخل کد QR؛ ثابت می‌ماند تا گوشی هر بار از نو کد نخواند.
    pub phone_key: String,
    /// شبکه‌هایی که بیننده کنترل با گوشی را در آن‌ها روشن کرده است
    pub phone_networks: Vec<String>,
    /// زیرنویس را کامپیوتر روی تصویری که به تلویزیون می‌رود بنویسد
    pub tv_burn: bool,
    /// فیلم همیشه برای تلویزیون تبدیل شود، حتی اگر خودش بشناسد
    pub tv_convert: bool,
    /// دکمه‌های نوار پایین، از کنار دکمهٔ پخش
    pub bar: Vec<String>,
    /// چیدمان نوار از کدام دوره است؛ دکمهٔ تازه فقط یک بار به چیدمان قدیمی اضافه می‌شود.
    pub bar_version: u32,
    /// فهرست فیلم‌ها ماهی یک بار خودش از ویکی‌داده تازه شود
    pub films_monthly: bool,
    /// آخرین بار که تازه شد، به ثانیه
    pub films_checked: u64,
    /// ورودی هر کار، فقط آن‌ها که با حالت اولیه فرق دارند.
    pub keys: BTreeMap<String, Vec<String>>,
}

/// آنچه متن زیرنویس را از تصویر جدا می‌کند.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SubtitleEdge {
    #[default]
    Outline,
    Shadow,
    Box,
}

impl SubtitleEdge {
    pub const ALL: [SubtitleEdge; 3] = [
        SubtitleEdge::Outline,
        SubtitleEdge::Shadow,
        SubtitleEdge::Box,
    ];
}

/// قلم اولیهٔ زیرنویس، که همراه برنامه است.
pub const DEFAULT_SUBTITLE_FONT: &str = "Vazirmatn Medium";

fn is_color(text: &str) -> bool {
    let digits = text.strip_prefix('#').unwrap_or_default();
    digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())
}

/// بازهٔ مجاز [`Settings::subtitle_size`].
pub const SUBTITLE_SIZES: std::ops::RangeInclusive<u32> = 50..=200;

/// نسخهٔ چیدمان: ۱ «پیدا کردن صحنه با توصیف» را نداشت و ۲ «دوبلهٔ فارسی» را.
const BAR_VERSION: u32 = 3;

/// چیدمان اولیهٔ [`Settings::bar`].
pub const DEFAULT_BAR: [&str; 12] = [
    "what-was-said",
    "tracks",
    "audio",
    "dub",
    "find",
    "find-scene",
    "tune",
    "enhance",
    "playlist",
    "settings",
    "next-speed",
    "far-view",
];

impl Default for Settings {
    fn default() -> Self {
        Self {
            always_on_top: AlwaysOnTop::Off,
            open_mode: OpenMode::Replace,
            auto_add_folder_videos: true,
            subtitle_size: 100,
            subtitle_font: DEFAULT_SUBTITLE_FONT.to_owned(),
            subtitle_color: "#ffffff".to_owned(),
            subtitle_edge: SubtitleEdge::Outline,
            restyle_subtitles: false,
            sync_subtitles: true,
            skip_titles: false,
            clear_speech: false,
            caption_model: "quick".into(),
            translate_to: String::new(),
            dub_voice: "auto".to_owned(),
            dub_original: 20,
            volume: 90,
            fine_scaling: false,
            debanding: false,
            smooth: false,
            smooth_gentle: true,
            scene_light: false,
            ai: false,
            ai_level: "auto".to_owned(),
            ai_strength: 50,
            sites: false,
            phone: false,
            phone_key: String::new(),
            phone_networks: Vec::new(),
            tv_burn: false,
            tv_convert: false,
            bar: DEFAULT_BAR.map(str::to_owned).to_vec(),
            bar_version: BAR_VERSION,
            films_monthly: false,
            films_checked: 0,
            keys: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// خواندن تنظیمات از متن TOML با تحمل خطای فیلدبه‌فیلد.
    ///
    /// هر فیلدی که نبود یا نامعتبر بود، پیش‌فرض خودش را می‌گیرد.
    pub fn from_toml(text: &str) -> Settings {
        let mut settings = Settings::default();
        let Ok(table) = text.parse::<toml::Table>() else {
            return settings;
        };

        if let Some(value) = table.get("always_on_top").and_then(|v| v.as_str())
            && let Some(mode) = AlwaysOnTop::parse(value)
        {
            settings.always_on_top = mode;
        }
        if let Some(value) = table.get("open_mode").and_then(|v| v.as_str())
            && let Some(mode) = OpenMode::parse(value)
        {
            settings.open_mode = mode;
        }
        if let Some(value) = table
            .get("auto_add_folder_videos")
            .and_then(|v| v.as_bool())
        {
            settings.auto_add_folder_videos = value;
        }
        if let Some(value) = table.get("subtitle_size").and_then(|v| v.as_integer())
            && let Ok(value) = u32::try_from(value)
            && SUBTITLE_SIZES.contains(&value)
        {
            settings.subtitle_size = value;
        }
        if let Some(value) = table.get("subtitle_font").and_then(|v| v.as_str())
            && !value.trim().is_empty()
        {
            settings.subtitle_font = value.to_owned();
        }
        if let Some(value) = table.get("subtitle_color").and_then(|v| v.as_str())
            && is_color(value)
        {
            settings.subtitle_color = value.to_owned();
        }
        if let Some(value) = table.get("subtitle_edge")
            && let Ok(edge) = value.clone().try_into()
        {
            settings.subtitle_edge = edge;
        }
        if let Some(value) = table.get("restyle_subtitles").and_then(|v| v.as_bool()) {
            settings.restyle_subtitles = value;
        }
        if let Some(value) = table.get("volume").and_then(|v| v.as_integer())
            && (0..=100).contains(&value)
        {
            settings.volume = value as u32;
        }
        if let Some(value) = table.get("translate_to").and_then(|v| v.as_str()) {
            settings.translate_to = value.to_owned();
        }
        if let Some(value) = table.get("dub_voice").and_then(|v| v.as_str()) {
            settings.dub_voice = value.to_owned();
        }
        if let Some(value) = table.get("dub_original").and_then(|v| v.as_integer())
            && (0..=100).contains(&value)
        {
            settings.dub_original = value as u32;
        }
        if let Some(value) = table.get("films_checked").and_then(|v| v.as_integer())
            && let Ok(value) = u64::try_from(value)
        {
            settings.films_checked = value;
        }
        if let Some(value) = table.get("caption_model").and_then(|v| v.as_str()) {
            settings.caption_model = value.to_owned();
        }
        if let Some(values) = table.get("bar").and_then(|v| v.as_array()) {
            let ids = values.iter().filter_map(|v| v.as_str());
            settings.bar = ids.map(str::to_owned).collect();
            let version = table.get("bar_version").and_then(|v| v.as_integer());
            if version.is_none_or(|v| v < 2)
                && !settings.bar.iter().any(|id| id == "find-scene")
                && let Some(find) = settings.bar.iter().position(|id| id == "find")
            {
                settings.bar.insert(find + 1, "find-scene".to_owned());
            }
            if version.is_none_or(|v| v < 3) && !settings.bar.iter().any(|id| id == "dub") {
                let beside = |id: &str| settings.bar.iter().position(|b| b == id);
                if let Some(at) = beside("audio").or_else(|| beside("tracks")) {
                    settings.bar.insert(at + 1, "dub".to_owned());
                }
            }
        }
        if let Some(value) = table.get("ai_level").and_then(|v| v.as_str()) {
            settings.ai_level = value.to_owned();
        }
        if let Some(value) = table.get("phone_key").and_then(|v| v.as_str()) {
            settings.phone_key = value.to_owned();
        }
        if let Some(values) = table.get("phone_networks").and_then(|v| v.as_array()) {
            let ids = values.iter().filter_map(|v| v.as_str());
            settings.phone_networks = ids.map(str::to_owned).collect();
        }
        if let Some(value) = table.get("ai_strength").and_then(|v| v.as_integer())
            && (0..=100).contains(&value)
        {
            settings.ai_strength = value as u32;
        }
        for (name, field) in [
            ("sync_subtitles", &mut settings.sync_subtitles),
            ("skip_titles", &mut settings.skip_titles),
            ("clear_speech", &mut settings.clear_speech),
            ("fine_scaling", &mut settings.fine_scaling),
            ("debanding", &mut settings.debanding),
            ("smooth", &mut settings.smooth),
            ("smooth_gentle", &mut settings.smooth_gentle),
            ("scene_light", &mut settings.scene_light),
            ("ai", &mut settings.ai),
            ("sites", &mut settings.sites),
            ("phone", &mut settings.phone),
            ("tv_burn", &mut settings.tv_burn),
            ("tv_convert", &mut settings.tv_convert),
            ("films_monthly", &mut settings.films_monthly),
        ] {
            if let Some(value) = table.get(name).and_then(|v| v.as_bool()) {
                *field = value;
            }
        }
        if let Some(keys) = table.get("keys").and_then(|v| v.as_table()) {
            for (action, inputs) in keys {
                let Some(inputs) = inputs.as_array() else {
                    continue;
                };
                let inputs = inputs.iter().filter_map(|i| i.as_str());
                settings
                    .keys
                    .insert(action.clone(), inputs.map(str::to_owned).collect());
            }
        }

        settings
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).expect("settings are always serializable")
    }
}

/// مسیر پیش‌فرض فایل تنظیمات:
/// `%APPDATA%\MakaPlayer\settings.toml` در ویندوز و مسیرهای متعارف در سایر سیستم‌ها.
pub fn default_settings_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("MakaPlayer").join("settings.toml")
}

/// ذخیره‌گاه تنظیمات روی دیسک.
#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
    settings: Settings,
}

impl SettingsStore {
    /// باز کردن ذخیره‌گاه؛ فایل ناموجود یا خراب به تنظیمات پیش‌فرض برمی‌گردد.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let settings = fs::read_to_string(&path)
            .map(|text| Settings::from_toml(&text))
            .unwrap_or_default();
        Self { path, settings }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get(&self) -> &Settings {
        &self.settings
    }

    /// جایگزینی کل تنظیمات و ذخیرهٔ فوری روی دیسک.
    pub fn set(&mut self, settings: Settings) -> io::Result<()> {
        self.settings = settings;
        self.save()
    }

    /// تغییر جزئی تنظیمات و ذخیرهٔ فوری روی دیسک.
    pub fn update(&mut self, change: impl FnOnce(&mut Settings)) -> io::Result<()> {
        change(&mut self.settings);
        self.save()
    }

    pub fn save(&self) -> io::Result<()> {
        replace_file(&self.path, &self.settings.to_toml())
    }
}

/// نوشتن اتمیک، تا قطع برق فایل نیمه‌کاره نگذارد.
fn replace_file(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_off_replace_and_auto_add_on() {
        let s = Settings::default();
        assert_eq!(s.always_on_top, AlwaysOnTop::Off);
        assert_eq!(s.open_mode, OpenMode::Replace);
        assert!(s.auto_add_folder_videos);
    }

    #[test]
    fn every_always_on_top_value_round_trips_through_toml() {
        for mode in AlwaysOnTop::ALL {
            let s = Settings {
                always_on_top: mode,
                ..Settings::default()
            };
            let parsed = Settings::from_toml(&s.to_toml());
            assert_eq!(parsed.always_on_top, mode);
        }
    }

    #[test]
    fn every_open_mode_value_round_trips_through_toml() {
        for mode in OpenMode::ALL {
            let s = Settings {
                open_mode: mode,
                ..Settings::default()
            };
            let parsed = Settings::from_toml(&s.to_toml());
            assert_eq!(parsed.open_mode, mode);
        }
    }

    #[test]
    fn auto_add_round_trips_both_ways() {
        for flag in [true, false] {
            let s = Settings {
                auto_add_folder_videos: flag,
                ..Settings::default()
            };
            assert_eq!(
                Settings::from_toml(&s.to_toml()).auto_add_folder_videos,
                flag
            );
        }
    }

    /// هر تنظیمی که ذخیره می‌شود باید دوباره خوانده هم بشود.
    #[test]
    fn every_saved_field_is_read_back() {
        let saved = Settings::default().to_toml();
        let changed: toml::Table = saved
            .parse::<toml::Table>()
            .unwrap()
            .into_iter()
            .map(|(name, value)| {
                let value = match (name.as_str(), value) {
                    ("always_on_top", _) => "always".into(),
                    ("open_mode", _) => "new-window".into(),
                    ("subtitle_edge", _) => "box".into(),
                    ("subtitle_color", _) => "#ffd400".into(),
                    ("bar_version", v) => v,
                    ("keys", _) => toml::toml! { find = ["KeyB"] }.into(),
                    (_, toml::Value::Boolean(b)) => (!b).into(),
                    (_, toml::Value::Integer(n)) => (n - 1).abs().into(),
                    (_, toml::Value::String(_)) => "other".into(),
                    (_, toml::Value::Array(_)) => vec!["one", "two"].into(),
                    (_, v) => v,
                };
                (name, value)
            })
            .collect();
        let read = Settings::from_toml(&changed.to_string());
        let read: toml::Table = read.to_toml().parse().unwrap();
        assert_eq!(read, changed);
    }

    #[test]
    fn an_old_bar_gets_the_new_button_only_once() {
        let old = Settings::from_toml("bar = [\"tracks\", \"find\", \"tune\"]");
        assert_eq!(old.bar, ["tracks", "dub", "find", "find-scene", "tune"]);
        let removed = Settings {
            bar: vec!["find".into(), "tune".into()],
            ..Settings::default()
        };
        assert_eq!(Settings::from_toml(&removed.to_toml()), removed);
        let empty = Settings::from_toml("bar = []");
        assert!(empty.bar.is_empty());
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::open(dir.path().join("does-not-exist.toml"));
        assert_eq!(store.get(), &Settings::default());
    }

    #[test]
    fn corrupt_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "this is [[[ not toml").unwrap();
        let store = SettingsStore::open(&path);
        assert_eq!(store.get(), &Settings::default());
    }

    #[test]
    fn invalid_field_falls_back_only_for_that_field() {
        let text = r#"
            always_on_top = "sometimes"
            open_mode = "new-window"
            auto_add_folder_videos = false
        "#;
        let s = Settings::from_toml(text);
        assert_eq!(
            s.always_on_top,
            AlwaysOnTop::Off,
            "invalid value falls back to default"
        );
        assert_eq!(s.open_mode, OpenMode::NewWindow, "valid fields are kept");
        assert!(!s.auto_add_folder_videos);
    }

    #[test]
    fn wrong_type_field_is_ignored() {
        let text = r#"
            always_on_top = "always"
            open_mode = 42
            auto_add_folder_videos = "yes"
        "#;
        let s = Settings::from_toml(text);
        assert_eq!(s.always_on_top, AlwaysOnTop::Always);
        assert_eq!(s.open_mode, OpenMode::Replace);
        assert!(s.auto_add_folder_videos);
    }

    #[test]
    fn subtitle_look_survives_and_bad_values_are_ignored() {
        let look = Settings {
            subtitle_font: "Lalezar".into(),
            subtitle_color: "#ffe14d".into(),
            subtitle_edge: SubtitleEdge::Box,
            restyle_subtitles: true,
            translate_to: "fa".into(),
            ..Settings::default()
        };
        assert_eq!(Settings::from_toml(&look.to_toml()), look);
        let bad = "subtitle_font = ' '\nsubtitle_color = '#ff'\nsubtitle_edge = 'x'";
        assert_eq!(Settings::from_toml(bad), Settings::default());
    }

    #[test]
    fn subtitle_size_outside_the_range_is_ignored() {
        for text in [
            "subtitle_size = 5",
            "subtitle_size = -1",
            "subtitle_size = 9999",
        ] {
            assert_eq!(Settings::from_toml(text).subtitle_size, 100, "{text}");
        }
        assert_eq!(
            Settings::from_toml("subtitle_size = 150").subtitle_size,
            150
        );
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let s = Settings::from_toml("future_option = true\nalways_on_top = \"playing\"\n");
        assert_eq!(s.always_on_top, AlwaysOnTop::Playing);
        assert_eq!(s.open_mode, OpenMode::Replace);
    }

    #[test]
    fn settings_survive_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("settings.toml");

        let mut store = SettingsStore::open(&path);
        store
            .set(Settings {
                always_on_top: AlwaysOnTop::Playing,
                open_mode: OpenMode::NewWindow,
                auto_add_folder_videos: false,
                subtitle_size: 130,
                volume: 35,
                keys: BTreeMap::from([("mute".into(), vec!["KeyB".into()])]),
                ..Settings::default()
            })
            .unwrap();
        drop(store);

        let reopened = SettingsStore::open(&path);
        assert_eq!(reopened.get().always_on_top, AlwaysOnTop::Playing);
        assert_eq!(reopened.get().open_mode, OpenMode::NewWindow);
        assert!(!reopened.get().auto_add_folder_videos);
        assert_eq!(reopened.get().subtitle_size, 130);
        assert_eq!(reopened.get().volume, 35);
        assert_eq!(reopened.get().keys["mute"], ["KeyB"]);
    }

    #[test]
    fn update_changes_only_requested_fields_and_persists() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut store = SettingsStore::open(&path);
        store
            .update(|s| s.always_on_top = AlwaysOnTop::Always)
            .unwrap();
        store.update(|s| s.open_mode = OpenMode::NewWindow).unwrap();

        let reopened = SettingsStore::open(&path);
        assert_eq!(reopened.get().always_on_top, AlwaysOnTop::Always);
        assert_eq!(reopened.get().open_mode, OpenMode::NewWindow);
        assert!(reopened.get().auto_add_folder_videos);
    }

    #[test]
    fn save_leaves_no_temp_file_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut store = SettingsStore::open(&path);
        store.update(|s| s.auto_add_folder_videos = false).unwrap();

        let names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["settings.toml".to_string()]);
    }
}
