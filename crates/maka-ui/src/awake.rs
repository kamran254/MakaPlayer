//! کامپیوتر وسط فیلم نخوابد و صفحه‌اش خاموش نشود.
//!
//! ویندوز فقط تکان خوردن موس و کیبورد را نشانهٔ بودن کسی می‌داند؛ بینندهٔ فیلم هیچ‌کدام را
//! تکان نمی‌دهد.

use std::cell::Cell;

use crate::app;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Need {
    Nothing,
    /// فیلم روی تلویزیون است؛ صفحهٔ کامپیوتر می‌تواند خاموش شود.
    Computer,
    Display,
}

fn need(playing: bool, on_tv: bool) -> Need {
    match (playing, on_tv) {
        (_, true) => Need::Computer,
        (true, false) => Need::Display,
        (false, false) => Need::Nothing,
    }
}

thread_local! {
    static NOW: Cell<Need> = const { Cell::new(Need::Nothing) };
}

/// باید همیشه از نخ رابط صدا زده شود، چون ویندوز درخواست را به نخ گره می‌زند.
pub fn keep() {
    let needs = app::windows()
        .into_iter()
        .map(|w| need(w.model().get_playing(), w.tv.is_on()));
    let most = needs.max_by_key(|n| *n as u8).unwrap_or(Need::Nothing);
    if NOW.replace(most) != most {
        ask(most);
    }
}

#[cfg(windows)]
fn ask(need: Need) {
    const CONTINUOUS: u32 = 0x8000_0000;
    const SYSTEM: u32 = 1;
    const DISPLAY: u32 = 2;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }
    let flags = match need {
        Need::Nothing => 0,
        Need::Computer => SYSTEM,
        Need::Display => SYSTEM | DISPLAY,
    };
    unsafe { SetThreadExecutionState(CONTINUOUS | flags) };
}

#[cfg(not(windows))]
fn ask(_: Need) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paused_film_lets_the_computer_sleep_unless_a_tv_waits_for_it() {
        assert_eq!(need(false, false), Need::Nothing);
        assert_eq!(need(true, false), Need::Display);
        assert_eq!(need(false, true), Need::Computer);
        assert_eq!(need(true, true), Need::Computer);
    }
}
