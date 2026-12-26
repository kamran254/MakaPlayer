//! نمونهٔ آزمایشی: نمایش خروجی libmpv داخل یک صحنهٔ Qt Quick.

mod player;

use std::error::Error;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QUrl};
use libmpv2::Mpv;
use player::{SHARED, Shared, ffi};

fn main() -> Result<(), Box<dyn Error>> {
    let file = std::env::args().nth(1).ok_or("usage: qt-mpv <video>")?;

    let mut app = QGuiApplication::new();
    ffi::prepare_qt();

    let mpv = Mpv::with_initializer(|init| {
        init.set_option("vo", "libmpv")?;
        init.set_option("hwdec", "auto-safe")?;
        init.set_option("sub-auto", "fuzzy")?;
        init.set_option("keep-open", "yes")?;
        init.set_option("video-timing-offset", 0i64)?;
        Ok(())
    })?;
    if SHARED.set(Shared { mpv, file }).is_err() {
        unreachable!("set only once");
    }

    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from("qrc:/qt/qml/maka/qml/main.qml"));
    }
    if let Some(app) = app.as_mut() {
        app.exec();
    }
    Ok(())
}
