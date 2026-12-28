//! آنچه برنامه از فیلم باز می‌داند: صحنه‌ها، بلندی صدا و جمله‌ها، و نقشه‌ای که از
//! آن‌ها کشیده می‌شود.

use std::ops::Range;

use maka_player::{Finding, Thumbnail};
use maka_subtitle::Dialogue;
use slint::{Rgba8Pixel, SharedPixelBuffer};

/// تعداد صحنه‌هایی که از هر فیلم دیده می‌شود.
pub const SCENES: usize = 300;

/// فاصلهٔ خط‌ها و خط پایهٔ نقشه، در بزرگ‌نمایی ۱.
const PITCH: f32 = 5.0;
const GAP: f32 = 1.3;
const BASE: f32 = 76.0;
const TALLEST: f32 = 68.0;

#[derive(Default)]
pub struct Film {
    scenes: Vec<Option<Scene>>,
    /// دسی‌بل، هر `step` ثانیه یک عدد
    loudness: Vec<f32>,
    step: f64,
    pub dialogue: Dialogue,
    /// همان جمله‌ها به زبان دیگر، اگر فیلم داشته باشد.
    pub translation: Dialogue,
}

struct Scene {
    picture: SharedPixelBuffer<Rgba8Pixel>,
    color: [f32; 3],
}

/// وضعیت پخش هنگام کشیدن نقشه.
#[derive(Clone, Copy, Default)]
pub struct MapView<'a> {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub duration: f64,
    pub position: f64,
    pub hover: Option<f32>,
    /// جمله‌های پیدا شده؛ بقیهٔ فیلم کم‌رنگ می‌شود.
    pub hits: Option<&'a [usize]>,
    /// یکدست شدن صدا، که در نقشه هم دیده می‌شود.
    pub level: f32,
    pub vivid: f32,
    pub subtitle_delay: f64,
    /// کم‌رنگ، چون بیشتر بیننده‌ها ردش می‌کنند
    pub titles: &'a [Range<f64>],
    /// شروع فصل‌ها
    pub chapters: &'a [f64],
    /// جای گفتار، وقتی زیرنویسی نیست
    pub speech: &'a [Range<f64>],
}

impl Film {
    pub fn learn(&mut self, finding: Finding) {
        match finding {
            Finding::Frame {
                index,
                count,
                image,
            } => {
                if self.scenes.len() != count {
                    self.scenes.clear();
                    self.scenes.resize_with(count, || None);
                }
                if let Some(scene) = self.scenes.get_mut(index) {
                    *scene = Some(Scene {
                        color: scene_color(&image),
                        picture: SharedPixelBuffer::clone_from_slice(
                            &image.rgba,
                            image.width,
                            image.height,
                        ),
                    });
                }
            }
            Finding::Loudness {
                from,
                step,
                decibels,
            } => {
                self.step = step;
                self.loudness.resize((from / step).round() as usize, -90.0);
                self.loudness.extend(decibels);
            }
            // گفتار به کار نقشه نمی‌آید؛ زیرنویس با آن هماهنگ می‌شود.
            Finding::Speech { .. } | Finding::AllHeard => {}
        }
    }

    /// دسی‌بل‌ها و فاصلهٔ زمانی آن‌ها
    pub fn loudness(&self) -> (&[f32], f64) {
        (&self.loudness, self.step)
    }

    /// تصویر صحنه‌های دیده‌شده؛ کپی ارزان است، چون پیکسل‌ها مشترک می‌مانند.
    pub fn pictures(&self) -> Vec<(usize, SharedPixelBuffer<Rgba8Pixel>)> {
        let scenes = self.scenes.iter().enumerate();
        scenes
            .filter_map(|(i, s)| Some((i, s.as_ref()?.picture.clone())))
            .collect()
    }

    /// چه کسری از صحنه‌ها دیده شده است
    pub fn seen(&self) -> f64 {
        let seen = self.scenes.iter().flatten().count();
        seen as f64 / self.scenes.len().max(1) as f64
    }

    pub fn is_unknown(&self) -> bool {
        self.scenes.is_empty() && self.loudness.is_empty() && self.dialogue.is_empty()
    }

    /// نزدیک‌ترین صحنهٔ دیده‌شده به کسر `at` از فیلم.
    pub fn scene(&self, at: f64) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
        self.nearest(at).map(|s| s.picture.clone())
    }

    fn nearest(&self, at: f64) -> Option<&Scene> {
        let wanted = (at.clamp(0.0, 1.0) * self.scenes.len() as f64) as usize;
        let last = self.scenes.len().checked_sub(1)?;
        let wanted = wanted.min(last);
        (0..=last).find_map(|away| {
            let before = wanted.checked_sub(away).and_then(|i| self.scenes.get(i));
            let after = self.scenes.get(wanted + away);
            [before, after].into_iter().flatten().flatten().next()
        })
    }

    /// بلندی ۰ تا ۱ برای هر خط؛ `None` یعنی هنوز شنیده نشده است.
    fn levels(&self, bars: usize, duration: f64) -> Vec<Option<f32>> {
        if self.loudness.is_empty() {
            return vec![None; bars];
        }
        // بازهٔ بلندی هر فیلم فرق دارد؛ نقشه نسبت به همان فیلم کشیده می‌شود.
        let mut sorted: Vec<f32> = self
            .loudness
            .iter()
            .copied()
            .filter(|d| *d > -80.0)
            .collect();
        sorted.sort_by(f32::total_cmp);
        let pick = |part: f32| sorted.get((sorted.len() as f32 * part) as usize).copied();
        let (low, high) = (pick(0.04).unwrap_or(-60.0), pick(0.995).unwrap_or(-10.0));
        let range = (high - low).max(12.0);
        (0..bars)
            .map(|i| {
                let index = |i: usize| (i as f64 / bars as f64 * duration / self.step) as usize;
                let from = index(i);
                let to = index(i + 1).max(from + 1);
                let part = self.loudness.get(from..to.min(self.loudness.len()))?;
                let loudest = part.iter().copied().reduce(f32::max)?;
                Some(((loudest - low) / range).clamp(0.0, 1.0))
            })
            .collect()
    }

    /// بلندی و رنگ هر خط، برای نقشه‌ای که جای دیگری کشیده می‌شود.
    pub fn bars(&self, count: usize, duration: f64) -> Vec<(f32, [f32; 3])> {
        if duration <= 0.0 || self.is_unknown() {
            return Vec::new();
        }
        let levels = self.levels(count, duration).into_iter().enumerate();
        let bar = |(i, level): (usize, Option<f32>)| {
            let scene = self.nearest((i as f64 + 0.5) / count as f64);
            let level = level.map_or(0.1, |l| l.powf(1.7));
            (level, scene.map_or([150.0; 3], |s| s.color))
        };
        levels.map(bar).collect()
    }

    pub fn draw_map(&self, view: &MapView) -> SharedPixelBuffer<Rgba8Pixel> {
        let (width, height) = (view.width.max(1), view.height.max(1));
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
        let pixels = buffer.make_mut_slice();
        pixels.fill(Rgba8Pixel::new(0, 0, 0, 0));
        if view.duration <= 0.0 || self.is_unknown() {
            return buffer;
        }
        let mut fill =
            |x: u32, y: f32, w: u32, h: f32, color: [f32; 3], alpha: f32, round: bool| {
                let (top, bottom) = (y.max(0.0), (y + h).min(height as f32));
                for row in top.floor() as u32..bottom.ceil() as u32 {
                    // لبهٔ بالا و پایین با شفافیت نرم می‌شود.
                    let cover =
                        (bottom.min(row as f32 + 1.0) - top.max(row as f32)).clamp(0.0, 1.0);
                    for column in x..(x + w).min(width) {
                        let corner = round
                            && w > 2
                            && (column == x || column + 1 == x + w)
                            && (row as f32 - top < 1.0 || bottom - row as f32 <= 1.0);
                        let alpha = alpha * cover * if corner { 0.35 } else { 1.0 };
                        pixels[(row * width + column) as usize] = Rgba8Pixel::new(
                            color[0] as u8,
                            color[1] as u8,
                            color[2] as u8,
                            (alpha * 255.0) as u8,
                        );
                    }
                }
            };

        let pitch = (PITCH * view.scale).round().max(3.0) as u32;
        let gap = (GAP * view.scale).round().max(1.0) as u32;
        let bars = (width / pitch).max(1) as usize;
        let place = |time: f64| (time / view.duration * f64::from(width)) as f32;
        let played = view.position / view.duration;
        let seconds = view.duration / bars as f64;
        let lines = self.dialogue.lines();
        for (i, level) in self.levels(bars, view.duration).into_iter().enumerate() {
            let at = (i as f64 + 0.5) / bars as f64;
            let x = (i as u64 * u64::from(width) / bars as u64) as u32;
            let mut tall = match level {
                Some(level) => {
                    let level = level + view.level * (0.30 + level * 0.42 - level);
                    level.powf(1.7) * TALLEST + 3.0
                }
                None => 10.0,
            };
            if let Some(hover) = view.hover {
                let away = (x as f32 - hover * width as f32) / view.scale;
                tall *= 1.0 + 0.22 * (-away * away / 900.0).exp();
            }
            let alpha = match view.hits {
                Some(hits) => {
                    let time = at * view.duration;
                    let hit = hits
                        .iter()
                        .filter_map(|h| lines.get(*h))
                        .any(|l| time + seconds > l.start - 1.0 && time - seconds < l.end + 1.0);
                    if hit { 1.0 } else { 0.18 }
                }
                None if at <= played => 1.0,
                None => 0.6,
            };
            let time = at * view.duration;
            let alpha = if view.titles.iter().any(|t| t.contains(&time)) {
                alpha * 0.38
            } else {
                alpha
            };
            let color = self.nearest(at).map_or([150.0; 3], |s| s.color);
            let color = more_vivid(color, view.vivid);
            let tall = tall.min(BASE) * view.scale;
            fill(
                x,
                BASE * view.scale - tall,
                pitch - gap,
                tall,
                color,
                alpha,
                true,
            );
        }
        for part in view.speech {
            let x = place(part.start).max(0.0) as u32;
            let w = place(part.end - part.start).max(view.scale) as u32;
            let alpha = if view.position >= part.start {
                0.5
            } else {
                0.24
            };
            let (y, h) = ((BASE + 6.0) * view.scale, 3.0 * view.scale);
            fill(x, y, w.max(1), h, [255.0; 3], alpha, false);
        }
        // فصل‌های خیلی ریز فقط نقشه را خط‌خطی می‌کنند.
        let close = view
            .chapters
            .windows(2)
            .filter(|c| place(c[1] - c[0]) < 8.0 * view.scale);
        if close.count() * 4 <= view.chapters.len() {
            for start in view.chapters.iter().filter(|s| **s > 1.0) {
                let w = (2.0 * view.scale).round().max(1.0) as u32;
                let x = (place(*start) as u32).saturating_sub(w / 2);
                let h = 34.0 * view.scale;
                fill(
                    x,
                    (BASE + 1.0) * view.scale - h,
                    w,
                    h,
                    [255.0; 3],
                    0.7,
                    false,
                );
            }
        }
        for (i, line) in lines.iter().enumerate() {
            let start = line.start + view.subtitle_delay;
            let bright = match view.hits {
                Some(hits) => hits.contains(&i),
                None => view.position >= start,
            };
            let x = place(start).max(0.0) as u32;
            let w = (place(line.end - line.start) - view.scale).max(2.0 * view.scale) as u32;
            let alpha = if bright { 1.0 } else { 0.44 };
            let (y, h) = ((BASE + 6.0) * view.scale, 3.0 * view.scale);
            fill(x, y, w.max(1), h, [255.0; 3], alpha, false);
        }
        buffer
    }
}

/// رنگ غالب صحنه؛ نوارهای سیاه حساب نمی‌شوند و رنگ آن‌قدر روشن می‌شود که روی سیاه دیده شود.
fn scene_color(image: &Thumbnail) -> [f32; 3] {
    let mut sum = [0f32; 3];
    let mut weight = 0f32;
    for pixel in image.rgba.as_chunks::<4>().0 {
        let color = [0, 1, 2].map(|i| f32::from(pixel[i]));
        let (high, low) = (
            color.iter().copied().fold(0.0, f32::max),
            color.iter().copied().fold(255.0, f32::min),
        );
        if high < 14.0 {
            continue;
        }
        // پیکسل‌های رنگی بیشتر از خاکستری‌ها حال صحنه را می‌گویند.
        let w = 0.15 + (high - low) / high;
        weight += w;
        for (sum, value) in sum.iter_mut().zip(color) {
            *sum += value * w;
        }
    }
    if weight == 0.0 {
        return [70.0; 3];
    }
    let color = sum.map(|c| c / weight);
    let high = color.iter().copied().fold(1.0, f32::max);
    color.map(|c| c * high.max(165.0) / high)
}

fn more_vivid(color: [f32; 3], vivid: f32) -> [f32; 3] {
    let gray = color.iter().sum::<f32>() / 3.0;
    color.map(|c| (gray + (c - gray) * (1.0 + vivid * 0.9)).clamp(0.0, 255.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maka_subtitle::Line;

    fn picture(color: [u8; 3]) -> Thumbnail {
        let bar = [0, 0, 0, 255].repeat(4 * 2);
        let film = [color[0], color[1], color[2], 255].repeat(4 * 5);
        Thumbnail {
            width: 4,
            height: 9,
            rgba: [bar.clone(), film, bar].concat(),
        }
    }

    fn film() -> Film {
        let mut film = Film::default();
        film.learn(Finding::Frame {
            index: 0,
            count: 4,
            image: picture([200, 20, 20]),
        });
        film.learn(Finding::Frame {
            index: 3,
            count: 4,
            image: picture([20, 20, 100]),
        });
        film.learn(Finding::Loudness {
            from: 0.0,
            step: 0.5,
            decibels: [[-50.0; 100], [-10.0; 100]].concat(),
        });
        film.dialogue = Dialogue::new(vec![Line {
            start: 80.0,
            end: 90.0,
            text: "سلام".into(),
        }]);
        film
    }

    fn rounded(color: [f32; 3]) -> [f32; 3] {
        color.map(f32::round)
    }

    #[test]
    fn colors_ignore_black_bars_and_are_bright_enough() {
        assert_eq!(
            rounded(scene_color(&picture([200, 20, 20]))),
            [200.0, 20.0, 20.0]
        );
        assert_eq!(
            rounded(scene_color(&picture([20, 20, 100]))),
            [33.0, 33.0, 165.0]
        );
        assert_eq!(rounded(scene_color(&picture([0, 0, 0]))), [70.0; 3]);
    }

    #[test]
    fn an_unseen_scene_uses_its_nearest_neighbour() {
        let film = film();
        let color = |at| rounded(film.nearest(at).unwrap().color);
        assert_eq!(color(0.3), [200.0, 20.0, 20.0]);
        assert_eq!(color(0.99), [33.0, 33.0, 165.0]);
        assert!(Film::default().scene(0.5).is_none());
    }

    #[test]
    fn loud_parts_are_taller_and_hits_stand_out() {
        let film = film();
        let view = MapView {
            width: 500,
            height: 92,
            scale: 1.0,
            duration: 100.0,
            position: 50.0,
            ..MapView::default()
        };
        let map = film.draw_map(&view);
        let alpha =
            |map: &SharedPixelBuffer<Rgba8Pixel>, x: usize, y: usize| map.as_slice()[y * 500 + x].a;
        assert_eq!(alpha(&map, 101, 30), 0, "quiet part is short");
        assert!(alpha(&map, 401, 30) > 100, "loud part is tall");
        assert!(alpha(&map, 101, 75) > alpha(&map, 401, 75), "played part");
        assert!(alpha(&map, 420, 83) > 0 && alpha(&map, 300, 83) == 0);

        let map = film.draw_map(&MapView {
            hits: Some(&[0]),
            ..view
        });
        assert!(alpha(&map, 421, 75) > 200 && alpha(&map, 101, 75) < 60);
    }

    #[test]
    fn a_film_seen_before_it_is_heard_is_drawn() {
        let mut film = film();
        film.loudness.clear();
        film.step = 0.0;
        let map = film.draw_map(&MapView {
            width: 500,
            height: 92,
            scale: 1.0,
            duration: 100.0,
            ..MapView::default()
        });
        assert!(map.as_slice()[75 * 500 + 101].a > 0);
    }
}
