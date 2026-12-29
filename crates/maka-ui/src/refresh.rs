//! تازه کردن فهرست فیلم‌ها از ویکی‌داده.
//!
//! فیلم‌هایی که پس از ساخته شدن فهرست آمده‌اند به آن اضافه می‌شوند، تا شناخته شوند و پیشنهاد
//! داشته باشند. این کار با دکمه است، یا اگر بیننده روشنش کرده باشد ماهی یک بار.

use std::cell::Cell;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use maka_films::Films;

use crate::app::{self, change_settings, settings};
use crate::labels::persian;
use crate::lookup::{self, Candidate};
use crate::recap::today;
use crate::suggest::{films, keep_found};
use crate::window::PlayerWindow;

/// فهرست همراه برنامه در دسامبر ۲۰۲۶ ساخته شده است؛ فیلم‌های یک سال پیش از آن هم شاید آن وقت
/// هنوز در کمتر از سه زبان ویکی‌پدیا بوده‌اند.
const SINCE: &str = "2025-12-01";
/// هر بار اطلاعات چند فیلم پرسیده می‌شود
const AT_ONCE: usize = 50;
/// میان دو پرسش
const BREATH: Duration = Duration::from_secs(3);
/// ویکی‌داده معمولاً هزار ثانیه صبر می‌خواهد.
const LATER: Duration = Duration::from_secs(1020);
/// اگر بعد از چند نوبت هم تمام نشد، دیگر اصرار نمی‌کنیم.
const TURNS: u8 = 6;
const DAY: u64 = 24 * 3600;
const MONTH: u64 = 30 * DAY;
/// کار خودکار مزاحم شروع پخش نشود.
const AFTER_START: Duration = Duration::from_secs(40);

#[derive(Clone, Copy, Default, PartialEq)]
enum State {
    #[default]
    Idle,
    /// فهرست فیلم‌ها باز می‌شود و بعد کار شروع می‌شود
    Opening,
    Asking,
    Reading(usize, usize),
    Added(usize),
    /// ویکی‌داده فعلاً پرسش بیشتری نمی‌پذیرد
    Later,
    Failed,
}

thread_local! {
    static STATE: Cell<State> = const { Cell::new(State::Idle) };
    static TURN: Cell<u8> = const { Cell::new(0) };
}

fn is_running() -> bool {
    matches!(
        STATE.get(),
        State::Opening | State::Asking | State::Reading(..)
    )
}

fn show(state: State) {
    STATE.set(state);
    for window in app::windows() {
        window.show_refresh();
    }
}

/// متن زیر دکمه
fn told(state: State, checked: u64, now: u64) -> String {
    match state {
        State::Opening => "در حال باز کردن فهرست فیلم‌ها…".into(),
        State::Asking => "در حال پرسیدن فیلم‌های تازه از ویکی‌داده…".into(),
        State::Reading(done, all) => persian(&format!("{done} از {all} فیلم تازه گرفته شد.")),
        State::Added(0) => "فهرست تازه است و فیلم دیگری نبود.".into(),
        State::Added(count) => persian(&format!("{count} فیلم و سریال تازه اضافه شد.")),
        State::Later => {
            "ویکی‌داده فعلاً پرسش بیشتری نمی‌پذیرد. آنچه گرفته شد ماند و اگر برنامه باز باشد، حدود یک ربع دیگر خودش ادامه می‌دهد."
                .into()
        }
        State::Failed => {
            "ویکی‌داده جواب نداد. اینترنت را بررسی کنید و دوباره بزنید؛ آنچه گرفته شد ماند.".into()
        }
        State::Idle if checked == 0 => "فهرست همراه برنامه تا دسامبر ۲۰۲۶ است.".into(),
        State::Idle => match now.saturating_sub(checked) / DAY {
            0 => "امروز تازه شده است.".into(),
            days => persian(&format!("{days} روز پیش تازه شده است.")),
        },
    }
}

/// دکمه زده شد، یا وقت کار ماهانه رسیده است.
pub fn start() {
    if !is_running() {
        TURN.set(0);
        begin();
    }
}

fn begin() {
    match films() {
        Some(films) => run(films),
        None => show(State::Opening),
    }
}

/// فهرست فیلم‌ها باز شد؛ شاید کسی منتظرش بود.
pub fn films_ready() {
    if STATE.get() == State::Opening
        && let Some(films) = films()
    {
        run(films);
    }
}

/// یک بار، هنگام شروع برنامه
pub fn plan() {
    slint::Timer::single_shot(AFTER_START, || {
        if due(settings().films_monthly, settings().films_checked, today()) {
            start();
        }
    });
}

fn due(monthly: bool, checked: u64, now: u64) -> bool {
    monthly && now.saturating_sub(checked) >= MONTH
}

fn run(films: Arc<Films>) {
    show(State::Asking);
    std::thread::spawn(move || {
        let tell = |state| {
            let _ = slint::invoke_from_event_loop(move || show(state));
        };
        let result = refresh(&films, |done, all| tell(State::Reading(done, all)));
        let _ = slint::invoke_from_event_loop(move || {
            match result {
                Ok(count) => {
                    TURN.set(0);
                    change_settings(|s| s.films_checked = today());
                    show(State::Added(count));
                }
                Err(e) => {
                    eprintln!("film list: {e}");
                    let later = e.kind() == io::ErrorKind::QuotaExceeded;
                    let again = later && TURN.get() < TURNS;
                    show(if again { State::Later } else { State::Failed });
                    if again {
                        TURN.set(TURN.get() + 1);
                        slint::Timer::single_shot(LATER, go_on);
                    }
                }
            }
            for window in app::windows() {
                window.films_ready();
            }
        });
    });
}

/// ادامهٔ کار نیمه‌تمام، مگر این که بیننده در این میان خودش دوباره زده باشد
fn go_on() {
    if STATE.get() == State::Later {
        begin();
    }
}

fn refresh(films: &Films, progress: impl Fn(usize, usize)) -> io::Result<usize> {
    let mut new = lookup::fresh(SINCE)?;
    new.retain(|f: &Candidate| !films.knows(&f.id, &[&f.name, &f.persian], f.year));
    let mut done = 0;
    for some in new.chunks(AT_ONCE) {
        progress(done, new.len());
        std::thread::sleep(BREATH);
        films.learn_all(lookup::facts(some)?);
        keep_found(films)?;
        done += some.len();
    }
    Ok(done)
}

impl PlayerWindow {
    pub fn show_refresh(&self) {
        let model = self.model();
        let settings = settings();
        let told = told(STATE.get(), settings.films_checked, today());
        model.set_films_note(told.into());
        model.set_films_busy(is_running());
        model.set_films_monthly(settings.films_monthly);
    }

    pub fn toggle_films_monthly(&self) {
        change_settings(|s| s.films_monthly = !s.films_monthly);
        if due(settings().films_monthly, settings().films_checked, today()) {
            start();
        }
        show(STATE.get());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_monthly_refresh_waits_for_its_month_and_permission() {
        assert!(!due(false, 0, 900 * DAY));
        assert!(due(true, 0, 900 * DAY));
        assert!(!due(true, 880 * DAY, 900 * DAY));
        assert!(due(true, 870 * DAY, 900 * DAY));
    }

    #[test]
    fn the_note_says_how_old_the_list_is() {
        assert!(told(State::Idle, 0, 900 * DAY).contains("۲۰۲۶"));
        assert!(told(State::Idle, 900 * DAY, 900 * DAY).contains("امروز"));
        assert!(told(State::Idle, 888 * DAY, 900 * DAY).contains("۱۲ روز"));
        assert!(told(State::Reading(50, 120), 0, 0).contains("۵۰ از ۱۲۰"));
    }
}
