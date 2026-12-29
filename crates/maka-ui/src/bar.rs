//! دکمه‌های نوار پایین: کدام‌ها، به چه ترتیبی، و کدام‌ها در این پهنا جا می‌شوند.
//!
//! پخش، باز کردن، صدا، زمان، «بیشتر» و تمام‌صفحه همیشه هستند. بقیه را بیننده می‌چیند و هر
//! کدام جا نشود یا خاموش باشد در منوی «بیشتر» می‌ماند.

use std::cell::{Cell, RefCell};

use maka_player::TrackKind;
use maka_settings::DEFAULT_BAR;
use slint::{Model as _, ModelRc, VecModel};

use crate::app::{change_settings, settings};
use crate::window::{BarEntry, BarSwitch, PlayerWindow};

struct Kind {
    id: &'static str,
    icon: &'static str,
    title: &'static str,
    /// نوشتهٔ کنار نشانه، وقتی جا باشد
    text: &'static str,
}

const fn kind(
    id: &'static str,
    icon: &'static str,
    title: &'static str,
    text: &'static str,
) -> Kind {
    Kind {
        id,
        icon,
        title,
        text,
    }
}

/// ترتیب این فهرست، ترتیب دکمه‌های خاموش در منو هم هست.
const KINDS: [Kind; 29] = [
    kind("what-was-said", "say", "چی گفت؟", "چی گفت؟"),
    kind("tracks", "subtitle", "زیرنویس", ""),
    kind("audio", "language", "زبان صدای فیلم", ""),
    kind("dub", "dub", "دوبلهٔ فارسی", "دوبلهٔ فارسی"),
    kind("find", "find", "پیدا کردن با جمله", "پیدا کردن با جمله"),
    kind("find-scene", "scene", "پیدا کردن صحنه با توصیف", ""),
    kind("tune", "tune", "تنظیم صدا و تصویر", "بهتر ببین، بهتر بشنو"),
    kind("enhance", "enhance", "بهبود تصویر", "بهبود تصویر"),
    kind("smooth", "motion", "حرکت روان‌تر", ""),
    kind("scene-light", "sun", "نور و رنگ خودکار هر صحنه", ""),
    kind("playlist", "list", "فهرست پخش", ""),
    kind("settings", "settings", "تنظیمات", ""),
    kind("next-speed", "speed", "سرعت پخش", ""),
    kind("far-view", "far", "نمای راه دور", ""),
    kind("back", "back", "پنج ثانیه عقب", ""),
    kind("forward", "forward", "پنج ثانیه جلو", ""),
    kind("previous-line", "previous-line", "جملهٔ قبل", ""),
    kind("next-line", "next-line", "جملهٔ بعد", ""),
    kind("previous-video", "previous", "ویدئوی قبلی", ""),
    kind("next-video", "next", "ویدئوی بعدی", ""),
    kind("other-language", "language", "همین جمله به زبان دیگر", ""),
    kind("clear-speech", "mood", "گفت‌وگوی همیشه واضح", ""),
    kind("recap", "resume", "تا این‌جا چه شد؟", ""),
    kind("who-is-this", "face", "این کی بود؟", ""),
    kind("write-subtitle", "line", "ساختن زیرنویس از صدا", ""),
    kind("phone", "phone", "کنترل با گوشی", ""),
    kind("suggest", "popcorn", "پیشنهاد فیلم", ""),
    kind("tv", "cast", "پخش روی تلویزیون", ""),
    kind("web", "web", "پخش از وب", ""),
];

/// اندازه‌ها با بزرگ‌نمایی ۱
const STEP: f32 = 48.0;
const SLIDER: f32 = 88.0;
const MARGINS: f32 = 42.0;
const PLAY: f32 = 58.0;
/// باز کردن، تمام‌صفحه، بیشتر و قطع صدا
const PINNED: f32 = 4.0 * STEP;
/// فاصلهٔ خالی میان دو سر نوار
const AIR: f32 = 26.0;

#[derive(Default)]
pub struct Bar {
    room: Cell<f32>,
    shown: RefCell<Option<(Vec<BarEntry>, Vec<BarEntry>)>>,
}

/// پهنای یک نوشته کنار نشانه؛ کمی بیشتر از واقعی، تا هیچ‌وقت از نوار بیرون نزند.
fn wide(text: &str) -> f32 {
    let letters = text.chars().filter(|c| *c != '\u{200c}').count();
    if letters == 0 {
        0.0
    } else {
        33.0 + letters as f32 * 8.6
    }
}

#[derive(Debug, PartialEq)]
struct Fit {
    /// چند دکمهٔ اول جا می‌شوند
    count: usize,
    named: Vec<bool>,
    slider: bool,
    duration: bool,
    open_named: bool,
}

const OPEN: &str = "باز کردن";

/// `texts` نوشتهٔ هر دکمه است و این‌که گفتنش مهم است (مثل زبان زیرنویس) یا فقط راهنماست.
fn fit(room: f32, hour: bool, texts: &[(&str, bool)]) -> Fit {
    let clock = if hour { 58.0 } else { 40.0 };
    let mut left = room - MARGINS - PLAY - PINNED - AIR - clock;
    let duration = left >= clock + 14.0 + STEP * texts.len().min(3) as f32;
    if duration {
        left -= clock + 14.0;
    }
    let count = ((left / STEP).max(0.0) as usize).min(texts.len());
    left -= count as f32 * STEP;
    let mut named = vec![false; texts.len()];
    let mut name = |left: &mut f32, wanted: bool| {
        for (i, (text, matters)) in texts.iter().take(count).enumerate() {
            if *matters == wanted && !text.is_empty() && wide(text) <= *left {
                *left -= wide(text);
                named[i] = true;
            }
        }
    };
    name(&mut left, true);
    let slider = left >= SLIDER;
    if slider {
        left -= SLIDER;
    }
    let open_named = left >= wide(OPEN);
    if open_named {
        left -= wide(OPEN);
    }
    name(&mut left, false);
    Fit {
        count,
        named,
        slider,
        duration,
        open_named,
    }
}

/// دکمه‌های روشن به ترتیب بیننده؛ نام‌های ناشناس و تکراری کنار می‌روند.
fn chosen(saved: &[String]) -> Vec<&'static Kind> {
    let mut list: Vec<&Kind> = Vec::new();
    for id in saved {
        if let Some(kind) = KINDS.iter().find(|k| k.id == id)
            && !list.iter().any(|k| k.id == kind.id)
        {
            list.push(kind);
        }
    }
    list
}

fn rest(chosen: &[&'static Kind]) -> Vec<&'static Kind> {
    let is_chosen = |kind: &&Kind| chosen.iter().any(|k| k.id == kind.id);
    KINDS.iter().filter(|k| !is_chosen(k)).collect()
}

fn save(list: &[&'static Kind]) {
    let ids = list.iter().map(|k| k.id.to_owned()).collect();
    change_settings(|s| s.bar = ids);
}

impl PlayerWindow {
    /// پهنای تازهٔ نوار، با بزرگ‌نمایی ۱
    pub fn resize_bar(&self, room: f32) {
        self.bar.room.set(room);
        self.show_bar();
    }

    pub fn show_bar(&self) {
        let list = chosen(&settings().bar);
        let model = self.model();
        let many = self.tracks_of(TrackKind::Audio).len() > 1;
        let subtitle = model.get_subtitle_shown();
        let speech = |kind: &Kind| match kind.id {
            "tracks" if subtitle => (format!("زیرنویس: {}", model.get_subtitle_language()), true),
            "audio" if many => (format!("صدا: {}", model.get_audio_language()), true),
            _ => (kind.text.to_owned(), false),
        };
        let texts: Vec<_> = list.iter().map(|k| speech(k)).collect();
        let texts: Vec<_> = texts.iter().map(|(t, m)| (t.as_str(), *m)).collect();
        let fit = fit(self.bar.room.get(), model.get_duration() >= 3600.0, &texts);
        let entry = |kind: &Kind, text: &str| BarEntry {
            id: kind.id.into(),
            icon: kind.icon.into(),
            title: kind.title.into(),
            text: text.into(),
        };
        // در رابط از چپ چیده می‌شود و اولین دکمهٔ بیننده کنار پخش، سمت راست، است.
        let on_bar: Vec<_> = (0..fit.count)
            .rev()
            .map(|i| entry(list[i], if fit.named[i] { texts[i].0 } else { "" }))
            .collect();
        let hidden = list[fit.count..].iter().copied().chain(rest(&list));
        let more: Vec<_> = hidden.map(|k| entry(k, "")).collect();
        model.set_bar_slider(fit.slider);
        model.set_bar_duration(fit.duration);
        model.set_bar_open_named(fit.open_named);
        let now = Some((on_bar, more));
        // عوض کردن بی‌دلیل، دکمهٔ زیر موس را از نو می‌سازد.
        if *self.bar.shown.borrow() != now {
            if let Some((on_bar, more)) = &now {
                model.set_bar(ModelRc::new(VecModel::from(on_bar.clone())));
                model.set_bar_more(ModelRc::new(VecModel::from(more.clone())));
            }
            self.bar.shown.replace(now);
        }
    }

    /// ردیف‌های صفحهٔ چیدن: روشن‌ها به ترتیب، بعد خاموش‌ها
    pub fn show_bar_setup(&self) {
        let list = chosen(&settings().bar);
        let switch = |on: bool| {
            move |kind: &&Kind| BarSwitch {
                icon: kind.icon.into(),
                title: kind.title.into(),
                on,
            }
        };
        let rows = list.iter().map(switch(true));
        let rows: Vec<_> = rows.chain(rest(&list).iter().map(switch(false))).collect();
        let model = self.model();
        let old = model.get_bar_setup();
        if !old.iter().eq(rows.iter().cloned()) {
            model.set_bar_setup(ModelRc::new(VecModel::from(rows)));
        }
        model.set_bar_changed(settings().bar != DEFAULT_BAR);
        self.show_bar();
    }

    pub fn toggle_bar_button(&self, row: i32) {
        let Ok(row) = usize::try_from(row) else {
            return;
        };
        let mut list = chosen(&settings().bar);
        if row < list.len() {
            list.remove(row);
        } else if let Some(kind) = rest(&list).get(row - list.len()) {
            list.push(kind);
        }
        save(&list);
    }

    pub fn move_bar_button(&self, from: i32, to: i32) {
        let mut list = chosen(&settings().bar);
        if let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to))
            && from < list.len()
            && to < list.len()
        {
            let kind = list.remove(from);
            list.insert(to, kind);
            save(&list);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_texts() -> Vec<(&'static str, bool)> {
        let ids: Vec<_> = DEFAULT_BAR.iter().map(|s| (*s).to_owned()).collect();
        let list = chosen(&ids);
        assert_eq!(list.len(), DEFAULT_BAR.len(), "نام ناشناس در نوار اولیه");
        list.iter()
            .map(|k| match k.id {
                "tracks" => ("زیرنویس: انگلیسی", true),
                _ => (k.text, false),
            })
            .collect()
    }

    #[test]
    fn nothing_ever_spills_over() {
        let texts = default_texts();
        for hour in [false, true] {
            for room in (320..2600).step_by(7) {
                let room = room as f32;
                let f = fit(room, hour, &texts);
                let names = f.named.iter().zip(&texts).filter(|(n, _)| **n);
                let clock = if hour { 58.0 } else { 40.0 };
                let used = MARGINS
                    + PLAY
                    + PINNED
                    + clock * if f.duration { 2.0 } else { 1.0 }
                    + f.count as f32 * STEP
                    + names.map(|(_, (t, _))| wide(t)).sum::<f32>()
                    + if f.slider { SLIDER } else { 0.0 }
                    + if f.open_named { wide(OPEN) } else { 0.0 };
                assert!(used <= room || f.count == 0, "{room} {f:?}");
            }
        }
        // پهنای کوچک‌ترین پنجره
        assert!(fit(640.0, true, &texts).count >= 4);
        let wide = fit(1900.0, false, &texts);
        assert!(wide.count == texts.len() && wide.slider && wide.named[0]);
    }

    #[test]
    fn a_hand_edited_list_is_harmless() {
        let saved = ["find", "nonsense", "find", "tracks"].map(str::to_owned);
        let list = chosen(&saved);
        let ids: Vec<_> = list.iter().map(|k| k.id).collect();
        assert_eq!(ids, ["find", "tracks"]);
        assert_eq!(rest(&list).len(), KINDS.len() - 2);
    }
}
