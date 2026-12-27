//! تنظیم صدا و تصویر یک پنجره.

use std::collections::BTreeMap;

use maka_audio::{BAND_LIMIT, Mood, Sound};
use maka_video::Look;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Tuning {
    pub sound: Sound,
    pub look: Look,
}

impl Tuning {
    fn slot(&mut self, name: &str) -> Option<(&mut f32, f32)> {
        let (sound, look) = (&mut self.sound, &mut self.look);
        Some(match name {
            "voice" => (&mut sound.voice, 0.0),
            "level" => (&mut sound.level, 0.0),
            "bass" => (&mut sound.bass, 0.0),
            "dark" => (&mut look.dark, 0.0),
            "vivid" => (&mut look.vivid, 0.0),
            "noise" => (&mut look.noise, 0.0),
            "sharp" => (&mut look.sharp, 0.0),
            "bright" => (&mut look.bright, -1.0),
            "contrast" => (&mut look.contrast, -1.0),
            "warm" => (&mut look.warm, -1.0),
            "saturation" => (&mut look.saturation, -1.0),
            _ => return None,
        })
    }

    /// تغییر یک دستگیره؛ عدد بیرون از بازه به نزدیک‌ترین مقدار مجاز می‌رسد.
    pub fn set(&mut self, name: &str, value: f32) {
        if let Some((slot, lowest)) = self.slot(name)
            && value.is_finite()
        {
            *slot = value.clamp(lowest, 1.0);
        }
    }

    pub fn set_band(&mut self, band: usize, gain: f32) {
        if let Some(slot) = self.sound.bands.get_mut(band)
            && gain.is_finite()
        {
            let gain = (gain.clamp(-BAND_LIMIT, BAND_LIMIT) * 2.0).round() / 2.0;
            *slot = if gain.abs() < 0.8 { 0.0 } else { gain };
        }
    }

    /// فقط آنچه از حالت عادی خارج شده است، برای یادِ فیلم.
    pub fn changes(&self) -> BTreeMap<String, f32> {
        const NAMES: [&str; 11] = [
            "voice",
            "level",
            "bass",
            "dark",
            "vivid",
            "noise",
            "sharp",
            "bright",
            "contrast",
            "warm",
            "saturation",
        ];
        let mut copy = *self;
        let mut changes: BTreeMap<_, _> = NAMES
            .iter()
            .filter_map(|n| Some(((*n).to_owned(), *copy.slot(n)?.0)))
            .collect();
        for (i, gain) in self.sound.bands.iter().enumerate() {
            changes.insert(format!("band-{i}"), *gain);
        }
        changes.retain(|_, value| *value != 0.0);
        changes
    }

    pub fn from_changes(changes: &BTreeMap<String, f32>) -> Self {
        let mut tuning = Self::default();
        for (name, value) in changes {
            match name.strip_prefix("band-").and_then(|b| b.parse().ok()) {
                Some(band) => tuning.set_band(band, *value),
                None => tuning.set(name, *value),
            }
        }
        tuning
    }
}

pub fn mood_name(mood: Mood) -> &'static str {
    match mood {
        Mood::Plain => "ساده",
        Mood::Dialogue => "گفت‌وگو",
        Mood::Night => "شب",
        Mood::Cinema => "سینما",
    }
}

/// منحنی اکولایزر در کادر ۳۶۰ در ۱۷۲؛ وسط کادر یعنی بدون تغییر.
pub fn curve(bands: &[f32; 10]) -> String {
    let y = |gain: f32| 172.0 * (0.5 - gain / 26.0);
    let mut path = format!("M 0 {}", y(bands[0]));
    let mut from = (0.0, y(bands[0]));
    for (i, gain) in bands.iter().enumerate() {
        let to = ((i as f32 + 0.5) * 36.0, y(*gain));
        let middle = (from.0 + to.0) / 2.0;
        path += &format!(" C {middle} {} {middle} {} {} {}", from.1, to.1, to.0, to.1);
        from = to;
    }
    path + &format!(" L 360 {}", from.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changes_are_remembered_and_they_come_back() {
        let mut t = Tuning::default();
        assert!(t.changes().is_empty());
        t.set("voice", 0.5);
        t.set("warm", -0.25);
        t.set("dark", 7.0);
        t.set("no-such-thing", 1.0);
        t.set_band(2, -3.3);
        t.set_band(3, 0.5);
        t.set_band(99, 3.0);
        assert_eq!(t.look.dark, 1.0);
        assert_eq!((t.sound.bands[2], t.sound.bands[3]), (-3.5, 0.0));
        assert_eq!(t.changes().len(), 4);
        assert_eq!(Tuning::from_changes(&t.changes()), t);
    }

    #[test]
    fn the_curve_passes_through_every_band() {
        let mut bands = [0.0; 10];
        bands[9] = 12.0;
        let path = curve(&bands);
        assert!(path.starts_with("M 0 86 C") && path.contains(" 342 6.6"));
    }
}
