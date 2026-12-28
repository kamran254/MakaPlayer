//! هماهنگ کردن زیرنویس با گفتار فیلم، خودکار یا با خواست بیننده.

use std::cell::{Cell, RefCell};

use maka_player::TrackKind;
use maka_subtitle::sync::{Fit, Verdict, compare};
use slint::ComponentHandle;

use crate::app::{self, settings};
use crate::labels::delay_label;
use crate::web::is_web;
use crate::window::{PlayerUi, PlayerWindow};

#[derive(Default)]
pub struct Sync {
    /// احتمال گفتار از اول فیلم، هر `step` ثانیه یک عدد
    speech: RefCell<Vec<f32>>,
    step: Cell<f64>,
    /// همهٔ فیلم شنیده شده است.
    heard: Cell<bool>,
    /// زیرنویسی که جمله‌هایش خوانده شده است.
    loaded: Cell<Option<i64>>,
    /// زیرنویسی که دربارهٔ آن داوری شده و خودکار دوباره سنجیده نمی‌شود.
    judged: Cell<Option<i64>>,
    applied: Cell<Option<Fit>>,
    /// بیننده خواسته و منتظر شنیده شدن فیلم است.
    asked: Cell<bool>,
}

impl PlayerWindow {
    pub fn learn_speech(&self, step: f64, chances: Vec<f32>) {
        self.sync.step.set(step);
        self.sync.speech.borrow_mut().extend(chances);
    }

    pub fn with_speech<T>(&self, read: impl FnOnce(&[f32], f64) -> T) -> T {
        read(&self.sync.speech.borrow(), self.sync.step.get())
    }

    pub fn has_heard_all(&self) -> bool {
        self.sync.heard.get()
    }

    pub fn all_heard(&self) {
        self.sync.heard.set(true);
        self.sync_soon();
    }

    pub fn forget_sync(&self) {
        self.sync.speech.borrow_mut().clear();
        self.sync.heard.set(false);
        self.sync.loaded.set(None);
        self.sync.judged.set(None);
        self.sync.applied.set(None);
        self.sync.asked.set(false);
        self.show_sync();
    }

    /// زمان زیرنویس چند برابر شده تا با صدا بخواند
    pub fn subtitle_stretch(&self) -> f64 {
        self.sync.applied.get().map_or(1.0, |fit| fit.speed)
    }

    /// زیرنویس دیگری انتخاب شده و هماهنگی قبلی به آن ربطی ندارد.
    pub fn subtitle_changed(&self) {
        self.sync.loaded.set(None);
        self.sync.judged.set(None);
        if self.sync.applied.take().is_some() {
            self.run(|p| p.set_subtitle_timing(1.0, 0.0));
        }
        self.show_sync();
    }

    /// همان زیرنویس با متن دیگر: اصل و ترجمهٔ آن. هماهنگی و تأخیر می‌مانند.
    pub fn subtitle_renewed(&self, id: Option<i64>) {
        self.sync.loaded.set(None);
        if self.sync.judged.get().is_some() {
            self.sync.judged.set(id);
        }
    }

    pub fn subtitle_loaded(&self, id: Option<i64>) {
        self.sync.loaded.set(id);
        if let Some(fit) = self.sync.applied.get() {
            self.stretch_lines(fit.speed);
        }
        self.sync_soon();
    }

    /// زیرنویسی که اکنون دیده می‌شود، اگر جمله‌هایش خوانده شده باشد.
    fn shown_subtitle(&self) -> Option<i64> {
        let shown = self.tracks_of(TrackKind::Subtitle);
        let shown = shown.iter().find(|t| t.selected)?.id;
        (self.sync.loaded.get() == Some(shown)).then_some(shown)
    }

    /// اگر همه چیز آماده باشد، زیرنویسِ نشان‌داده‌شده یک بار سنجیده می‌شود.
    pub fn sync_soon(&self) {
        let asked = self.sync.asked.get();
        let Some(id) = self.shown_subtitle().filter(|_| self.sync.heard.get()) else {
            return;
        };
        // زیرنویسی که از همین صدا نوشته شده با آن هماهنگ است.
        if !asked && (self.is_own_subtitle(id) || self.is_sound_translation(id)) {
            return;
        }
        // تأخیری که بیننده داده یا داوری قبلی، خودکار عوض نمی‌شود.
        let untouched = self.sync.judged.get() != Some(id) && self.subtitle_delay() == 0.0;
        if !asked && !(settings().sync_subtitles && untouched && !self.is_replaying()) {
            return;
        }
        self.sync.asked.set(false);
        self.sync.judged.set(Some(id));
        let lines = self.film.borrow().dialogue.lines().to_vec();
        let speech = self.sync.speech.borrow().clone();
        let step = self.sync.step.get();
        let (window, generation) = (self.id, self.generation.get());
        std::thread::spawn(move || {
            let verdict = compare(&lines, &speech, step);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(this) = app::window(window)
                    && this.generation.get() == generation
                    && this.shown_subtitle() == Some(id)
                    && this.sync.applied.get().is_none()
                {
                    this.apply_verdict(verdict, asked);
                }
            });
        });
    }

    fn apply_verdict(&self, verdict: Verdict, asked: bool) {
        match verdict {
            Verdict::Move(fit) if asked || self.subtitle_delay() == 0.0 => {
                self.sync.applied.set(Some(fit));
                self.run(|p| p.set_subtitle_timing(fit.speed, fit.delay));
                self.stretch_lines(fit.speed);
                self.show_sync();
                self.notify(&format!(
                    "زیرنویس با صدای فیلم هماهنگ شد: {}. برای برگرداندن، کلید Y.",
                    describe(fit)
                ));
            }
            Verdict::Fine if asked => self.notify("این زیرنویس از قبل با صدای فیلم هماهنگ است."),
            Verdict::Unsure if asked => self.notify(
                "نشد با اطمینان هماهنگ کنم و زیرنویس دست نخورد. زمانش را در منوی زیرنویس (T) تنظیم کنید.",
            ),
            _ => {}
        }
    }

    /// هماهنگ کردن به خواست بیننده، یا برگرداندن هماهنگی قبلی.
    pub fn toggle_sync(&self) {
        if let Some(fit) = self.sync.applied.take() {
            self.run(|p| p.set_subtitle_timing(1.0, 0.0));
            self.stretch_lines(1.0 / fit.speed);
            self.show_sync();
            self.osd("subtitle", "زمان زیرنویس مثل اول شد", None);
            return;
        }
        if is_web(&self.address.borrow()) {
            self.notify("هماهنگی با صدا فقط برای فیلم‌های روی کامپیوتر کار می‌کند.");
        } else if self.shown_subtitle().is_none() {
            self.notify("اول یک زیرنویس متنی روشن کنید.");
        } else {
            self.sync.asked.set(true);
            if !self.sync.heard.get() {
                self.notify("دارم به فیلم گوش می‌دهم؛ چند لحظه دیگر زیرنویس هماهنگ می‌شود.");
            }
            self.sync_soon();
        }
    }

    /// جمله‌ها همان سرعتی را می‌گیرند که زیرنویس روی تصویر دارد.
    fn stretch_lines(&self, speed: f64) {
        if speed != 1.0 {
            let mut film = self.film.borrow_mut();
            film.dialogue = film.dialogue.at_speed(speed);
        }
        self.redraw_map();
    }

    fn show_sync(&self) {
        let synced = self.sync.applied.get().is_some();
        self.ui.global::<PlayerUi>().set_synced(synced);
    }
}

fn describe(fit: Fit) -> String {
    let moved = (fit.delay.abs() >= 0.05).then(|| delay_label(fit.delay));
    let stretched = match fit.speed {
        s if s > 1.0 => Some("کمی کندتر"),
        s if s < 1.0 => Some("کمی تندتر"),
        _ => None,
    };
    [moved, stretched.map(str::to_owned)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" و ")
}
