//! تصویر فیلم برای دیدن در جای دیگر، مثلاً روی گوشی.
//!
//! مثل صدا (`earphones`) پخش اصلی دست نمی‌خورد: یک نمونهٔ جدا از mpv فیلم را از ثانیهٔ
//! خواسته‌شده کوچک و دوباره فشرده می‌کند (H.264 در MP4 تکه‌تکه)، کمی جلوتر از بیننده
//! می‌ماند و صبر می‌کند. مرورگر هر گوشی این قالب را بدون برنامهٔ اضافه پخش می‌کند.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::analysis::{Heard, Reader, Scratch};

/// سازنده بیش از این از بیننده جلو نمی‌افتد، بر حسب ثانیهٔ فیلم.
const AHEAD: f64 = 25.0;
/// فایل موقت طولانی‌تر از این نمی‌شود؛ گوشی ادامه‌اش را تازه می‌خواهد.
const LONGEST: f64 = 600.0;
const UNUSED: Duration = Duration::from_secs(20);
const PATIENCE: Duration = Duration::from_secs(3);
const LARGEST_PIECE: u64 = 512 * 1024;
/// ساختن تصویر سنگین است؛ بیننده‌های بیشتر، پخش اصلی را کند می‌کنند.
const MOST_REELS: usize = 2;

/// تصویری که خواسته شده است.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub file: String,
    /// زیرنویس تصویری داخل فیلم؛ متنی‌ها را خود گوشی می‌نویسد.
    pub subtitle: Option<i64>,
    /// بلندترین ارتفاع تصویر؛ فیلم کوچک‌تر بزرگ نمی‌شود.
    pub height: u32,
}

/// همهٔ تصویرهای در حال ساخت؛ از هر نخی قابل استفاده است.
#[derive(Default)]
pub struct Reels {
    reels: Mutex<Vec<Arc<Reel>>>,
    next: AtomicU64,
}

struct Reel {
    id: u64,
    who: String,
    scene: Scene,
    start: f64,
    scratch: Scratch,
    progress: Mutex<Progress>,
    stop: AtomicBool,
}

struct Progress {
    written: u64,
    /// جای بیننده در فیلم
    seen: f64,
    used: Instant,
    ended: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Reels {
    /// ساختن تصویر از ثانیهٔ `at`، به‌جای تصویر قبلی همین بیننده. شماره‌اش برای [`Self::read`] است.
    pub fn start(&self, who: &str, scene: Scene, at: f64) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let mut reels = lock(&self.reels);
        reels.retain(|r| {
            let keep = r.who != who && !r.stop.load(Ordering::Relaxed);
            if !keep {
                r.leave();
            }
            keep
        });
        if reels.len() >= MOST_REELS {
            let oldest = (0..reels.len()).min_by_key(|i| lock(&reels[*i].progress).used);
            reels.remove(oldest.unwrap_or(0)).leave();
        }
        reels.push(Reel::start(id, who.to_owned(), scene, at));
        id
    }

    /// آنچه از بایت `from` به بعد آماده است. `None` یعنی این تصویر تمام شده یا ساخته نشده است.
    pub fn read(&self, id: u64, from: u64, seen: f64) -> Option<Vec<u8>> {
        let reel = lock(&self.reels).iter().find(|r| r.id == id).cloned()?;
        reel.read(from, seen)
    }

    /// تمام کردن همه؛ کمی منتظر می‌ماند تا فایل‌های موقت پاک شوند.
    pub fn close(&self) {
        let reels = std::mem::take(&mut *lock(&self.reels));
        for reel in &reels {
            reel.leave();
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        while reels.iter().any(|r| Arc::strong_count(r) > 1) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Reels {
    fn drop(&mut self) {
        self.close();
    }
}

impl Reel {
    fn start(id: u64, who: String, scene: Scene, start: f64) -> Arc<Self> {
        let reel = Arc::new(Self {
            id,
            who,
            scene,
            start,
            scratch: Scratch::new(),
            progress: Mutex::new(Progress {
                written: 0,
                seen: start,
                used: Instant::now(),
                ended: false,
            }),
            stop: AtomicBool::new(false),
        });
        let worker = reel.clone();
        thread::spawn(move || {
            if let Err(reason) = worker.work() {
                eprintln!("reels: {reason}");
                worker.leave();
            }
            let mut progress = lock(&worker.progress);
            progress.written = worker.size();
            progress.ended = true;
            drop(progress);
            // آخر تصویر تا وقتی خوانده می‌شود، می‌ماند.
            while !worker.stop.load(Ordering::Relaxed)
                && lock(&worker.progress).used.elapsed() < UNUSED
            {
                thread::sleep(Duration::from_millis(50));
            }
            worker.leave();
        });
        reel
    }

    fn leave(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn size(&self) -> u64 {
        std::fs::metadata(&self.scratch.0).map_or(0, |m| m.len())
    }

    fn work(&self) -> Result<(), String> {
        let target = self.scratch.0.to_str().ok_or("temp path is not UTF-8")?;
        let start = self.start.to_string();
        let subtitle = self.scene.subtitle.map_or("no".into(), |id| id.to_string());
        let height = self.scene.height;
        // تصویر ۶۰ فریمی روی گوشی فرق چندانی ندارد و دو برابر کار می‌برد.
        let shrink = format!(
            "lavfi=[scale=-2:trunc(min({height}\\,ih)/2)*2:flags=bilinear,fps=min(source_fps\\,30)],format=yuv420p"
        );
        let rate = match height {
            ..=480 => "1800k",
            481..=720 => "4000k",
            _ => "8000k",
        };
        // نقطهٔ شروع در هر ثانیه یک بار، بدون فریم وابسته به آینده تا زمان اول صفر باشد.
        let encoder = format!(
            "preset=veryfast,crf=23,maxrate={rate},bufsize={rate},profile=main,bf=0,g=30,threads=2"
        );
        let reader = Reader::new(&[
            ("o", target),
            ("of", "mp4"),
            (
                "ofopts",
                "movflags=+frag_keyframe+empty_moov+default_base_moof,flush_packets=1",
            ),
            ("ovc", "libx264"),
            ("ovcopts", &encoder),
            ("vf", &shrink),
            ("aid", "no"),
            ("sid", &subtitle),
            ("hwdec", "auto-copy-safe"),
            ("hr-seek", "yes"),
            ("start", &start),
        ])?;
        reader.observe(c"time-pos")?;
        reader.open(Path::new(&self.scene.file))?;
        let (mut waiting, mut at) = (false, self.start);
        while !self.stop.load(Ordering::Relaxed) {
            match reader.listen(0.02, &mut at) {
                // پایان mpv آخرین تکه را هم می‌نویسد.
                Heard::Ended => return Ok(()),
                Heard::Failed(reason) => return Err(reason),
                _ => {}
            }
            let mut progress = lock(&self.progress);
            progress.written = self.size();
            if progress.used.elapsed() > UNUSED || at > self.start + LONGEST {
                return Ok(());
            }
            let enough = at > progress.seen + AHEAD;
            drop(progress);
            if enough != waiting {
                waiting = enough;
                reader.command(&["set", "pause", if enough { "yes" } else { "no" }])?;
            }
        }
        Ok(())
    }

    fn read(&self, from: u64, seen: f64) -> Option<Vec<u8>> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let mut progress = lock(&self.progress);
            progress.used = Instant::now();
            progress.seen = seen;
            let (written, ended) = (progress.written, progress.ended);
            drop(progress);
            if written > from {
                let mut piece = Vec::new();
                let mut file = File::open(&self.scratch.0).ok()?;
                file.seek(SeekFrom::Start(from)).ok()?;
                file.take((written - from).min(LARGEST_PIECE))
                    .read_to_end(&mut piece)
                    .ok()?;
                return Some(piece);
            }
            if ended || self.stop.load(Ordering::Relaxed) {
                return None;
            }
            if Instant::now() > deadline {
                return Some(Vec::new());
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(file: &str) -> Scene {
        Scene {
            file: file.to_owned(),
            subtitle: None,
            height: 480,
        }
    }

    fn drain(reels: &Reels, id: u64, seen: f64, most: usize) -> Vec<u8> {
        let (mut all, began) = (Vec::new(), Instant::now());
        while all.len() < most && began.elapsed() < Duration::from_secs(20) {
            let Some(piece) = reels.read(id, all.len() as u64, seen) else {
                break;
            };
            all.extend(piece);
        }
        all
    }

    /// فیلمی از خود mpv، تا آزمون به فایلی وابسته نباشد.
    fn made_up(seconds: u32) -> String {
        format!("av://lavfi:testsrc=size=640x360:rate=24:duration={seconds}")
    }

    fn installed() -> bool {
        let found = crate::sys::Api::load().is_ok();
        if !found {
            eprintln!("libmpv is not installed; skipped");
        }
        found
    }

    #[test]
    fn a_picture_is_a_fragmented_mp4_that_ends_with_the_film() {
        if !installed() {
            return;
        }
        let reels = Reels::default();
        let id = reels.start("a", scene(&made_up(4)), 0.0);
        let all = drain(&reels, id, 0.0, usize::MAX);
        assert_eq!(&all[4..8], b"ftyp");
        let fragments = all.windows(4).filter(|w| *w == b"moof").count();
        assert!((3..=6).contains(&fragments), "{fragments}");
        assert!(reels.read(id, all.len() as u64, 4.0).is_none());
    }

    #[test]
    fn a_new_place_replaces_the_old_picture_of_the_same_viewer() {
        if !installed() {
            return;
        }
        let reels = Reels::default();
        let first = reels.start("a", scene(&made_up(60)), 0.0);
        let other = reels.start("b", scene(&made_up(60)), 0.0);
        let second = reels.start("a", scene(&made_up(60)), 0.0);
        assert!(reels.read(first, 0, 0.0).is_none());
        assert!(!drain(&reels, second, 0.0, 1).is_empty());
        assert!(!drain(&reels, other, 0.0, 1).is_empty());
        let files: Vec<_> = lock(&reels.reels)
            .iter()
            .map(|r| r.scratch.0.clone())
            .collect();
        reels.close();
        assert!(files.iter().all(|f| !f.exists()));
    }

    #[test]
    fn the_maker_waits_for_its_viewer() {
        if !installed() {
            return;
        }
        let reels = Reels::default();
        let id = reels.start("a", scene(&made_up(400)), 0.0);
        drain(&reels, id, 0.0, 1);
        let size = || lock(&lock(&reels.reels)[0].progress).written;
        // کامپیوتر شلوغ دیرتر به آن‌جا می‌رسد.
        let within = |seconds: u64, done: &dyn Fn(u64) -> bool| {
            let began = Instant::now();
            while began.elapsed() < Duration::from_secs(seconds) {
                let last = size();
                thread::sleep(Duration::from_millis(1000));
                if done(last) {
                    return true;
                }
            }
            false
        };
        assert!(within(30, &|last| size() == last), "it never waits");
        let before = size();
        reels.read(id, 0, 100.0);
        assert!(within(30, &|_| size() > before), "it never goes on");
    }

    #[test]
    fn a_broken_file_gives_no_picture() {
        if !installed() {
            return;
        }
        let reels = Reels::default();
        let id = reels.start("a", scene("/nowhere/film.mkv"), 0.0);
        let began = Instant::now();
        assert!(reels.read(id, 0, 0.0).is_none());
        assert!(began.elapsed() < Duration::from_secs(2));
    }
}
