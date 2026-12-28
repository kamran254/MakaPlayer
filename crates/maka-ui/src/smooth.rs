//! حرکت روان‌تر با فریم‌های میانی، و نور و رنگ خودکار هر صحنه.

use std::cell::{Cell, RefCell};

use maka_player::Status;
use maka_video::motion::{Fineness, is_useful};
use slint::ComponentHandle;

use crate::app::{change_settings, settings};
use crate::labels::persian;
use crate::motion::Smooth;
use crate::window::PlayerWindow;

/// کمی بیشتر از فاصلهٔ دو فریم، تا فریم بعدی پیش از تمام شدن راه فریم قبلی رسیده باشد.
const SPARE: f64 = 0.002;

#[derive(Default)]
pub struct Smoothing {
    fps: Cell<f64>,
    /// این فیلم برای کارت گرافیک سنگین بود: اول سبک‌تر و بعد خاموش
    tired: Cell<u32>,
    problem: RefCell<Option<String>>,
    lead: Cell<f64>,
}

impl PlayerWindow {
    /// آنچه الان باید ساخته شود
    pub fn wanted_smooth(&self) -> Option<Smooth> {
        let smoothing = &self.smoothing;
        let settings = settings();
        let able = smoothing.problem.borrow().is_none() && smoothing.tired.get() < 2;
        (settings.smooth && able && is_useful(smoothing.fps.get())).then(|| Smooth {
            gentle: settings.smooth_gentle,
            fineness: match smoothing.tired.get() {
                0 => Fineness::Full,
                _ => Fineness::Light,
            },
        })
    }

    pub fn forget_smoothing(&self) {
        self.smoothing.tired.set(0);
    }

    pub fn watch_smoothing(&self, status: &Status) {
        let smoothing = &self.smoothing;
        let fps = if status.fps > 1.0 { status.fps } else { 25.0 } * status.speed;
        // وب و فیلم‌های خراب گاهی عدد بی‌معنی می‌دهند.
        smoothing.fps.set(if fps < 1000.0 { fps } else { 0.0 });
        let lead = if self.wanted_smooth().is_some() {
            1.0 / fps + SPARE
        } else {
            0.0
        };
        if (smoothing.lead.replace(lead) - lead).abs() > 1e-4 {
            self.run(|p| p.set_lead(lead));
            self.ui.window().request_redraw();
        }
    }

    /// آنچه بعد از کشیدن هر تصویر معلوم می‌شود
    pub fn smoothing_answered(&self, strained: bool, problem: Option<String>) {
        let smoothing = &self.smoothing;
        if strained {
            smoothing.tired.set(smoothing.tired.get() + 1);
            if smoothing.tired.get() == 2 {
                self.notify("کارت گرافیک به فریم‌های میانی نرسید؛ برای این فیلم کنار رفت.");
            }
            self.show_smoothing();
        }
        if problem.is_some() && smoothing.problem.borrow().is_none() {
            smoothing.problem.replace(problem);
            self.show_smoothing();
        }
    }

    pub fn show_smoothing(&self) {
        let smoothing = &self.smoothing;
        let settings = settings();
        let fps = smoothing.fps.get();
        let note = if smoothing.problem.borrow().is_some() {
            "کارت گرافیک این دستگاه از این کار پشتیبانی نمی‌کند.".to_owned()
        } else if !settings.smooth {
            "با ساختن فریم‌های میانی، صحنه‌های پرتحرک نرم‌تر دیده می‌شوند.".to_owned()
        } else if self.is_empty() {
            "با باز شدن فیلم شروع می‌شود.".to_owned()
        } else if !is_useful(fps) {
            let fps = persian(&format!("{fps:.0}"));
            format!("این فیلم خودش {fps} فریم در ثانیه دارد و روان است.")
        } else {
            match smoothing.tired.get() {
                0 => "روشن است؛ زیرنویس و صحنه‌های ثابت دست نمی‌خورند.".to_owned(),
                1 => "با دقت کمتر اجرا می‌شود تا فیلم روان بماند.".to_owned(),
                _ => "این فیلم برای کارت گرافیک سنگین بود و کنار رفت.".to_owned(),
            }
        };
        let model = self.model();
        model.set_smooth(settings.smooth && smoothing.problem.borrow().is_none());
        model.set_smooth_gentle(settings.smooth_gentle);
        model.set_smooth_note(note.into());
        model.set_scene_light(settings.scene_light);
    }

    /// خاموش، ملایم، روان
    pub fn next_smooth(&self) {
        if self.smoothing.problem.borrow().is_some() {
            self.osd("motion", "کارت گرافیک پشتیبانی نمی‌کند", None);
            return;
        }
        let (on, gentle, title) = match (settings().smooth, settings().smooth_gentle) {
            (false, _) => (true, true, "ملایم"),
            (true, true) => (true, false, "کاملاً روان"),
            (true, false) => (false, true, "خاموش"),
        };
        self.forget_smoothing();
        change_settings(|s| (s.smooth, s.smooth_gentle) = (on, gentle));
        self.osd("motion", &format!("حرکت روان‌تر: {title}"), None);
    }

    pub fn toggle_scene_light(&self) {
        let on = !settings().scene_light;
        change_settings(|s| s.scene_light = on);
        let state = if on { "روشن" } else { "خاموش" };
        self.osd("sun", &format!("نور و رنگ خودکار: {state}"), None);
    }

    /// خلاصه برای `MAKA_STATS`
    pub fn describe_smoothing(&self) -> String {
        let shown = self.describe_video();
        format!(
            "{:?}/{} {shown}",
            self.wanted_smooth(),
            self.smoothing.tired.get()
        )
    }
}
