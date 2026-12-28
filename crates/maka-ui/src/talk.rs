//! گفت‌وگوی همیشه واضح: دستی که به‌جای بیننده روی ولوم است.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maka_audio::ride::Ride;
use slint::{Timer, TimerMode};

use crate::app::{self, settings};
use crate::web::is_web;
use crate::window::PlayerWindow;

const TICK: Duration = Duration::from_millis(100);
/// صدایی که از زنجیره رد شده، این‌قدر بعد شنیده می‌شود.
const ALREADY_SENT: f64 = 0.25;
/// تا پایان شنیدن فیلم، نقشهٔ ولوم با این فاصله تازه می‌شود.
const REPLAN: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Talk {
    ride: RefCell<Arc<Ride>>,
    /// تعداد عددهایی که نقشه با آن‌ها کشیده شده است
    planned: Cell<(usize, Option<Instant>)>,
    timer: Timer,
}

impl PlayerWindow {
    pub fn forget_talk(&self) {
        self.talk.ride.take();
        self.talk.planned.set((0, None));
    }

    /// روشن یا خاموش شدن از تنظیمات
    pub fn refresh_talk(&self) {
        let on = settings().clear_speech;
        if on && !self.talk.timer.running() {
            self.build_sound();
            let id = self.id;
            self.talk.timer.start(TimerMode::Repeated, TICK, move || {
                if let Some(this) = app::window(id) {
                    this.ride_volume();
                }
            });
        } else if !on && self.talk.timer.running() {
            self.talk.timer.stop();
            self.set_ride(0.0);
        }
    }

    fn set_ride(&self, decibels: f32) {
        let factor = 10f32.powf(decibels / 20.0);
        self.run(|p| p.tune_sound("volume@ride", "volume", factor));
    }

    fn ride_volume(&self) {
        if !self.model().get_playing() {
            return;
        }
        self.plan_ride();
        let ride = self.talk.ride.borrow().clone();
        if ride.is_empty() {
            return;
        }
        let ahead = ALREADY_SENT * f64::from(self.model().get_speed());
        // mpv با هر پرش زنجیره را از نو می‌سازد، پس عدد هر بار دوباره گفته می‌شود.
        let gain = if self.is_holding() {
            0.0
        } else {
            ride.at(self.position() + ahead)
        };
        self.set_ride(gain);
    }

    fn plan_ride(&self) {
        let (count, when) = self.talk.planned.get();
        if when.is_some_and(|t| t.elapsed() < REPLAN) {
            return;
        }
        let film = self.film.borrow();
        let (loudness, step) = film.loudness();
        if loudness.len() == count {
            return;
        }
        let ride =
            self.with_speech(|speech, speech_step| Ride::plan(loudness, step, speech, speech_step));
        self.talk.ride.replace(Arc::new(ride));
        self.talk
            .planned
            .set((loudness.len(), Some(Instant::now())));
    }

    /// همین نقشه برای صدایی که گوشی پخش می‌کند.
    pub fn ride_for_phone(&self) -> Option<Arc<Ride>> {
        let ride = self.talk.ride.borrow().clone();
        (settings().clear_speech && !ride.is_empty()).then_some(ride)
    }

    pub fn toggle_talk(&self) {
        app::change_settings(|s| s.clear_speech = !s.clear_speech);
        let text = if !settings().clear_speech {
            "گفت‌وگوی واضح خاموش شد"
        } else if is_web(&self.address.borrow()) {
            "گفت‌وگوی واضح برای فیلم وب کار نمی‌کند"
        } else {
            "گفت‌وگوی همیشه واضح"
        };
        self.osd("mood", text, None);
    }
}
