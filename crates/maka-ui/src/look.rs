//! ظاهر زیرنویس: قلم، رنگ و آنچه متن را از تصویر جدا می‌کند.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;

use maka_player::{Edge, Look};
use maka_settings::{Settings, SubtitleEdge, default_settings_path};
use slint::{Color, ModelRc, VecModel};

use crate::app::{self, change_settings, settings};
use crate::window::{FontEntry, Panel, PlayerWindow};

/// قلم‌های همراه برنامه: نام خانواده، نامی که دیده می‌شود، و فایل.
const FONTS: [(&str, &str, &str, &[u8]); 5] = [
    (
        "Vazirmatn Medium",
        "وزیرمتن",
        "Vazirmatn-Medium.ttf",
        include_bytes!("../ui/fonts/Vazirmatn-Medium.ttf"),
    ),
    (
        "Lalezar",
        "لاله‌زار",
        "Lalezar.ttf",
        include_bytes!("../ui/fonts/Lalezar.ttf"),
    ),
    (
        "Markazi Text SemiBold",
        "مرکزی",
        "MarkaziText-SemiBold.ttf",
        include_bytes!("../ui/fonts/MarkaziText-SemiBold.ttf"),
    ),
    (
        "Noto Naskh Arabic SemiBold",
        "نسخ",
        "NotoNaskhArabic-SemiBold.ttf",
        include_bytes!("../ui/fonts/NotoNaskhArabic-SemiBold.ttf"),
    ),
    (
        "Noto Nastaliq Urdu SemiBold",
        "نستعلیق",
        "NotoNastaliqUrdu-SemiBold.ttf",
        include_bytes!("../ui/fonts/NotoNastaliqUrdu-SemiBold.ttf"),
    ),
];

thread_local! {
    /// قلم‌های فارسی خود کامپیوتر؛ یک بار و فقط وقتی لازم شد پیدا می‌شوند.
    static INSTALLED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static LOOKED: Cell<bool> = const { Cell::new(false) };
}

/// قلم‌های برنامه روی دیسک، تا زیرنویس‌ها هم با همان‌ها نوشته شوند.
fn fonts_folder() -> io::Result<PathBuf> {
    let folder = default_settings_path().with_file_name("fonts");
    for (_, _, name, data) in FONTS {
        let file = folder.join(name);
        if std::fs::metadata(&file).map_or(0, |m| m.len()) != data.len() as u64 {
            std::fs::create_dir_all(&folder)?;
            std::fs::write(&file, data)?;
        }
    }
    Ok(folder)
}

/// خانواده‌هایی که همهٔ حرف‌های فارسی را دارند.
fn installed_fonts() -> Vec<String> {
    let mut fonts = fontdb::Database::new();
    fonts.load_system_fonts();
    let ours: Vec<&str> = FONTS.iter().map(|f| f.0).collect();
    let mut names = BTreeSet::new();
    for face in fonts.faces() {
        let Some((name, _)) = face.families.first() else {
            continue;
        };
        if names.contains(name) || ours.contains(&name.as_str()) || name.starts_with(['.', '@']) {
            continue;
        }
        let persian = fonts.with_face_data(face.id, |data, index| {
            ttf_parser::Face::parse(data, index)
                .is_ok_and(|face| "پچژگیکآ۴".chars().all(|c| face.glyph_index(c).is_some()))
        });
        if persian == Some(true) {
            names.insert(name.clone());
        }
    }
    names.into_iter().collect()
}

fn hex(color: Color) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        color.red(),
        color.green(),
        color.blue()
    )
}

fn color(text: &str) -> Color {
    let value = u32::from_str_radix(text.trim_start_matches('#'), 16).unwrap_or(0x00ff_ffff);
    Color::from_argb_encoded(0xff00_0000 | value)
}

/// رابط، وزن قلم را جدا از نام خانواده می‌شناسد.
fn shown_family(family: &str) -> &str {
    family.strip_suffix(" Medium").unwrap_or(family)
}

/// رنگ‌های رنگین‌کمان، روشن تا روی هر تصویری خوانده شوند.
const SATURATION: f32 = 0.55;

fn hue_color(part: f32) -> Color {
    // دو سر رنگین‌کمان یک رنگ‌اند و جای دستگیره باید معلوم بماند.
    Color::from_hsva(part.clamp(0.0, 0.997) * 360.0, SATURATION, 1.0, 1.0)
}

/// جای رنگ در رنگین‌کمان، یا منفی اگر از آن‌جا انتخاب نشده باشد.
fn hue_of(color: Color) -> f32 {
    let hsva = color.to_hsva();
    let part = hsva.hue.rem_euclid(360.0) / 360.0;
    if hex(hue_color(part)) == hex(color) {
        part
    } else {
        -1.0
    }
}

fn player_edge(edge: SubtitleEdge) -> Edge {
    match edge {
        SubtitleEdge::Outline => Edge::Outline,
        SubtitleEdge::Shadow => Edge::Shadow,
        SubtitleEdge::Box => Edge::Box,
    }
}

/// ظاهر و زمان زیرنویس، وقتی کامپیوتر آن را روی تصویر تلویزیون می‌نویسد
pub fn for_conversion(delay: f64, speed: f64) -> Vec<(String, String)> {
    let settings = settings();
    let look = Look {
        fonts: &fonts_folder().unwrap_or_default(),
        font: &settings.subtitle_font,
        color: &settings.subtitle_color,
        edge: player_edge(settings.subtitle_edge),
        // تلویزیون را از دورتر می‌بینند و نوار سیاه بالا و پایین جزو تصویر فرستاده‌شده نیست.
        percent: f64::from(settings.subtitle_size) * 1.3,
        restyle: settings.restyle_subtitles,
    };
    let mut options = look.options();
    options.push(("sub-delay".into(), delay.to_string()));
    options.push(("sub-speed".into(), speed.to_string()));
    options
}

impl PlayerWindow {
    pub fn prepare_look(&self) {
        match fonts_folder() {
            Ok(folder) => self.run(|p| p.set_font_folder(&folder)),
            Err(e) => eprintln!("font: {e}"),
        }
    }

    pub fn show_look(&self) {
        let Settings {
            subtitle_font,
            subtitle_color,
            subtitle_edge,
            restyle_subtitles,
            ..
        } = settings();
        let edge = player_edge(subtitle_edge);
        self.run(|p| {
            p.set_subtitle_font(&subtitle_font)?;
            p.set_subtitle_look(&subtitle_color, edge)?;
            p.restyle_subtitles(restyle_subtitles)
        });
        let model = self.model();
        let index = SubtitleEdge::ALL.iter().position(|e| *e == subtitle_edge);
        model.set_subtitle_edge(index.map_or(0, |i| i as i32));
        model.set_subtitle_color(color(&subtitle_color));
        model.set_subtitle_hue(hue_of(color(&subtitle_color)));
        model.set_subtitle_font(shown_family(&subtitle_font).into());
        model.set_restyle_subtitles(restyle_subtitles);
        let entry = |family: &str, name: &str| FontEntry {
            family: family.into(),
            shown: shown_family(family).into(),
            name: name.into(),
            selected: family == subtitle_font && !family.is_empty(),
        };
        let mut entries = vec![entry("", "قلم")];
        entries.extend(FONTS.iter().map(|(family, name, ..)| entry(family, name)));
        INSTALLED.with_borrow(|names| {
            if !names.is_empty() {
                entries.push(entry("", "قلم‌های این کامپیوتر"));
            }
            entries.extend(names.iter().map(|name| entry(name, name)));
        });
        model.set_fonts(ModelRc::new(VecModel::from(entries)));
    }

    /// خواندن قلم‌های کامپیوتر کمی طول می‌کشد؛ تا آن وقت قلم‌های برنامه دیده می‌شوند.
    pub fn look_for_fonts(&self) {
        if self.ui.get_panel() != Panel::Look || LOOKED.replace(true) {
            return;
        }
        std::thread::spawn(|| {
            let names = installed_fonts();
            let _ = slint::invoke_from_event_loop(move || {
                INSTALLED.set(names);
                for window in app::windows() {
                    window.show_look();
                }
            });
        });
    }
}

pub fn choose_font(family: &str) {
    change_settings(|s| s.subtitle_font = family.to_owned());
}

pub fn choose_color(color: Color) {
    change_settings(|s| s.subtitle_color = hex(color));
}

pub fn choose_hue(part: f32) {
    choose_color(hue_color(part));
}

pub fn choose_edge(index: i32) {
    let edge = usize::try_from(index).ok();
    let edge = edge.and_then(|i| SubtitleEdge::ALL.get(i).copied());
    change_settings(|s| s.subtitle_edge = edge.unwrap_or_default());
}

pub fn reset() {
    let first = Settings::default();
    change_settings(|s| {
        s.subtitle_font = first.subtitle_font;
        s.subtitle_color = first.subtitle_color;
        s.subtitle_edge = first.subtitle_edge;
        s.subtitle_size = first.subtitle_size;
        s.restyle_subtitles = first.restyle_subtitles;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_survive_being_saved() {
        for text in ["#ffffff", "#ffe14d", "#000000"] {
            assert_eq!(hex(color(text)), text);
            assert!(hue_of(color(text)) < 0.0, "{text}");
        }
        for step in 0..=40 {
            let part = step as f32 / 40.0;
            let back = hue_of(color(&hex(hue_color(part))));
            assert!((back - part).abs() < 0.01, "{part} {back}");
        }
    }

    #[test]
    fn our_fonts_have_the_names_we_ask_for() {
        for (family, _, file, data) in FONTS {
            let mut fonts = fontdb::Database::new();
            fonts.load_font_data(data.to_vec());
            let names: Vec<_> = fonts.faces().flat_map(|f| f.families.clone()).collect();
            let shown = shown_family(family);
            assert!(names.iter().any(|(n, _)| n == shown), "{file} {names:?}");
        }
    }
}
