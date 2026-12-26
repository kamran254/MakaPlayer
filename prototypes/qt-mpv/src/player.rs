//! شیء QML که فرمان‌ها و وضعیت پخش را به mpv وصل می‌کند.

use std::pin::Pin;
use std::sync::OnceLock;

use cxx_qt_lib::QString;
use libmpv2::Mpv;

#[cxx_qt::bridge]
pub mod ffi {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;

        include!("video_surface.h");
        fn prepare_qt();
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(i64, handle)]
        #[qproperty(bool, paused)]
        #[qproperty(f64, position)]
        #[qproperty(f64, duration)]
        #[qproperty(QString, file_name, cxx_name = "fileName")]
        #[qproperty(QString, time_text, cxx_name = "timeText")]
        type Player = super::PlayerState;

        #[qinvokable]
        fn load(&self);
        #[qinvokable]
        #[cxx_name = "togglePause"]
        fn toggle_pause(&self);
        #[qinvokable]
        fn seek(&self, to: f64);
        #[qinvokable]
        fn refresh(self: Pin<&mut Player>);
    }
}

pub struct Shared {
    pub mpv: Mpv,
    pub file: String,
}

/// برای سادگی نمونه، mpv تا پایان برنامه زنده می‌ماند.
pub static SHARED: OnceLock<Shared> = OnceLock::new();

fn shared() -> &'static Shared {
    SHARED.get().expect("mpv is created before the QML scene")
}

pub struct PlayerState {
    handle: i64,
    paused: bool,
    position: f64,
    duration: f64,
    file_name: QString,
    time_text: QString,
}

impl Default for PlayerState {
    fn default() -> Self {
        let name = std::path::Path::new(&shared().file)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        Self {
            handle: shared().mpv.ctx.as_ptr() as i64,
            paused: false,
            position: 0.0,
            duration: 0.0,
            file_name: QString::from(&*name),
            time_text: QString::default(),
        }
    }
}

fn command(name: &str, args: &[&str]) {
    if let Err(e) = shared().mpv.command(name, args) {
        eprintln!("{name}: {e}");
    }
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

impl ffi::Player {
    fn load(&self) {
        command("loadfile", &[&shared().file]);
    }

    fn toggle_pause(&self) {
        command("cycle", &["pause"]);
    }

    fn seek(&self, to: f64) {
        command("seek", &[&to.to_string(), "absolute"]);
    }

    fn refresh(mut self: Pin<&mut Self>) {
        let mpv = &shared().mpv;
        let position = mpv.get_property::<f64>("time-pos").unwrap_or(0.0);
        let duration = mpv.get_property::<f64>("duration").unwrap_or(0.0);
        self.as_mut().set_position(position);
        self.as_mut().set_duration(duration);
        self.as_mut()
            .set_paused(mpv.get_property::<bool>("pause").unwrap_or(false));
        let text = format!("{} / {}", clock(position), clock(duration));
        self.as_mut().set_time_text(QString::from(&text));
        if std::env::var_os("MAKA_STATS").is_some() {
            let drops = mpv.get_property::<i64>("frame-drop-count").unwrap_or(-1);
            let delayed = mpv
                .get_property::<i64>("vo-delayed-frame-count")
                .unwrap_or(-1);
            println!("t={position:.2} dropped={drops} delayed={delayed}");
        }
    }
}
