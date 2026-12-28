//! یک تلویزیون در حال پخش: فرمان‌ها را به ترتیب می‌فرستد و گهگاه حالش را می‌پرسد.
//!
//! همهٔ گفت‌وگو با تلویزیون در یک نخ جداست، چون جواب بعضی‌ها چند ثانیه طول می‌کشد.

use std::io;
use std::net::{Ipv4Addr, UdpSocket};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::control::{Control, Fault, Transport};
use crate::find::Tv;
use crate::serve::{Body, Good, Pour, Shop};
use crate::words::{clock, escape};

const ASK_EVERY: Duration = Duration::from_secs(1);
/// یک در چند بار پرسیدن حال، بلندی صدا هم پرسیده می‌شود.
const VOLUME_EVERY: u32 = 5;
/// سامسونگ اگر نزدیک آخر فیلم جای پخش را بپرسند چند ثانیه از جواب دادن می‌افتد.
const TAIL: f64 = 4.0;
/// بعد از پرش، تلویزیون تا این مدت شاید هنوز جای قبلی را بگوید.
const LANDING: Duration = Duration::from_secs(5);
const NEAR: f64 = 6.0;
const START_PATIENCE: Duration = Duration::from_secs(30);
/// تلویزیونی که فرمان پخش را پذیرفته ولی ایستاده، بعد از این دوباره فرمان می‌گیرد.
const START_AGAIN: Duration = Duration::from_secs(4);
const STARTS: u32 = 3;
const SILENT: u32 = 6;

const WHOLE: &str = "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000";
const CONVERTED: &str =
    "DLNA.ORG_OP=00;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000";
const CAPTIONS: &str = "DLNA.ORG_OP=00;DLNA.ORG_CI=0";

pub enum Source {
    /// خود فایل و نوع آن
    File(PathBuf, String),
    /// جریانی که از ثانیهٔ `from` فیلم ساخته می‌شود (MPEG-TS)
    Live { pour: Pour, from: f64 },
}

/// چیزی که باید روی تلویزیون دیده شود
pub struct Reel {
    pub title: String,
    pub source: Source,
    /// متن زیرنویس به شکل SRT
    pub subtitle: Option<String>,
    pub duration: f64,
    /// جایی از فیلم که پخش از آن شروع می‌شود
    pub at: f64,
    pub playing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// فیلم فرستاده شده و هنوز دیده نمی‌شود
    Preparing,
    Playing,
    Paused,
    /// منتظر رسیدن ادامهٔ فیلم
    Buffering,
    /// تلویزیون خودش ایستاده: فیلم تمام شده یا کسی با کنترل تلویزیون بسته است
    Ended,
    /// تلویزیون این فیلم را نپذیرفت
    Refused,
    /// تلویزیون دیگر جواب نمی‌دهد
    Lost,
}

#[derive(Debug, Clone)]
pub struct Status {
    /// چندمین فیلمی که فرستاده شده است
    pub round: u64,
    pub phase: Phase,
    /// جای فیلم در لحظهٔ `when`
    at: f64,
    when: Instant,
    pub volume: Option<u8>,
    pub muted: bool,
}

impl Status {
    /// جای فیلم در همین لحظه
    pub fn now(&self) -> f64 {
        if self.phase == Phase::Playing {
            self.at + self.when.elapsed().as_secs_f64()
        } else {
            self.at
        }
    }
}

enum Order {
    Show(Box<Reel>),
    Play,
    Pause,
    Seek(f64),
    Volume(u8),
    Mute(bool),
}

/// با رها شدن، پخش روی تلویزیون هم متوقف می‌شود.
pub struct Screen {
    pub tv: Tv,
    orders: Option<Sender<Order>>,
    status: Arc<Mutex<Status>>,
    round: u64,
    worker: Option<JoinHandle<()>>,
    formats: Arc<Mutex<Option<Vec<String>>>>,
}

/// نشانی این کامپیوتر در همان شبکه‌ای که تلویزیون هست
fn own_address(tv: Ipv4Addr) -> io::Result<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    // فقط مسیر انتخاب می‌شود؛ چیزی فرستاده نمی‌شود.
    socket.connect((tv, 9))?;
    match socket.local_addr()?.ip() {
        std::net::IpAddr::V4(ip) => Ok(ip),
        std::net::IpAddr::V6(_) => Err(io::ErrorKind::AddrNotAvailable.into()),
    }
}

impl Screen {
    pub fn start(tv: Tv) -> io::Result<Self> {
        let shop = Shop::open(own_address(tv.address)?, tv.address)?;
        let status = Arc::new(Mutex::new(Status {
            round: 0,
            phase: Phase::Preparing,
            at: 0.0,
            when: Instant::now(),
            volume: None,
            muted: false,
        }));
        let formats = Arc::new(Mutex::new(None));
        let (orders, inbox) = channel();
        let mut worker = Worker {
            samsung: tv.is_samsung(),
            control: Control::new(tv.clone()),
            shop,
            status: status.clone(),
            show: None,
            silences: 0,
            asked: 0,
        };
        let known = formats.clone();
        let worker = thread::spawn(move || {
            let kinds = worker.control.formats();
            *known.lock().unwrap_or_else(PoisonError::into_inner) = Some(kinds);
            worker.work(&inbox);
        });
        Ok(Self {
            tv,
            orders: Some(orders),
            status,
            round: 0,
            worker: Some(worker),
            formats,
        })
    }

    /// نوع فایل‌هایی که تلویزیون می‌شناسد؛ `None` یعنی هنوز جواب نداده است.
    pub fn formats(&self) -> Option<Vec<String>> {
        let formats = self.formats.lock();
        formats.unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn status(&self) -> Status {
        let status = self.status.lock();
        status.unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn show(&mut self, reel: Reel) -> u64 {
        self.round += 1;
        {
            let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
            status.round = self.round;
            status.phase = Phase::Preparing;
            status.at = reel.at;
        }
        self.order(Order::Show(Box::new(reel)));
        self.round
    }

    pub fn play(&self) {
        self.order(Order::Play);
    }

    pub fn pause(&self) {
        self.order(Order::Pause);
    }

    /// `to` ثانیه‌ای از خود فیلم است.
    pub fn seek(&self, to: f64) {
        self.order(Order::Seek(to));
    }

    pub fn set_volume(&self, volume: u8) {
        self.order(Order::Volume(volume));
    }

    pub fn set_muted(&self, muted: bool) {
        self.order(Order::Mute(muted));
    }

    fn order(&self, order: Order) {
        if let Some(orders) = &self.orders {
            let _ = orders.send(order);
        }
    }

    /// منتظر ماندن تا تلویزیون فرمان ایست را بگیرد؛ هنگام بسته شدن برنامه لازم است.
    pub fn close(mut self) {
        self.orders = None;
        let deadline = Instant::now() + Duration::from_secs(2);
        while let Some(worker) = &self.worker
            && !worker.is_finished()
            && Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// فیلمی که الان روی تلویزیون است
struct Show {
    url: String,
    about: String,
    /// ثانیه‌ای از فیلم که صفر تلویزیون است
    from: f64,
    duration: f64,
    playing: bool,
    since: Instant,
    /// آخرین فرمان پخش
    told: Instant,
    starts: u32,
    started: bool,
    stops: u32,
    /// جایی که خواسته‌ایم و هنوز نرسیده
    aim: Option<(f64, Instant)>,
    /// پرشی که باید بعد از دیده شدن فیلم فرستاده شود
    later: Option<f64>,
    /// جریان زنده جابه‌جا نمی‌شود.
    fixed: bool,
}

struct Worker {
    control: Control,
    samsung: bool,
    shop: Shop,
    status: Arc<Mutex<Status>>,
    show: Option<Show>,
    silences: u32,
    asked: u32,
}

impl Worker {
    fn work(&mut self, inbox: &Receiver<Order>) {
        let mut next = Instant::now() + ASK_EVERY;
        loop {
            match inbox.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(order) => {
                    let mut orders = vec![order];
                    orders.extend(inbox.try_iter());
                    for order in newest(orders) {
                        self.obey(order);
                    }
                    // بعد از هر فرمان کمی به تلویزیون فرصت داده می‌شود.
                    next = Instant::now() + ASK_EVERY / 2;
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.ask();
                    next = Instant::now() + ASK_EVERY;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    if self.show.is_some() {
                        let _ = self.control.stop();
                    }
                    return;
                }
            }
        }
    }

    fn tell(&self, change: impl FnOnce(&mut Status)) {
        let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut status);
    }

    fn phase(&self, phase: Phase) {
        self.tell(|s| {
            if s.phase == Phase::Playing && phase != Phase::Playing {
                s.at += s.when.elapsed().as_secs_f64();
            }
            if s.phase != phase {
                s.when = Instant::now();
            }
            s.phase = phase;
        });
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Show(reel) => {
                if self.start(*reel).is_err() {
                    self.show = None;
                    self.phase(Phase::Refused);
                }
            }
            Order::Play | Order::Pause => {
                let playing = matches!(order, Order::Play);
                let Some(show) = &mut self.show else { return };
                show.playing = playing;
                if show.started {
                    let done = if playing {
                        self.control.play()
                    } else {
                        self.control.pause()
                    };
                    note("play", done);
                }
            }
            Order::Seek(to) => {
                let Some(show) = &mut self.show else { return };
                if show.fixed {
                    return;
                }
                if show.started {
                    show.aim = Some((to, Instant::now()));
                    let done = self.control.seek(&clock(to - show.from));
                    if done.is_err() {
                        show.aim = None;
                    }
                    note("seek", done);
                } else {
                    show.later = Some(to);
                }
                self.tell(|s| (s.at, s.when) = (to, Instant::now()));
            }
            Order::Volume(volume) => {
                self.tell(|s| s.volume = Some(volume));
                note("volume", self.control.set_volume(volume));
            }
            Order::Mute(muted) => {
                self.tell(|s| s.muted = muted);
                note("mute", self.control.set_muted(muted));
            }
        }
    }

    fn start(&mut self, reel: Reel) -> Result<(), ()> {
        self.shop.clear();
        if self.show.is_some() {
            let _ = self.control.stop();
        }
        let captions = reel.subtitle.map(|text| {
            self.shop.offer(
                "film.srt",
                Good {
                    body: Body::Text(text),
                    kind: "application/x-srt".into(),
                    features: CAPTIONS,
                    captions: None,
                },
            )
        });
        let captions = captions.transpose().map_err(drop)?;
        let (body, kind, features, extension, from) = match reel.source {
            Source::File(path, kind) => {
                let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("mkv");
                let extension = extension.to_ascii_lowercase();
                (Body::File(path), kind, WHOLE, extension, 0.0)
            }
            Source::Live { pour, from } => {
                let kind = "video/mpeg".to_owned();
                (Body::Live(pour), kind, CONVERTED, "ts".into(), from)
            }
        };
        let fixed = matches!(body, Body::Live(_));
        let good = Good {
            body,
            kind: kind.clone(),
            features,
            captions: captions.clone(),
        };
        let url = self.shop.offer(&format!("film.{extension}"), good);
        let url = url.map_err(drop)?;
        let about = about(&About {
            title: &reel.title,
            url: &url,
            kind: &kind,
            features,
            duration: reel.duration - from,
            captions: captions.as_deref(),
            samsung: self.samsung,
        });
        let now = Instant::now();
        let mut show = Show {
            url,
            about,
            from,
            duration: reel.duration,
            playing: reel.playing,
            since: now,
            told: now,
            starts: 0,
            started: false,
            stops: 0,
            aim: None,
            later: (!fixed && reel.at > 2.0).then_some(reel.at),
            fixed,
        };
        self.silences = 0;
        self.begin(&mut show)?;
        self.show = Some(show);
        Ok(())
    }

    /// فرستادن نشانی و فرمان پخش؛ تلویزیونی که مشغول است کمی بعد دوباره می‌شنود.
    fn begin(&self, show: &mut Show) -> Result<(), ()> {
        show.starts += 1;
        show.told = Instant::now();
        for step in [true, false] {
            let mut tries = 0;
            loop {
                let done = if step {
                    self.control.show(&show.url, &show.about)
                } else {
                    self.control.play()
                };
                match done {
                    Ok(()) => break,
                    Err(Fault::Refused(701 | 705) | Fault::Silent) if tries < 4 => {
                        tries += 1;
                        thread::sleep(Duration::from_millis(700));
                    }
                    Err(fault) => {
                        eprintln!("tv: start: {fault:?}");
                        return Err(());
                    }
                }
            }
        }
        Ok(())
    }

    fn ask(&mut self) {
        let Some(mut show) = self.show.take() else {
            return;
        };
        if self.follow(&mut show) {
            self.show = Some(show);
        }
    }

    /// پرسیدن حال تلویزیون؛ `false` یعنی پخش این فیلم تمام شده است.
    fn follow(&mut self, show: &mut Show) -> bool {
        let state = match self.control.state() {
            Ok(state) => state,
            Err(fault) => {
                self.silences += 1;
                if self.silences >= SILENT {
                    eprintln!("tv: lost: {fault:?}");
                    self.phase(Phase::Lost);
                    return false;
                }
                return true;
            }
        };
        self.silences = 0;
        if !show.started && show.since.elapsed() > START_PATIENCE {
            self.phase(Phase::Refused);
            return false;
        }
        match state {
            (Transport::Stopped, broken) => return self.stopped(show, broken),
            (Transport::Busy, _) => {
                show.stops = 0;
                self.phase(if show.started {
                    Phase::Buffering
                } else {
                    Phase::Preparing
                });
            }
            (Transport::Playing, _) => {
                show.stops = 0;
                if !show.started {
                    self.started(show);
                    return true;
                }
                self.measure(show);
                self.phase(Phase::Playing);
            }
            (Transport::Paused, _) => {
                show.stops = 0;
                self.phase(Phase::Paused);
                self.measure(show);
            }
        }
        self.asked += 1;
        if self.asked % VOLUME_EVERY == 1
            && let Ok(Some((volume, muted))) = self.control.volume()
        {
            self.tell(|s| (s.volume, s.muted) = (Some(volume), muted));
        }
        true
    }

    fn started(&mut self, show: &mut Show) {
        show.started = true;
        // پیش از پخش، بیشتر تلویزیون‌ها پرش را نمی‌پذیرند.
        if let Some(to) = show.later.take() {
            let done = self.control.seek(&clock(to - show.from));
            if done.is_ok() {
                show.aim = Some((to, Instant::now()));
            }
            note("seek", done);
        }
        if !show.playing {
            note("pause", self.control.pause());
        }
    }

    fn stopped(&mut self, show: &mut Show, broken: bool) -> bool {
        if show.started {
            // وسط پرش هم بعضی‌ها یک لحظه «ایستاده» می‌گویند.
            show.stops += 1;
            if show.stops < 3 {
                return true;
            }
            self.phase(Phase::Ended);
            return false;
        }
        if broken || show.starts >= STARTS && show.told.elapsed() > START_AGAIN {
            self.phase(Phase::Refused);
            return false;
        }
        if show.told.elapsed() > START_AGAIN && self.begin(show).is_err() {
            self.phase(Phase::Refused);
            return false;
        }
        true
    }

    fn measure(&self, show: &mut Show) {
        let known = {
            let status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
            status.now()
        };
        if show.duration > 0.0 && known > show.duration - TAIL {
            return;
        }
        let Ok(Some(at)) = self.control.position() else {
            return;
        };
        // تلویزیون کسر ثانیه را نمی‌گوید؛ میانهٔ آن کمترین خطا را دارد.
        let at = show.from + at + if at.fract() == 0.0 { 0.5 } else { 0.0 };
        if let Some((to, since)) = show.aim {
            if (at - to).abs() > NEAR && since.elapsed() < LANDING {
                return;
            }
            show.aim = None;
        }
        self.tell(|s| (s.at, s.when) = (at, Instant::now()));
    }
}

fn note(what: &str, done: Result<(), Fault>) {
    if let Err(fault) = done {
        eprintln!("tv: {what}: {fault:?}");
    }
}

/// از هر نوع فرمان فقط آخری مهم است و فیلم تازه همهٔ فرمان‌های پیش از خودش را باطل می‌کند.
fn newest(orders: Vec<Order>) -> Vec<Order> {
    let shown = orders.iter().rposition(|o| matches!(o, Order::Show(..)));
    let sort = |order: &Order| match order {
        Order::Show(..) => 0,
        Order::Play | Order::Pause => 1,
        Order::Seek(_) => 2,
        Order::Volume(_) => 3,
        Order::Mute(_) => 4,
    };
    let kinds: Vec<_> = orders.iter().map(sort).collect();
    orders
        .into_iter()
        .enumerate()
        .filter(|(i, order)| {
            let late = kinds[i + 1..].contains(&kinds[*i]);
            let past = shown.is_some_and(|shown| *i < shown)
                && matches!(order, Order::Play | Order::Pause | Order::Seek(_));
            !late && !past
        })
        .map(|(_, order)| order)
        .collect()
}

struct About<'a> {
    title: &'a str,
    url: &'a str,
    kind: &'a str,
    features: &'a str,
    duration: f64,
    captions: Option<&'a str>,
    samsung: bool,
}

/// معرفی فیلم به زبان DIDL-Lite
fn about(film: &About) -> String {
    let (url, title) = (escape(film.url), escape(film.title));
    let duration = if film.duration > 0.0 {
        format!(" duration=\"{}\"", clock(film.duration))
    } else {
        String::new()
    };
    let (mut captions, mut beside) = (String::new(), String::new());
    if let Some(file) = film.captions.map(escape) {
        captions = format!(
            "<sec:CaptionInfo sec:type=\"srt\">{file}</sec:CaptionInfo>\
             <sec:CaptionInfoEx sec:type=\"srt\">{file}</sec:CaptionInfoEx>\
             <res protocolInfo=\"http-get:*:text/srt:*\">{file}</res>"
        );
        // ال‌جی و پاناسونیک نشانی زیرنویس را کنار خود فیلم می‌خواهند.
        if !film.samsung {
            beside = format!(
                " xmlns:pv=\"http://www.pv.com/pvns/\" pv:subtitleFileType=\"SRT\" pv:subtitleFileUri=\"{file}\""
            );
        }
    }
    format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:sec=\"http://www.sec.co.kr/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\">\
         <item id=\"1\" parentID=\"0\" restricted=\"1\"><dc:title>{title}</dc:title>\
         <upnp:class>object.item.videoItem.movie</upnp:class>\
         <res protocolInfo=\"http-get:*:{}:{}\"{duration}{beside}>{url}</res>{captions}\
         </item></DIDL-Lite>",
        film.kind, film.features
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film(samsung: bool) -> String {
        about(&About {
            title: "Tom & Jerry <1>",
            url: "http://192.168.1.5:1/a/film.mkv",
            kind: "video/x-mkv",
            features: WHOLE,
            duration: 3_661.0,
            captions: Some("http://192.168.1.5:1/b/film.srt"),
            samsung,
        })
    }

    #[test]
    fn the_film_is_described_with_its_subtitle() {
        for samsung in [true, false] {
            let text = film(samsung);
            let document = roxmltree::Document::parse(&text).unwrap();
            let find = |name| {
                let mut all = document.descendants();
                all.find(|n| n.tag_name().name() == name).unwrap()
            };
            assert_eq!(find("title").text(), Some("Tom & Jerry <1>"));
            assert_eq!(find("res").attribute("duration"), Some("1:01:01"));
            assert!(find("CaptionInfoEx").text().unwrap().ends_with(".srt"));
            assert_eq!(text.contains("pv:subtitleFileUri"), !samsung);
        }
    }

    #[test]
    fn hurried_orders_become_one() {
        let short = |orders| -> String {
            let name = |o: &Order| match o {
                Order::Show(..) => 'f',
                Order::Play => 'p',
                Order::Pause => 's',
                Order::Seek(to) => char::from(b'0' + *to as u8),
                Order::Volume(_) => 'v',
                Order::Mute(_) => 'm',
            };
            newest(orders).iter().map(name).collect()
        };
        use Order::{Pause, Play, Seek, Volume};
        let show = || {
            Order::Show(Box::new(Reel {
                title: String::new(),
                source: Source::File("a".into(), String::new()),
                subtitle: None,
                duration: 0.0,
                at: 0.0,
                playing: true,
            }))
        };
        assert_eq!(short(vec![Seek(1.0), Seek(2.0), Pause, Play]), "2p");
        assert_eq!(short(vec![Seek(1.0), Volume(3), show(), Pause]), "vfs");
        assert_eq!(short(vec![show(), Seek(4.0), show()]), "f");
    }
}
