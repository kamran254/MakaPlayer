//! زیرنویسی که کم‌کم کامل می‌شود، و تصمیم این‌که بعد کجای فیلم شنیده شود.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Instant;

use maka_speech::{Lift, Listener, STEP};
use maka_subtitle::Line;
use serde::{Deserialize, Serialize};

use crate::helper::{Helper, SURE};
use crate::tidy::tidy;
use crate::{Model, RATE};

/// پنجرهٔ خود مدل
const WINDOW: f64 = 30.0;
/// تکه از این کوتاه‌تر بریده نمی‌شود؛ هر تکه، کوتاه یا بلند، به یک اندازه زمان می‌برد.
const SHORTEST: f64 = 15.0;
const SPOKEN: f32 = 0.4;
/// کمی پیش از جای بیننده هم نوشته می‌شود تا جملهٔ همان لحظه نصفه نباشد.
const BEHIND: f64 = 3.0;
/// اگر نوشتن یک تکه بیشتر از این طول بکشد، تا آماده شود بیننده از آن گذشته است.
const SLOW: f64 = 18.0;

/// با بهتر شدن روش نوشتن زیاد می‌شود، تا زیرنویس‌های قدیمی دوباره ساختنی باشند.
const EDITION: u32 = 1;

/// کار نیمه‌تمام هم ذخیره می‌شود و بار بعد ادامه پیدا می‌کند.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub model: String,
    /// شمارهٔ صدایی از فیلم که نوشته شده است
    pub voice: i64,
    /// زبانی که بیشتر حرف‌ها به آن است
    pub language: String,
    /// ثانیه‌های گفتار به هر زبان؛ هر تکه به خط زبان خودش نوشته می‌شود.
    languages: BTreeMap<String, f64>,
    edition: u32,
    pub duration: f64,
    /// بازه‌های شنیده‌شده، مرتب و جدا از هم
    covered: Vec<Range<f64>>,
    lines: Vec<(f64, f64, String)>,
}

/// آنچه هنگام نوشتن خبر داده می‌شود.
#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    /// چند جملهٔ تازه، یا فقط پیشرفت
    Wrote {
        fresh: bool,
    },
    Finished,
}

impl Draft {
    pub fn new(model: Model, voice: i64, duration: f64) -> Self {
        Self {
            model: model.key().to_owned(),
            voice,
            duration,
            edition: EDITION,
            ..Self::default()
        }
    }

    pub fn open(file: &Path) -> Option<Self> {
        let draft: Self = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        (draft.duration > 0.0).then_some(draft)
    }

    /// ذخیرهٔ کار و فایل زیرنویس کنار آن.
    pub fn save(&self, file: &Path) -> io::Result<PathBuf> {
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let subtitle = file.with_extension("srt");
        for (to, text) in [
            (file, serde_json::to_string(self)?),
            (&subtitle, self.to_srt()),
        ] {
            let part = to.with_extension("part");
            fs::write(&part, text)?;
            fs::rename(&part, to)?;
        }
        Ok(subtitle)
    }

    /// با روش فعلی نوشته شده است.
    pub fn is_current(&self) -> bool {
        self.edition == EDITION
    }

    fn hear_language(&mut self, language: &str, seconds: f64) {
        *self.languages.entry(language.to_owned()).or_default() += seconds;
        let most = self.languages.iter().max_by(|a, b| a.1.total_cmp(b.1));
        if let Some((language, _)) = most.filter(|(_, seconds)| **seconds >= 5.0) {
            self.language.clone_from(language);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn is_finished(&self) -> bool {
        self.gap(0.0).is_none()
    }

    /// سهم نوشته‌شدهٔ فیلم، ۰ تا ۱
    pub fn progress(&self) -> f64 {
        let covered: f64 = self.covered.iter().map(|r| r.end - r.start).sum();
        (covered / self.duration.max(1.0)).min(1.0)
    }

    fn cover(&mut self, range: Range<f64>) {
        self.covered.push(range);
        self.covered.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut joined: Vec<Range<f64>> = Vec::new();
        for range in self.covered.drain(..) {
            match joined.last_mut() {
                Some(last) if range.start <= last.end + 0.05 => last.end = last.end.max(range.end),
                _ => joined.push(range),
            }
        }
        self.covered = joined;
    }

    /// اولین جای ننوشته از `from` به بعد، تا شروع بخش نوشته‌شدهٔ بعدی.
    fn gap(&self, from: f64) -> Option<Range<f64>> {
        let inside = self.covered.iter().find(|r| r.contains(&from));
        let start = inside.map_or(from, |r| r.end);
        let next = self.covered.iter().find(|r| r.start > start);
        let end = next.map_or(self.duration, |r| r.start);
        // تکهٔ خیلی کوتاه بین دو بخش چیزی برای شنیدن ندارد.
        if end - start > 0.3 {
            Some(start..end)
        } else {
            next.and_then(|r| self.gap(r.end))
        }
    }

    /// جای بعدی: از تماشای بیننده به جلو، بعد هر چه از اول مانده است.
    ///
    /// `cost` ثانیه‌هایی است که تکهٔ قبلی طول کشید. اگر کامپیوتر از پخش کندتر است، جلوتر از
    /// بیننده نوشته می‌شود تا وقتی به آن‌جا رسید آماده باشد.
    fn next(&self, viewer: f64, cost: f64) -> Option<Range<f64>> {
        let lead = if cost > SLOW { cost } else { -BEHIND };
        let near = (viewer + lead).clamp(0.0, self.duration);
        self.gap(near).or_else(|| self.gap(0.0))
    }

    fn add(&mut self, from: f64, lines: Vec<Line>) {
        let lines = lines.into_iter();
        self.lines
            .extend(lines.map(|l| (from + l.start, from + l.end, l.text)));
        self.lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    }

    pub fn to_srt(&self) -> String {
        let lines = self.lines.iter().map(|(start, end, text)| Line {
            start: *start,
            end: *end,
            text: text.clone(),
        });
        maka_subtitle::to_srt(&lines.collect::<Vec<_>>())
    }
}

/// بخشی از یک تکهٔ صدا که به مدل داده می‌شود.
#[derive(Debug, Clone, PartialEq)]
enum Cut {
    /// تا این ثانیه کسی حرف نمی‌زند.
    Quiet(f64),
    /// تا این ثانیه، که وسط یک مکث است
    Until(f64),
}

/// `whole` یعنی بعد از این تکه چیزی نیست و لازم نیست مکثی پیدا شود.
fn cut(chances: &[f32], seconds: f64, whole: bool) -> Cut {
    let spoken = |c: &f32| *c >= SPOKEN;
    let Some(first) = chances.iter().position(spoken) else {
        return Cut::Quiet(seconds);
    };
    let first = first as f64 * STEP;
    if first > 5.0 {
        return Cut::Quiet(first - 0.5);
    }
    if whole {
        return Cut::Until(seconds);
    }
    // بلندترین مکث؛ بین مکث‌های هم‌اندازه، آخری.
    let mut best = (0, seconds);
    let mut pause = 0;
    for (i, chance) in chances.iter().enumerate() {
        if spoken(chance) {
            pause = 0;
            continue;
        }
        pause += 1;
        let middle = (i as f64 - f64::from(pause) / 2.0) * STEP;
        // مکث بلندتر از یک ثانیه با هم فرقی ندارند.
        let worth = pause.min(30);
        if middle >= SHORTEST && worth >= best.0 {
            best = (worth, middle);
        }
    }
    Cut::Until(if best.0 >= 6 { best.1 } else { seconds })
}

fn speech(sound: &[i16]) -> Vec<f32> {
    // مدل گفتار ۸ کیلوهرتز می‌خواهد.
    let half = sound.as_chunks::<2>().0.iter();
    let half: Vec<i16> = half
        .map(|[a, b]| ((i32::from(*a) + i32::from(*b)) / 2) as i16)
        .collect();
    Listener::new().feed(Lift::default().feed(&half))
}

/// نوشتن بقیهٔ `draft` تا آخر فیلم یا لغو.
///
/// `hear` صدای فیلم را از ثانیهٔ داده‌شده می‌دهد، `viewer` جای فعلی تماشاست، و `report` با
/// `false` کار را متوقف می‌کند.
pub fn write(
    draft: &mut Draft,
    helper: &mut Helper,
    hint: Option<&str>,
    hear: impl Fn(f64, f64) -> Result<Vec<i16>, String>,
    viewer: impl Fn() -> f64,
    mut report: impl FnMut(&Draft, Stage) -> bool,
) -> Result<(), String> {
    let mut cost = 0.0;
    while let Some(gap) = draft.next(viewer(), cost) {
        let started = Instant::now();
        let seconds = (gap.end - gap.start).min(WINDOW);
        let sound = hear(gap.start, seconds)?;
        let heard = sound.len() as f64 / RATE as f64;
        let mut fresh = false;
        let done = if heard < 0.2 {
            // صدا زودتر از تصویر تمام شده، یا این‌جا صدایی نیست.
            seconds
        } else {
            let chances = speech(&sound);
            let whole = gap.end - gap.start <= WINDOW;
            match cut(&chances, heard.min(seconds), whole) {
                Cut::Quiet(until) if until >= heard - 0.1 => seconds,
                Cut::Quiet(until) => until,
                Cut::Until(until) => {
                    let sound = &sound[..((until * RATE as f64) as usize).min(sound.len())];
                    let known = Some(draft.language.as_str()).filter(|l| !l.is_empty());
                    let found = helper.hear(sound, known.or(hint));
                    let found = found.map_err(|e| e.to_string())?;
                    let lines = tidy(&found.lines, &chances, STEP);
                    let spoken = chances.iter().filter(|c| **c >= SPOKEN).count() as f64 * STEP;
                    if found.sure >= SURE {
                        draft.hear_language(&found.language, spoken);
                    }
                    fresh = !lines.is_empty();
                    cost = started.elapsed().as_secs_f64();
                    draft.add(gap.start, lines);
                    if whole { seconds } else { until }
                }
            }
        };
        draft.cover(gap.start..gap.start + done);
        if !report(draft, Stage::Wrote { fresh }) {
            return Ok(());
        }
    }
    report(draft, Stage::Finished);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Draft {
        Draft::new(Model::Quick, 1, 600.0)
    }

    #[test]
    fn the_viewer_comes_first_and_nothing_is_left_out() {
        let mut d = draft();
        assert_eq!(d.next(300.0, 5.0), Some(297.0..600.0));
        assert_eq!(d.next(300.0, 40.0), Some(340.0..600.0));
        d.cover(297.0..330.0);
        assert_eq!(d.next(300.0, 0.0), Some(330.0..600.0));
        // بیننده به عقب می‌رود.
        assert_eq!(d.next(100.0, 0.0), Some(97.0..297.0));
        d.cover(97.0..297.0);
        d.cover(330.0..600.0);
        assert_eq!(d.next(300.0, 0.0), Some(0.0..97.0));
        d.cover(0.0..96.9);
        assert!(d.is_finished() && d.next(50.0, 0.0).is_none());
        assert!(d.progress() > 0.99);
        assert_eq!(d.covered.len(), 2);
    }

    #[test]
    fn the_film_is_named_after_its_main_language() {
        let mut d = draft();
        d.hear_language("fa", 3.0);
        assert_eq!(d.language, "");
        d.hear_language("fa", 6.0);
        d.hear_language("en", 8.0);
        assert_eq!(d.language, "fa");
        d.hear_language("en", 20.0);
        assert_eq!(d.language, "en");
        assert!(d.is_current() && !Draft::default().is_current());
    }

    #[test]
    fn sound_is_cut_in_a_pause() {
        let frames = (WINDOW / STEP) as usize;
        let at = |t: f64| (t / STEP) as usize;
        let mut chances = vec![0.9; frames];
        chances[at(8.0)..at(9.5)].fill(0.1);
        chances[at(21.0)..at(21.6)].fill(0.1);
        chances[at(27.0)..at(27.2)].fill(0.1);
        let Cut::Until(until) = cut(&chances, WINDOW, false) else {
            panic!()
        };
        assert!((21.2..21.6).contains(&until), "{until}");
        assert_eq!(cut(&chances, WINDOW, true), Cut::Until(WINDOW));
        assert_eq!(cut(&vec![0.9; frames], WINDOW, false), Cut::Until(WINDOW));
        assert_eq!(cut(&vec![0.1; frames], WINDOW, false), Cut::Quiet(WINDOW));
        chances[..at(12.0)].fill(0.1);
        let Cut::Quiet(until) = cut(&chances, WINDOW, false) else {
            panic!()
        };
        assert!((11.4..11.6).contains(&until), "{until}");
    }

    #[test]
    fn a_draft_is_saved_with_its_subtitle() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a").join("film.json");
        let mut d = draft();
        d.cover(0.0..30.0);
        let line = |start: f64, text: &str| Line {
            start,
            end: start + 1.5,
            text: text.into(),
        };
        d.add(3600.0, vec![line(1.0, "بعد")]);
        d.add(10.0, vec![line(0.25, "سلام")]);
        let subtitle = d.save(&file).unwrap();
        assert_eq!(Draft::open(&file), Some(d));
        let text = fs::read_to_string(subtitle).unwrap();
        assert_eq!(
            text,
            "1\n00:00:10,250 --> 00:00:11,750\nسلام\n\n2\n01:00:01,000 --> 01:00:02,500\nبعد\n\n"
        );
        assert_eq!(Draft::open(&folder.path().join("none.json")), None);
    }
}
