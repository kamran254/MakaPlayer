//! دوبلهٔ فارسی: جمله‌های زیرنویس فارسی همان‌طور که فیلم پخش می‌شود با صدا خوانده می‌شوند و
//! صدای اصلی زیر آن‌ها آرام می‌شود. همه چیز روی همین کامپیوتر است.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use maka_player::{Overdub, Track, TrackKind, hear_voice};
use maka_translate::{is_written_in, known};
use maka_voice::{RATE, Reel, Speaker, Turn, Voice, finish, key, pitch, turns};
use slint::{ModelRc, Timer, TimerMode, VecModel};

use crate::app::{self, change_settings, settings};
use crate::captions::{SPEED, Speed, measure, megabytes, waiting_time};
use crate::labels::{TRANSLATED_SUBTITLE, is_picture, persian};
use crate::translate::{hands, models};
use crate::web::is_web;
use crate::window::{ModelOffer, PlayerWindow};

const TICK: Duration = Duration::from_millis(100);
/// زیرنویس با این فاصله دوباره نگاه می‌شود؛ شاید ترجمه جلو رفته باشد.
const LOOK: Duration = Duration::from_millis(1500);
/// تا این‌قدر جلوتر از فیلم آماده می‌شود.
const AHEAD: f64 = 90.0;
/// جمله‌ای که زودتر از این گفته می‌شود دیگر نمی‌رسد.
const SOONEST: f64 = 2.2;
/// جمله‌های گذشته تا این‌قدر می‌مانند، برای برگشتن به عقب.
const BEHIND: f64 = 90.0;
/// صدایی که از زنجیره رد شده، این‌قدر بعد شنیده می‌شود.
const ALREADY_SENT: f64 = 0.25;
/// میان دو جملهٔ نزدیک، صدای اصلی بالا و پایین نمی‌پرد.
const HOLD: f64 = 0.7;
/// نمونه در ثانیه برای شناختن زیر و بمی صدا
const LISTEN: usize = 8000;

/// آنچه نخ‌های سازنده و پخش‌کننده با هم دارند
#[derive(Default)]
struct Stage {
    turns: Vec<Turn>,
    reel: Reel,
    /// جمله‌هایی که همین حالا ساخته می‌شوند
    busy: BTreeSet<u64>,
    speakers: BTreeMap<u64, Speaker>,
}

impl Stage {
    /// نزدیک‌ترین جمله‌ای که هنوز ساخته نشده، با شروع جملهٔ بعدش
    fn next(&self, now: f64) -> Option<(Turn, Option<f64>)> {
        let first = self.turns.partition_point(|t| t.start < now + SOONEST);
        let near = self.turns[first..]
            .iter()
            .take_while(|t| t.start < now + AHEAD);
        let index = near.enumerate().find_map(|(i, turn)| {
            let open = !self.reel.has(turn) && !self.busy.contains(&key(turn.start));
            open.then_some(first + i)
        })?;
        let next = self.turns.get(index + 1).map(|t| t.start);
        Some((self.turns[index].clone(), next))
    }

    /// تا کجای فیلم همهٔ جمله‌ها آماده‌اند؛ بی‌نهایت یعنی تا آخر.
    fn ready_until(&self, now: f64) -> f64 {
        let first = self.turns.partition_point(|t| t.start < now);
        let missing = self.turns[first..].iter().find(|t| !self.reel.has(t));
        missing.map_or(f64::INFINITY, |t| t.start)
    }

    /// گوینده از زیر و بمی صدای اصلی؛ صدای مبهم همان نفر قبلی است.
    fn speaker(&self, turn: &Turn, pitch: Option<f32>) -> Speaker {
        const SAME: f64 = 20.0;
        match pitch {
            Some(p) if p < 155.0 => return Speaker::Man,
            Some(p) if p > 180.0 => return Speaker::Woman,
            _ => {}
        }
        let before = self.speakers.range(..key(turn.start)).next_back();
        let before = before.filter(|(k, _)| **k + key(SAME) > key(turn.start));
        match (before, pitch) {
            (Some((_, who)), _) => *who,
            (None, Some(p)) if p > 168.0 => Speaker::Woman,
            _ => Speaker::Man,
        }
    }
}

struct Shared {
    stage: Mutex<Stage>,
    /// جای فیلم (بیت‌های f64)
    now: AtomicU64,
    stop: AtomicBool,
}

impl Shared {
    fn stage(&self) -> MutexGuard<'_, Stage> {
        self.stage.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> f64 {
        f64::from_bits(self.now.load(Ordering::Relaxed))
    }

    fn is_over(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// زیرنویسی که خوانده شده: شماره، زمان آخرین تغییر فایل، و کشیدگی و تأخیرش
type Known = (i64, Option<SystemTime>, u64, u64);

#[derive(Default)]
pub struct Dub {
    on: Cell<bool>,
    shared: RefCell<Option<Arc<Shared>>>,
    voice: RefCell<Option<Arc<Voice>>>,
    loading: Cell<bool>,
    working: Cell<bool>,
    sound: RefCell<Option<Overdub>>,
    known: Cell<Option<Known>>,
    looked: Cell<Option<Instant>>,
    /// برای این فیلم یک بار ترجمه و یک بار زیرنویس خواسته می‌شود.
    asked: Cell<(bool, bool)>,
    /// بلندی کنونی صدای اصلی
    under: Cell<f32>,
    asking: Cell<bool>,
    problem: Cell<Option<&'static str>>,
    timer: Timer,
}

thread_local! {
    /// بایت‌های دانلودشده و کل دانلود؛ فقط در نخ رابط.
    static LOADING: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
}

/// دانلود ادامه پیدا کند.
static WANTED: AtomicBool = AtomicBool::new(false);

fn missing() -> u64 {
    let pieces = maka_voice::pieces(&models());
    pieces.iter().map(maka_voice::Piece::missing).sum()
}

fn is_persian(track: &Track) -> bool {
    track.language.as_deref().and_then(known) == Some("fa")
}

impl PlayerWindow {
    pub fn is_dubbing(&self) -> bool {
        self.dub.on.get()
    }

    /// فیلم دیگری باز می‌شود؛ اگر دوبله روشن بوده، برای آن هم روشن می‌ماند.
    pub fn forget_dub(&self) {
        let d = &self.dub;
        if let Some(shared) = d.shared.take() {
            shared.stop.store(true, Ordering::Relaxed);
        }
        d.sound.take();
        d.known.set(None);
        d.looked.set(None);
        d.working.set(false);
        d.asked.set((false, false));
        d.problem.set(None);
        self.show_dub();
    }

    /// کلید یا دکمهٔ دوبله
    pub fn toggle_dub(&self) {
        let d = &self.dub;
        if d.on.get() {
            self.stop_dub();
            self.osd("dub", "دوبلهٔ فارسی خاموش شد", None);
        } else if LOADING.with(Cell::get).is_some() {
            WANTED.store(false, Ordering::Relaxed);
        } else if !maka_voice::is_fast() {
            self.notify("پردازندهٔ این کامپیوتر برای ساختن دوبله قدیمی است.");
        } else if missing() > 0 {
            d.asking.set(true);
            if let Some(piece) = maka_voice::pieces(&models()).first() {
                measure(piece.address, 6_000_000);
            }
            self.show_dub();
        } else {
            self.start_dub();
        }
    }

    fn start_dub(&self) {
        let d = &self.dub;
        d.on.set(true);
        d.problem.set(None);
        d.asked.set((false, false));
        d.looked.set(None);
        d.under.set(1.0);
        self.osd("dub", "دوبلهٔ فارسی", None);
        self.build_sound();
        let id = self.id();
        d.timer.start(TimerMode::Repeated, TICK, move || {
            if let Some(this) = app::window(id) {
                this.tick_dub();
            }
        });
        self.show_dub();
    }

    fn stop_dub(&self) {
        let d = &self.dub;
        d.on.set(false);
        d.timer.stop();
        self.forget_dub();
        // مدل حدود نیم گیگابایت حافظه می‌گیرد.
        d.voice.take();
        self.set_under(1.0);
    }

    fn set_under(&self, factor: f32) {
        self.dub.under.set(factor);
        self.run(|p| p.tune_sound("volume@dub", "volume", factor));
    }

    fn tick_dub(&self) {
        let d = &self.dub;
        let Some(player) = &self.player else { return };
        if self.is_empty() || is_web(&self.address.borrow()) {
            return self.show_dub();
        }
        let status = player.status();
        if status.duration <= 0.0 {
            return;
        }
        let shared = d.shared.borrow().clone();
        let shared = shared.unwrap_or_else(|| {
            let shared = Arc::new(Shared {
                stage: Mutex::default(),
                now: AtomicU64::new(status.position.to_bits()),
                stop: AtomicBool::new(false),
            });
            d.shared.replace(Some(shared.clone()));
            shared
        });
        shared
            .now
            .store(status.position.to_bits(), Ordering::Relaxed);
        shared.stage().reel.wake(status.position);
        if d.looked.get().is_none_or(|t| t.elapsed() > LOOK) {
            d.looked.set(Some(Instant::now()));
            self.look_for_lines(&shared);
            self.show_dub();
        }
        let has_lines = !shared.stage().turns.is_empty();
        if has_lines && !d.working.get() {
            self.start_voices(&shared);
        }
        if has_lines && d.sound.borrow().is_none() {
            let reel = shared.clone();
            let fill = Box::new(move |from: u64, out: &mut [i16]| {
                reel.stage().reel.fill(from, out);
            });
            let sound = Overdub::start(player.clock(), status.duration, RATE, fill);
            d.sound.replace(Some(sound));
        }
        if let Some(sound) = &*d.sound.borrow() {
            sound.set_level(if self.is_holding() { 0.0 } else { 1.0 });
        }
        if self.model().get_playing() {
            self.duck(&shared, status.position, status.speed);
        }
    }

    /// صدای اصلی زیر دوبله نرم پایین می‌آید و بعد از آن برمی‌گردد.
    fn duck(&self, shared: &Shared, now: f64, speed: f64) {
        const DOWN: f32 = 0.35;
        const UP: f32 = 0.15;
        let at = now + ALREADY_SENT * speed;
        let talks = shared.stage().reel.speaks(at - HOLD / 2.0, at + HOLD / 2.0);
        let wanted = if talks && !self.is_holding() {
            settings().dub_original as f32 / 100.0
        } else {
            1.0
        };
        let old = self.dub.under.get();
        // mpv با هر پرش زنجیره را از نو می‌سازد، پس عدد هر بار دوباره گفته می‌شود.
        self.set_under(old + (wanted - old).clamp(-DOWN, UP));
    }

    // --- متن فارسی ---

    /// زیرنویس فارسی: همان که دیده می‌شود، بعد زیرنویس خود فیلم، بعد ترجمه.
    fn persian_track(&self) -> Option<Track> {
        let mut tracks = self.tracks_of(TrackKind::Subtitle);
        tracks.retain(|t| !is_picture(t));
        let unknown = |t: &Track| t.selected && t.language.is_none() && self.reads_persian();
        tracks.retain(|t| is_persian(t) || unknown(t));
        let translated = |t: &Track| t.title.as_deref() == Some(TRANSLATED_SUBTITLE);
        tracks.into_iter().min_by_key(|t| {
            let own = !translated(t);
            (!t.selected, !own, t.forced)
        })
    }

    /// متنی که خوانده شده فارسی است، هر چند فایل چیزی نگفته باشد.
    fn reads_persian(&self) -> bool {
        let film = self.film.borrow();
        let lines = film.dialogue.lines();
        let step = (lines.len() / 40).max(1);
        let some: Vec<&str> = lines.iter().step_by(step).map(|l| &*l.text).collect();
        !some.is_empty() && is_written_in(&some.join(" "), "fa")
    }

    fn look_for_lines(&self, shared: &Arc<Shared>) {
        let d = &self.dub;
        let Some(track) = self.persian_track() else {
            return self.ask_for_persian();
        };
        // زمان زیرنویسی که دیده می‌شود شاید با صدا هماهنگ شده باشد.
        let (stretch, delay) = if track.selected {
            (self.subtitle_stretch(), self.subtitle_delay())
        } else {
            (1.0, 0.0)
        };
        let changed = track.external_file.as_ref();
        let changed = changed.and_then(|f| fs::metadata(f).and_then(|m| m.modified()).ok());
        let known = (track.id, changed, stretch.to_bits(), delay.to_bits());
        if d.known.replace(Some(known)) == Some(known) {
            return;
        }
        d.problem.set(None);
        let source = self.source_of(&track);
        let shared = shared.clone();
        std::thread::spawn(move || {
            let dialogue = source.read(&shared.stop);
            let lines = dialogue.lines().iter();
            let turns = turns(lines.map(|l| {
                let time = |t: f64| t * stretch + delay;
                (time(l.start), time(l.end), &*l.text)
            }));
            if turns.is_empty() || shared.is_over() {
                return;
            }
            let mut stage = shared.stage();
            stage.reel.follow(&turns);
            stage.turns = turns;
        });
    }

    /// فیلم متن فارسی ندارد: زیرنویسش ترجمه، و اگر هیچ ندارد اول از صدا نوشته می‌شود.
    fn ask_for_persian(&self) {
        let d = &self.dub;
        let (translation, captions) = d.asked.get();
        if !translation && !self.is_translating_to_persian() {
            d.asked.set((true, captions));
            self.choose_translation(1);
        } else if !self.has_text() && !captions && !self.is_writing_captions() {
            d.asked.set((translation, true));
            self.toggle_captions();
        }
    }

    /// هم زیرنویس و هم ترجمه خواسته شده، ولی کاربر یکی را نپذیرفته است.
    fn has_nothing_coming(&self) -> bool {
        let (translation, captions) = self.dub.asked.get();
        let refused = captions && !self.has_text() && !self.is_writing_captions();
        refused || translation && !self.is_translating_to_persian()
    }

    fn has_text(&self) -> bool {
        let tracks = self.tracks_of(TrackKind::Subtitle);
        tracks.iter().any(|t| !is_picture(t))
    }

    // --- ساختن صدا ---

    fn start_voices(&self, shared: &Arc<Shared>) {
        let d = &self.dub;
        if d.loading.get() {
            return;
        }
        let Some(voice) = d.voice.borrow().clone() else {
            d.loading.set(true);
            let window = self.id();
            std::thread::spawn(move || {
                let voice = Voice::load(&models()).map(Arc::new);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(this) = app::window(window) {
                        this.dub.loading.set(false);
                        match voice {
                            Ok(voice) if this.dub.on.get() => {
                                this.dub.voice.replace(Some(voice));
                            }
                            Ok(_) => {}
                            Err(e) => {
                                eprintln!("dub: {e}");
                                this.stop_dub();
                                this.dub.problem.set(Some("مدل صدا خوانده نشد."));
                                this.show_dub();
                            }
                        }
                    }
                });
            });
            return;
        };
        d.working.set(true);
        let choice = match &*settings().dub_voice {
            "man" => Some(Speaker::Man),
            "woman" => Some(Speaker::Woman),
            _ => None,
        };
        let film = PathBuf::from(&*self.address.borrow());
        let original = self.voice().map(|(id, _)| id);
        for _ in 0..hands().min(3) {
            let maker = Maker {
                voice: voice.clone(),
                shared: shared.clone(),
                film: film.clone(),
                original,
                choice,
            };
            std::thread::spawn(move || maker.work());
        }
    }

    /// گویندهٔ دیگر: ۰ از روی صدای اصلی، ۱ مرد، ۲ زن
    pub fn choose_dub_voice(&self, index: i32) {
        let name = ["auto", "man", "woman"];
        let name = name.get(index as usize).unwrap_or(&"auto");
        change_settings(|s| (*name).clone_into(&mut s.dub_voice));
        let d = &self.dub;
        // جمله‌های ساخته‌شده با صدای قبلی کنار می‌روند.
        if let Some(shared) = d.shared.take() {
            shared.stop.store(true, Ordering::Relaxed);
        }
        d.sound.take();
        d.known.set(None);
        d.looked.set(None);
        d.working.set(false);
        self.show_dub();
    }

    /// بلندی صدای اصلی زیر دوبله: ۰ خاموش، ۱ آرام، ۲ شنیدنی
    pub fn choose_dub_original(&self, index: i32) {
        let percent = LEVELS.get(index as usize).copied().unwrap_or(LEVELS[1]);
        change_settings(|s| s.dub_original = percent);
        self.show_dub();
    }

    // --- نوشته‌ها ---

    pub fn show_dub(&self) {
        self.show_dub_offer();
        let d = &self.dub;
        let ui = self.model();
        ui.set_dub(d.on.get());
        let settings = settings();
        ui.set_dub_voice(match &*settings.dub_voice {
            "man" => 1,
            "woman" => 2,
            _ => 0,
        });
        let near = |i: &usize| LEVELS[*i].abs_diff(settings.dub_original);
        ui.set_dub_original((0..LEVELS.len()).min_by_key(near).unwrap_or(1) as i32);
        ui.set_dub_note(self.dub_note().into());
    }

    fn dub_note(&self) -> String {
        let d = &self.dub;
        if let Some((have, all)) = LOADING.with(Cell::get) {
            let time = match SPEED.with(Cell::get) {
                Speed::Known(speed) => {
                    format!("، {} مانده", waiting_time(all.saturating_sub(have), speed))
                }
                _ => String::new(),
            };
            return persian(&format!(
                "دانلود مدل صدا: {} از {}{time}. دوباره بزنید تا نگه داشته شود.",
                have / 1_000_000,
                megabytes(all)
            ));
        }
        if let Some(problem) = d.problem.get() {
            return problem.to_owned();
        }
        if !d.on.get() {
            let left = missing();
            return if left > 0 {
                format!(
                    "حرف‌های فیلم با صدای فارسی خوانده می‌شود، بدون اینترنت. بار اول مدلی به حجم {} دانلود می‌شود.",
                    megabytes(left)
                )
            } else {
                "حرف‌های فیلم با صدای فارسی خوانده می‌شود، بدون اینترنت.".to_owned()
            };
        }
        if self.is_empty() {
            return "با باز شدن فیلم شروع می‌شود.".to_owned();
        }
        if is_web(&self.address.borrow()) {
            return "دوبله فقط برای فیلم‌های روی کامپیوتر کار می‌کند.".to_owned();
        }
        let shared = d.shared.borrow();
        let Some(shared) = shared.as_ref() else {
            return "آماده می‌شود…".to_owned();
        };
        let stage = shared.stage();
        if stage.turns.is_empty() {
            return if self.persian_track().is_some() {
                "زیرنویس فارسی خوانده می‌شود…".to_owned()
            } else if self.has_nothing_coming() {
                "این فیلم متن فارسی ندارد و ساختن آن شروع نشده است. برای شروع، دوبله را خاموش و دوباره روشن کنید.".to_owned()
            } else {
                "دوبله از روی زیرنویس فارسی خوانده می‌شود. این فیلم ندارد، پس زیرنویسش ترجمه می‌شود؛ وضعیت ترجمه در صفحهٔ «زیرنویس» است.".to_owned()
            };
        }
        if d.voice.borrow().is_none() {
            return "مدل صدا آماده می‌شود…".to_owned();
        }
        let now = shared.now();
        let ahead = stage.ready_until(now) - now;
        if ahead == f64::INFINITY {
            "همهٔ جمله‌های باقی‌مانده آماده است.".to_owned()
        } else if ahead >= 60.0 {
            "بیشتر از یک دقیقه جلوتر از فیلم آماده است.".to_owned()
        } else if ahead > 4.0 {
            persian(&format!("{ahead:.0} ثانیه جلوتر از فیلم آماده است."))
        } else {
            "جمله‌ها ساخته می‌شود… اگر جمله‌ای جا می‌ماند، چند ثانیه مکث کنید تا جلو بیفتد.".to_owned()
        }
    }

    /// خلاصه برای `MAKA_STATS`
    pub fn describe_dub(&self) -> String {
        let d = &self.dub;
        let shared = d.shared.borrow();
        let Some(shared) = shared.as_ref().filter(|_| d.on.get()) else {
            return "-".to_owned();
        };
        let stage = shared.stage();
        let now = shared.now();
        let off = d.sound.borrow().as_ref().and_then(Overdub::offset);
        format!(
            "{}/{:.0}/{:.2}/{off:.3?}/{:?}",
            stage.turns.len(),
            stage.ready_until(now) - now,
            d.under.get(),
            stage.speakers.values().collect::<Vec<_>>()
        )
    }

    // --- دانلود مدل ---

    pub fn is_offering_dub(&self) -> bool {
        self.dub.asking.get()
    }

    pub fn answer_dub_offer(&self, yes: bool) {
        self.dub.asking.set(false);
        self.dub.problem.set(None);
        if yes {
            WAITING.set(Some(self.id()));
            download();
            self.osd("dub", "مدل صدا دانلود می‌شود", None);
        }
        // پرسش بسته می‌شود.
        self.show_captions();
        self.show_dub();
    }

    fn show_dub_offer(&self) {
        if !self.dub.asking.get() {
            return;
        }
        let left = missing();
        let (time, note) = match SPEED.with(Cell::get) {
            Speed::Known(speed) => (
                waiting_time(left, speed),
                "زمان با سرعت الان اینترنت شما حساب شده است.",
            ),
            Speed::Measuring => ("…".to_owned(), "سرعت اینترنت سنجیده می‌شود…"),
            Speed::Unknown => (
                "زمان نامعلوم".to_owned(),
                "سرعت اینترنت سنجیده نشد. شاید وصل نیستید.",
            ),
        };
        let offer = ModelOffer {
            name: "صدای مرد و زن".into(),
            about: "یک مدل برای هر دو صدا و همهٔ فیلم‌ها.".into(),
            size: megabytes(left).into(),
            time: time.into(),
        };
        let ui = self.model();
        ui.set_offer_kind(4);
        ui.set_offers(ModelRc::new(VecModel::from(vec![offer])));
        ui.set_offer_note(note.into());
        ui.set_offer_ready(false);
        ui.set_offering(true);
    }
}

/// درصد بلندی صدای اصلی برای هر گزینه
const LEVELS: [u32; 3] = [0, 20, 45];

thread_local! {
    /// پنجره‌ای که دوبله را خواسته و منتظر دانلود است
    static WAITING: Cell<Option<maka_core::WindowId>> = const { Cell::new(None) };
}

/// یک نخ که جمله‌ها را یکی‌یکی می‌خواند
struct Maker {
    voice: Arc<Voice>,
    shared: Arc<Shared>,
    film: PathBuf,
    /// شمارهٔ صدای اصلی در فایل
    original: Option<i64>,
    choice: Option<Speaker>,
}

impl Maker {
    fn work(&self) {
        while !self.shared.is_over() {
            let now = self.shared.now();
            let next = {
                let mut stage = self.shared.stage();
                let next = stage.next(now);
                if let Some((turn, _)) = &next {
                    stage.busy.insert(key(turn.start));
                }
                next
            };
            let Some((turn, after)) = next else {
                std::thread::sleep(TICK);
                continue;
            };
            let who = self.choice.unwrap_or_else(|| self.recognize(&turn));
            let sound = finish(&self.voice.say(&turn.text, who));
            let now = self.shared.now();
            let mut stage = self.shared.stage();
            stage.busy.remove(&key(turn.start));
            // شاید در این میان زیرنویس عوض شده باشد.
            if stage.turns.contains(&turn) {
                stage.reel.add(&turn, after, &sound, now);
            }
            stage.reel.keep(now - BEHIND, now + AHEAD + 30.0);
        }
    }

    /// زن یا مرد بودن گوینده از صدای خود فیلم در همان لحظه
    fn recognize(&self, turn: &Turn) -> Speaker {
        let at = key(turn.start);
        if let Some(who) = self.shared.stage().speakers.get(&at) {
            return *who;
        }
        let seconds = (turn.end - turn.start).clamp(0.8, 5.0);
        let heard = self.original.map(|track| {
            let (film, stop) = (&self.film, &self.shared.stop);
            hear_voice(film, Some(track), LISTEN, turn.start, seconds, stop)
        });
        let sound = heard.and_then(|h| h.inspect_err(|e| eprintln!("dub: {e}")).ok());
        let height = sound.and_then(|s| pitch(&s, LISTEN as u32));
        let mut stage = self.shared.stage();
        let who = stage.speaker(turn, height);
        stage.speakers.insert(at, who);
        who
    }
}

fn download() {
    WANTED.store(true, Ordering::Relaxed);
    if LOADING.with(Cell::get).is_some() {
        return;
    }
    let all = missing();
    LOADING.set(Some((0, all)));
    std::thread::spawn(move || {
        let shown = Cell::new((Instant::now(), 0));
        let result = fetch(|have| {
            let (when, before) = shown.get();
            let seconds = when.elapsed().as_secs_f64();
            if seconds < 1.0 {
                return;
            }
            shown.set((Instant::now(), have));
            let speed = have.saturating_sub(before) as f64 / seconds;
            let _ = slint::invoke_from_event_loop(move || {
                LOADING.set(Some((have, all)));
                SPEED.set(Speed::Known(speed));
                for window in app::windows() {
                    window.show_dub();
                }
            });
        });
        let _ = slint::invoke_from_event_loop(move || downloaded(&result));
    });
}

fn fetch(progress: impl Fn(u64)) -> io::Result<()> {
    fs::create_dir_all(models())?;
    let wanted = || WANTED.load(Ordering::Relaxed);
    let mut before = 0;
    for piece in maka_voice::pieces(&models()) {
        let left = piece.missing();
        if left == 0 {
            continue;
        }
        let had = piece.size - left;
        let range = (piece.from, piece.size);
        let to = &piece.file;
        maka_stream::download_piece(piece.address, range, piece.sha256, to, wanted, |part| {
            let have = (piece.size as f64 * f64::from(part)) as u64;
            progress(before + have.saturating_sub(had));
        })?;
        before += left;
    }
    Ok(())
}

fn downloaded(result: &io::Result<()>) {
    LOADING.set(None);
    let stopped = !WANTED.load(Ordering::Relaxed);
    let problem = result.as_ref().err().map(|e| {
        eprintln!("dub: {e}");
        if stopped {
            "دانلود نگه داشته شد و از همین‌جا ادامه پیدا می‌کند."
        } else if e.kind() == io::ErrorKind::StorageFull {
            "جای خالی دیسک برای مدل صدا کافی نیست."
        } else if maka_stream::is_refused(e) {
            "سرور مدل به این شبکه اجازهٔ دانلود نمی‌دهد. با شبکهٔ دیگری امتحان کنید."
        } else {
            "مدل صدا دانلود نشد. اینترنت را بررسی کنید و دوباره بزنید."
        }
    });
    let waiting = WAITING.take().and_then(app::window);
    if let (None, Some(window)) = (problem, waiting) {
        window.start_dub();
    }
    for window in app::windows() {
        window.dub.problem.set(problem);
        window.show_dub();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(start: f64) -> Turn {
        Turn {
            start,
            end: start + 2.0,
            text: format!("جملهٔ {start}"),
        }
    }

    #[test]
    fn the_nearest_sentence_that_can_still_arrive_is_made_first() {
        let mut stage = Stage {
            turns: [5.0, 11.0, 14.0, 20.0, 300.0].map(turn).to_vec(),
            ..Stage::default()
        };
        assert_eq!(stage.next(10.0), Some((turn(14.0), Some(20.0))));
        stage.busy.insert(key(14.0));
        assert_eq!(stage.next(10.0), Some((turn(20.0), Some(300.0))));
        stage.reel.add(&turn(20.0), None, &[0.1; 2400], 10.0);
        // جملهٔ خیلی دور هنوز لازم نیست.
        assert_eq!(stage.next(10.0), None);
        assert_eq!(stage.ready_until(12.0), 14.0);
        assert_eq!(stage.ready_until(15.0), 300.0);
    }

    #[test]
    fn an_unclear_voice_belongs_to_the_last_speaker() {
        let mut stage = Stage::default();
        assert_eq!(stage.speaker(&turn(1.0), None), Speaker::Man);
        assert_eq!(stage.speaker(&turn(1.0), Some(210.0)), Speaker::Woman);
        stage.speakers.insert(key(1.0), Speaker::Woman);
        assert_eq!(stage.speaker(&turn(4.0), Some(165.0)), Speaker::Woman);
        assert_eq!(stage.speaker(&turn(4.0), Some(110.0)), Speaker::Man);
        assert_eq!(stage.speaker(&turn(90.0), None), Speaker::Man);
    }
}
