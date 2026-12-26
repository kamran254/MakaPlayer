//! Maka Player — برنامهٔ گرافیکی.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod single;
mod video;

use std::error::Error;

use maka_core::extract_file_args;
use maka_settings::{SettingsStore, default_settings_path};
use single::Instance;

fn main() -> Result<(), Box<dyn Error>> {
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

    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("femtovg".into())
        .require_opengl()
        .select()?;

    app::init(SettingsStore::open(default_settings_path()));
    app::open_from_os(&files)?;
    if let Some(listener) = listener {
        single::listen(listener, |files| {
            let _ = slint::invoke_from_event_loop(move || {
                if let Err(e) = app::open_from_os(&files) {
                    eprintln!("{e}");
                }
            });
        });
    }
    // با بسته شدن آخرین پنجره تمام می‌شود.
    slint::run_event_loop()?;
    Ok(())
}
