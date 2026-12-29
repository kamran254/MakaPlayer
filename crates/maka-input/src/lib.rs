//! میان‌برها: هر ورودی موس و صفحه‌کلید از یک جدول به یک کار می‌رسد.
//!
//! ورودی با یک نام نوشته می‌شود: نام فیزیکی کلید (`KeyM`، `ArrowLeft`)، پس با
//! صفحه‌کلید فارسی هم کار می‌کند، یا نام حرکت موس (`WheelUp`، `Click`). پیشوندها
//! `Ctrl+`، `Alt+`، `Shift+` و `Right+` (راست‌کلیک نگه‌داشته‌شده) هستند.

use std::collections::BTreeMap;

/// بیشترین تعداد ورودی برای یک کار؛ در صفحهٔ میان‌برها همین تعداد جا دارد.
pub const SLOTS: usize = 2;

macro_rules! actions {
    ($($name:ident, $key:literal, $title:literal, [$($input:literal),*];)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Action { $($name),* }

        impl Action {
            pub const ALL: &'static [Self] = &[$(Self::$name),*];

            /// نام پایدار در فایل تنظیمات.
            pub fn key(self) -> &'static str {
                match self { $(Self::$name => $key),* }
            }

            pub fn title(self) -> &'static str {
                match self { $(Self::$name => $title),* }
            }

            fn default_inputs(self) -> &'static [&'static str] {
                match self { $(Self::$name => &[$($input),*]),* }
            }
        }
    };
}

actions! {
    PlayPause, "play-pause", "پخش و توقف", ["Click", "Space"];
    Ring, "ring", "حلقهٔ فرمان، دور موس", ["RightClick"];
    Back, "back", "پنج ثانیه عقب", ["ArrowLeft", "Right+WheelDown"];
    Forward, "forward", "پنج ثانیه جلو", ["ArrowRight", "Right+WheelUp"];
    FarBack, "far-back", "یک دقیقه عقب", ["Ctrl+ArrowLeft"];
    FarForward, "far-forward", "یک دقیقه جلو", ["Ctrl+ArrowRight"];
    FromStart, "from-start", "از اول فیلم", ["Home"];
    Louder, "louder", "صدا بلندتر", ["WheelUp", "ArrowUp"];
    Quieter, "quieter", "صدا آرام‌تر", ["WheelDown", "ArrowDown"];
    Mute, "mute", "قطع و وصل صدا", ["KeyM"];
    WhatWasSaid, "what-was-said", "چی گفت؟", ["MouseMiddle", "KeyR"];
    OtherLanguage, "other-language", "همین جمله به زبان دیگر", ["KeyE"];
    PreviousLine, "previous-line", "جملهٔ قبل", ["MouseBack", "Comma"];
    NextLine, "next-line", "جملهٔ بعد", ["MouseForward", "Period"];
    Fullscreen, "fullscreen", "تمام‌صفحه", ["DoubleClick", "Enter"];
    FarView, "far-view", "نمای راه دور", ["KeyD"];
    Slower, "slower", "کندتر", ["BracketLeft"];
    Faster, "faster", "تندتر", ["BracketRight"];
    NextMood, "next-mood", "حالت بعدی صدا", ["KeyN"];
    ClearSpeech, "clear-speech", "گفت‌وگوی همیشه واضح", ["KeyC"];
    NextSubtitle, "next-subtitle", "زیرنویس بعدی", ["KeyV"];
    SyncSubtitle, "sync-subtitle", "هماهنگ کردن زیرنویس با صدا", ["KeyY"];
    WriteSubtitle, "write-subtitle", "ساختن زیرنویس از صدای فیلم", ["KeyW"];
    NextAudio, "next-audio", "زبان بعدی صدا", ["KeyB"];
    SkipTitles, "skip-titles", "رد کردن تیتراژ", ["KeyJ"];
    PreviousChapter, "previous-chapter", "فصل قبلی", ["Ctrl+PageUp"];
    NextChapter, "next-chapter", "فصل بعدی", ["Ctrl+PageDown"];
    Recap, "recap", "تا این‌جا چه شد؟", ["KeyX"];
    PreviousVideo, "previous-video", "ویدئوی قبلی", ["PageUp"];
    NextVideo, "next-video", "ویدئوی بعدی", ["PageDown"];
    Sound, "sound", "منوی صدا", ["KeyS"];
    Picture, "picture", "منوی نور و رنگ", ["KeyP"];
    Enhance, "enhance", "بهبود تصویر", ["KeyI"];
    NextAi, "next-ai", "سطح بازسازی با هوش مصنوعی", ["KeyA"];
    Smooth, "smooth", "حرکت روان‌تر", ["KeyZ"];
    SceneLight, "scene-light", "نور و رنگ خودکار هر صحنه", ["Shift+KeyP"];
    Tracks, "tracks", "منوی زیرنویس و زبان", ["KeyT"];
    Find, "find", "پیدا کردن با جمله", ["KeyF", "Slash"];
    FindScene, "find-scene", "پیدا کردن صحنه با توصیف", ["Shift+KeyF"];
    Dub, "dub", "دوبلهٔ فارسی", ["Shift+KeyD"];
    WhoIsThis, "who-is-this", "این کی بود؟", ["Ctrl+Click", "Shift+KeyW"];
    Playlist, "playlist", "فهرست پخش", ["KeyL"];
    OpenFile, "open-file", "باز کردن فایل", ["Ctrl+KeyO"];
    Web, "web", "باز کردن از وب", ["KeyO"];
    Settings, "settings", "تنظیمات", ["KeyG"];
    Phone, "phone", "کنترل با گوشی", ["KeyH"];
    Tv, "tv", "پخش روی تلویزیون", ["KeyU"];
    Suggest, "suggest", "پیشنهاد فیلم", ["KeyQ"];
    Status, "status", "وضعیت پخش", ["Shift+KeyI"];
    Keys, "keys", "میان‌برها", ["KeyK", "F1"];
}

impl Action {
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|a| a.key() == key)
    }

    /// نگه داشتن کلید این کار را تکرار می‌کند.
    pub fn repeats(self) -> bool {
        matches!(
            self,
            Self::Back
                | Self::Forward
                | Self::FarBack
                | Self::FarForward
                | Self::Louder
                | Self::Quieter
                | Self::PreviousLine
                | Self::NextLine
        )
    }
}

/// ورودی‌های هر کار؛ هر ورودی حداکثر به یک کار وصل است.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bindings(BTreeMap<Action, Vec<String>>);

impl Default for Bindings {
    fn default() -> Self {
        Self(
            Action::ALL
                .iter()
                .map(|a| {
                    let inputs = a.default_inputs().iter().map(|i| (*i).to_owned());
                    (*a, inputs.collect())
                })
                .collect(),
        )
    }
}

impl Bindings {
    pub fn inputs(&self, action: Action) -> &[String] {
        self.0.get(&action).map_or(&[], Vec::as_slice)
    }

    pub fn action(&self, input: &str) -> Option<Action> {
        self.0
            .iter()
            .find(|(_, inputs)| inputs.iter().any(|i| i == input))
            .map(|(action, _)| *action)
    }

    /// وصل کردن ورودی به جای شمارهٔ `slot` یک کار.
    ///
    /// اگر ورودی مال کار دیگری بود، از آن برداشته و همان کار برگردانده می‌شود.
    pub fn assign(&mut self, action: Action, slot: usize, input: &str) -> Option<Action> {
        let previous = self.action(input).filter(|a| *a != action);
        for inputs in self.0.values_mut() {
            // جای همین ورودی در کار خودش حفظ شود تا شمارهٔ `slot` جابه‌جا نشود.
            inputs
                .iter_mut()
                .filter(|i| *i == input)
                .for_each(String::clear);
        }
        let inputs = self.0.entry(action).or_default();
        if slot < inputs.len() {
            inputs[slot] = input.to_owned();
        } else {
            inputs.push(input.to_owned());
        }
        for inputs in self.0.values_mut() {
            inputs.retain(|i| !i.is_empty());
            inputs.truncate(SLOTS);
        }
        previous
    }

    /// آنچه با حالت اولیه فرق دارد، برای ذخیره.
    pub fn changes(&self) -> BTreeMap<String, Vec<String>> {
        let default = Self::default();
        self.0
            .iter()
            .filter(|(action, inputs)| default.inputs(**action) != inputs.as_slice())
            .map(|(action, inputs)| (action.key().to_owned(), inputs.clone()))
            .collect()
    }

    /// نام‌های ناشناخته نادیده گرفته می‌شوند؛ شاید از نسخهٔ دیگری مانده باشند.
    pub fn with_changes(changes: &BTreeMap<String, Vec<String>>) -> Self {
        let mut bindings = Self::default();
        let changed: Vec<_> = changes
            .iter()
            .filter_map(|(key, inputs)| Some((Action::from_key(key)?, inputs)))
            .collect();
        for (action, _) in &changed {
            bindings.0.insert(*action, Vec::new());
        }
        for (action, inputs) in changed {
            for input in inputs.iter().filter(|i| !i.is_empty()).take(SLOTS) {
                bindings.assign(action, SLOTS, input);
            }
        }
        bindings
    }
}

/// نام خوانای ورودی برای نمایش.
pub fn input_label(input: &str) -> String {
    let part = |part: &str| -> String {
        let name = match part {
            "Right" => "راست‌کلیک نگه‌دار",
            "Click" => "کلیک",
            "RightClick" => "راست‌کلیک",
            "DoubleClick" => "دوبار کلیک",
            "WheelUp" => "چرخ بالا",
            "WheelDown" => "چرخ پایین",
            "MouseMiddle" => "فشار چرخ",
            "MouseBack" => "دکمهٔ کناری عقب",
            "MouseForward" => "دکمهٔ کناری جلو",
            "Space" => "فاصله",
            "ArrowLeft" => "\u{2190}",
            "ArrowRight" => "\u{2192}",
            "ArrowUp" => "\u{2191}",
            "ArrowDown" => "\u{2193}",
            "Comma" => "ویرگول",
            "Period" => "نقطه",
            "Slash" => "/",
            "Backslash" => "\\",
            "BracketLeft" => "\u{2066}[\u{2069}",
            "BracketRight" => "\u{2066}]\u{2069}",
            "Semicolon" => ";",
            "Quote" => "'",
            "Backquote" => "`",
            "Minus" => "-",
            "Equal" => "=",
            other => other
                .strip_prefix("Key")
                .or_else(|| other.strip_prefix("Digit"))
                .unwrap_or(other),
        };
        name.to_owned()
    };
    let parts: Vec<_> = input.split('+').map(part).collect();
    // کلیدها در متن راست‌به‌چپ هم مثل روی صفحه‌کلید از چپ خوانده شوند.
    let persian = |text: &String| text.chars().any(|c| ('\u{600}'..='\u{6ff}').contains(&c));
    if parts.len() > 1 && !parts.iter().any(persian) {
        format!("\u{2066}{}\u{2069}", parts.join(" + "))
    } else {
        parts.join(" و ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_click_can_play_and_pause() {
        let mut b = Bindings::default();
        assert_eq!(b.action("RightClick"), Some(Action::Ring));
        assert_eq!(
            b.assign(Action::PlayPause, 1, "RightClick"),
            Some(Action::Ring)
        );
        assert_eq!(b.action("RightClick"), Some(Action::PlayPause));
        assert!(b.inputs(Action::Ring).is_empty());
        assert_eq!(Bindings::with_changes(&b.changes()), b);
    }

    #[test]
    fn default_inputs_are_unique_and_fit() {
        let bindings = Bindings::default();
        for action in Action::ALL {
            assert_eq!(Action::from_key(action.key()), Some(*action));
            assert!((1..=SLOTS).contains(&bindings.inputs(*action).len()));
            for input in bindings.inputs(*action) {
                assert_eq!(bindings.action(input), Some(*action), "{input}");
            }
        }
        assert!(bindings.changes().is_empty());
    }

    #[test]
    fn a_taken_input_moves_and_its_old_action_is_reported() {
        let mut b = Bindings::default();
        assert_eq!(b.assign(Action::Mute, 1, "Space"), Some(Action::PlayPause));
        assert_eq!(b.inputs(Action::Mute), ["KeyM", "Space"]);
        assert_eq!(b.inputs(Action::PlayPause), ["Click"]);
        assert_eq!(b.assign(Action::Mute, 0, "Space"), None);
        assert_eq!(b.inputs(Action::Mute), ["Space"]);
        assert_eq!(b.assign(Action::Louder, 0, "Ctrl+KeyZ"), None);
        assert_eq!(b.inputs(Action::Louder), ["Ctrl+KeyZ", "ArrowUp"]);
        assert_eq!(b.action("WheelUp"), None);
    }

    #[test]
    fn changes_survive_saving_and_bad_entries_are_ignored() {
        let mut b = Bindings::default();
        b.assign(Action::Mute, 1, "Space");
        b.assign(Action::Find, 0, "Ctrl+KeyF");
        assert_eq!(Bindings::with_changes(&b.changes()), b);
        let odd = BTreeMap::from([
            ("no-such-action".to_owned(), vec!["Ctrl+KeyZ".to_owned()]),
            ("mute".to_owned(), vec![String::new(), "KeyB".to_owned()]),
        ]);
        let b = Bindings::with_changes(&odd);
        assert_eq!(b.action("Ctrl+KeyZ"), None);
        assert_eq!(b.inputs(Action::Mute), ["KeyB"]);
    }

    #[test]
    fn labels_are_readable() {
        assert_eq!(input_label("Right+WheelUp"), "راست‌کلیک نگه‌دار و چرخ بالا");
        assert_eq!(input_label("Ctrl+KeyO"), "\u{2066}Ctrl + O\u{2069}");
    }
}
