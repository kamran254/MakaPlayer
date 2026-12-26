//! تست سرتاسری ابزار خط فرمان `maka`.

use std::fs;
use std::process::Command;

fn maka() -> Command {
    Command::new(env!("CARGO_BIN_EXE_maka"))
}

fn stdout_of(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn cli_builds_natural_playlist_and_remembers_settings() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("media");
    fs::create_dir(&media).unwrap();
    for name in ["ep 1.mp4", "ep 2.mp4", "ep 10.mp4", "cover.jpg"] {
        fs::write(media.join(name), b"x").unwrap();
    }
    let settings_path = dir.path().join("settings.toml");
    let selected = media.join("ep 2.mp4");

    // اجرای اول: افزودن خودکار روشن، فایل دوم انتخاب شده
    let out = maka()
        .args([
            "--settings",
            settings_path.to_str().unwrap(),
            "--set-auto-add-folder-videos",
            "on",
            selected.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = stdout_of(&out);
    let i1 = text.find("1. ep 1.mp4").expect("ep 1 in playlist");
    let i2 = text.find("2. ep 2.mp4").expect("ep 2 in playlist");
    let i10 = text.find("3. ep 10.mp4").expect("ep 10 in playlist");
    assert!(i1 < i2 && i2 < i10, "natural order expected, got:\n{text}");
    assert!(!text.contains("cover.jpg"), "non-video must not be listed");
    assert!(
        text.contains("▶ 2. ep 2.mp4"),
        "playback starts at selected file:\n{text}"
    );
    assert!(
        text.contains("قسمت قبلی: ep 1.mp4 | قسمت بعدی: ep 10.mp4"),
        "{text}"
    );

    // اجرای دوم (شبیه‌سازی اجرای مجدد برنامه): تنظیم باید حفظ شده باشد
    let out2 = maka()
        .args([
            "--settings",
            settings_path.to_str().unwrap(),
            "--show-settings",
        ])
        .output()
        .unwrap();
    assert!(out2.status.success());
    let text2 = stdout_of(&out2);
    assert!(
        text2.contains("افزودن خودکار ویدئوهای پوشه: روشن"),
        "{text2}"
    );
    assert!(text2.contains("نمایش روی سایر پنجره‌ها: off"), "{text2}");

    // خاموش کردن افزودن خودکار: فقط فایل انتخابی در فهرست می‌آید
    let out3 = maka()
        .args([
            "--settings",
            settings_path.to_str().unwrap(),
            "--set-auto-add-folder-videos",
            "off",
            selected.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let text3 = stdout_of(&out3);
    assert!(text3.contains("(1 آیتم، شروع از آیتم 1)"), "{text3}");
    assert!(!text3.contains("ep 10.mp4"), "{text3}");
}

#[test]
fn cli_open_mode_changes_window_decision() {
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("movie.mp4");
    fs::write(&video, b"x").unwrap();
    let settings_path = dir.path().join("settings.toml");

    let out = maka()
        .args([
            "--settings",
            settings_path.to_str().unwrap(),
            "--set-open-mode",
            "replace",
            video.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let text = stdout_of(&out);
    assert!(
        text.contains("از داخل برنامه: جایگزینی در پنجرهٔ 1"),
        "{text}"
    );
    assert!(
        text.contains("از ویندوز (دابل‌کلیک): جایگزینی در پنجرهٔ 1"),
        "{text}"
    );

    let out = maka()
        .args([
            "--settings",
            settings_path.to_str().unwrap(),
            "--set-open-mode",
            "new-window",
            video.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let text = stdout_of(&out);
    assert!(text.contains("از داخل برنامه: پنجرهٔ مستقل جدید"), "{text}");
    assert!(
        text.contains("از ویندوز (دابل‌کلیک): پنجرهٔ مستقل جدید"),
        "{text}"
    );
}

#[test]
fn cli_playing_mode_toggles_on_top_through_pause_resume_end() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.toml");

    let out = maka()
        .args([
            "--settings",
            settings_path.to_str().unwrap(),
            "--set-always-on-top",
            "playing",
            "--simulate-playback",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = stdout_of(&out);
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| {
            l.contains("شروع پخش")
                || l.contains("مکث")
                || l.contains("ادامه")
                || l.contains("پایان پخش")
        })
        .collect();
    assert_eq!(lines.len(), 4, "{text}");
    assert!(lines[0].contains("روی سایر پنجره‌ها"), "{lines:?}");
    assert!(lines[1].contains("حالت عادی"), "{lines:?}");
    assert!(lines[2].contains("روی سایر پنجره‌ها"), "{lines:?}");
    assert!(lines[3].contains("حالت عادی"), "{lines:?}");
}

#[test]
fn cli_rejects_invalid_option_values() {
    let out = maka()
        .args(["--set-always-on-top", "sometimes"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("نامعتبر"));

    let out = maka().args(["--unknown"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}
