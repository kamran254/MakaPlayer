//! فهرست پخش Maka Player.
//!
//! - [`natural_compare`] — مرتب‌سازی طبیعی نام فایل‌ها («قسمت ۲» پیش از «قسمت ۱۰»)
//! - [`list_folder_videos`] — همهٔ ویدئوهای قابل پخش یک پوشه، بدون تکرار، به ترتیب طبیعی
//! - [`build_playlist`] — ساخت پلی‌لیست هنگام باز کردن یک فایل، بر اساس تنظیم
//!   «افزودن خودکار ویدئوهای پوشه»
//!
//! ارقام فارسی (۰-۹) و عربی (٠-٩) هنگام مقایسهٔ عددی مثل ارقام لاتین شناخته می‌شوند.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

/// پسوندهایی که به عنوان ویدئوی قابل پخش شناخته می‌شوند.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "webm", "ogv", "mkv", "avi", "wmv", "flv", "mpg", "mpeg", "mpe", "m2v",
    "ts", "m2ts", "mts", "3gp", "3g2", "vob", "asf", "divx", "f4v", "ogm", "rm", "rmvb",
];

fn digit_value(ch: char) -> Option<u32> {
    match ch {
        '0'..='9' => Some(ch as u32 - '0' as u32),
        '\u{06F0}'..='\u{06F9}' => Some(ch as u32 - 0x06F0), // ۰-۹
        '\u{0660}'..='\u{0669}' => Some(ch as u32 - 0x0660), // ٠-٩
        _ => None,
    }
}

enum Token {
    /// تکهٔ عددی، با ارقام لاتین نرمال‌شده.
    Num(String),
    /// تکهٔ غیرعددی.
    Text(String),
}

fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut current_is_num: Option<bool> = None;

    for ch in text.chars() {
        match digit_value(ch) {
            Some(d) => {
                if current_is_num == Some(false) {
                    tokens.push(Token::Text(std::mem::take(&mut current)));
                }
                current_is_num = Some(true);
                current.push(char::from_digit(d, 10).expect("digit < 10"));
            }
            None => {
                if current_is_num == Some(true) {
                    tokens.push(Token::Num(std::mem::take(&mut current)));
                }
                current_is_num = Some(false);
                current.push(ch);
            }
        }
    }
    if let Some(is_num) = current_is_num {
        if is_num {
            tokens.push(Token::Num(current));
        } else {
            tokens.push(Token::Text(current));
        }
    }
    tokens
}

fn compare_numeric(a: &str, b: &str) -> Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// مقایسهٔ طبیعی دو رشته: تکه‌های عددی بر اساس مقدار عددی و تکه‌های متنی
/// بدون حساسیت به بزرگی/کوچکی حروف مقایسه می‌شوند.
pub fn natural_compare(a: &str, b: &str) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }

    let ta = tokenize(a);
    let tb = tokenize(b);

    for (x, y) in ta.iter().zip(tb.iter()) {
        let ord = match (x, y) {
            (Token::Num(x), Token::Num(y)) => compare_numeric(x, y),
            (Token::Text(x), Token::Text(y)) => {
                let lx = x.to_lowercase();
                let ly = y.to_lowercase();
                lx.cmp(&ly)
            }
            (Token::Num(_), Token::Text(_)) => Ordering::Less,
            (Token::Text(_), Token::Num(_)) => Ordering::Greater,
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }

    // یکی از دو رشته تکه‌های بیشتری دارد (مثلاً «file» و «file.mp4»)
    ta.len().cmp(&tb.len()).then_with(|| a.cmp(b)) // تساوی عددی مثل «01» و «1»: مقایسهٔ قطعی
}

/// آیا پسوند فایل از پسوندهای ویدئویی شناخته‌شده است؟
pub fn is_playable_video(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            let ext = ext.to_ascii_lowercase();
            VIDEO_EXTENSIONS.contains(&ext.as_str())
        })
        .unwrap_or(false)
}

/// کلید مقایسهٔ مسیر؛ در ویندوز بزرگی/کوچکی حروف اهمیتی ندارد.
fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// حذف مسیرهای تکراری با حفظ ترتیب اولین ظهور.
pub fn dedupe_paths(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for path in paths {
        let key = path_key(&path);
        if seen.insert(key) {
            out.push(path);
        }
    }
    out
}

/// مرتب‌سازی طبیعی بر اساس نام فایل (و سپس مسیر کامل به عنوان مرجع قطعی).
pub fn sort_paths_naturally(paths: &mut [PathBuf]) {
    paths.sort_by(|a, b| {
        let na = a
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let nb = b
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        natural_compare(&na, &nb)
            .then_with(|| natural_compare(&a.to_string_lossy(), &b.to_string_lossy()))
    });
}

/// همهٔ ویدئوهای قابل پخش یک پوشه، بدون تکرار، به ترتیب طبیعی نام فایل.
///
/// خطاهای خواندن پوشه (پوشهٔ ناموجود، دسترسی نداشتن) به فهرست خالی تبدیل می‌شوند.
pub fn list_folder_videos(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut videos = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let is_file = if file_type.is_file() {
            true
        } else if file_type.is_symlink() {
            fs::metadata(&path).map(|m| m.is_file()).unwrap_or(false)
        } else {
            false
        };
        if is_file && is_playable_video(&path) {
            videos.push(path);
        }
    }

    let mut videos = dedupe_paths(videos);
    sort_paths_naturally(&mut videos);
    videos
}

/// یک آیتم فهرست پخش.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistItem {
    pub path: PathBuf,
    pub name: String,
}

/// خروجی ساخت پلی‌لیست برای فایل انتخابی.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltPlaylist {
    pub items: Vec<PlaylistItem>,
    /// جایگاه فایل انتخابی؛ پخش از همین آیتم شروع می‌شود.
    pub start_index: usize,
}

/// ساخت فهرست پخش برای فایلی که کاربر باز کرده است.
///
/// - `auto_add_folder_videos == true`: همهٔ ویدئوهای قابل پخش همان پوشه، بدون
///   تکرار و به ترتیب طبیعی نام فایل در فهرست قرار می‌گیرند و `start_index`
///   روی فایل انتخابی تنظیم می‌شود.
/// - `auto_add_folder_videos == false`: فقط همان فایل وارد فهرست می‌شود.
pub fn build_playlist(file: &Path, auto_add_folder_videos: bool) -> BuiltPlaylist {
    let selected = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    let selected_key = path_key(&selected);

    let paths: Vec<PathBuf> = if auto_add_folder_videos {
        let mut paths = match selected.parent() {
            Some(dir) => list_folder_videos(dir),
            None => Vec::new(),
        };
        if !paths.iter().any(|p| path_key(p) == selected_key) {
            // فایل انتخابی ممکن است پسوند ناشناخته داشته باشد؛ در هر حال باید
            // در فهرست باشد و جای خود را در ترتیب طبیعی بگیرد.
            paths.push(selected.clone());
            paths = dedupe_paths(paths);
            sort_paths_naturally(&mut paths);
        }
        paths
    } else {
        vec![selected.clone()]
    };

    let start_index = paths
        .iter()
        .position(|p| path_key(p) == selected_key)
        .unwrap_or(0);

    let items = paths
        .into_iter()
        .map(|path| {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            PlaylistItem { path, name }
        })
        .collect();

    BuiltPlaylist { items, start_index }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &BuiltPlaylist) -> Vec<&str> {
        list.items.iter().map(|i| i.name.as_str()).collect()
    }

    fn touch(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, b"x").unwrap();
        path
    }

    #[test]
    fn natural_order_puts_2_before_10() {
        let mut v = vec!["ep 10.mp4", "ep 1.mp4", "ep 2.mp4"];
        v.sort_by(|a, b| natural_compare(a, b));
        assert_eq!(v, vec!["ep 1.mp4", "ep 2.mp4", "ep 10.mp4"]);
    }

    #[test]
    fn natural_order_handles_persian_digits() {
        let mut v = vec!["قسمت ۱۰.mp4", "قسمت ۱.mp4", "قسمت ۲.mp4"];
        v.sort_by(|a, b| natural_compare(a, b));
        assert_eq!(v, vec!["قسمت ۱.mp4", "قسمت ۲.mp4", "قسمت ۱۰.mp4"]);
    }

    #[test]
    fn natural_order_handles_arabic_indic_digits() {
        let mut v = vec!["ep ١٠.mp4", "ep ٢.mp4", "ep ١.mp4"];
        v.sort_by(|a, b| natural_compare(a, b));
        assert_eq!(v, vec!["ep ١.mp4", "ep ٢.mp4", "ep ١٠.mp4"]);
    }

    #[test]
    fn natural_order_leading_zeros_and_case() {
        let mut v = vec![
            "Episode 10.mkv",
            "episode 02.mkv",
            "Episode 1.mkv",
            "episode 2.mkv",
        ];
        v.sort_by(|a, b| natural_compare(a, b));
        assert_eq!(
            v,
            vec![
                "Episode 1.mkv",
                "episode 02.mkv",
                "episode 2.mkv",
                "Episode 10.mkv"
            ]
        );
    }

    #[test]
    fn natural_order_is_a_total_order() {
        let items = ["a1", "a01", "a2", "b", "10", "2", "x", "a1b", "a1a", "A1"];
        for a in items {
            assert_eq!(natural_compare(a, a), Ordering::Equal);
            for b in items {
                let ab = natural_compare(a, b);
                let ba = natural_compare(b, a);
                assert_eq!(ab, ba.reverse(), "antisymmetry failed for {a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn is_playable_video_checks_extension_case_insensitively() {
        assert!(is_playable_video(Path::new("movie.MP4")));
        assert!(is_playable_video(Path::new("movie.mkv")));
        assert!(!is_playable_video(Path::new("movie.srt")));
        assert!(!is_playable_video(Path::new("movie.txt")));
        assert!(!is_playable_video(Path::new("no-extension")));
    }

    #[test]
    fn auto_add_on_collects_folder_videos_in_natural_order_and_starts_at_selected() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "قسمت ۱۰.mp4",
            "قسمت ۱.mp4",
            "قسمت ۲.mp4",
            "poster.jpg",
            "notes.txt",
            "قسمت ۲.srt",
        ] {
            touch(dir.path(), name);
        }
        // پوشه‌ای با نام ویدئویی نباید وارد فهرست شود
        fs::create_dir(dir.path().join("قسمت ۳.mp4")).unwrap();

        let selected = dir.path().join("قسمت ۲.mp4");
        let list = build_playlist(&selected, true);

        assert_eq!(
            names(&list),
            vec!["قسمت ۱.mp4", "قسمت ۲.mp4", "قسمت ۱۰.mp4"]
        );
        assert_eq!(list.start_index, 1);
        assert_eq!(list.items[1].path, std::path::absolute(&selected).unwrap());
    }

    #[test]
    fn example_from_requirements_episode_1_2_10() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "ep 1.mp4");
        touch(dir.path(), "ep 2.mp4");
        touch(dir.path(), "ep 10.mp4");

        let list = build_playlist(&dir.path().join("ep 2.mp4"), true);
        assert_eq!(names(&list), vec!["ep 1.mp4", "ep 2.mp4", "ep 10.mp4"]);
        assert_eq!(list.start_index, 1);
        // قسمت قبلی ۱ و قسمت بعدی ۱۰
        assert_eq!(list.items[list.start_index - 1].name, "ep 1.mp4");
        assert_eq!(list.items[list.start_index + 1].name, "ep 10.mp4");
    }

    #[test]
    fn auto_add_off_keeps_only_the_selected_file() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "ep 1.mp4");
        touch(dir.path(), "ep 2.mp4");
        touch(dir.path(), "ep 10.mp4");

        let list = build_playlist(&dir.path().join("ep 2.mp4"), false);
        assert_eq!(names(&list), vec!["ep 2.mp4"]);
        assert_eq!(list.start_index, 0);
    }

    #[test]
    fn auto_add_on_never_duplicates_the_selected_file() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "ep 1.mp4");
        touch(dir.path(), "ep 2.mp4");

        let list = build_playlist(&dir.path().join("ep 2.mp4"), true);
        assert_eq!(names(&list), vec!["ep 1.mp4", "ep 2.mp4"]);
        let unique: std::collections::HashSet<_> =
            list.items.iter().map(|i| path_key(&i.path)).collect();
        assert_eq!(unique.len(), list.items.len());
    }

    #[test]
    fn selected_file_with_unknown_extension_is_still_included_when_auto_add_on() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "ep 1.mp4");
        touch(dir.path(), "ep 2.mp4");
        touch(dir.path(), "ep 3.dat");

        let list = build_playlist(&dir.path().join("ep 3.dat"), true);
        assert_eq!(names(&list), vec!["ep 1.mp4", "ep 2.mp4", "ep 3.dat"]);
        assert_eq!(list.start_index, 2);
    }

    #[test]
    fn selected_file_in_empty_folder_gives_single_item() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "only.mp4");

        let list = build_playlist(&dir.path().join("only.mp4"), true);
        assert_eq!(names(&list), vec!["only.mp4"]);
        assert_eq!(list.start_index, 0);
    }

    #[test]
    fn missing_folder_still_yields_the_selected_file() {
        let dir = tempfile::tempdir().unwrap();
        let selected = dir.path().join("no-such-folder").join("movie.mp4");

        let list = build_playlist(&selected, true);
        assert_eq!(names(&list), vec!["movie.mp4"]);
        assert_eq!(list.start_index, 0);
    }

    #[test]
    fn dedupe_paths_is_case_insensitive() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("Movie.mp4");
        let b = dir.path().join("movie.MP4");
        let deduped = dedupe_paths(vec![a.clone(), b, a.clone()]);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0], a);
    }

    #[test]
    fn relative_selected_path_resolves_to_absolute() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "ep 1.mp4");
        let list = build_playlist(Path::new("ep 1.mp4"), false);
        assert!(list.items[0].path.is_absolute());
        assert_eq!(list.items[0].name, "ep 1.mp4");
        let _ = dir; // فقط برای اطمینان از دست‌نخورده ماندن پوشه
    }
}
