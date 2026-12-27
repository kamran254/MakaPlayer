//! نگه داشتن کار کارت گرافیک زیر زمان هر فریم.
//!
//! زمان واقعی کشیدن هر فریم سنجیده می‌شود. سنجش از سطح سبک شروع می‌شود و تا
//! جایی که کاربر خواسته و جا هست بالا می‌رود؛ آماده شدن سطح سنگین چند ثانیه طول می‌کشد
//! و سطحی که معلوم است کارت از پسش برنمی‌آید امتحان نمی‌شود. هر سطحی که فیلم را کند کند، موقتاً با سطح سبک‌تر عوض می‌شود.

use crate::Level;

/// فریم‌های اول هر سطح شامل آماده شدن سایه‌زن است و سنجیده نمی‌شود.
const WARM_UP: usize = 4;
/// پس از بالا رفتن، کارت باید از حالت کم‌مصرف بیرون بیاید و فریم‌های عقب‌مانده را برساند؛
/// حدود یک ثانیهٔ اول کندتر از توان واقعی آن است.
const SETTLE: usize = 24;
const WINDOW: usize = 12;
const URGENT: usize = 4;
const HOPELESS: f64 = 4.0;
/// بالاتر از این سهم از زمان هر فریم، پخش در خطر پرش است.
const HIGH: f64 = 0.8;

/// خواست کاربر
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Auto,
    Fixed(Level),
}

/// آنچه کارت گرافیک نشان داده است.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Load {
    /// سهم کار از زمان هر فریم؛ ۱ یعنی همهٔ وقت
    pub part: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Governor {
    wish: Wish,
    /// `None` یعنی حتی سطح سبک هم برای این فیلم سنگین بوده است.
    level: Option<Level>,
    ceiling: Level,
    times: Vec<f64>,
    skip: usize,
    last: f64,
    load: Option<Load>,
}

impl Governor {
    pub fn new(wish: Wish) -> Self {
        let mut this = Self {
            wish,
            level: None,
            ceiling: Level::Most,
            times: Vec::new(),
            skip: WARM_UP,
            last: 0.0,
            load: None,
        };
        this.restart(None);
        this
    }

    pub fn wish(&self) -> Wish {
        self.wish
    }

    pub fn level(&self) -> Option<Level> {
        self.level
    }

    pub fn load(&self) -> Option<Load> {
        self.load
    }

    /// سطح خواسته‌شده برای این فیلم سنگین بوده و سبک‌تر اجرا می‌شود.
    pub fn is_lowered(&self) -> bool {
        match self.wish {
            Wish::Auto => self.level.is_none(),
            Wish::Fixed(level) => self.level.is_none() || self.ceiling < level,
        }
    }

    pub fn set_wish(&mut self, wish: Wish) {
        if self.wish != wish {
            let before = self.level;
            self.wish = wish;
            self.restart(before);
        }
    }

    /// فیلم، سرعت یا اندازهٔ پنجره عوض شده و سنجش‌های قبلی دیگر درست نیست.
    pub fn conditions_changed(&mut self) {
        self.restart(self.level);
    }

    fn restart(&mut self, from: Option<Level>) {
        self.ceiling = Level::Most;
        self.go(Some(match self.wish {
            Wish::Fixed(level) => from.unwrap_or(Level::Light).min(level),
            Wish::Auto => from.unwrap_or(Level::Light),
        }));
    }

    fn go(&mut self, level: Option<Level>) {
        self.skip = if level > self.level { SETTLE } else { WARM_UP };
        self.level = level;
        self.times.clear();
        self.last = 0.0;
        self.load = None;
    }

    /// زمان کشیدن یک فریم و زمانی که برای آن هست، بر حسب ثانیه.
    ///
    /// اگر سطح عوض شود `true` برمی‌گرداند.
    pub fn measure(&mut self, time: f64, budget: f64) -> bool {
        let Some(level) = self.level else {
            return false;
        };
        // چند برابر وقت، حتی در فریم‌های اول هم اتفاقی نیست و پنجره را کند می‌کند.
        let hopeless = time > HOPELESS * budget && self.last > HOPELESS * budget;
        self.last = time;
        if self.skip > 0 && !hopeless {
            self.skip -= 1;
            return false;
        }
        if hopeless {
            // فریم‌های روان پیش از گیر کردن، میانه را پایین نگه ندارند.
            self.times.clear();
        }
        self.times.push(time);
        // وقتی فیلم همین حالا کند است، زودتر تصمیم گرفته شود.
        let struggling =
            hopeless || self.times.len() >= URGENT && self.times.iter().all(|t| *t > budget);
        if self.times.len() < WINDOW && !struggling {
            return false;
        }
        self.times.sort_by(f64::total_cmp);
        let part = self.times[self.times.len() / 2] / budget;
        self.times.clear();
        self.load = Some(Load { part });
        if part > HIGH {
            let fits = |l: &&Level| part * l.cost() / level.cost() < HIGH;
            let lighter = Level::ALL.iter().filter(|l| **l < level);
            let lower = lighter.clone().rev().find(fits).or(lighter.min()).copied();
            self.ceiling = lower.unwrap_or(level);
            self.go(lower);
            return true;
        }
        if let Wish::Fixed(wish) = self.wish {
            // کارت کم‌کار کند می‌چرخد؛ پس پیش‌بینی کمی سخت‌گیرانه‌تر از واقعیت است.
            let fits = |l: &&Level| part * l.cost() / level.cost() < 1.5;
            let best = Level::ALL.iter().rev();
            let best = best
                .filter(|l| **l <= wish && **l <= self.ceiling)
                .find(fits);
            let best = best.copied().unwrap_or(level).max(level);
            if best < wish {
                self.ceiling = best;
            }
            if best > level {
                self.go(Some(best));
                return true;
            }
            return false;
        }
        if self.wish == Wish::Auto
            && let Some(next) = level.step(1)
            && next <= self.ceiling
        {
            // کارت کم‌کار با سرعت پایین می‌چرخد و زمان را بیشتر نشان می‌دهد؛ پس گام‌های
            // ارزان آزمایش می‌شوند و فقط گام آخر که گران است محتاط‌تر برداشته می‌شود.
            let room = if next == Level::Most { 0.6 } else { 1.2 };
            if part * next.cost() / level.cost() < room {
                self.go(Some(next));
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// کارتی که سطح سبک را در این سهم از زمان فریم می‌کشد.
    fn play(governor: &mut Governor, light: f64) -> usize {
        let mut changes = 0;
        for _ in 0..500 {
            let part = governor.level().map_or(0.0, |l| light * l.cost());
            changes += usize::from(governor.measure(part * 0.04, 0.04));
        }
        changes
    }

    #[test]
    fn auto_climbs_as_far_as_the_card_allows() {
        for (light, level) in [
            (0.01, Some(Level::Most)),
            (0.05, Some(Level::Strong)),
            (0.12, Some(Level::Strong)),
            (0.3, Some(Level::Balanced)),
            (0.7, Some(Level::Light)),
            (1.5, None),
        ] {
            let mut governor = Governor::new(Wish::Auto);
            assert!(play(&mut governor, light) <= 4, "{light}");
            assert_eq!(governor.level(), level, "{light}");
            assert!(governor.load().is_none_or(|l| l.part <= HIGH));
        }
    }

    #[test]
    fn a_fixed_level_is_lowered_only_when_too_heavy() {
        let mut governor = Governor::new(Wish::Fixed(Level::Strong));
        assert_eq!(governor.level(), Some(Level::Light));
        assert_eq!(play(&mut governor, 0.1), 1);
        assert_eq!(governor.level(), Some(Level::Strong));
        assert!(!governor.is_lowered());
        assert_eq!(play(&mut governor, 0.2), 1);
        assert_eq!(governor.level(), Some(Level::Balanced));
        assert!(governor.is_lowered());
        // پنجرهٔ کوچک‌تر یا فیلم دیگر، فرصت دوباره است.
        governor.conditions_changed();
        assert!(!governor.is_lowered());
        play(&mut governor, 0.1);
        assert_eq!(governor.level(), Some(Level::Strong));
    }

    #[test]
    fn a_level_far_too_heavy_is_never_tried() {
        // GTX 960M: سطح سبک ۷ میلی‌ثانیه و بیشترین ۱۶۶ میلی‌ثانیه
        let mut governor = Governor::new(Wish::Fixed(Level::Most));
        assert_eq!(play(&mut governor, 0.12), 1);
        assert_eq!(governor.level(), Some(Level::Strong));
        assert!(governor.is_lowered());
    }

    #[test]
    fn a_very_slow_card_gets_the_right_level_at_once() {
        let mut governor = Governor::new(Wish::Fixed(Level::Most));
        play(&mut governor, 0.01);
        assert_eq!(governor.level(), Some(Level::Most));
        let time = |l: Level| 0.04 * 0.5 * l.cost();
        let frames = (0..100).take_while(|_| !governor.measure(time(Level::Most), 0.04));
        assert_eq!(frames.count(), 1);
        assert_eq!(governor.level(), Some(Level::Light));
        assert_eq!(play(&mut governor, 0.5), 0);
    }

    #[test]
    fn a_lighter_wish_applies_at_once() {
        let mut governor = Governor::new(Wish::Fixed(Level::Strong));
        play(&mut governor, 0.01);
        governor.set_wish(Wish::Fixed(Level::Balanced));
        assert_eq!(governor.level(), Some(Level::Balanced));
    }

    #[test]
    fn a_card_that_is_slow_to_wake_keeps_the_level() {
        let mut governor = Governor::new(Wish::Fixed(Level::Strong));
        while governor.level() == Some(Level::Light) {
            governor.measure(0.12 * 0.04, 0.04);
        }
        // یک ثانیهٔ اول دو برابر کندتر از وضعیت عادی
        for frame in 0..200 {
            let part = if frame < 24 { 1.5 } else { 0.72 };
            governor.measure(part * 0.04, 0.04);
        }
        assert_eq!(governor.level(), Some(Level::Strong));
    }

    #[test]
    fn one_slow_frame_changes_nothing() {
        let mut governor = Governor::new(Wish::Fixed(Level::Light));
        for frame in 0..200 {
            let time = if frame % 12 == 0 { 0.2 } else { 0.01 };
            assert!(!governor.measure(time, 0.04));
        }
    }
}
