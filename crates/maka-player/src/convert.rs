//! تبدیل زندهٔ فیلم برای تلویزیونی که خود فایل را نمی‌شناسد.
//!
//! یک نمونهٔ جدا از mpv فیلم را از ثانیهٔ خواسته‌شده با H.264 و AC-3 در MPEG-TS می‌نویسد.
//! خروجی به‌جای فایل به یک اتصال داخل همین کامپیوتر می‌رود و در حافظه‌ای محدود می‌ماند؛
//! پر که شد، سازنده خودش می‌ایستد. پس فیلم دوساعته هم جایی روی دیسک نمی‌گیرد.

use std::collections::VecDeque;
use std::io::Read;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::analysis::{Heard, Reader};

/// سازنده بیش از این از تلویزیون جلو نمی‌افتد.
const AHEAD: usize = 48 * 1024 * 1024;
/// تلویزیون گاهی چند بار از اول شروع به خواندن می‌کند؛ این مقدار پشت سرش می‌ماند.
const BEHIND: usize = 32 * 1024 * 1024;
const PIECE: usize = 128 * 1024;
const PATIENCE: Duration = Duration::from_secs(2);
/// کندی فقط بعد از این مدت کار واقعی معلوم می‌شود.
const TRIAL: Duration = Duration::from_secs(12);
/// کمتر از این، تصویر روی تلویزیون می‌ایستد.
const SLOWEST: f64 = 1.05;

/// آنچه باید تبدیل شود
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub file: String,
    pub start: f64,
    pub height: u32,
    /// صدای داخل فیلم یا فایلی جدا؛ `None` یعنی فیلم صدا ندارد.
    pub sound: Option<Side>,
    /// زیرنویسی که روی خود تصویر نوشته می‌شود
    pub subtitle: Option<Side>,
    /// گزینه‌های ظاهر و زمان زیرنویس برای mpv
    pub look: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Side {
    /// شمارهٔ ترک در خود فیلم
    Inside(i64),
    File(String),
}

/// با رها شدن آخرین نسخه، ساختن هم تمام می‌شود.
pub struct Conversion(Arc<Shared>);

struct Shared {
    store: Mutex<Store>,
    changed: Condvar,
    stop: AtomicBool,
}

#[derive(Default)]
struct Store {
    bytes: VecDeque<u8>,
    /// جای اولین بایت حافظه در کل فیلم
    first: u64,
    /// دورترین بایتی که تلویزیون گرفته است
    read: u64,
    ended: bool,
    /// زمانی که سازنده برای خالی شدن حافظه صبر کرده است
    waited: Duration,
    slow: bool,
}

impl Store {
    fn last(&self) -> u64 {
        self.first + self.bytes.len() as u64
    }

    fn is_full(&self) -> bool {
        self.last().saturating_sub(self.read) > AHEAD as u64
    }

    fn add(&mut self, piece: &[u8]) {
        self.bytes.extend(piece);
        let keep = self.read.saturating_sub(BEHIND as u64);
        let old = keep.saturating_sub(self.first).min(self.bytes.len() as u64);
        self.bytes.drain(..old as usize);
        self.first += old;
    }

    fn piece(&self, from: u64) -> Option<Vec<u8>> {
        let skip = usize::try_from(from.checked_sub(self.first)?).ok()?;
        let left = self.bytes.len().checked_sub(skip)?;
        let range = skip..skip + left.min(PIECE);
        Some(self.bytes.range(range).copied().collect())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Conversion {
    pub fn start(order: Order) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared {
            store: Mutex::default(),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let keeper = shared.clone();
        thread::spawn(move || {
            keeper.keep(&listener);
            lock(&keeper.store).ended = true;
            keeper.changed.notify_all();
        });
        let maker = shared.clone();
        thread::spawn(move || {
            if let Err(reason) = maker.make(&order, port) {
                eprintln!("convert: {reason}");
                maker.leave();
            }
            // اگر سازنده هیچ‌وقت وصل نشده باشد، نگهبان با این اتصال آزاد می‌شود.
            let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, port));
        });
        Ok(Self(shared))
    }

    /// خواننده‌ای برای نخ‌های دیگر: بایت‌های از `from` به بعد. خالی یعنی هنوز آماده نیست و
    /// `None` یعنی تمام شده یا این‌قدر قدیمی است که دیگر در حافظه نیست.
    pub fn reader(&self) -> impl Fn(u64) -> Option<Vec<u8>> + Send + Sync + 'static {
        let shared = Arc::downgrade(&self.0);
        move |from| shared.upgrade()?.read(from)
    }

    /// این کامپیوتر به این اندازه از تصویر نمی‌رسد.
    pub fn is_slow(&self) -> bool {
        lock(&self.0.store).slow
    }
}

impl Drop for Conversion {
    fn drop(&mut self) {
        self.0.leave();
    }
}

impl Shared {
    fn leave(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.changed.notify_all();
    }

    fn is_over(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn read(&self, from: u64) -> Option<Vec<u8>> {
        let mut store = lock(&self.store);
        let deadline = Instant::now() + PATIENCE;
        loop {
            if self.is_over() {
                return None;
            }
            let piece = store.piece(from)?;
            if !piece.is_empty() {
                store.read = store.read.max(from + piece.len() as u64);
                self.changed.notify_all();
                return Some(piece);
            }
            if store.ended {
                return None;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Some(piece);
            }
            store = self
                .changed
                .wait_timeout(store, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// برداشتن خروجی سازنده و نگه داشتن آن برای تلویزیون
    fn keep(&self, listener: &TcpListener) {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        let mut piece = vec![0; PIECE];
        while !self.is_over() {
            match stream.read(&mut piece) {
                Ok(0) => return,
                Ok(read) => {
                    let mut store = lock(&self.store);
                    store.add(&piece[..read]);
                    self.changed.notify_all();
                    let began = Instant::now();
                    while store.is_full() && !self.is_over() {
                        store = self
                            .changed
                            .wait_timeout(store, Duration::from_millis(200))
                            .unwrap_or_else(PoisonError::into_inner)
                            .0;
                    }
                    store.waited += began.elapsed();
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock
                            | std::io::ErrorKind::TimedOut
                            | std::io::ErrorKind::Interrupted
                    ) => {}
                Err(_) => return,
            }
        }
    }

    fn make(&self, order: &Order, port: u16) -> Result<(), String> {
        let target = format!("tcp://127.0.0.1:{port}");
        let start = order.start.to_string();
        let height = order.height;
        // `limited` یعنی همان بازهٔ رنگی که هر تلویزیونی انتظار دارد.
        let shape =
            format!("lavfi=[scale=-2:trunc(min({height}\\,ih)/2)*2:flags=bilinear],format=yuv420p");
        let rate = if height > 720 { "14000k" } else { "7000k" };
        let encoder =
            format!("preset=veryfast,crf=20,maxrate={rate},bufsize={rate},profile=high,g=48,bf=0");
        let track = |side: &Option<Side>| match side {
            Some(Side::Inside(id)) => id.to_string(),
            Some(Side::File(_)) => "auto".to_owned(),
            None => "no".to_owned(),
        };
        let (sound, subtitle) = (track(&order.sound), track(&order.subtitle));
        let mut options = vec![
            ("o", target.as_str()),
            ("of", "mpegts"),
            ("ovc", "libx264"),
            ("ovcopts", &encoder),
            ("oac", "ac3"),
            ("oacopts", "b=448k"),
            ("audio-samplerate", "48000"),
            ("vf", &shape),
            ("aid", &sound),
            ("sid", &subtitle),
            ("hwdec", "auto-copy-safe"),
            ("hr-seek", "yes"),
            ("start", &start),
        ];
        options.extend(order.look.iter().map(|(n, v)| (n.as_str(), v.as_str())));
        let reader = Reader::new(&options)?;
        reader.observe(c"time-pos")?;
        // فایل جدا به فهرست اضافه می‌شود تا علامت‌های داخل مسیرش جداکننده حساب نشوند.
        for (list, side) in [
            ("audio-files", &order.sound),
            ("sub-files", &order.subtitle),
        ] {
            if let Some(Side::File(file)) = side {
                reader.command(&["change-list", list, "append", file])?;
            }
        }
        reader.open(Path::new(&order.file))?;
        let (mut at, mut began) = (order.start, None);
        while !self.is_over() {
            match reader.listen(0.1, &mut at) {
                Heard::Ended => return Ok(()),
                Heard::Failed(reason) => return Err(reason),
                Heard::Shown if began.is_none() => began = Some((Instant::now(), at)),
                _ => {}
            }
            if let Some((when, from)) = began {
                let mut store = lock(&self.store);
                let worked = when.elapsed().saturating_sub(store.waited);
                store.slow = worked > TRIAL && at - from < worked.as_secs_f64() * SLOWEST;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed() -> bool {
        let found = crate::sys::Api::load().is_ok();
        if !found {
            eprintln!("libmpv is not installed; skipped");
        }
        found
    }

    fn order(seconds: u32) -> Order {
        Order {
            file: format!("av://lavfi:testsrc=size=640x360:rate=24:duration={seconds}"),
            start: 0.0,
            height: 720,
            sound: None,
            subtitle: None,
            look: Vec::new(),
        }
    }

    #[test]
    fn only_a_window_around_the_reader_stays_in_memory() {
        let mut store = Store::default();
        let piece = vec![7; 1024 * 1024];
        for _ in 0..=48 {
            store.add(&piece);
        }
        assert!(store.is_full());
        store.read = 40 * 1024 * 1024;
        store.add(&[1, 2, 3]);
        assert_eq!(store.first, 8 * 1024 * 1024);
        assert!(!store.is_full());
        assert!(store.piece(0).is_none());
        assert_eq!(store.piece(store.last() - 3), Some(vec![1, 2, 3]));
        assert_eq!(store.piece(store.last()), Some(vec![]));
        assert!(store.piece(store.last() + 1).is_none());
    }

    #[test]
    fn a_film_becomes_a_transport_stream_that_can_be_read_again() {
        if !installed() {
            return;
        }
        let conversion = Conversion::start(order(4)).unwrap();
        let read = conversion.reader();
        let mut all = Vec::new();
        let began = Instant::now();
        while let Some(piece) = read(all.len() as u64) {
            all.extend(piece);
            assert!(began.elapsed() < Duration::from_secs(20));
        }
        assert!(all.len() > 188 * 100);
        assert!(all.chunks(188).all(|packet| packet[0] == 0x47));
        assert_eq!(read(0).unwrap()[..188], all[..188]);
        drop(conversion);
        assert!(read(0).is_none());
    }

    /// `MAKA_CONVERT_TEST=<فیلم>,<صدا>,<زیرنویس>,<خروجی>`، برای دیدن نتیجه با چشم
    #[test]
    fn outside_sound_and_subtitle_are_written_in() {
        let Ok(files) = std::env::var("MAKA_CONVERT_TEST") else {
            return;
        };
        let files: Vec<_> = files.split(',').map(str::to_owned).collect();
        let conversion = Conversion::start(Order {
            file: files[0].clone(),
            start: 2.0,
            height: 720,
            sound: Some(Side::File(files[1].clone())),
            subtitle: Some(Side::File(files[2].clone())),
            look: vec![("sub-color".into(), "#ffe14d".into())],
        })
        .unwrap();
        let (read, mut all) = (conversion.reader(), Vec::new());
        while let Some(piece) = read(all.len() as u64) {
            all.extend(piece);
        }
        std::fs::write(&files[3], all).unwrap();
    }

    #[test]
    fn a_broken_file_ends_at_once() {
        if !installed() {
            return;
        }
        let mut broken = order(1);
        broken.file = "/nowhere/film.mkv".into();
        let conversion = Conversion::start(broken).unwrap();
        let began = Instant::now();
        assert!(conversion.reader()(0).is_none());
        assert!(began.elapsed() < Duration::from_secs(2));
    }
}
