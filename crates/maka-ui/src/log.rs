//! گزارش خطا: نسخهٔ نصب‌شده کنسول ندارد، پس خطاهایی که برنامه می‌نویسد به فایل می‌رود.
//!
//! فایل فقط روی همین کامپیوتر می‌ماند. گزارش اجرای قبلی هم نگه داشته می‌شود، چون بعد از یک
//! خرابی معمولاً برنامه دوباره باز شده است.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use maka_settings::default_settings_path;

const NAME: &str = "log.txt";
const PREVIOUS: &str = "log-previous.txt";
/// خطایی که با هر فریم تکرار شود نباید دیسک را پر کند.
const LARGEST: u64 = 2_000_000;

static FILE: OnceLock<File> = OnceLock::new();

/// فقط وقتی نوشته‌ها جای دیگری برای رفتن ندارند، یا با `MAKA_LOG`.
pub fn start() {
    if !cfg!(windows) || !(is_mute() || std::env::var_os("MAKA_LOG").is_some()) {
        return;
    }
    if let Ok(file) = open(&default_settings_path().with_file_name("")) {
        speak_into(&file);
        let _ = FILE.set(file);
        println!(
            "MakaPlayer {} ({})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::ARCH
        );
    }
}

fn open(folder: &Path) -> std::io::Result<File> {
    fs::create_dir_all(folder)?;
    // پنجرهٔ دیگری که هنوز می‌نویسد اجازهٔ جابه‌جایی نمی‌دهد؛ آن وقت هر دو در یک فایل می‌نویسند.
    let _ = fs::rename(folder.join(NAME), folder.join(PREVIOUS));
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(NAME))
}

/// در هر تیک
pub fn keep_small() {
    if let Some(file) = FILE.get()
        && file.metadata().is_ok_and(|m| m.len() > LARGEST)
    {
        let _ = file.set_len(0);
        println!("the log grew too large and was started again");
    }
}

pub fn is_on() -> bool {
    FILE.get().is_some()
}

/// نشان دادن فایل در پوشه‌اش
pub fn reveal() -> std::io::Result<()> {
    let file: PathBuf = default_settings_path().with_file_name(NAME);
    let mut choose = std::ffi::OsString::from("/select,");
    choose.push(file);
    Command::new("explorer.exe").arg(choose).spawn().map(drop)
}

#[cfg(windows)]
fn is_mute() -> bool {
    use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
    unsafe { GetStdHandle(STD_ERROR_HANDLE) }.is_ok_and(|h| h.is_invalid())
}

#[cfg(windows)]
fn speak_into(file: &File) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Console::{STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};
    // فایل تا پایان برنامه در `FILE` باز می‌ماند.
    for place in [STD_ERROR_HANDLE, STD_OUTPUT_HANDLE] {
        let _ = unsafe { SetStdHandle(place, HANDLE(file.as_raw_handle())) };
    }
}

#[cfg(not(windows))]
fn is_mute() -> bool {
    false
}

#[cfg(not(windows))]
fn speak_into(_: &File) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn the_last_run_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        for text in ["one", "two", "three"] {
            open(folder.path())
                .unwrap()
                .write_all(text.as_bytes())
                .unwrap();
        }
        let read = |name| fs::read_to_string(folder.path().join(name)).unwrap();
        assert_eq!((read(NAME), read(PREVIOUS)), ("three".into(), "two".into()));
    }
}
