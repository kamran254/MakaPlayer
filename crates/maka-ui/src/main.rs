//! Maka Player — برنامهٔ گرافیکی.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod app;
mod awake;
mod bar;
mod captions;
mod chapters;
mod dub;
mod ears;
mod film;
mod input;
mod labels;
mod log;
mod look;
mod lookup;
mod motion;
mod options;
mod phone;
mod recap;
mod refresh;
mod seeing;
mod single;
mod smooth;
mod status;
mod study;
mod suggest;
mod sync;
mod talk;
mod taskbar;
mod titles;
mod translate;
mod tuning;
mod tv;
mod video;
mod web;
mod who;
mod window;

/// در لپ‌تاپ‌های دو کارته، راه‌انداز NVIDIA و AMD با دیدن این نام‌ها در فایل برنامه، آن را
/// روی کارت قوی‌تر اجرا می‌کند. بدون آن، ویندوز کارت کم‌مصرف را می‌دهد.
#[cfg(windows)]
mod strong_card {
    #[used]
    #[unsafe(no_mangle)]
    static NvOptimusEnablement: u32 = 1;
    #[used]
    #[unsafe(no_mangle)]
    static AmdPowerXpressRequestHighPerformance: u32 = 1;

    std::arch::global_asm!(
        ".section .drectve,\"yni\"",
        ".ascii \" -export:NvOptimusEnablement,data\"",
        ".ascii \" -export:AmdPowerXpressRequestHighPerformance,data\"",
        ".text",
    );
}

use std::error::Error;

use maka_core::extract_file_args;
use maka_settings::{History, SettingsStore, default_settings_path};
use single::Instance;

fn main() -> Result<(), Box<dyn Error>> {
    if captions::serve_if_asked() {
        return Ok(());
    }
    let files = extract_file_args(
        std::env::args_os(),
        std::env::current_exe().ok().as_deref(),
        &std::env::current_dir().unwrap_or_default(),
    );

    let listener = match single::start(&files) {
        Instance::Delivered => return Ok(()),
        Instance::Primary(listener) => Some(listener),
        Instance::Standalone => None,
    };

    log::start();

    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("femtovg".into())
        // بدون نسخه، ویندوز زمینهٔ ۳٫۳ می‌دهد که سایه‌زن محاسباتی ندارد؛ کارت قدیمی‌تر
        // با همان ۳٫۳ باز می‌شود و فقط بازسازی را ندارد.
        .require_opengl_with_version(4, 3)
        .select()?;

    let settings = default_settings_path();
    let history = History::open(settings.with_file_name("history.toml"));
    app::init(SettingsStore::open(settings), history);
    app::open_from_os(&files)?;
    phone::refresh();
    refresh::plan();
    if let Some(listener) = listener {
        single::listen(listener, |files, done| {
            let _ = slint::invoke_from_event_loop(move || {
                if app::is_quitting() {
                    return;
                }
                if let Err(e) = app::open_from_os(&files) {
                    eprintln!("{e}");
                }
                let _ = done.send(());
            });
        });
    }
    // app پس از بسته شدن آخرین پنجره و موتور پخش آن، حلقه را تمام می‌کند.
    let result = slint::run_event_loop_until_quit();
    app::shut_down();
    result?;
    Ok(())
}
