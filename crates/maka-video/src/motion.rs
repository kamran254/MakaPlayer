//! ساختن فریم‌های میانی: برنامه‌های سایه‌زن، و حساب زمان و توان کارت گرافیک.

pub const SHRINK: &str = include_str!("../shaders/shrink.glsl");
pub const SEARCH: &str = include_str!("../shaders/search.glsl");
pub const SETTLE: &str = include_str!("../shaders/settle.glsl");
pub const DOUBT: &str = include_str!("../shaders/doubt.glsl");
pub const BETWEEN_VERTEX: &str = include_str!("../shaders/between_vertex.glsl");
pub const BETWEEN: &str = include_str!("../shaders/between.glsl");

/// اندازهٔ نقشهٔ جاهایی که حرکتشان پیدا نشد
pub const DOUBT_SIZE: (u32, u32) = (32, 18);

/// کمتر از این بین دو فریم، فیلم خودش روان است؛ بیشتر از آن، پخش بریده یا پریده است.
const GAP: std::ops::Range<i64> = 18_000..210_000;

/// اندازهٔ سطح‌هایی که حرکت در آن‌ها جست‌وجو می‌شود، از ریز به درشت
pub fn levels(size: (u32, u32), fineness: Fineness) -> Vec<(u32, u32)> {
    let part = match fineness {
        Fineness::Full => 4,
        Fineness::Light => 8,
    };
    let first = (size.0 / part, size.1 / part);
    let halves = std::iter::successors(Some(first), |s| Some((s.0 / 2, s.1 / 2)));
    let all: Vec<_> = halves
        .take(5)
        .take_while(|s| s.0 >= 8 && s.1 >= 8)
        .collect();
    all
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fineness {
    Full,
    /// برای کارت گرافیک ضعیف‌تر
    Light,
}

/// چه اندازه از راه بین دو فریم گذشته است؛ زمان‌ها میکروثانیه‌اند. `None` یعنی بین این دو فریم
/// چیزی ساخته نمی‌شود.
pub fn part(before: i64, after: i64, now: i64, gentle: bool) -> Option<f32> {
    let gap = after - before;
    if !GAP.contains(&gap) {
        return None;
    }
    let part = ((now - before) as f32 / gap as f32).clamp(0.0, 1.0);
    // حالت ملایم کمی روی هر فریم اصلی می‌ایستد تا حس سینمایی فیلم بماند.
    Some(if gentle {
        ((part - 0.22) / 0.56).clamp(0.0, 1.0)
    } else {
        part
    })
}

/// فیلمی که خودش به اندازهٔ کافی فریم دارد، فریم میانی نمی‌خواهد.
pub fn is_useful(fps: f64) -> bool {
    fps > 1.0 && 1e6 / fps >= GAP.start as f64
}

/// آیا کارت گرافیک به کار می‌رسد؟
#[derive(Debug, Default)]
pub struct Strain {
    busy: f64,
    since: Option<f64>,
    /// چند بازهٔ پشت سر هم سنگین بوده است
    heavy: u32,
}

impl Strain {
    const SPAN: f64 = 1.0;
    const LIMIT: f64 = 0.88;
    const PATIENCE: u32 = 3;

    /// کار کارت گرافیک تا لحظهٔ `now` (ثانیه)؛ `true` یعنی باید سبک‌تر شود.
    pub fn feed(&mut self, work: impl IntoIterator<Item = f64>, now: f64) -> bool {
        let since = *self.since.get_or_insert(now);
        self.busy += work.into_iter().sum::<f64>();
        let passed = now - since;
        if passed < Self::SPAN {
            return false;
        }
        // وقفهٔ طولانی یعنی مکث، نه کندی.
        let is_heavy = passed < 3.0 * Self::SPAN && self.busy / passed > Self::LIMIT;
        self.heavy = if is_heavy { self.heavy + 1 } else { 0 };
        self.busy = 0.0;
        self.since = Some(now);
        if self.heavy < Self::PATIENCE {
            return false;
        }
        *self = Self::default();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_follows_the_clock_between_two_frames() {
        let film = |now| part(1_000_000, 1_041_700, now, false);
        assert_eq!(film(900_000), Some(0.0));
        assert!((film(1_020_850).unwrap() - 0.5).abs() < 0.001);
        assert_eq!(film(1_060_000), Some(1.0));
        let gentle = |now| part(1_000_000, 1_041_700, now, true).unwrap();
        assert_eq!(gentle(1_005_000), 0.0);
        assert!((gentle(1_020_850) - 0.5).abs() < 0.001);
        assert_eq!(gentle(1_037_000), 1.0);
    }

    #[test]
    fn jumps_and_fast_films_are_left_alone() {
        assert_eq!(part(1_000_000, 1_016_600, 1_008_000, false), None);
        assert_eq!(part(1_000_000, 9_000_000, 2_000_000, false), None);
        assert_eq!(part(1_000_000, 900_000, 950_000, false), None);
        assert!(is_useful(23.976) && is_useful(30.0) && !is_useful(59.94) && !is_useful(0.0));
    }

    #[test]
    fn levels_get_coarser_until_they_are_too_small() {
        let all = levels((1920, 1080), Fineness::Full);
        assert_eq!(all, [(480, 270), (240, 135), (120, 67), (60, 33), (30, 16)]);
        assert_eq!(
            levels((1920, 1080), Fineness::Light).first(),
            Some(&(240, 135))
        );
        assert!(levels((20, 20), Fineness::Full).is_empty());
    }

    #[test]
    fn only_a_lasting_overload_is_strain() {
        let mut strain = Strain::default();
        let mut run = |load: f64, from: i32| {
            (from..from + 300).any(|i| strain.feed([load / 60.0], f64::from(i) / 60.0))
        };
        assert!(!run(0.6, 0));
        assert!(run(0.95, 300));
        // پخش ایستاده بود.
        let mut strain = Strain::default();
        assert!((0..20).all(|i| !strain.feed([9.9], f64::from(i) * 10.0)));
    }
}
