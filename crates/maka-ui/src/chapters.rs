//! بخش‌هایی از فیلم که روی نقشه نشان دارند: فصل‌های خود فایل، تیتراژ و جای گفتار.

use std::ops::Range;

use maka_player::Chapter;

use crate::labels::{clock, persian};
use crate::window::PlayerWindow;

/// با فاصلهٔ کمتر از این، دو تکه گفتار یکی دیده می‌شوند.
const BREATH: f64 = 1.0;
const WORD: f64 = 0.4;
/// همان فصل تا این مدت بعد از شروعش، با «قبلی» به فصل پیش از آن می‌رود.
const JUST_BEGUN: f64 = 3.0;

/// تکه‌هایی که کسی حرف می‌زند
pub fn spoken(chances: &[f32], step: f64) -> Vec<Range<f64>> {
    let mut parts: Vec<Range<f64>> = Vec::new();
    for (i, _) in chances.iter().enumerate().filter(|(_, c)| **c > 0.5) {
        let (start, end) = (i as f64 * step, (i + 1) as f64 * step);
        match parts.last_mut() {
            Some(last) if start - last.end < BREATH => last.end = end,
            _ => parts.push(start..end),
        }
    }
    parts.retain(|p| p.end - p.start >= WORD);
    parts
}

/// فصلی که `now` در آن است
fn current(chapters: &[Chapter], now: f64) -> Option<usize> {
    chapters.iter().rposition(|c| c.start <= now)
}

fn target(chapters: &[Chapter], now: f64, forward: bool) -> Option<usize> {
    if forward {
        return chapters.iter().position(|c| c.start > now + 0.5);
    }
    let here = current(chapters, now)?;
    if now - chapters[here].start < JUST_BEGUN {
        here.checked_sub(1)
    } else {
        Some(here)
    }
}

fn name(chapters: &[Chapter], index: usize) -> String {
    match chapters[index].title.as_deref() {
        // خیلی از فایل‌ها به جای نام، فقط «Chapter 3» یا زمان دارند.
        Some(title) if !is_dull(title) => title.to_owned(),
        _ => persian(&format!("فصل {}", index + 1)),
    }
}

fn is_dull(title: &str) -> bool {
    let rest = title.trim().to_lowercase().replace("chapter", "");
    !rest.chars().any(char::is_alphabetic)
}

impl PlayerWindow {
    pub fn chapters(&self) -> Vec<Chapter> {
        let chapters = self.player.as_ref().map(|p| p.chapters());
        // یک فصل از اول تا آخر چیزی نمی‌گوید.
        chapters.filter(|c| c.len() > 1).unwrap_or_default()
    }

    /// نام بخشی از فیلم که `time` در آن است؛ تیتراژ مهم‌تر از فصل است.
    pub fn part_name(&self, time: f64) -> String {
        if self.title_ranges().iter().any(|r| r.contains(&time)) {
            return "تیتراژ".into();
        }
        let chapters = self.chapters();
        current(&chapters, time).map_or(String::new(), |i| name(&chapters, i))
    }

    pub fn step_chapter(&self, forward: bool) {
        let chapters = self.chapters();
        let icon = if forward { "next" } else { "previous" };
        if chapters.is_empty() {
            self.osd(icon, "این فیلم فصل‌بندی ندارد", None);
            return;
        }
        let Some(index) = target(&chapters, self.position(), forward) else {
            let edge = if forward {
                "فصل دیگری نیست"
            } else {
                "اول فیلم است"
            };
            self.osd(icon, edge, None);
            return;
        };
        self.go_to(chapters[index].start);
        let place = clock(chapters[index].start);
        self.osd(icon, &format!("{}، {place}", name(&chapters, index)), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapters() -> Vec<Chapter> {
        [(0.0, "Prologue"), (100.0, "Chapter 2"), (200.0, "00:03:20")]
            .map(|(start, title)| Chapter {
                start,
                title: Some(title.into()),
            })
            .to_vec()
    }

    #[test]
    fn steps_go_to_the_start_and_then_to_the_one_before() {
        let all = chapters();
        assert_eq!(target(&all, 150.0, false), Some(1));
        assert_eq!(target(&all, 101.0, false), Some(0));
        assert_eq!(target(&all, 1.0, false), None);
        assert_eq!(target(&all, 150.0, true), Some(2));
        assert_eq!(target(&all, 250.0, true), None);
    }

    #[test]
    fn dull_names_become_numbers() {
        let all = chapters();
        assert_eq!(name(&all, 0), "Prologue");
        assert_eq!(
            (name(&all, 1), name(&all, 2)),
            ("فصل ۲".into(), "فصل ۳".into())
        );
    }

    #[test]
    fn short_breaths_do_not_split_speech() {
        let mut chances = vec![0.0; 100];
        chances[10..20].fill(0.9);
        chances[25..30].fill(0.9);
        chances[60] = 0.9;
        let parts = spoken(&chances, 0.1);
        assert_eq!(parts.len(), 1);
        assert!((parts[0].start - 1.0).abs() < 1e-9 && (parts[0].end - 3.0).abs() < 1e-9);
    }
}
