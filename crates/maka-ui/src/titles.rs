//! تیتراژ سریال: از مقایسهٔ صدای قسمت‌های یک پوشه پیدا و با یک کلید رد می‌شود.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use maka_audio::echo::{Print, print, shared};
use maka_library::list_folder_videos;
use maka_player::hear;

use crate::app::{self, settings};
use crate::web::is_web;
use crate::window::PlayerWindow;

/// تیتراژ اول در این بخش از شروع قسمت است.
const OPENING: f64 = 600.0;
const CLOSING: f64 = 300.0;
/// کوتاه‌تر یا بلندتر از این قسمتی از سریال نیست.
const EPISODE: Range<f64> = 300.0..6000.0;
const NEIGHBOURS: usize = 3;
/// اول باز شدن فیلم، دیسک مال پخش است.
const PATIENCE: Duration = Duration::from_secs(3);
/// تا این مدت، همان کلید تیتراژ ردشده را برمی‌گرداند.
const REGRET: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Titles {
    parts: RefCell<Vec<Part>>,
    skipped: Cell<Option<(Instant, f64)>>,
    cancel: RefCell<Arc<AtomicBool>>,
}

impl Titles {
    pub fn describe(&self) -> String {
        let parts = self.parts.borrow();
        let parts = parts.iter().map(|p| &p.range);
        parts
            .map(|r| format!("{:.1}-{:.1},", r.start, r.end))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Part {
    range: Range<f64>,
    /// بعد از این تیتراژ چیزی از قسمت نمانده است.
    last: bool,
    /// یک بار رد شده؛ اگر بیننده برگردد، خودکار دوباره رد نمی‌شود.
    done: bool,
}

/// همسایه‌ها به ترتیب احتمال داشتن همان تیتراژ
fn neighbours(videos: &[PathBuf], file: &Path) -> Vec<PathBuf> {
    let Some(at) = videos.iter().position(|v| v == file) else {
        return Vec::new();
    };
    let near = [
        Some(at + 1),
        at.checked_sub(1),
        Some(at + 2),
        at.checked_sub(2),
    ];
    let near = near.into_iter().flatten().filter_map(|i| videos.get(i));
    near.take(NEIGHBOURS).cloned().collect()
}

fn listen(file: &Path, start: f64, seconds: f64, cancel: &AtomicBool) -> Print {
    let sound = hear(file, start, seconds, cancel).unwrap_or_default();
    if cancel.load(Ordering::Relaxed) {
        return Print::new();
    }
    print(&sound)
}

/// تیتراژهای `file`؛ تا پیدا شدن هر کدام، همسایهٔ بعدی شنیده می‌شود.
fn find(file: &Path, duration: f64, others: &[PathBuf], cancel: &AtomicBool) -> Vec<Part> {
    let opening = OPENING.min(duration * 0.5);
    let closing = CLOSING.min(duration * 0.3);
    let search = |start: f64, their_start: f64, seconds: f64| {
        let own = listen(file, start, seconds, cancel);
        others.iter().find_map(|other| {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let (range, _) = shared(&own, &listen(other, their_start, seconds, cancel))?;
            Some(start.max(0.0) + range.start..start.max(0.0) + range.end)
        })
    };
    let first = search(0.0, 0.0, opening);
    // زمان منفی یعنی از آخر فایل؛ مدت قسمت همسایه معلوم نیست.
    let last = search(duration - closing, -closing, closing);
    let part = |range: Range<f64>| Part {
        last: duration - range.end < 20.0,
        range,
        done: false,
    };
    [first, last].into_iter().flatten().map(part).collect()
}

impl PlayerWindow {
    pub fn forget_titles(&self) {
        self.titles.cancel.borrow().store(true, Ordering::Relaxed);
        self.titles.parts.borrow_mut().clear();
        self.titles.skipped.set(None);
        self.model().set_skip("".into());
    }

    pub fn title_ranges(&self) -> Vec<Range<f64>> {
        let parts = self.titles.parts.borrow();
        parts.iter().map(|p| p.range.clone()).collect()
    }

    /// گشتن دنبال تیتراژ در پس‌زمینه، اگر فیلم قسمتی از یک پوشه باشد.
    pub fn look_for_titles(&self, duration: f64) {
        let address = self.address.borrow().clone();
        if is_web(&address) || !EPISODE.contains(&duration) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.titles.cancel.replace(cancel.clone());
        let (window, generation) = (self.id, self.generation.get());
        std::thread::spawn(move || {
            std::thread::sleep(PATIENCE);
            let file = PathBuf::from(address);
            let videos = file.parent().map(list_folder_videos).unwrap_or_default();
            let others = neighbours(&videos, &file);
            if others.is_empty() || cancel.load(Ordering::Relaxed) {
                return;
            }
            let parts = find(&file, duration, &others, &cancel);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(this) = app::window(window)
                    && this.generation.get() == generation
                {
                    this.titles.parts.replace(parts);
                    this.redraw_map();
                }
            });
        });
    }

    /// تیتراژی که اکنون پخش می‌شود
    fn current_title(&self, now: f64) -> Option<usize> {
        let parts = self.titles.parts.borrow();
        parts
            .iter()
            .position(|p| p.range.start <= now && now < p.range.end - 2.0)
    }

    pub fn watch_titles(self: &Rc<Self>, now: f64, playing: bool) {
        // وسط خلاصه، دکمه مال برگشت به فیلم است.
        let current = self.current_title(now).filter(|_| !self.recap.is_running());
        let title = current.map_or("", |i| self.title_label(i));
        let recap = title.is_empty();
        let label = if recap { self.recap_label() } else { title };
        self.model()
            .set_skip_icon(if recap { "resume" } else { "next" }.into());
        if self.model().get_skip() != label {
            self.model().set_skip(label.into());
        }
        let Some(index) = current.filter(|_| playing && settings().skip_titles) else {
            return;
        };
        let fresh = {
            let parts = self.titles.parts.borrow();
            !parts[index].done
        };
        if fresh {
            self.skip_part(index, now);
        }
    }

    fn title_label(&self, index: usize) -> &'static str {
        let parts = self.titles.parts.borrow();
        if !parts[index].last {
            "رد کردن تیتراژ"
        } else if self.playlist.borrow().has_next() {
            "قسمت بعدی"
        } else {
            ""
        }
    }

    fn skip_part(self: &Rc<Self>, index: usize, now: f64) {
        let part = {
            let mut parts = self.titles.parts.borrow_mut();
            parts[index].done = true;
            parts[index].clone()
        };
        if part.last {
            if self.playlist.borrow().has_next() {
                self.act(maka_input::Action::NextVideo);
            } else {
                self.osd("next", "قسمت بعدی در فهرست نیست", None);
            }
            return;
        }
        self.titles.skipped.set(Some((Instant::now(), now)));
        self.go_to(part.range.end);
        self.osd("next", "تیتراژ رد شد. همین کلید: برگشت", None);
    }

    /// کلید یا دکمهٔ رد کردن؛ کمی بعد از رد شدن، تیتراژ را برمی‌گرداند.
    pub fn skip_title(self: &Rc<Self>) {
        let now = self.position();
        let title = self.current_title(now);
        if let Some(index) = title.filter(|_| !self.recap.is_running()) {
            self.skip_part(index, now);
            return;
        }
        if !self.recap_label().is_empty() {
            self.toggle_recap();
            return;
        }
        match self.titles.skipped.take() {
            Some((when, from)) if when.elapsed() < REGRET => {
                self.go_to(from);
                self.osd("previous", "برگشت به تیتراژ", None);
            }
            _ => self.osd("next", "اینجا تیتراژی پیدا نشد", None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_episode_is_asked_first() {
        let videos: Vec<PathBuf> = (1..=6).map(|i| format!("{i}.mkv").into()).collect();
        let names = |at: usize| -> Vec<String> {
            let near = neighbours(&videos, &videos[at]);
            near.iter().map(|p| p.display().to_string()).collect()
        };
        assert_eq!(names(2), ["4.mkv", "2.mkv", "5.mkv"]);
        assert_eq!(names(0), ["2.mkv", "3.mkv"]);
        assert_eq!(names(5), ["5.mkv", "4.mkv"]);
        assert!(neighbours(&videos, Path::new("other.mkv")).is_empty());
    }
}
