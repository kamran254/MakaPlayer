//! «تا این‌جا چه شد؟»: چند لحظهٔ مهم از آنچه دیده شده، پشت سر هم، و بعد برگشت به همان‌جا.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use slint::{Timer, TimerMode};

use crate::app;
use crate::labels::persian;
use crate::web::is_web;
use crate::window::PlayerWindow;

/// کوتاه‌تر از این چیزی برای یادآوری ندارد.
const WORTH: f64 = 120.0;
/// خلاصه فقط وقتی پیشنهاد می‌شود که بیننده این‌قدر دیده باشد
const FAR: f64 = 300.0;
/// و این‌قدر از آخرین تماشا گذشته باشد.
const FORGOTTEN: u64 = 3 * 3600;
const OFFERED: Duration = Duration::from_secs(20);

const SHORTEST: f64 = 3.0;
const LONGEST: f64 = 8.0;
/// دو طرف جمله کمی باز می‌ماند تا بریده نشود.
const AROUND: f64 = 0.3;
/// آخرین تکه همیشه از همین چند ثانیهٔ آخر است.
const JUST_NOW: f64 = 60.0;
/// تاریک شدن پیش از رفتن به تکهٔ بعد
const FADE: f64 = 0.2;
const TICK: Duration = Duration::from_millis(40);

/// آنچه از فیلم برای انتخاب لازم است.
struct Heard<'a> {
    /// جمله‌ها، به ترتیب زمان
    lines: &'a [Range<f64>],
    /// دسی‌بل، هر `step` ثانیه یک عدد
    loudness: &'a [f32],
    step: f64,
    /// بخش‌هایی مثل تیتراژ که به داستان ربط ندارند
    dull: &'a [Range<f64>],
}

/// جمله‌ها از روی تشخیص گفتار، برای فیلم بی‌زیرنویس.
fn sentences(chances: &[f32], step: f64) -> Vec<Range<f64>> {
    let mut found: Vec<Range<f64>> = Vec::new();
    for (i, _) in chances.iter().enumerate().filter(|(_, c)| **c >= 0.5) {
        let (from, to) = (i as f64 * step, (i + 1) as f64 * step);
        match found.last_mut() {
            Some(last) if from - last.end < 0.45 => last.end = to,
            _ => found.push(from..to),
        }
    }
    found.retain(|s| s.end - s.start > 0.5);
    found
}

impl Heard<'_> {
    fn level(&self, part: &Range<f64>) -> f32 {
        let index = |t: f64| ((t / self.step) as usize).min(self.loudness.len());
        let part = &self.loudness[index(part.start)..index(part.end)];
        if part.is_empty() {
            return -60.0;
        }
        let power: f32 = part.iter().map(|d| 10f32.powf(d / 10.0)).sum();
        10.0 * (power / part.len() as f32).log10()
    }

    /// تکه‌ای که با جملهٔ `first` شروع و با پایان یک جمله تمام می‌شود، با امتیاز آن.
    fn moment(&self, first: usize, usual: f32, until: f64) -> Option<(Range<f64>, f32)> {
        let start = self.lines[first].start;
        let gap_after = |i: usize| {
            let next = self.lines.get(i + 1).map_or(f64::MAX, |l| l.start);
            next - self.lines[i].end
        };
        // پایانی که بعد از آن سکوت است، گفت‌وگو را نیمه‌کاره نمی‌گذارد.
        let last = (first..self.lines.len())
            .take_while(|i| self.lines[*i].end - start <= LONGEST)
            .filter(|i| self.lines[*i].end - start >= SHORTEST && self.lines[*i].end < until)
            .max_by(|a, b| gap_after(*a).min(2.0).total_cmp(&gap_after(*b).min(2.0)))
            // جملهٔ کوتاه و تنها، با مکث بعدش نشان داده می‌شود.
            .or_else(|| (start + SHORTEST < until).then_some(first))?;
        let end = self.lines[last].end;
        if end - start > LONGEST {
            return None;
        }
        let part = start..end.max(start + SHORTEST);
        let dull = |d: &Range<f64>| d.start < part.end && part.start < d.end;
        if self.dull.iter().any(dull) {
            return None;
        }
        let spoken: f64 = self.lines[first..=last]
            .iter()
            .map(|l| (l.end - l.start).max(0.0))
            .sum();
        let before = first
            .checked_sub(1)
            .map_or(2.0, |i| start - self.lines[i].end);
        // حرف بلندتر از معمول، یعنی کشمکش و هیجان.
        let heat = (self.level(&part) - usual).clamp(-6.0, 6.0) / 6.0;
        let score = heat
            + (spoken / (part.end - part.start)).min(1.0) as f32
            + 0.5 * (gap_after(last).clamp(0.0, 2.0) / 2.0) as f32
            + 0.3 * (before.clamp(0.0, 2.0) / 2.0) as f32;
        Some((part, score))
    }

    /// مهم‌ترین لحظهٔ هر بخش از فیلم تا `until`، به ترتیب زمان.
    fn moments(&self, until: f64) -> Vec<Range<f64>> {
        let mut levels: Vec<f32> = self.lines.iter().map(|l| self.level(l)).collect();
        levels.sort_by(f32::total_cmp);
        let Some(usual) = levels.get(levels.len() / 2).copied() else {
            return Vec::new();
        };
        let count = ((until / 420.0) as usize + 3).clamp(3, 8);
        let recent = (until - JUST_NOW).max(until * 0.7);
        // بخش‌های نزدیک‌تر کوتاه‌ترند، پس از آن‌ها بیشتر یادآوری می‌شود.
        let edge = |i: usize| {
            let left = 1.0 - i as f64 / count as f64;
            recent * (1.0 - left.powf(1.4))
        };
        let mut parts: Vec<_> = (0..count).map(|i| edge(i)..edge(i + 1)).collect();
        parts.push(recent..until);
        let mut chosen: Vec<Range<f64>> = Vec::new();
        for part in parts {
            let from = chosen.last().map_or(0.0, |c| c.end + 10.0).max(part.start);
            let best = (0..self.lines.len())
                .filter(|i| self.lines[*i].start >= from && self.lines[*i].start < part.end)
                .filter_map(|i| self.moment(i, usual, until))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            chosen.extend(best.map(|(part, _)| part));
        }
        chosen
            .into_iter()
            .map(|c| (c.start - AROUND).max(0.0)..c.end + AROUND)
            .collect()
    }
}

#[derive(Default)]
pub struct Recap {
    running: RefCell<Option<Running>>,
    offered: Cell<Option<Instant>>,
    timer: Timer,
}

struct Running {
    moments: Vec<Range<f64>>,
    now: usize,
    /// جایی که تماشا نیمه‌کاره مانده بود
    back: f64,
    /// از وقتی به تکهٔ تازه پریده‌ایم
    since: Instant,
    /// پرش هنوز به مقصد نرسیده است.
    going: bool,
}

impl Recap {
    /// جای واقعی بیننده، وقتی خلاصه در حال پخش است.
    pub fn home(&self) -> Option<f64> {
        self.running.borrow().as_ref().map(|r| r.back)
    }

    pub fn is_running(&self) -> bool {
        self.running.borrow().is_some()
    }

    pub fn describe(&self) -> String {
        let running = self.running.borrow();
        let Some(running) = running.as_ref() else {
            return String::new();
        };
        let moments = running.moments.iter();
        let moments: String = moments
            .map(|m| format!("{:.1}-{:.1},", m.start, m.end))
            .collect();
        format!("{}/{moments}back={:.1}", running.now, running.back)
    }
}

/// اکنون، به ثانیه؛ برای دانستن فاصله از آخرین تماشا.
pub fn today() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl PlayerWindow {
    /// ادامهٔ فیلمی که آخرین بار در `seen` دیده شده است.
    pub fn offer_recap(&self, start: f64, seen: u64, address: &str) {
        let forgotten = today().saturating_sub(seen) > FORGOTTEN;
        let offer = start >= FAR && forgotten && !is_web(address);
        self.recap.offered.set(offer.then(Instant::now));
    }

    /// نوشتهٔ دکمه‌ای که روی فیلم دیده می‌شود
    pub fn recap_label(&self) -> &'static str {
        if self.recap.is_running() {
            return "برگشت به ادامهٔ فیلم";
        }
        let fresh = |t: Instant| t.elapsed() < OFFERED;
        if self.recap.offered.get().is_some_and(fresh) && self.knows_until(self.position()) {
            "تا این‌جا چه شد؟"
        } else {
            ""
        }
    }

    /// صدای فیلم تا لحظهٔ `at` شنیده شده است.
    fn knows_until(&self, at: f64) -> bool {
        let film = self.film.borrow();
        let (loudness, step) = film.loudness();
        loudness.len() as f64 * step >= at
    }

    pub fn toggle_recap(self: &Rc<Self>) {
        if self.recap.is_running() {
            self.finish_recap();
            return;
        }
        self.recap.offered.set(None);
        let back = self.position();
        let excuse = if is_web(&self.address.borrow()) {
            Some("خلاصه برای فیلم وب کار نمی‌کند")
        } else if back < WORTH {
            Some("هنوز چیزی از فیلم نگذشته است")
        } else if !self.knows_until(back) {
            Some("فیلم هنوز شنیده می‌شود، کمی بعد")
        } else {
            None
        };
        if let Some(excuse) = excuse {
            self.osd("resume", excuse, None);
            return;
        }
        let moments = self.pick_moments(back);
        if moments.len() < 2 {
            self.osd("resume", "گفت‌وگویی برای خلاصه پیدا نشد", None);
            return;
        }
        self.end_replay();
        self.recap.running.replace(Some(Running {
            moments,
            now: 0,
            back,
            since: Instant::now(),
            going: true,
        }));
        self.show_moment();
        self.run(|p| p.play());
        let id = self.id;
        self.recap.timer.start(TimerMode::Repeated, TICK, move || {
            if let Some(this) = app::window(id) {
                this.watch_recap();
            }
        });
    }

    fn pick_moments(&self, until: f64) -> Vec<Range<f64>> {
        let delay = self.subtitle_delay();
        let film = self.film.borrow();
        let (loudness, step) = film.loudness();
        let written = film.dialogue.lines().iter();
        let mut lines: Vec<_> = written
            .map(|l| l.start + delay..l.end + delay)
            .filter(|l| l.start < until)
            .collect();
        if lines.len() < 8 {
            lines = self.with_speech(sentences);
        }
        let dull = self.title_ranges();
        let heard = Heard {
            lines: &lines,
            loudness,
            step,
            dull: &dull,
        };
        heard.moments(until)
    }

    /// پرش به تکهٔ فعلی
    fn show_moment(&self) {
        let (start, text) = {
            let mut running = self.recap.running.borrow_mut();
            let Some(running) = running.as_mut() else {
                return;
            };
            running.since = Instant::now();
            running.going = true;
            let text = format!("{} از {}", running.now + 1, running.moments.len());
            (running.moments[running.now].start, text)
        };
        self.model().set_curtain(true);
        self.run(|p| p.seek_exactly(start));
        self.osd(
            "resume",
            &format!("تا این‌جا چه شد: {}", persian(&text)),
            None,
        );
    }

    fn watch_recap(self: &Rc<Self>) {
        let now = self.position();
        let mut leave = false;
        {
            let mut running = self.recap.running.borrow_mut();
            let Some(running) = running.as_mut() else {
                self.recap.timer.stop();
                return;
            };
            let moment = &running.moments[running.now];
            let inside = moment.start - 1.0 <= now && now < moment.end;
            let waited = running.since.elapsed();
            if running.going {
                // پرده تا رسیدن تصویر تازه بسته می‌ماند.
                let arrived = inside && waited > Duration::from_millis(250);
                if arrived || waited > Duration::from_secs(4) {
                    running.going = false;
                    self.model().set_curtain(false);
                }
            } else if now >= moment.end {
                leave = true;
            } else if now >= moment.end - FADE * self.speed() {
                self.model().set_curtain(true);
            }
        }
        if leave {
            self.next_moment();
        }
    }

    fn next_moment(self: &Rc<Self>) {
        let more = {
            let mut running = self.recap.running.borrow_mut();
            running.as_mut().is_some_and(|r| {
                r.now += 1;
                r.now < r.moments.len()
            })
        };
        if more {
            self.show_moment();
        } else {
            self.finish_recap();
        }
    }

    /// جلو و عقب رفتن وسط خلاصه یعنی تکهٔ بعد یا همین تکه از اول.
    pub fn step_recap(self: &Rc<Self>, forward: bool) -> bool {
        if !self.recap.is_running() {
            return false;
        }
        if forward {
            self.next_moment();
        } else {
            self.show_moment();
        }
        true
    }

    /// برگشت به جایی که تماشا مانده بود
    pub fn finish_recap(&self) {
        let Some(back) = self.recap.home() else {
            return;
        };
        self.drop_recap();
        self.run(|p| p.seek_exactly(back));
        self.osd("play", "ادامهٔ فیلم", None);
    }

    /// بیننده خودش جای دیگری رفته است.
    pub fn drop_recap(&self) {
        self.recap.timer.stop();
        if self.recap.running.take().is_some() {
            self.model().set_curtain(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f64 = 0.5;

    /// هر ۵ ثانیه یک جملهٔ دو ثانیه‌ای؛ `loud` جاهایی که فریاد است.
    fn film(seconds: usize, loud: &[usize]) -> (Vec<Range<f64>>, Vec<f32>) {
        let lines = (0..seconds / 5).map(|i| (i * 5) as f64..(i * 5 + 2) as f64);
        let mut loudness = vec![-30.0; seconds * 2];
        for at in loud {
            loudness[at * 2..at * 2 + 20].fill(-18.0);
        }
        (lines.collect(), loudness)
    }

    fn pick(seconds: usize, loud: &[usize], dull: &[Range<f64>], until: f64) -> Vec<Range<f64>> {
        let (lines, loudness) = film(seconds, loud);
        let heard = Heard {
            lines: &lines,
            loudness: &loudness,
            step: STEP,
            dull,
        };
        heard.moments(until)
    }

    #[test]
    fn heated_moments_are_chosen_in_order_and_never_from_the_future() {
        let found = pick(3600, &[200, 900, 1500, 2900], &[], 1800.0);
        assert!((5..=8).contains(&found.len()), "{found:?}");
        for at in [200.0, 900.0, 1500.0] {
            let near = |m: &&Range<f64>| m.start < at + 10.0 && at < m.end;
            assert!(found.iter().any(|m| near(&m)), "{at}: {found:?}");
        }
        assert!(found.windows(2).all(|m| m[0].end < m[1].start));
        let last = found.last().unwrap();
        assert!(last.start > 1735.0 && last.end < 1800.5, "{last:?}");
        for m in &found {
            assert!((3.0..9.0).contains(&(m.end - m.start)), "{m:?}");
        }
    }

    #[test]
    fn short_lonely_lines_are_enough() {
        let lines = (0..60).map(|i| f64::from(i * 9)..f64::from(i * 9) + 1.5);
        let lines = lines.collect::<Vec<_>>();
        let heard = Heard {
            lines: &lines,
            loudness: &[-30.0; 1200],
            step: STEP,
            dull: &[],
        };
        let found = heard.moments(500.0);
        assert!(found.len() >= 4, "{found:?}");
        assert!(found.iter().all(|m| m.end - m.start >= SHORTEST));
    }

    #[test]
    fn titles_are_left_out() {
        let title = 190.0..230.0;
        let found = pick(3600, &[200], std::slice::from_ref(&title), 1200.0);
        assert!(!found.is_empty());
        assert!(
            found
                .iter()
                .all(|m| m.end - AROUND <= title.start || m.start + AROUND >= title.end)
        );
    }

    #[test]
    fn a_silent_film_has_no_recap() {
        let heard = Heard {
            lines: &[],
            loudness: &[-40.0; 1000],
            step: STEP,
            dull: &[],
        };
        assert!(heard.moments(400.0).is_empty());
    }

    #[test]
    fn speech_becomes_sentences() {
        let mut chances = vec![0.1; 10];
        chances.extend([0.9; 40]);
        chances.extend([0.2; 5]);
        chances.extend([0.9; 20]);
        chances.extend([0.1; 40]);
        chances.extend([0.9; 5]);
        let found = sentences(&chances, 0.032);
        assert_eq!(found.len(), 1);
        assert!((found[0].start - 0.32).abs() < 0.01 && (found[0].end - 2.4).abs() < 0.01);
    }
}
