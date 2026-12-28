//! تلویزیون به‌جای پردهٔ فیلم.
//!
//! فیلم روی کامپیوتر هم بی‌صدا جلو می‌رود و تلویزیون دنبال آن است: هر توقف، پرش یا عوض
//! کردن زبان، از هر راهی که باشد (کیبورد، موس، گوشی)، به تلویزیون فرستاده می‌شود و اگر کسی
//! با کنترل خود تلویزیون فیلم را نگه دارد، این‌جا هم می‌ایستد.

use std::cell::{Cell, RefCell};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use maka_core::{PlaybackState, WindowId};
use maka_player::{Conversion, Order, Player, Side, Track, TrackKind};
use maka_subtitle::{Line, to_srt};
use maka_tv::{Film, Phase, Reel, Screen, Source, Tv, Why, look, plays};
use slint::{ModelRc, Timer, TimerMode, VecModel};

use crate::app::{self, change_settings, settings};
use crate::labels::{is_picture, persian};
use crate::look;
use crate::web::is_web;
use crate::window::{Panel, PlayerWindow, TvEntry};

const TICK: Duration = Duration::from_millis(200);
/// چند تغییر پشت سر هم (مثل جابه‌جا کردن زمان زیرنویس) یک بار فرستاده می‌شود.
const SETTLES: Duration = Duration::from_millis(900);
const SEEK_SETTLES: Duration = Duration::from_millis(400);
/// تلویزیون بعد از پرش یا توقف، حال تازه‌اش را با این تأخیر می‌گوید.
const ANSWER: Duration = Duration::from_secs(4);
const PAUSE_ANSWER: Duration = Duration::from_millis(2500);
/// جابه‌جایی کمتر از این، پیشرفت عادی فیلم است.
const JUMP: f64 = 1.2;
/// اختلاف قابل قبول با تلویزیون، که جایش را فقط به ثانیه می‌گوید
const DRIFT: f64 = 1.5;
const LINES_PATIENCE: Duration = Duration::from_secs(6);
/// ایستادن تلویزیون در این فاصله از آخر، یعنی فیلم تمام شده است.
const TAIL: f64 = 20.0;
const DELAY_MATTERS: f64 = 0.25;
const TALL: u32 = 1080;
const SHORT: u32 = 720;

#[derive(Default)]
struct State {
    found: Vec<Tv>,
    searching: bool,
    /// بعد از اولین جست‌وجو، فهرست خالی یعنی پیدا نشد.
    searched: bool,
    cast: Option<Cast>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// آنچه اگر عوض شود، فیلم باید از نو فرستاده شود
#[derive(Debug, Clone, PartialEq)]
struct Key {
    generation: u64,
    audio: Option<Side>,
    subtitle: Option<Side>,
    delay: i64,
    burn: bool,
    height: Option<u32>,
}

struct Cast {
    window: WindowId,
    screen: Screen,
    /// پیش از فرستادن، کامپیوتر بی‌صدا بوده است.
    was_muted: bool,
    sent: Option<Key>,
    round: u64,
    /// گرد فعلی به آخر رسیده و پاسخش داده شده است.
    done: u64,
    conversion: Option<Conversion>,
    /// فیلمی که تلویزیون خود فایلش را نپذیرفته است
    refused: Option<u64>,
    height: u32,
    wanted: Option<(Key, Instant)>,
    /// از کی منتظر خوانده شدن جمله‌های زیرنویس هستیم
    reading: Option<Instant>,
    shown: bool,
    track: Local,
    seek: Option<(f64, Instant)>,
    /// تا این لحظه به گفتهٔ تلویزیون دربارهٔ جای فیلم اعتماد نمی‌شود.
    place_after: Instant,
    pause_after: Instant,
    own_until: Instant,
    note: String,
    _timer: Timer,
}

/// فیلم روی کامپیوتر، همان‌طور که بار قبل دیده شد
#[derive(Debug, Clone, Copy)]
struct Local {
    at: f64,
    playing: bool,
    speed: f64,
    when: Instant,
}

impl Local {
    /// آیا بیننده فیلم را جابه‌جا کرده است؟ عقب ماندن ساده، کندی کامپیوتر است.
    fn moved(&self, at: f64, now: Instant) -> bool {
        let passed = now.duration_since(self.when).as_secs_f64() * self.speed;
        let ahead = self.at + if self.playing { passed } else { 0.0 };
        at > ahead + JUMP || at < self.at - 0.5
    }
}

/// بخشی از پنجره که به تلویزیون مربوط است
#[derive(Default)]
pub struct OnTv {
    on: Cell<bool>,
    volume: Cell<Option<(u8, bool)>>,
}

impl OnTv {
    pub fn is_on(&self) -> bool {
        self.on.get()
    }

    /// بلندی و قطع بودن صدای تلویزیون، وقتی فیلم روی آن است
    pub fn volume(&self) -> Option<(u8, bool)> {
        self.volume.get().filter(|_| self.on.get())
    }
}

fn with_cast<T>(f: impl FnOnce(&mut Cast) -> T) -> Option<T> {
    STATE.with_borrow_mut(|state| state.cast.as_mut().map(f))
}

pub fn set_volume(volume: f64) {
    with_cast(|cast| {
        cast.screen
            .set_volume(volume.clamp(0.0, 100.0).round() as u8)
    });
}

pub fn set_muted(muted: bool) {
    with_cast(|cast| cast.screen.set_muted(muted));
}

/// گشتن دنبال تلویزیون‌های روشن خانه
pub fn search() {
    if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.searching, true)) {
        return;
    }
    show();
    std::thread::spawn(|| {
        let hosts = maka_remote::look_around();
        let real: Vec<_> = hosts.iter().filter(|h| !h.made_up).map(|h| h.ip).collect();
        let all: Vec<_> = hosts.iter().map(|h| h.ip).collect();
        // اگر کارت‌های شبکه شناخته نشدند، خود سیستم‌عامل راه را انتخاب کند.
        let any = [Ipv4Addr::UNSPECIFIED];
        let from = [&real[..], &all, &any].into_iter().find(|f| !f.is_empty());
        let found = look(from.unwrap_or(&any));
        let _ = slint::invoke_from_event_loop(move || {
            STATE.with_borrow_mut(|state| {
                state.searching = false;
                state.searched = true;
                state.found = found;
            });
            show();
        });
    });
}

/// فرستادن فیلم این پنجره به تلویزیون انتخاب‌شده
pub fn choose(window: &Rc<PlayerWindow>, index: i32) {
    let tv = STATE.with_borrow(|state| {
        let index = usize::try_from(index).ok()?;
        state.found.get(index).cloned()
    });
    let Some(tv) = tv else { return };
    if window.is_empty() {
        window.notify("اول یک فیلم باز کنید، بعد تلویزیون را انتخاب کنید.");
        return;
    }
    if is_web(&window.address.borrow()) {
        window.notify("فعلاً فقط فیلم‌های روی کامپیوتر به تلویزیون می‌روند، نه فیلم وب.");
        return;
    }
    let same = with_cast(|c| c.window == window.id && c.screen.tv.id == tv.id);
    if same == Some(true) {
        return;
    }
    leave(true);
    let name = tv.name.clone();
    let screen = match Screen::start(tv) {
        Ok(screen) => screen,
        Err(e) => {
            eprintln!("tv: {e}");
            window.notify(&format!("به «{name}» وصل نشدم. شبکهٔ خانه را ببینید."));
            return;
        }
    };
    let Some(player) = &window.player else { return };
    window.end_replay();
    let status = player.status();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, TICK, tick);
    let now = Instant::now();
    window.tv.on.set(true);
    window.tv.volume.set(None);
    window.run(|p| {
        p.set_speed(1.0)?;
        p.set_muted(true)?;
        p.play()
    });
    STATE.with_borrow_mut(|state| {
        state.cast = Some(Cast {
            window: window.id,
            screen,
            was_muted: status.muted,
            sent: None,
            round: 0,
            done: 0,
            conversion: None,
            refused: None,
            height: TALL,
            wanted: None,
            reading: None,
            shown: false,
            track: Local {
                at: status.position,
                playing: true,
                speed: 1.0,
                when: now,
            },
            seek: None,
            place_after: now,
            pause_after: now,
            own_until: now + PAUSE_ANSWER,
            note: "در حال وصل شدن".into(),
            _timer: timer,
        });
    });
    show();
}

/// برگشتن فیلم به کامپیوتر؛ `playing` یعنی همین‌جا ادامه پیدا کند.
pub fn leave(playing: bool) {
    let cast = STATE.with_borrow_mut(|state| state.cast.take());
    if let Some(cast) = cast {
        finish(cast, playing);
        show();
    }
}

fn finish(cast: Cast, playing: bool) {
    if let Some(window) = app::window(cast.window) {
        window.tv.on.set(false);
        window.run(|p| {
            p.set_speed(window.speed())?;
            p.set_muted(cast.was_muted)
        });
        if !playing && window.model().get_playing() {
            window.run(Player::toggle_pause);
        }
    }
}

/// پنجره‌ای که فیلمش روی تلویزیون بود بسته شده است.
pub fn window_closed(id: WindowId) {
    let ours = with_cast(|c| c.window == id) == Some(true);
    let cast = STATE.with_borrow_mut(|state| ours.then(|| state.cast.take()).flatten());
    if let Some(cast) = cast {
        cast.screen.close();
    }
}

/// پایان برنامه
pub fn stop() {
    if let Some(cast) = STATE.with_borrow_mut(|state| state.cast.take()) {
        cast.screen.close();
    }
}

pub fn toggle_burn() {
    change_settings(|s| s.tv_burn = !s.tv_burn);
}

pub fn toggle_convert() {
    change_settings(|s| s.tv_convert = !s.tv_convert);
}

fn tick() {
    let Some(mut cast) = STATE.with_borrow_mut(|state| state.cast.take()) else {
        return;
    };
    let after = match app::window(cast.window) {
        Some(window) => cast.follow(&window),
        None => After::Leave { playing: false },
    };
    match after {
        After::Stay => STATE.with_borrow_mut(|state| state.cast = Some(cast)),
        After::Leave { playing } => finish(cast, playing),
    }
    show();
}

enum After {
    Stay,
    Leave { playing: bool },
}

/// زیرنویسی که باید روی تلویزیون دیده شود
enum Words {
    None,
    Text(String),
    /// کامپیوتر روی تصویر می‌نویسد
    Draw,
    /// جمله‌ها هنوز خوانده نشده‌اند.
    Later,
}

impl Cast {
    fn follow(&mut self, window: &Rc<PlayerWindow>) -> After {
        let Some(player) = &window.player else {
            return After::Leave { playing: false };
        };
        let now = Instant::now();
        let status = player.status();
        let tv = self.screen.status();
        window.tv.volume.set(tv.volume.map(|v| (v, tv.muted)));
        // قابلیت‌های دیگر گاهی صدا یا سرعت را برمی‌گردانند.
        if !status.muted {
            window.run(|p| p.set_muted(true));
        }

        if self.sent.is_some() && tv.round == self.round && self.done != self.round {
            match tv.phase {
                Phase::Ended => {
                    self.done = self.round;
                    let end = status.state == PlaybackState::Ended
                        || status.duration > 0.0 && tv.now() > status.duration - TAIL;
                    if !end {
                        window.notify("پخش روی تلویزیون بسته شد و فیلم همین‌جا ایستاد.");
                        return After::Leave { playing: false };
                    }
                    if !window.play_next() {
                        window.notify("فیلم روی تلویزیون تمام شد.");
                        return After::Leave { playing: false };
                    }
                    return After::Stay;
                }
                Phase::Refused => {
                    self.done = self.round;
                    if self.conversion.is_some() {
                        window.notify(
                            "تلویزیون این فیلم را نپذیرفت. اگر روی صفحه‌اش اجازه خواسته، «Allow» را بزنید و دوباره بفرستید.",
                        );
                        return After::Leave { playing: false };
                    }
                    self.refused = Some(window.generation.get());
                    window.notify("تلویزیون خود فایل را نشناخت؛ کامپیوتر آن را تبدیل می‌کند.");
                }
                Phase::Lost => {
                    window.notify("تلویزیون دیگر جواب نمی‌دهد. فیلم را همین‌جا نگه داشتم.");
                    return After::Leave { playing: false };
                }
                _ => {}
            }
        }
        if self.height == TALL && self.conversion.as_ref().is_some_and(Conversion::is_slow) {
            self.height = SHORT;
            window.notify(&persian(
                "کامپیوتر به تبدیل با این کیفیت نمی‌رسد؛ با کیفیت 720 ادامه می‌دهم.",
            ));
        }

        self.watch_viewer(window, &status, now);
        self.send(window, &status, now);
        self.obey_tv(window, &status, &tv, now);
        self.note = self.describe(&tv.phase);
        After::Stay
    }

    /// کارهایی که بیننده با فیلم کرده، به تلویزیون هم گفته می‌شود.
    fn watch_viewer(&mut self, window: &PlayerWindow, status: &maka_player::Status, now: Instant) {
        let playing = status.state == PlaybackState::Playing;
        let ended = status.state == PlaybackState::Ended;
        if playing != self.track.playing && !ended && now > self.own_until {
            self.pause_after = now + PAUSE_ANSWER;
            if playing {
                self.screen.play();
            } else {
                self.screen.pause();
            }
        }
        let same_film = self
            .sent
            .as_ref()
            .is_some_and(|key| key.generation == window.generation.get());
        let jumping = window.player.as_ref().is_some_and(Player::is_jumping);
        if same_film && !jumping && !ended && self.track.moved(status.position, now) {
            self.seek = Some((status.position, now));
        }
        if !jumping {
            self.track = Local {
                at: status.position,
                playing: if now > self.own_until {
                    playing
                } else {
                    self.track.playing
                },
                speed: status.speed,
                when: now,
            };
        }
        if let Some((_, when)) = self.seek
            && now.duration_since(when) > SEEK_SETTLES
        {
            self.seek = None;
            self.place_after = now + ANSWER;
            if self.conversion.is_some() {
                // تبدیل فقط رو به جلو می‌رود؛ از جای تازه شروع می‌شود.
                self.sent = None;
                self.wanted = None;
            } else {
                self.screen.seek(status.position);
            }
        }
    }

    /// هماهنگ شدن با تلویزیون، وقتی فرمان تازه‌ای در راه نیست
    fn obey_tv(
        &mut self,
        window: &PlayerWindow,
        status: &maka_player::Status,
        tv: &maka_tv::Status,
        now: Instant,
    ) {
        if self.sent.is_none() || tv.round != self.round || self.seek.is_some() {
            return;
        }
        let running = match tv.phase {
            Phase::Playing => true,
            Phase::Paused => false,
            _ => return,
        };
        if !self.shown {
            self.shown = true;
            self.place_after = now + Duration::from_millis(1500);
            self.pause_after = now + PAUSE_ANSWER;
        }
        let playing = status.state == PlaybackState::Playing;
        let steady = matches!(status.state, PlaybackState::Playing | PlaybackState::Paused);
        if steady && playing != running && now > self.pause_after && now > self.own_until {
            window.run(Player::toggle_pause);
            self.track.playing = running;
            self.own_until = now + Duration::from_secs(1);
        }
        let at = tv.now();
        if steady && now > self.place_after && (at - status.position).abs() > DRIFT {
            window.run(|p| p.seek_exactly(at));
            self.track.at = at;
            self.track.when = now;
            self.place_after = now + ANSWER;
            self.seek = None;
        }
    }

    /// فرستادن فیلم، اگر تازه است یا چیزی در آن عوض شده
    fn send(&mut self, window: &Rc<PlayerWindow>, status: &maka_player::Status, now: Instant) {
        let ready = status.duration > 0.0
            && matches!(status.state, PlaybackState::Playing | PlaybackState::Paused);
        let Some(sink) = self.screen.formats().filter(|_| ready) else {
            return;
        };
        // «چی گفت؟» زیرنویس و صدا را فقط چند لحظه عوض می‌کند.
        if window.is_replaying() {
            return;
        }
        let film = film_of(window);
        let options = settings();
        let subtitles = window.tracks_of(TrackKind::Subtitle);
        let subtitle = subtitles.iter().find(|t| t.selected);
        let words = self.words(window, subtitle, options.tv_burn, now);
        if matches!(words, Words::Later) {
            return;
        }
        let burn = matches!(words, Words::Draw);
        let generation = window.generation.get();
        let plan = plays(&film, &sink);
        let convert =
            options.tv_convert || burn || plan.is_err() || self.refused == Some(generation);
        let audio = window.tracks_of(TrackKind::Audio);
        let mut key = Key {
            generation,
            audio: audio.iter().find(|t| t.selected).map(side),
            subtitle: subtitle.map(side),
            delay: (status.subtitle_delay * 1000.0).round() as i64,
            burn,
            height: convert.then_some(self.height),
        };
        if let Some(sent) = &self.sent {
            // هماهنگی‌های خیلی کوچک ارزش قطع شدن فیلم را ندارد.
            if ((sent.delay - key.delay) as f64).abs() < DELAY_MATTERS * 1000.0
                || key.subtitle.is_none()
            {
                key.delay = sent.delay;
            }
            if *sent == key {
                self.wanted = None;
                return;
            }
            match &self.wanted {
                Some((wanted, since)) if *wanted == key => {
                    if now.duration_since(*since) < SETTLES {
                        return;
                    }
                }
                _ => {
                    self.wanted = Some((key, now));
                    return;
                }
            }
        }
        self.wanted = None;
        let fresh = self
            .sent
            .as_ref()
            .is_none_or(|sent| sent.generation != generation);
        if fresh && let Err(why) = plan {
            window.notify(&why_convert(why, &film));
        }
        let at = status.position;
        let address = window.address.borrow().clone();
        self.conversion = None;
        let source = if convert {
            let order = Order {
                file: address,
                start: at,
                height: self.height,
                sound: key.audio.clone(),
                subtitle: key.subtitle.clone().filter(|_| burn),
                look: look::for_conversion(status.subtitle_delay, window.subtitle_stretch()),
            };
            match Conversion::start(order) {
                Ok(conversion) => {
                    let pour = Arc::new(conversion.reader());
                    self.conversion = Some(conversion);
                    Source::Live { pour, from: at }
                }
                Err(e) => {
                    eprintln!("tv: {e}");
                    return;
                }
            }
        } else {
            Source::File(PathBuf::from(address), plan.unwrap_or_default().to_owned())
        };
        let subtitle = match words {
            // جریان تبدیل‌شده از ثانیهٔ صفر شروع می‌شود و زیرنویس هم باید همان‌قدر جلو بیاید.
            Words::Text(_) if convert => window.srt_from(at),
            Words::Text(text) => Some(text),
            _ => None,
        };
        let name = window.model().get_playlist();
        let title = slint::Model::iter(&name).find(|e| e.current);
        self.round = self.screen.show(Reel {
            title: title.map_or("Maka Player".into(), |e| plain(&e.name)),
            source,
            subtitle,
            duration: status.duration,
            at,
            playing: status.state == PlaybackState::Playing,
        });
        self.sent = Some(key);
        self.shown = false;
        self.place_after = now + ANSWER;
    }

    fn words(
        &mut self,
        window: &PlayerWindow,
        track: Option<&Track>,
        burn: bool,
        now: Instant,
    ) -> Words {
        let Some(track) = track else {
            self.reading = None;
            return Words::None;
        };
        if burn || is_picture(track) {
            return Words::Draw;
        }
        if let Some(text) = window.srt_from(0.0) {
            self.reading = None;
            return Words::Text(text);
        }
        let since = *self.reading.get_or_insert(now);
        if now.duration_since(since) < LINES_PATIENCE {
            Words::Later
        } else {
            // متنی که ما نمی‌توانیم بخوانیم، mpv هنوز می‌تواند روی تصویر بنویسد.
            Words::Draw
        }
    }

    fn describe(&self, phase: &Phase) -> String {
        if self.sent.is_none() {
            return "در حال وصل شدن".into();
        }
        match phase {
            Phase::Preparing => "تلویزیون دارد فیلم را باز می‌کند",
            Phase::Buffering => "تلویزیون منتظر رسیدن ادامهٔ فیلم است",
            Phase::Paused => "فیلم روی تلویزیون ایستاده است",
            _ if self.conversion.is_some() => "کامپیوتر فیلم را برای تلویزیون تبدیل می‌کند",
            _ => "خود فایل پخش می‌شود، با کیفیت اصلی",
        }
        .into()
    }
}

fn side(track: &Track) -> Side {
    match &track.external_file {
        Some(file) => Side::File(file.clone()),
        None => Side::Inside(track.id),
    }
}

/// نشانه‌های جهت در نام فیلم برای رابط ماست، نه تلویزیون.
fn plain(name: &str) -> String {
    let name = name
        .chars()
        .filter(|c| !('\u{2066}'..='\u{2069}').contains(c));
    let name: String = name.collect();
    let stem = Path::new(&name).file_stem().and_then(|s| s.to_str());
    stem.map(str::to_owned).unwrap_or(name)
}

fn film_of(window: &PlayerWindow) -> Film {
    let address = window.address.borrow().clone();
    let extension = Path::new(&address).extension();
    let format = window.player.as_ref().map(Player::picture_format);
    let (video, deep) = format.unwrap_or_default();
    let tracks = window.tracks_of(TrackKind::Audio);
    let chosen = tracks.iter().find(|t| t.selected);
    Film {
        extension: extension.and_then(|e| e.to_str()).unwrap_or("").to_owned(),
        video,
        deep,
        sound: chosen.map(|t| t.codec.clone()),
        // تلویزیون همیشه صدای اول خود فایل را پخش می‌کند.
        first_sound: chosen.is_none_or(|t| t.id == 1 && t.external_file.is_none()),
    }
}

fn why_convert(why: Why, film: &Film) -> String {
    let what = match why {
        Why::Container => "تلویزیون این نوع فایل را نمی‌شناسد".to_owned(),
        Why::Picture => "تلویزیون تصویر این فیلم را نمی‌شناسد".to_owned(),
        Why::Sound => format!(
            "تلویزیون صدای {} را نمی‌شناسد",
            film.sound.as_deref().unwrap_or_default().to_uppercase()
        ),
        Why::OtherSound => "صدایی که انتخاب کرده‌اید صدای اول فایل نیست".to_owned(),
    };
    format!("{what}؛ کامپیوتر فیلم را هم‌زمان تبدیل می‌کند.")
}

impl PlayerWindow {
    /// جمله‌های زیرنویس روشن، از ثانیهٔ `from` فیلم به بعد
    fn srt_from(&self, from: f64) -> Option<String> {
        let delay = self.subtitle_delay() - from;
        let film = self.film.borrow();
        let lines = film.dialogue.lines();
        // بایت‌های اول می‌گویند متن یونیکد است؛ بدون آن بعضی تلویزیون‌ها فارسی را خراب نشان می‌دهند.
        (!lines.is_empty()).then(|| format!("\u{feff}{}", to_srt(&shifted(lines, delay))))
    }
}

fn shifted(lines: &[Line], delay: f64) -> Vec<Line> {
    let lines = lines.iter().filter(|l| l.end + delay > 0.0);
    lines
        .map(|l| Line {
            start: (l.start + delay).max(0.0),
            end: l.end + delay,
            text: l.text.clone(),
        })
        .collect()
}

/// آنچه در منوی تلویزیون و روی تصویر همهٔ پنجره‌ها دیده می‌شود
pub fn show() {
    STATE.with_borrow(|state| {
        let options = settings();
        for window in app::windows() {
            let cast = state.cast.as_ref().filter(|c| c.window == window.id);
            let model = window.model();
            let name = cast.map_or("", |c| c.screen.tv.name.as_str());
            model.set_tv_name(name.into());
            model.set_tv_state(cast.map_or("", |c| c.note.as_str()).into());
            model.set_tv_burn(options.tv_burn);
            model.set_tv_convert(options.tv_convert);
            model.set_tv_searching(state.searching);
            if window.ui.get_panel() != Panel::Tv {
                continue;
            }
            let entries: Vec<_> = state
                .found
                .iter()
                .map(|tv| TvEntry {
                    name: tv.name.as_str().into(),
                    maker: tv.maker.as_str().into(),
                    selected: cast.is_some_and(|c| c.screen.tv.id == tv.id),
                })
                .collect();
            let old = model.get_tvs();
            if !slint::Model::iter(&old).eq(entries.iter().cloned()) {
                model.set_tvs(ModelRc::new(VecModel::from(entries)));
            }
            let note = match (state.searching, state.searched, state.found.is_empty()) {
                (true, _, true) => "دنبال تلویزیون‌های روشن خانه می‌گردم",
                (_, true, true) => {
                    "تلویزیونی پیدا نشد. تلویزیون باید روشن و به همین شبکه وصل باشد. اگر ویندوز دربارهٔ شبکه پرسید، اجازه بدهید و دوباره بگردید."
                }
                (_, _, false) if cast.is_none() => {
                    "یکی را انتخاب کنید. بار اول شاید خود تلویزیون اجازه بخواهد."
                }
                _ => "",
            };
            model.set_tv_note(note.into());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_computer_is_not_a_jumping_viewer() {
        let then = Instant::now();
        let after = |s: f64| then + Duration::from_secs_f64(s);
        let film = Local {
            at: 100.0,
            playing: true,
            speed: 1.0,
            when: then,
        };
        assert!(!film.moved(102.0, after(2.0)));
        assert!(!film.moved(100.1, after(3.0)));
        assert!(film.moved(105.0, after(0.2)));
        assert!(film.moved(95.0, after(0.2)));
        let still = Local {
            playing: false,
            ..film
        };
        assert!(!still.moved(100.0, after(60.0)));
        assert!(still.moved(130.0, after(60.0)));
    }

    #[test]
    fn subtitles_of_a_converted_film_start_at_its_own_zero() {
        let line = |start, end| Line {
            start,
            end,
            text: "سلام".into(),
        };
        let lines = shifted(&[line(1.0, 2.0), line(9.0, 11.0), line(20.0, 21.0)], -10.0);
        let times: Vec<_> = lines.iter().map(|l| (l.start, l.end)).collect();
        assert_eq!(times, [(0.0, 1.0), (10.0, 11.0)]);
    }

    #[test]
    fn the_tv_shows_a_clean_name() {
        assert_eq!(plain("قسمت \u{2066}2.mp4\u{2069}"), "قسمت 2");
        assert_eq!(plain("Film.2024.mkv"), "Film.2024");
    }
}
