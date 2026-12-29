//! یک پنجرهٔ پخش: موتور، فهرست، شناخت فیلم و منوهای خودش.

use std::cell::{Cell, RefCell};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use maka_audio::{Mood, Sound};
use maka_core::{OpenSource, PlaybackState, WindowId, always_on_top};
use maka_input::{Action, Bindings, input_label};
use maka_library::{Playlist, VIDEO_EXTENSIONS, display_name, title_name};
use maka_player::{Analysis, Player, PlayerError, SoundClock, Track, TrackKind};
use maka_settings::{
    AlwaysOnTop, Film as Memory, OpenMode, SUBTITLE_SIZES, Settings, default_settings_path,
};
use maka_subtitle::{Dialogue, Line};
use serde_json::{Value, json};
use slint::winit_030::winit::dpi::{LogicalPosition, LogicalSize};
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::window::Window as WinitWindow};
use slint::{
    CloseRequestResponse, ComponentHandle, Global, Image, ModelRc, PlatformError, RenderingState,
    Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode, VecModel,
};

use crate::ai::{Ai, Card};
use crate::app::{self, change_settings, settings};
use crate::awake;
use crate::bar::Bar;
use crate::captions::Captions;
use crate::chapters::spoken;
use crate::dub::Dub;
use crate::ears::can_be_heard;
use crate::film::{Film, MapView};
use crate::input::Input;
use crate::labels::{
    clock, counted_label, delay_label, persian, short_label, signed, speed_label, track_label,
    track_note,
};
use crate::look;
use crate::phone;
use crate::recap::{Recap, today};
use crate::refresh;
use crate::seeing::{Seeing, sights_folder};
use crate::smooth::Smoothing;
use crate::status::Health;
use crate::suggest::Lookup;
use crate::sync::Sync;
use crate::talk::Talk;
use crate::titles::Titles;
use crate::translate::Translation;
use crate::tuning::{Tuning, curve, mood_name};
use crate::tv::{self, OnTv};
use crate::video::{Video, View};
use crate::web::{self, Web, is_web, playback_error};
use crate::who::Who;

mod ui {
    slint::include_modules!();
}
pub use ui::{Panel, Player as PlayerUi, *};

const HIDE_CONTROLS_AFTER: Duration = Duration::from_millis(2600);
const NOTICE_TIME: Duration = Duration::from_secs(5);
const OSD_TIME: Duration = Duration::from_millis(1100);
const SOUND_SETTLES: Duration = Duration::from_millis(700);
const TICK: Duration = Duration::from_millis(100);
/// یادِ فیلم با قطع برق هم بیشتر از این عقب نمی‌ماند.
const REMEMBER_EVERY: Duration = Duration::from_secs(20);

const DELAY_STEP: f64 = 0.1;
const SIZE_STEP: i32 = 10;
const SPEEDS: [f32; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
/// بزرگ‌نمایی رابط وقتی بیننده دور نشسته است.
const FAR: f32 = 1.42;
const MAGNIFIER: f32 = 3.0;

/// در «چی گفت؟» جمله کمی کندتر و حرف‌ها روشن‌تر پخش می‌شود.
const REPLAY_SPEED: f64 = 0.82;
const REPLAY_VOICE: f32 = 0.9;
/// فاصلهٔ کوتاه پیش از جمله، تا حرف اول بریده نشود.
const LEAD_IN: f64 = 0.15;
/// بدون زیرنویس، «چی گفت؟» همین‌قدر برمی‌گردد.
const REPLAY_BLIND: f64 = 5.0;
/// جمله‌ای که بیش از این از پایانش گذشته باشد، جمله‌ای نیست که بیننده الان نشنیده است.
const REPLAY_REACH: f64 = 15.0;
/// «جملهٔ قبل» از یک صحنهٔ بی‌حرف رد می‌شود، ولی با زیرنویس ناقص به اول فیلم نمی‌رود.
const PREVIOUS_REACH: f64 = 180.0;

/// ترتیب حالت‌ها در منو؛ با گزینه‌های `Segment` در panels.slint یکی است.
const MOODS: [Mood; 4] = Mood::ALL;
const MOST_HITS: usize = 60;
const RECENT: usize = 8;

const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "smi"];
const AUDIO_EXTENSIONS: &[&str] = &[
    "mka", "mp3", "aac", "m4a", "ac3", "eac3", "dts", "flac", "ogg", "opus", "wav",
];

/// جمله‌ای که دوباره پخش می‌شود و آنچه پس از آن باید برگردد.
struct Replay {
    start: f64,
    end: f64,
    /// زیرنویس خاموش بوده و فقط برای این جمله روشن شده است.
    peeked: bool,
    /// صدایی که بعد از شنیدن جمله به زبان دیگر باید برگردد
    home: Option<i64>,
}

pub struct PlayerWindow {
    pub id: WindowId,
    pub ui: Main,
    pub player: Option<Player>,
    video: RefCell<Option<Video>>,
    pub smoothing: Smoothing,
    pub health: Health,
    #[cfg(windows)]
    pub taskbar: crate::taskbar::Taskbar,
    pub seeing: Seeing,
    pub dub: Dub,
    pub lookup: Lookup,
    pub who: Who,
    pub playlist: RefCell<Playlist>,
    /// فیلمی که پیش از آماده شدن OpenGL خواسته شده است.
    pending: RefCell<Option<PathBuf>>,
    /// نشانی فیلمی که اکنون باز است.
    pub address: RefCell<String>,
    subtitle_position: Cell<f64>,
    /// ترک‌هایی که اکنون در منو نشان داده شده‌اند.
    pub tracks: RefCell<Vec<Track>>,

    pub film: RefCell<Film>,
    pub sync: Sync,
    pub titles: Titles,
    pub talk: Talk,
    pub captions: Captions,
    pub translation: Translation,
    pub bar: Bar,
    pub recap: Recap,
    pub tv: OnTv,
    pub analysis: RefCell<Option<Analysis>>,
    /// تحلیل این فیلم شروع شده است.
    pub studied: Cell<bool>,
    pub unsaved: Cell<bool>,
    /// با باز شدن فیلم بعدی، یافته‌های فیلم قبلی دور ریخته می‌شود.
    pub generation: Cell<u64>,
    reading: RefCell<Arc<AtomicBool>>,
    /// ترک‌هایی که جمله‌هایشان خوانده شده یا در حال خواندن است.
    dialogue_tracks: Cell<(Option<i64>, Option<i64>)>,
    dialogue_grown: Cell<bool>,
    map_key: RefCell<Option<MapKey>>,
    hover: Cell<Option<f32>>,
    query: RefCell<String>,
    hits: RefCell<Vec<usize>>,

    pub tuning: RefCell<Tuning>,
    /// زنجیرهٔ صدا فقط وقتی ساخته می‌شود که لازم شود، و بعد می‌ماند.
    sound_ready: Cell<bool>,
    mentioned: Cell<bool>,
    /// دکمهٔ «نگه دارید» فشرده است و فیلم اصلی دیده و شنیده می‌شود.
    holding: Cell<bool>,
    pub magnified: Cell<bool>,
    split: Cell<f32>,
    replay: RefCell<Option<Replay>>,
    speed: Cell<f64>,
    want_histogram: Cell<bool>,

    pub input: Input,
    pub web: Web,
    pub ai: Ai,
    remembered: Cell<Instant>,
    was_ended: Cell<bool>,
    hide_timer: Timer,
    notice_timer: Timer,
    osd_timer: Timer,
    sound_timer: Timer,
    clock_timer: Timer,
}

/// آنچه با عوض شدنش نقشهٔ فیلم باید دوباره کشیده شود.
#[derive(Debug, Clone, PartialEq)]
struct MapKey {
    size: (u32, u32),
    duration: u64,
    played: u64,
    hover: Option<u32>,
    level: u32,
    vivid: u32,
    delay: i64,
    chapters: usize,
}

impl PlayerWindow {
    pub fn create() -> Result<Rc<Self>, PlatformError> {
        let ui = Main::new()?;
        let id = app::next_id();
        let player = Player::new(move || {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(window) = app::window(id) {
                    window.poll();
                }
            });
        });
        let error = player.as_ref().err().map(PlayerError::to_string);
        let this = Rc::new(Self {
            id,
            ui,
            player: player.ok(),
            video: RefCell::new(None),
            smoothing: Smoothing::default(),
            health: Health::default(),
            #[cfg(windows)]
            taskbar: crate::taskbar::Taskbar::default(),
            seeing: Seeing::default(),
            dub: Dub::default(),
            lookup: Lookup::default(),
            who: Who::default(),
            playlist: RefCell::default(),
            pending: RefCell::new(None),
            address: RefCell::default(),
            subtitle_position: Cell::new(100.0),
            tracks: RefCell::default(),
            film: RefCell::default(),
            sync: Sync::default(),
            titles: Titles::default(),
            talk: Talk::default(),
            captions: Captions::default(),
            translation: Translation::default(),
            bar: Bar::default(),
            recap: Recap::default(),
            tv: OnTv::default(),
            analysis: RefCell::new(None),
            studied: Cell::new(false),
            unsaved: Cell::new(false),
            generation: Cell::new(0),
            reading: RefCell::default(),
            dialogue_tracks: Cell::new((None, None)),
            dialogue_grown: Cell::new(false),
            map_key: RefCell::new(None),
            hover: Cell::new(None),
            query: RefCell::default(),
            hits: RefCell::default(),
            tuning: RefCell::default(),
            sound_ready: Cell::new(false),
            mentioned: Cell::new(false),
            holding: Cell::new(false),
            magnified: Cell::new(false),
            split: Cell::new(0.5),
            replay: RefCell::new(None),
            speed: Cell::new(1.0),
            want_histogram: Cell::new(false),
            input: Input::default(),
            web: Web::default(),
            ai: Ai::default(),
            remembered: Cell::new(Instant::now()),
            was_ended: Cell::new(false),
            hide_timer: Timer::default(),
            notice_timer: Timer::default(),
            osd_timer: Timer::default(),
            sound_timer: Timer::default(),
            clock_timer: Timer::default(),
        });
        if let Some(error) = error {
            this.ui.set_message(error.into());
        }
        this.ui.set_split_at(this.split.get());
        this.connect_rendering();
        this.connect_labels();
        this.connect_controls();
        this.connect_panels();
        this.connect_window_events();
        this.run(|p| p.set_volume(settings().volume.into()));
        this.run(|p| p.set_shader_cache(&default_settings_path().with_file_name("shaders")));
        this.prepare_look();
        this.show_settings();
        this.show_tuning();
        this.show_films();
        app::register(id, this.clone());
        if let Err(e) = this.ui.show() {
            drop(app::forget(id));
            return Err(e);
        }
        this.fit_to_screen();
        Ok(this)
    }

    pub fn id(&self) -> WindowId {
        self.id
    }

    /// داده‌های مشترک منوها و کنترل‌ها در رابط.
    /// نامی که در فهرست پخش برای این فیلم دیده می‌شود
    pub fn shown_name(&self) -> Option<String> {
        let list = self.model().get_playlist();
        let entry = slint::Model::iter(&list).find(|e| e.current)?;
        Some(entry.name.into())
    }

    pub fn model(&self) -> PlayerUi<'_> {
        PlayerUi::get(&self.ui)
    }

    /// پنجره نباید زیر نوار وظیفه باز شود؛ در نمایشگر با بزرگ‌نمایی زیاد جا کم است.
    fn fit_to_screen(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let result = slint::spawn_local(async move {
            let Some(this) = weak.upgrade() else { return };
            match this.ui.window().winit_window().await {
                Ok(window) => place_window(&window, this.id),
                Err(e) => eprintln!("window: {e}"),
            }
        });
        if let Err(e) = result {
            eprintln!("window: {e}");
        }
    }

    // --- تصویر ---

    fn connect_rendering(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let result = self.ui.window().set_rendering_notifier(move |state, api| {
            let Some(this) = weak.upgrade() else { return };
            match state {
                RenderingState::RenderingSetup => this.set_up_video(api),
                RenderingState::BeforeRendering => this.draw(),
                RenderingState::AfterRendering => {
                    if let Some(video) = &*this.video.borrow() {
                        video.report_swap();
                    }
                }
                RenderingState::RenderingTeardown => {
                    if let Some(video) = this.video.take() {
                        video.delete();
                    }
                }
                _ => {}
            }
        });
        if let Err(e) = result {
            self.ui
                .set_message(format!("نمایش ویدئو ممکن نیست: {e}").into());
        }
    }

    fn set_up_video(self: &Rc<Self>, api: &slint::GraphicsAPI) {
        let Some(player) = &self.player else { return };
        let ui = self.ui.as_weak();
        let redraw = move || {
            let _ = ui.upgrade_in_event_loop(|ui| ui.window().request_redraw());
        };
        match Video::new(player, api, redraw) {
            Ok(video) => {
                let (name, able) = video.card();
                self.ai.set_card(Card { name, able });
                self.show_ai();
                self.video.replace(Some(video));
                // بیرون از رندر جاری باز شود.
                let weak = Rc::downgrade(self);
                Timer::single_shot(Duration::ZERO, move || {
                    if let Some(this) = weak.upgrade()
                        && let Some(file) = this.pending.take()
                    {
                        this.play(&file);
                    }
                });
            }
            Err(e) => self.ui.set_message(e.to_string().into()),
        }
    }

    pub fn ui_panel(&self) -> Panel {
        self.ui.get_panel()
    }

    pub fn is_studying(&self) -> bool {
        self.analysis.borrow().is_some()
    }

    /// خلاصه برای `MAKA_STATS`
    pub fn describe_video(&self) -> String {
        self.video
            .borrow()
            .as_ref()
            .map(Video::describe)
            .unwrap_or_default()
    }

    fn stage(&self) -> (u32, u32) {
        let window = self.ui.window();
        let width = self.ui.get_stage_width() * window.scale_factor();
        (width.round() as u32, window.size().height)
    }

    /// جای فیلم در صحنه؛ بقیه نوار سیاه است.
    fn film_frame(&self, stage: (u32, u32)) -> [f32; 4] {
        let (w, h) = self
            .player
            .as_ref()
            .map_or((0.0, 0.0), |p| p.status().picture);
        if w <= 0.0 || h <= 0.0 || stage.0 == 0 || stage.1 == 0 {
            return [0.0, 0.0, 1.0, 1.0];
        }
        let ratio = (w / h * f64::from(stage.1) / f64::from(stage.0)) as f32;
        let (x, y) = if ratio < 1.0 {
            ((1.0 - ratio) / 2.0, 0.0)
        } else {
            (0.0, (1.0 - 1.0 / ratio) / 2.0)
        };
        [x, y, 1.0 - x, 1.0 - y]
    }

    fn view(&self, stage: (u32, u32)) -> View {
        let frame = self.film_frame(stage);
        let film_width = f64::from(frame[2] - frame[0]) * f64::from(stage.0);
        let source = self.player.as_ref().map_or(0.0, |p| p.status().picture.0);
        let magnified = self.magnified.get();
        let split = if self.holding.get() {
            2.0
        } else if self.ui.get_comparing() {
            frame[0] + self.split.get() * (frame[2] - frame[0])
        } else {
            -1.0
        };
        let at = self.input.pointer.get();
        let window = self.ui.window();
        let height = window.size().height as f32 / window.scale_factor();
        View {
            look: self.tuning.borrow().look,
            split,
            zoom: if magnified { MAGNIFIER } else { 1.0 },
            focus: if magnified {
                (
                    // موس بیرون از فیلم هم گوشهٔ خود فیلم را بزرگ می‌کند.
                    (at.0 / self.ui.get_stage_width()).clamp(frame[0], frame[2]),
                    (at.1 / height).clamp(frame[1], frame[3]),
                )
            } else {
                (0.5, 0.5)
            },
            frame,
            dot: if source > 0.0 {
                (film_width / source).max(1.0) as f32
                    * if magnified { 1.0 / MAGNIFIER } else { 1.0 }
            } else {
                1.0
            },
            smooth: self.wanted_smooth(),
            scenes: settings().scene_light,
        }
    }

    fn draw(self: &Rc<Self>) {
        let stage = self.stage();
        let view = self.view(stage);
        let [left, top, right, bottom] = view.frame;
        self.ui.set_film_left(left);
        self.ui.set_film_top(top);
        self.ui.set_film_right(right);
        self.ui.set_film_bottom(bottom);
        let mut histogram = None;
        let times;
        let (strained, problem);
        let drawn = match &mut *self.video.borrow_mut() {
            Some(video) => {
                let drawn = video.draw(stage, view);
                times = video.times();
                strained = video.is_strained();
                problem = video.smooth_problem().map(str::to_owned);
                if video.is_unfinished() {
                    // وسط رندر، درخواست تازه به رندر جاری می‌چسبد و گم می‌شود.
                    let ui = self.ui.as_weak();
                    Timer::single_shot(Duration::ZERO, move || {
                        if let Some(ui) = ui.upgrade() {
                            ui.window().request_redraw();
                        }
                    });
                }
                if self.want_histogram.take() {
                    histogram = video.sample();
                }
                drawn
            }
            None => return,
        };
        match drawn {
            Ok(Some(frame)) => self.ui.set_frame(frame),
            Ok(None) => {}
            Err(e) => eprintln!("draw: {e}"),
        }
        self.measured(&times);
        self.smoothing_answered(strained, problem);
        if let Some(sample) = histogram {
            self.model().set_histogram(draw_histogram(&sample));
        }
    }

    // --- اتصال رابط ---

    fn connect_labels(&self) {
        let fmt = Fmt::get(&self.ui);
        fmt.on_clock(|s| clock(s.into()).into());
        fmt.on_number(|n| persian(&n.to_string()).into());
        fmt.on_signed(|n| signed(n).into());
        fmt.on_speed(|n| speed_label(n).into());
    }

    fn connect_controls(self: &Rc<Self>) {
        /// وصل کردن یک callback بدون ساختن چرخهٔ Rc.
        macro_rules! on {
            ($target:expr, $method:ident, |$this:ident $(, $arg:ident)*| $body:expr) => {{
                let weak: Weak<Self> = Rc::downgrade(self);
                $target.$method(move |$($arg),*| {
                    if let Some($this) = weak.upgrade() {
                        $body;
                    }
                });
            }};
        }
        let model = self.model();
        on!(self.ui, on_stage_pressed, |this, button| this
            .stage_pressed(button));
        on!(self.ui, on_stage_clicked, |this| this.stage_clicked());
        on!(self.ui, on_stage_double_clicked, |this| this
            .stage_double_clicked());
        on!(self.ui, on_ring_clicked, |this| this.ring_chosen());
        on!(self.ui, on_move_split, |this, at| {
            this.split.set(at.clamp(0.02, 0.98));
            this.ui.set_split_at(this.split.get());
            this.refresh_ai();
        });
        on!(model, on_run, |this, name| match Action::from_key(&name) {
            Some(action) => this.act(action),
            None if name == "next-speed" => {
                let next = SPEEDS
                    .iter()
                    .find(|s| f64::from(**s) > this.speed.get() + 0.01);
                this.set_speed(f64::from(*next.unwrap_or(&SPEEDS[0])));
            }
            None => {}
        });
        on!(model, on_seek, |this, at| {
            this.seek_part(at.into());
        });
        on!(model, on_hover, |this, at| {
            this.hover.set((at >= 0.0).then_some(at));
            this.show_preview();
            this.show_map();
        });
        on!(model, on_set_volume, |this, volume| this
            .set_volume(volume.into()));
        on!(model, on_select, |this, index| {
            this.go(|list| usize::try_from(index).is_ok_and(|i| list.select(i).is_some()))
        });
        on!(model, on_choose_file, |this| this.ask_for_files());
        on!(model, on_choose_subtitle, |this, id| {
            let id = (id > 0).then_some(i64::from(id));
            this.choose_track(TrackKind::Subtitle, id);
        });
        on!(model, on_choose_audio, |this, id| {
            this.choose_track(TrackKind::Audio, Some(id.into()));
        });
        on!(model, on_add_subtitle, |this| this
            .ask_for_track(TrackKind::Subtitle));
        on!(model, on_add_audio, |this| this
            .ask_for_track(TrackKind::Audio));
        on!(model, on_step_subtitle_delay, |this, step| {
            this.run(|p| p.set_subtitle_delay(next_delay(p.status().subtitle_delay, step)))
        });
        on!(model, on_step_audio_delay, |this, step| {
            this.run(|p| p.set_audio_delay(next_delay(p.status().audio_delay, step)))
        });

        // جای پخش با هر فریم عوض می‌شود؛ چند بار در ثانیه برای نمایش کافی است.
        let weak = Rc::downgrade(self);
        self.clock_timer.start(TimerMode::Repeated, TICK, move || {
            if let Some(this) = weak.upgrade() {
                this.tick();
            }
        });
    }

    fn connect_panels(self: &Rc<Self>) {
        macro_rules! on {
            ($method:ident, |$this:ident $(, $arg:ident)*| $body:expr) => {{
                let weak: Weak<Self> = Rc::downgrade(self);
                self.model().$method(move |$($arg),*| {
                    if let Some($this) = weak.upgrade() {
                        $body;
                    }
                });
            }};
        }
        on!(on_tune, |this, name, value| this
            .tune(|t| t.set(&name, value)));
        on!(on_set_band, |this, band, gain| {
            this.tune(|t| t.set_band(usize::try_from(band).unwrap_or(usize::MAX), gain))
        });
        on!(on_choose_mood, |this, index| {
            if let Some(mood) = usize::try_from(index).ok().and_then(|i| MOODS.get(i)) {
                this.tune(|t| t.sound = mood.sound());
            }
        });
        on!(on_hold, |this, on| {
            this.holding.set(on);
            this.apply_sound();
            this.refresh_comparison();
        });
        on!(on_reset, |this, panel| match panel {
            Panel::Sound => this.tune(|t| t.sound = Default::default()),
            Panel::Picture => this.tune(|t| {
                (t.look.dark, t.look.vivid) = (0.0, 0.0);
                (t.look.bright, t.look.contrast) = (0.0, 0.0);
                (t.look.warm, t.look.saturation) = (0.0, 0.0);
            }),
            Panel::Enhance => this.tune(|t| (t.look.noise, t.look.sharp) = (0.0, 0.0)),
            Panel::Look => look::reset(),
            Panel::Bar => change_settings(|s| s.bar = Settings::default().bar),
            Panel::Keys => {
                this.stop_recording();
                this.model().set_keys_note("کلیدهای اولیه برگشتند.".into());
                change_settings(|s| s.keys.clear());
            }
            _ => {}
        });
        on!(on_magnify, |this| {
            this.magnified.set(!this.magnified.get());
            this.refresh_comparison();
        });
        on!(on_find, |this, text| this.find(&text));
        on!(on_choose_hit, |this, index| {
            let line = usize::try_from(index)
                .ok()
                .and_then(|i| this.hits.borrow().get(i).copied());
            if let Some(line) = line {
                this.play_line(line);
            }
        });
        on!(on_search_scenes, |this, on| this.search_scenes(on));
        on!(on_describe_scene, |this, words| this.describe_scene(&words));
        on!(on_choose_scene, |this, index| this.choose_scene(index));
        on!(on_press_scene_button, |this| this.scene_button());
        on!(on_choose_face, |this, face| this.choose_face(face));
        on!(on_choose_actor, |this, row| this.choose_actor(row));
        on!(on_name_film, |this, words| this.name_film(&words));
        on!(on_name_copied, |this, name| this.name_copied(&name));
        on!(on_search_actor, |this, name| this.search_actor(&name));
        on!(on_leave_faces, |this| this.leave_faces(true));
        on!(on_ask_film, |this| this.show_panel(Panel::Who));
        on!(on_open_web, |this, text| this.open_web(&text));
        on!(on_open_film, |this, index| {
            let film = usize::try_from(index)
                .ok()
                .and_then(|i| recent_films().into_iter().nth(i));
            if let Some(film) = film {
                this.open_address(&film.address);
            }
        });
        on!(on_clear_films, |this| {
            if let Err(e) = app::clear_history() {
                this.notify(&format!("پاک نشد: {e}"));
            }
            let _ = std::fs::remove_dir_all(frames_folder());
            let _ = std::fs::remove_dir_all(sights_folder());
            let _ = std::fs::remove_dir_all(crate::study::folder());
            let _ = std::fs::remove_dir_all(crate::who::folder());
            this.show_films();
        });
        on!(on_choose_caption_model, |this, index| this
            .choose_caption_model(index));
        on!(on_resize_bar, |this, room| this.resize_bar(room));
        on!(on_toggle_bar_button, |this, row| this
            .toggle_bar_button(row));
        on!(on_move_bar_button, |this, from, to| this
            .move_bar_button(from, to));
        on!(on_answer_offer, |this, yes| this.answer_offer(yes));
        on!(on_save_captions, |this| this.save_captions());
        on!(on_choose_translation, |this, index| this
            .choose_translation(index));
        on!(on_choose_dub_voice, |this, index| this
            .choose_dub_voice(index));
        on!(on_choose_dub_original, |this, index| this
            .choose_dub_original(index));
        on!(on_save_translation, |this| this.save_translation());
        on!(on_record, |this, action, slot| this
            .start_recording(action, slot));

        let model = self.model();
        model.on_step_subtitle_size(|step| {
            change_settings(|s| s.subtitle_size = next_size(s.subtitle_size, step));
        });
        model.on_choose_font(|family| look::choose_font(&family));
        model.on_choose_subtitle_color(look::choose_color);
        model.on_choose_subtitle_hue(look::choose_hue);
        model.on_choose_subtitle_edge(look::choose_edge);
        model.on_toggle_restyle_subtitles(|| {
            change_settings(|s| s.restyle_subtitles = !s.restyle_subtitles);
        });
        model.on_choose_top_mode(|mode| {
            change_settings(|s| {
                s.always_on_top = usize::try_from(mode)
                    .ok()
                    .and_then(|i| AlwaysOnTop::ALL.get(i).copied())
                    .unwrap_or_default();
            });
        });
        model.on_choose_new_window(|new_window| {
            change_settings(|s| {
                s.open_mode = if new_window {
                    OpenMode::NewWindow
                } else {
                    OpenMode::Replace
                }
            });
        });
        model.on_toggle_auto_add(|| {
            change_settings(|s| s.auto_add_folder_videos = !s.auto_add_folder_videos);
        });
        model.on_toggle_sync_subtitles(|| {
            change_settings(|s| s.sync_subtitles = !s.sync_subtitles);
        });
        model.on_toggle_skip_titles(|| {
            change_settings(|s| s.skip_titles = !s.skip_titles);
        });
        model.on_toggle_clear_speech(|| {
            change_settings(|s| s.clear_speech = !s.clear_speech);
        });
        model.on_toggle_fine_scaling(|| {
            change_settings(|s| s.fine_scaling = !s.fine_scaling);
        });
        model.on_toggle_ai(|| change_settings(|s| s.ai = !s.ai));
        on!(on_choose_ai, |this, choice| this.choose_ai(choice));
        model.on_set_ai_strength(|v| {
            let strength = (v.clamp(0.0, 1.0) * 20.0).round() as u32 * 5;
            if settings().ai_strength != strength {
                change_settings(|s| s.ai_strength = strength);
            }
        });
        model.on_toggle_smooth(|| change_settings(|s| s.smooth = !s.smooth));
        model.on_choose_smooth(|gentle| change_settings(|s| s.smooth_gentle = gentle));
        model.on_toggle_scene_light(|| {
            change_settings(|s| s.scene_light = !s.scene_light);
        });
        model.on_toggle_debanding(|| change_settings(|s| s.debanding = !s.debanding));
        model.on_toggle_sites(web::toggle_sites);
        model.on_toggle_phone(phone::toggle);
        model.on_next_phone_address(phone::next_address);
        model.on_new_phone_code(phone::new_code);
        on!(on_step_speed, |this, by| match by {
            0 => this.set_speed(1.0),
            by if by < 0 => this.act(Action::Slower),
            _ => this.act(Action::Faster),
        });
        on!(on_find_option, |this, words| this.show_options(&words));
        on!(on_open_option, |this, panel| this.open_option(panel));
        on!(on_follow_advice, |this| this.follow_advice());
        on!(on_show_log, |this| if let Err(e) = crate::log::reveal() {
            this.notify(&format!("پوشهٔ گزارش باز نشد: {e}"));
        });
        model.set_has_log(crate::log::is_on());
        on!(on_suggest_for, |this, words| this.suggest_for(&words));
        on!(on_choose_similar, |this, name| this.choose_similar(&name));
        on!(on_look_online, |this| this.look_online());
        on!(on_similar_copied, |this| this.similar_copied());
        model.on_refresh_films(refresh::start);
        on!(on_toggle_films_monthly, |this| this.toggle_films_monthly());
        on!(on_choose_tv, |this, i| tv::choose(&this, i));
        model.on_leave_tv(|| tv::leave(true));
        model.on_look_for_tvs(tv::search);
        model.on_toggle_tv_burn(tv::toggle_burn);
        model.on_toggle_tv_convert(tv::toggle_convert);
        model.on_refresh_sites(web::get_sites);
        on!(on_choose_quality, |this, i| this.choose_quality(i));
    }

    fn connect_window_events(self: &Rc<Self>) {
        let id = self.id;
        let weak = Rc::downgrade(self);
        self.ui.window().on_close_requested(move || {
            if let Some(this) = weak.upgrade() {
                this.remember();
                this.keep_study();
            }
            // از همین لحظه فایل تازه‌ای به این پنجره نرسد؛ خودش پس از پنهان شدن
            // آزاد شود، نه وسط رویداد خودش.
            let closed = app::forget(id);
            Timer::single_shot(Duration::ZERO, move || {
                tv::window_closed(id);
                drop(closed);
                app::quit_after_last_window();
            });
            CloseRequestResponse::HideWindow
        });

        let weak = Rc::downgrade(self);
        // چند فایلی که با هم رها شوند، جدا جدا ولی پشت سر هم می‌رسند.
        let dropped = Rc::new(RefCell::new(Vec::<PathBuf>::new()));
        self.ui.window().on_winit_window_event(move |_, event| {
            let Some(this) = weak.upgrade() else {
                return EventResult::Propagate;
            };
            match event {
                WindowEvent::Focused(focused) => app::focus_changed(id, *focused),
                WindowEvent::Resized(_) => this.place_subtitles(),
                WindowEvent::DroppedFile(path) => {
                    let first = dropped.borrow().is_empty();
                    dropped.borrow_mut().push(path.clone());
                    if first {
                        let dropped = dropped.clone();
                        let this = this.clone();
                        Timer::single_shot(Duration::from_millis(50), move || {
                            let files: Vec<_> =
                                dropped.take().into_iter().filter(|f| f.is_file()).collect();
                            this.receive_dropped(files);
                        });
                    }
                }
                _ => {}
            }
            this.window_event(event)
        });
        self.pointer_moved();
    }

    // --- کارها ---

    /// اجرای یک کار، از هر راهی که خواسته شده باشد.
    pub fn act(self: &Rc<Self>, action: Action) {
        let has_file = !self.is_empty();
        match action {
            Action::PlayPause if has_file => {
                let playing = !self.model().get_playing();
                self.run(Player::toggle_pause);
                let (icon, text) = if playing {
                    ("play", "پخش")
                } else {
                    ("pause", "توقف")
                };
                self.osd(icon, text, None);
            }
            Action::Back => self.jump(-5.0),
            Action::Forward => self.jump(5.0),
            Action::FarBack => self.jump(-60.0),
            Action::FarForward => self.jump(60.0),
            Action::FromStart if has_file => {
                self.end_replay();
                self.run(|p| p.seek_to(0.0));
                self.osd("previous", "از اول", None);
            }
            Action::Louder => self.step_volume(5.0),
            Action::Quieter => self.step_volume(-5.0),
            Action::Mute if self.tv.is_on() => {
                let muted = !self.model().get_muted();
                tv::set_muted(muted);
                let (icon, text) = if muted {
                    ("muted", "تلویزیون بی‌صدا شد")
                } else {
                    ("volume", "صدای تلویزیون وصل شد")
                };
                self.osd(icon, text, None);
            }
            // این دو با صدا و پرش‌های پیاپی خود کامپیوتر کار می‌کنند.
            Action::OtherLanguage | Action::Recap if self.tv.is_on() => {
                self.notify("این کار وقتی فیلم روی تلویزیون است انجام نمی‌شود.");
            }
            Action::Mute => {
                self.run(|p| p.set_muted(!p.status().muted));
                let muted = !self.model().get_muted();
                self.model().set_muted(muted);
                let (icon, text) = if muted {
                    ("muted", "بی‌صدا")
                } else {
                    ("volume", "صدا وصل شد")
                };
                self.osd(icon, text, None);
            }
            Action::WhatWasSaid if has_file => self.say_again(None),
            Action::OtherLanguage if has_file => self.say_in_other_language(),
            Action::PreviousLine if has_file => self.step_line(false),
            Action::NextLine if has_file => self.step_line(true),
            Action::Fullscreen => self.set_fullscreen(!self.ui.get_fullscreen()),
            Action::FarView => self.set_far(!self.ui.get_is_far()),
            Action::Slower => self.step_speed(-1),
            Action::Faster => self.step_speed(1),
            Action::NextMood => {
                let mood = Mood::next(&self.tuning.borrow().sound);
                self.tune(|t| t.sound = mood.sound());
                self.osd("mood", &format!("حالت {}", mood_name(mood)), None);
            }
            Action::NextAi => self.next_ai(),
            Action::Smooth => self.next_smooth(),
            Action::SceneLight => self.toggle_scene_light(),
            Action::NextSubtitle if has_file => self.next_subtitle(),
            Action::NextAudio if has_file => self.next_audio(),
            Action::SyncSubtitle if has_file => self.toggle_sync(),
            Action::WriteSubtitle if has_file => self.toggle_captions(),
            Action::SkipTitles if has_file => self.skip_title(),
            Action::PreviousChapter if has_file => self.step_chapter(false),
            Action::NextChapter if has_file => self.step_chapter(true),
            Action::Recap if has_file => self.toggle_recap(),
            Action::ClearSpeech => self.toggle_talk(),
            Action::Dub => self.toggle_dub(),
            Action::PreviousVideo => self.go(|list| list.go_previous().is_some()),
            Action::NextVideo => self.go(|list| list.go_next().is_some()),
            Action::OpenFile => self.ask_for_files(),
            Action::Sound => self.show_panel(Panel::Sound),
            Action::Picture => self.show_panel(Panel::Picture),
            Action::Enhance => self.show_panel(Panel::Enhance),
            Action::Tracks => self.show_panel(Panel::Tracks),
            Action::Find | Action::FindScene => {
                let scenes = action == Action::FindScene;
                // از یکی به دیگری رفتن نباید پنل را ببندد.
                let turned = self.model().get_scene_search() != scenes;
                self.search_scenes(scenes);
                if !(turned && self.ui.get_panel() == Panel::Find) {
                    self.show_panel(Panel::Find);
                }
            }
            Action::WhoIsThis if has_file => self.who_is_this(),
            Action::Playlist => self.show_panel(Panel::Playlist),
            Action::Web => self.show_panel(Panel::Open),
            Action::Settings => self.show_panel(Panel::Settings),
            Action::Keys => self.show_panel(Panel::Keys),
            Action::Phone => self.show_panel(Panel::Phone),
            Action::Status => self.show_panel(Panel::Status),
            Action::Suggest => {
                self.show_panel(Panel::Suggest);
                self.suggest();
            }
            Action::Tv => {
                self.show_panel(Panel::Tv);
                if self.ui.get_panel() == Panel::Tv && !self.tv.is_on() {
                    tv::search();
                }
                tv::show();
            }
            Action::Ring => self.open_ring(),
            Action::PlayPause
            | Action::FromStart
            | Action::WhatWasSaid
            | Action::OtherLanguage
            | Action::PreviousLine
            | Action::NextLine
            | Action::NextSubtitle
            | Action::SyncSubtitle
            | Action::WriteSubtitle
            | Action::SkipTitles
            | Action::PreviousChapter
            | Action::NextChapter
            | Action::Recap
            | Action::WhoIsThis
            | Action::NextAudio => {}
        }
    }

    pub fn show_panel(&self, panel: Panel) {
        self.ui.invoke_show_panel(panel);
    }

    /// هماهنگ کردن آنچه به باز بودن منو بستگی دارد؛ منو از داخل رابط هم عوض می‌شود.
    /// چیزی روی تصویر عوض شده که با فیلم اصلی سنجیدنی باشد.
    fn can_compare(&self) -> bool {
        let panel = self.ui.get_panel();
        let ai = panel == Panel::Enhance && settings().ai && self.ai.is_running();
        matches!(panel, Panel::Picture | Panel::Enhance)
            && (ai || !self.tuning.borrow().look.is_plain())
            && !self.holding.get()
            && !self.is_empty()
    }

    pub fn is_holding(&self) -> bool {
        self.holding.get()
    }

    pub fn is_comparing(&self) -> bool {
        self.ui.get_comparing()
    }

    /// مرز مقایسه، بین چپ (۰) و راست (۱) خود فیلم
    pub fn split_at(&self) -> f32 {
        let view = self.view(self.stage());
        let [left, _, right, _] = view.frame;
        // زیر ذره‌بین، خط ثابت می‌ماند و جای دیگری از فیلم زیر آن می‌آید.
        let under = view.focus.0 + (view.split - view.focus.0) / view.zoom;
        ((under - left) / (right - left)).clamp(0.0, 1.0)
    }

    fn refresh_comparison(&self) {
        let panel = self.ui.get_panel();
        if panel != Panel::Enhance && self.magnified.get() {
            self.magnified.set(false);
        }
        self.model().set_magnified(self.magnified.get());
        self.ui.set_comparing(self.can_compare());
        self.refresh_ai();
        if panel != Panel::Find && !self.query.borrow().is_empty() {
            self.query.borrow_mut().clear();
            self.hits.borrow_mut().clear();
            self.map_key.take();
        }
        self.ui.window().request_redraw();
    }

    /// پرش به کسری از فیلم با کلیدهای عددی.
    pub fn jump_to_part(self: &Rc<Self>, part: f64) {
        let Some(player) = &self.player else { return };
        let status = player.status();
        self.jump(part * status.duration - status.position);
    }

    fn jump(self: &Rc<Self>, by: f64) {
        let Some(player) = &self.player else { return };
        let status = player.status();
        if self.is_empty() || status.duration <= 0.0 {
            return;
        }
        if self.step_recap(by > 0.0) {
            return;
        }
        self.end_replay();
        self.run(|p| p.seek_by(by));
        let to = (status.position + by).clamp(0.0, status.duration);
        let icon = if by < 0.0 { "back" } else { "forward" };
        self.osd(icon, &clock(to), Some(to / status.duration));
    }

    fn step_volume(&self, by: f64) {
        let Some(player) = &self.player else { return };
        let (now, by) = match self.tv.volume() {
            // بلندی تلویزیون پله‌های درشت‌تری دارد.
            Some((volume, _)) => (f64::from(volume), by.signum() * 2.0),
            None => (player.status().volume, by),
        };
        let volume = (now + by).clamp(0.0, 100.0).round();
        self.set_volume(volume);
        let icon = if volume < 40.0 { "quiet" } else { "volume" };
        self.osd(icon, &persian(&format!("{volume}٪")), Some(volume / 100.0));
    }

    pub fn set_volume(&self, volume: f64) {
        if self.tv.is_on() {
            if self.tv.volume().is_some() {
                tv::set_volume(volume);
                self.model().set_volume(volume as f32);
            } else {
                self.notify("صدا را با کنترل خود تلویزیون کم و زیاد کنید.");
            }
            return;
        }
        self.run(|p| {
            p.set_volume(volume)?;
            p.set_muted(false)
        });
        // پاسخ mpv کمی بعد می‌رسد؛ دستگیره نباید عقب بماند.
        self.model().set_volume(volume as f32);
    }

    fn step_speed(&self, by: i32) {
        let now = SPEEDS
            .iter()
            .position(|s| f64::from(*s) >= self.speed.get() - 0.01)
            .unwrap_or(SPEEDS.len() - 1);
        let next = now.saturating_add_signed(by as isize).min(SPEEDS.len() - 1);
        self.set_speed(f64::from(SPEEDS[next]));
    }

    fn set_speed(&self, speed: f64) {
        if self.tv.is_on() {
            self.notify("سرعت پخش روی تلویزیون عوض نمی‌شود.");
            return;
        }
        self.speed.set(speed);
        self.model().set_speed(speed as f32);
        if self.replay.borrow().is_none() {
            self.run(|p| p.set_speed(speed));
        }
        self.osd("speed", &speed_label(speed as f32), None);
    }

    pub fn tracks_of(&self, kind: TrackKind) -> Vec<Track> {
        let tracks = self.tracks.borrow();
        tracks.iter().filter(|t| t.kind == kind).cloned().collect()
    }

    fn next_subtitle(&self) {
        let tracks = self.tracks_of(TrackKind::Subtitle);
        if tracks.is_empty() {
            self.osd("subtitle", "این فیلم زیرنویس ندارد", None);
            return;
        }
        let next = tracks.iter().position(|t| t.selected).map_or(0, |i| i + 1);
        let id = tracks.get(next).map(|t| t.id);
        if self.choose_track(TrackKind::Subtitle, id) {
            let label = tracks.get(next).map_or("بدون زیرنویس".to_owned(), |t| {
                format!("زیرنویس: {}", counted_label(t, next + 1, tracks.len()))
            });
            self.osd("subtitle", &label, None);
        }
    }

    fn next_audio(&self) {
        let tracks = self.tracks_of(TrackKind::Audio);
        if tracks.len() < 2 {
            let text = if tracks.is_empty() {
                "این فیلم صدا ندارد"
            } else {
                "این فیلم فقط یک صدا دارد"
            };
            self.osd("language", text, None);
            return;
        }
        let now = tracks.iter().position(|t| t.selected);
        let next = now.map_or(0, |i| (i + 1) % tracks.len());
        if self.choose_track(TrackKind::Audio, Some(tracks[next].id)) {
            let label = counted_label(&tracks[next], next + 1, tracks.len());
            self.osd("language", &format!("صدا: {label}"), None);
        }
    }

    /// اگر سرور لینک اجازهٔ تعویض وسط پخش ندهد، `false` برمی‌گرداند و دلیل را می‌گوید.
    pub fn choose_track(&self, kind: TrackKind, id: Option<i64>) -> bool {
        let tracks = self.tracks_of(kind);
        let track = id.and_then(|id| tracks.iter().find(|t| t.id == id));
        let one_way = self.player.as_ref().is_some_and(|p| p.status().one_way);
        let locked = one_way
            && is_web(&self.address.borrow())
            && track.is_some_and(|t| !t.selected && t.external_file.is_none());
        if !locked {
            self.run(|p| p.select_track(kind, id));
            return true;
        }
        let why = "سرور این لینک اجازه نمی‌دهد وسط پخش عوض شود.";
        match track.and_then(|t| t.language.as_deref()) {
            Some(language) => {
                self.run(|p| p.prefer(kind, language));
                self.notify(&format!(
                    "{why} لینک را دوباره باز کنید تا با زبان تازه پخش شود."
                ));
            }
            None => self.notify(why),
        }
        false
    }

    /// یک بار در هر اجرا گفته شود که فیلم چند زبان دارد و کجا عوض می‌شود.
    fn mention_languages(&self) {
        let count = self.tracks_of(TrackKind::Audio).len();
        if count > 1 && !self.mentioned.replace(true) {
            self.notify(&persian(&format!(
                "این فیلم {count} صدا دارد. از دکمهٔ «صدا» در نوار پایین عوضش کنید."
            )));
        }
    }

    pub fn set_fullscreen(&self, on: bool) {
        self.ui.window().set_fullscreen(on);
        self.ui.set_fullscreen(on);
        // تمام‌صفحه یعنی بیننده عقب نشسته است.
        self.set_far(on);
    }

    fn set_far(&self, on: bool) {
        self.ui.set_is_far(on);
        Theme::get(&self.ui).set_k(if on { FAR } else { 1.0 });
        self.map_key.take();
        self.pointer_moved();
    }

    pub fn zoom_of_ui(&self) -> f32 {
        Theme::get(&self.ui).get_k()
    }

    // --- جمله‌ها ---

    pub fn play_line(&self, index: usize) {
        let line = self.film.borrow().dialogue.lines().get(index).cloned();
        if let Some(line) = line {
            self.go_to_line(&line);
            self.run(Player::play);
        }
    }

    /// پریدن به کسری از فیلم
    pub fn seek_part(&self, at: f64) {
        self.end_replay();
        self.run(|p| p.seek_to(at * p.status().duration));
    }

    // --- گوشی ---

    pub fn lines_like(&self, text: &str) -> (String, Vec<(usize, Line)>) {
        let (title, found) = self.search(text);
        let film = self.film.borrow();
        let lines = film.dialogue.lines();
        let found = found.into_iter().map(|i| (i, lines[i].clone())).collect();
        (title, found)
    }

    pub fn map_for_phone(&self) -> String {
        let duration = self.player.as_ref().map_or(0.0, |p| p.status().duration);
        let bars = self.film.borrow().bars(200, duration);
        let bars: Vec<_> = bars
            .into_iter()
            .map(|(level, [r, g, b])| {
                let color = format!("{:02x}{:02x}{:02x}", r as u8, g as u8, b as u8);
                json!([(level * 100.0).round() / 100.0, color])
            })
            .collect();
        Value::from(bars).to_string()
    }

    /// وضعیت برای گوشی، جای پخش، و ثانیه‌هایی از فیلم که در هر ثانیه جلو می‌رود
    pub fn state_for_phone(&self) -> (Value, f64, f64) {
        let Some(mut status) = self.player.as_ref().map(Player::status) else {
            return (json!({ "film": false }), 0.0, 0.0);
        };
        if let Some((volume, muted)) = self.tv.volume() {
            (status.volume, status.muted) = (f64::from(volume), muted);
        }
        let playing = status.state == PlaybackState::Playing && !status.buffering;
        let now = status.position - status.subtitle_delay;
        let name = self.ui.get_window_title();
        let name = name.strip_suffix(" — Maka Player").unwrap_or_default();
        let film = self.film.borrow();
        let line = film.dialogue.at(now);
        let is_now = line.is_some();
        let line = line.or_else(|| film.dialogue.before(now));
        let tracks = |kind| -> Vec<Value> {
            let tracks = self.tracks_of(kind);
            let tracks = tracks.iter().enumerate();
            tracks
                .map(|(i, t)| json!({ "id": t.id, "label": track_label(t, i + 1), "note": track_note(t), "on": t.selected }))
                .collect()
        };
        let playlist = self.playlist.borrow();
        let state = json!({
            "film": true,
            "name": name,
            "playing": playing,
            "speed": status.speed,
            "length": status.duration.round(),
            "volume": status.volume.round(),
            "muted": status.muted,
            "replay": self.model().get_replaying(),
            "line": line.map_or("", |l| l.text.as_str()),
            "now": is_now,
            "skip": self.model().get_skip().as_str(),
            "full": self.ui.get_fullscreen(),
            "tv": self.model().get_tv_name().as_str(),
            "list": [playlist.current_index(), playlist.items().len()],
            "ears": can_be_heard(&self.address.borrow()),
            "audios": tracks(TrackKind::Audio),
            "subtitles": tracks(TrackKind::Subtitle),
        });
        (
            state,
            status.position,
            if playing { status.speed } else { 0.0 },
        )
    }

    pub fn playlist_for_phone(&self) -> Vec<String> {
        let playlist = self.playlist.borrow();
        let names = playlist.items().iter().map(|i| display_name(&i.name));
        names.collect()
    }

    /// `name` همان است که گوشی دیده؛ شاید فهرست در این فاصله عوض شده باشد.
    pub fn play_item(&self, index: usize, name: &str) {
        let is_same = self
            .playlist_for_phone()
            .get(index)
            .is_some_and(|n| n == name);
        if is_same && index != self.playlist.borrow().current_index() {
            self.go(|list| list.select(index).is_some());
        }
    }

    /// بستن پنجره، مثل زدن ضربدر آن
    pub fn close(&self) {
        let event = slint::platform::WindowEvent::CloseRequested;
        let _ = self.ui.window().dispatch_event_with_result(event);
    }

    /// نام یکتای فیلم باز، ساعت صدایش و فایلش؛ `None` یعنی صدایی برای گوشی نیست.
    pub fn sound_for_phone(&self) -> Option<(String, SoundClock, String)> {
        let address = self.address.borrow().clone();
        let player = self.player.as_ref().filter(|_| can_be_heard(&address))?;
        let film = format!("{}-{}", self.id, self.generation.get());
        Some((film, player.clock(), address))
    }

    pub fn show_phone(&self, on: bool, code: Image, address: &str, more: bool, note: &str) {
        let model = self.model();
        model.set_phone(on);
        model.set_phone_code(code);
        model.set_phone_address(address.into());
        model.set_phone_more(more);
        model.set_phone_note(note.into());
    }

    fn go_to_line(&self, line: &Line) {
        self.end_replay();
        let delay = self.subtitle_delay();
        self.run(|p| p.seek_exactly(line.start + delay - LEAD_IN));
    }

    pub fn subtitle_delay(&self) -> f64 {
        self.player
            .as_ref()
            .map_or(0.0, |p| p.status().subtitle_delay)
    }

    pub fn go_to(&self, seconds: f64) {
        self.end_replay();
        self.run(|p| p.seek_exactly(seconds));
    }

    pub fn speed(&self) -> f64 {
        self.speed.get()
    }

    pub fn position(&self) -> f64 {
        self.player.as_ref().map_or(0.0, |p| p.status().position)
    }

    fn step_line(&self, forward: bool) {
        // زمان جمله‌ها بدون تأخیری است که بیننده داده است.
        let now = self.position() - self.subtitle_delay();
        let film = self.film.borrow();
        let line = if forward {
            film.dialogue.after(now + 0.35)
        } else {
            film.dialogue.just_before(now - 0.9, PREVIOUS_REACH)
        };
        let (line, empty) = (line.cloned(), film.dialogue.is_empty());
        drop(film);
        match line {
            Some(line) => {
                self.go_to_line(&line);
                self.osd("line", &clock(line.start), None);
            }
            None if empty => self.osd("line", "این فیلم زیرنویس متنی ندارد", None),
            None if !forward => self.osd("line", "جمله‌ای در این نزدیکی نیست", None),
            None => self.osd("line", "جملهٔ دیگری نیست", None),
        }
    }

    /// آخرین جمله با صدای زبان دیگر فیلم؛ بعد از جمله صدای قبلی برمی‌گردد.
    fn say_in_other_language(&self) {
        let home = self.replay.borrow().as_ref().and_then(|r| r.home);
        let tracks = self.tracks_of(TrackKind::Audio);
        let own = tracks
            .iter()
            .find(|t| home.map_or(t.selected, |id| t.id == id));
        match own.and_then(|own| other_voice(&tracks, own)) {
            Some(other) if self.player.as_ref().is_some_and(|p| p.status().one_way) => {
                // لینکی که وسط پخش عوض نمی‌شود؛ خود choose_track دلیلش را می‌گوید.
                self.choose_track(TrackKind::Audio, Some(other.id));
            }
            Some(other) => self.say_again(Some(other)),
            None => self.osd("language", "این فیلم صدای زبان دیگری ندارد", None),
        }
    }

    /// آخرین جمله را دوباره، کندتر و روشن‌تر پخش می‌کند؛ بار دوم یک جمله عقب‌تر.
    fn say_again(&self, voice: Option<&Track>) {
        self.drop_recap();
        let delay = self.subtitle_delay();
        let now = self.position() - delay;
        let film = self.film.borrow();
        let line = match &*self.replay.borrow() {
            Some(replay) if now < replay.start + 1.6 => {
                film.dialogue.just_before(replay.start - 0.05, REPLAY_REACH)
            }
            _ => film.dialogue.just_before(now - 0.25, REPLAY_REACH),
        };
        // این لحظه زیرنویس ندارد؛ به‌جای جملهٔ آخر، چند ثانیهٔ آخر تکرار می‌شود.
        let blind = line.is_none();
        let (start, end) = match line {
            Some(line) => (line.start, line.end),
            None => {
                let from = self.replay.borrow().as_ref().map_or(now, |r| r.start);
                ((from - REPLAY_BLIND).max(0.0), now)
            }
        };
        let (main, other) = self.dialogue_tracks.get();
        let has_other = !film.translation.is_empty();
        drop(film);

        let shown = self
            .tracks
            .borrow()
            .iter()
            .any(|t| t.kind == TrackKind::Subtitle && t.selected);
        let peeked = match &*self.replay.borrow() {
            Some(replay) => replay.peeked,
            None => !shown,
        };
        // صدای خود بیننده، چه الان پخش شود و چه برای جملهٔ قبلی عوض شده باشد.
        let away = self.replay.borrow().as_ref().and_then(|r| r.home);
        let playing = self.tracks_of(TrackKind::Audio);
        let own = away.or_else(|| playing.iter().find(|t| t.selected).map(|t| t.id));
        let home = voice.and(own);
        // دوبله گاهی کمی بعد از زیرنویس تمام می‌شود.
        let end = if voice.is_some() { end + 0.6 } else { end };
        self.replay.replace(Some(Replay {
            start,
            end,
            peeked,
            home,
        }));
        self.model().set_replaying(true);
        self.build_sound();
        self.run(|p| {
            if let Some(id) = voice.map(|t| t.id).or(away) {
                p.peek_audio(id)?;
            }
            p.set_speed(REPLAY_SPEED * self.speed.get())?;
            p.set_subtitle_size(f64::from(settings().subtitle_size) * 1.35)?;
            if !blind {
                if peeked {
                    p.peek_subtitle(main)?;
                }
                p.set_second_subtitle(other.filter(|_| has_other))?;
            }
            p.seek_exactly(start + delay - LEAD_IN)?;
            p.play()
        });
        match voice {
            Some(voice) => {
                let at = playing.iter().position(|t| t.id == voice.id);
                let label = short_label(voice, at.unwrap_or(0) + 1);
                self.osd("language", &format!("همین جمله: {label}"), None);
            }
            None => self.osd("say", "چی گفت؟", None),
        }
    }

    pub fn end_replay(&self) {
        self.drop_recap();
        let Some(replay) = self.replay.take() else {
            return;
        };
        self.model().set_replaying(false);
        self.run(|p| {
            p.set_speed(self.speed.get())?;
            p.set_subtitle_size(settings().subtitle_size.into())?;
            p.set_second_subtitle(None)?;
            if let Some(id) = replay.home {
                p.peek_audio(id)?;
            }
            if replay.peeked {
                p.peek_subtitle(None)?;
            }
            Ok(())
        });
        self.apply_sound();
        self.catch_up_translation();
    }

    /// شمارهٔ جمله‌های پیدا شده و عنوان فهرست آن‌ها؛ متن خالی، جمله‌های همین لحظه است.
    fn search(&self, text: &str) -> (String, Vec<usize>) {
        let film = self.film.borrow();
        let lines = film.dialogue.lines();
        let is_blank = text.trim().is_empty();
        let title = if self.is_empty() {
            "اول یک فیلم باز کنید."
        } else if lines.is_empty() {
            "این فیلم زیرنویس متنی ندارد. با افزودن فایل زیرنویس، جمله‌ها پیدا می‌شوند."
        } else if is_blank {
            "همین دور و بر گفته شد"
        } else {
            ""
        };
        let found = if is_blank {
            let now = self.position() - self.subtitle_delay();
            let next = lines.partition_point(|l| l.start < now);
            (next.saturating_sub(4)..(next + 3).min(lines.len())).collect()
        } else {
            film.dialogue.search(text)
        };
        let title = match (title, found.len()) {
            ("", 0) => "کسی چنین جمله‌ای نگفته است. یک کلمهٔ کوتاه‌تر بنویسید.".to_owned(),
            ("", n) => persian(&format!("{n} جمله")),
            (title, _) => title.to_owned(),
        };
        (title, found)
    }

    fn find(&self, text: &str) {
        text.trim().clone_into(&mut self.query.borrow_mut());
        let (title, mut found) = self.search(text);
        let film = self.film.borrow();
        let lines = film.dialogue.lines();
        let duration = self.player.as_ref().map_or(0.0, |p| p.status().duration);
        let entries: Vec<_> = found
            .iter()
            .take(MOST_HITS)
            .map(|i| {
                let line = &lines[*i];
                let scene = film.scene((line.start + 1.0) / duration.max(1.0));
                Hit {
                    text: line.text.as_str().into(),
                    time: line.start as f32,
                    picture: scene.map(Image::from_rgba8).unwrap_or_default(),
                }
            })
            .collect();
        drop(film);
        self.model().set_hits_title(title.into());
        self.model().set_hits(ModelRc::new(VecModel::from(entries)));
        found.shrink_to_fit();
        self.hits.replace(found);
        self.map_key.take();
        self.show_map();
    }

    // --- صدا و تصویر ---

    fn tune(&self, change: impl FnOnce(&mut Tuning)) {
        let before = *self.tuning.borrow();
        change(&mut self.tuning.borrow_mut());
        let after = *self.tuning.borrow();
        if before == after {
            return;
        }
        if before.sound != after.sound {
            self.apply_sound();
        }
        self.show_tuning();
        self.refresh_comparison();
        self.show_map();
    }

    /// صدایی که اکنون باید شنیده شود.
    fn wanted_sound(&self) -> Sound {
        let mut sound = if self.holding.get() {
            Sound::default()
        } else {
            self.tuning.borrow().sound
        };
        if self.replay.borrow().is_some() {
            sound.voice = sound.voice.max(REPLAY_VOICE);
        }
        sound
    }

    /// عوض کردن زندهٔ صدا، بدون قطع شدن.
    fn apply_sound(&self) {
        let sound = self.wanted_sound();
        if !self.sound_ready.get() {
            self.build_sound();
            return;
        }
        self.run(|p| {
            for c in sound.commands() {
                p.tune_sound(&c.filter, c.name, c.value)?;
            }
            Ok(())
        });
        // mpv با هر پرش زنجیره را از نو می‌سازد؛ عددهای تازه باید در متن آن هم باشند.
        let id = self.id;
        self.sound_timer
            .start(TimerMode::SingleShot, SOUND_SETTLES, move || {
                if let Some(this) = app::window(id) {
                    this.build_sound();
                }
            });
    }

    /// ساختن زنجیره با عددهای کنونی؛ پیش از پرش یا باز شدن فیلم شنیده نمی‌شود.
    pub fn build_sound(&self) {
        let sound = self.wanted_sound();
        if sound.is_plain()
            && !settings().clear_speech
            && !self.is_dubbing()
            && !self.sound_ready.get()
        {
            return;
        }
        self.sound_ready.set(true);
        self.sound_timer.stop();
        self.run(|p| p.set_sound_graph(&sound.graph()));
    }

    fn show_tuning(&self) {
        let tuning = *self.tuning.borrow();
        let (sound, look) = (tuning.sound, tuning.look);
        let model = self.model();
        model.set_sound(SoundValues {
            voice: sound.voice,
            level: sound.level,
            bass: sound.bass,
        });
        let mood = Mood::of(&sound).and_then(|m| MOODS.iter().position(|x| *x == m));
        model.set_mood(mood.map_or(-1, |i| i as i32));
        model.set_bands(ModelRc::new(VecModel::from(sound.bands.to_vec())));
        model.set_curve(curve(&sound.bands).into());
        model.set_picture(PictureValues {
            dark: look.dark,
            vivid: look.vivid,
            noise: look.noise,
            sharp: look.sharp,
            bright: look.bright,
            contrast: look.contrast,
            warm: look.warm,
            saturation: look.saturation,
        });
    }

    // --- باز کردن ---

    pub fn is_empty(&self) -> bool {
        self.playlist.borrow().current().is_none()
    }

    pub fn bring_to_front(&self) {
        self.ui.window().set_minimized(false);
        self.ui.window().with_winit_window(|w| w.focus_window());
    }

    /// باز کردن فایل از داخل همین پنجره، طبق تنظیم «باز کردن فایل جدید».
    fn open_here(&self, files: &[PathBuf]) {
        if files.is_empty() {
            return;
        }
        if let Err(e) = app::open(files, OpenSource::Window { sender: self.id }) {
            self.notify(&format!("پنجرهٔ جدید باز نشد: {e}"));
        }
    }

    pub fn open_address(&self, address: &str) {
        if is_web(address) {
            self.load(Playlist::address(address));
            if self.ui.get_panel() == Panel::Open {
                self.show_panel(Panel::Open);
            }
        } else {
            self.open_here(&[PathBuf::from(address)]);
        }
    }

    /// فایل زیرنویس به ویدئوی باز افزوده می‌شود و بقیه باز می‌شوند.
    fn receive_dropped(&self, files: Vec<PathBuf>) {
        let (subtitles, videos): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| {
            f.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| SUBTITLE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        });
        self.open_here(&videos);
        if !videos.is_empty() || subtitles.is_empty() {
            return;
        }
        if self.is_empty() {
            self.notify("اول ویدئو را باز کنید، بعد زیرنویس را اضافه کنید.");
        }
        for file in subtitles {
            self.run(|p| p.add_track(TrackKind::Subtitle, &file));
        }
    }

    fn ask_for_track(self: &Rc<Self>, kind: TrackKind) {
        let (title, extensions) = match kind {
            TrackKind::Subtitle => ("افزودن زیرنویس", SUBTITLE_EXTENSIONS),
            TrackKind::Audio => ("افزودن صدا یا دوبله", AUDIO_EXTENSIONS),
        };
        self.pick_files(title, extensions, move |this, files| {
            for file in files {
                this.run(|p| p.add_track(kind, &file));
            }
        });
    }

    fn ask_for_files(self: &Rc<Self>) {
        self.pick_files(
            "باز کردن ویدئو",
            VIDEO_EXTENSIONS,
            |this, files| {
                this.open_here(&files);
            },
        );
    }

    fn pick_files(
        self: &Rc<Self>,
        title: &str,
        extensions: &[&str],
        then: impl FnOnce(Rc<Self>, Vec<PathBuf>) + 'static,
    ) {
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title(title)
            .add_filter("فایل‌های قابل استفاده", extensions)
            .add_filter("همهٔ فایل‌ها", &["*"])
            .set_parent(&self.ui.window().window_handle());
        if let Some(folder) = self
            .playlist
            .borrow()
            .current()
            .and_then(|item| item.path.parent())
        {
            dialog = dialog.set_directory(folder);
        }
        let weak = Rc::downgrade(self);
        let result = slint::spawn_local(async move {
            let Some(files) = dialog.pick_files().await else {
                return;
            };
            let files: Vec<_> = files.iter().map(|f| f.path().to_path_buf()).collect();
            if let Some(this) = weak.upgrade() {
                then(this, files);
            }
        });
        if let Err(e) = result {
            self.notify(&format!("پنجرهٔ انتخاب فایل باز نشد: {e}"));
        }
    }

    pub fn load(&self, playlist: Playlist) {
        let file = playlist.current().map(|item| item.path.clone());
        self.playlist.replace(playlist);
        if let Some(file) = file {
            self.play(&file);
        }
    }

    /// جابه‌جایی در فهرست؛ `step` می‌گوید جای پخش عوض شد یا نه.
    fn go(&self, step: impl FnOnce(&mut Playlist) -> bool) {
        let file = {
            let mut playlist = self.playlist.borrow_mut();
            if !step(&mut playlist) {
                return;
            }
            playlist.current().map(|item| item.path.clone())
        };
        if let Some(file) = file {
            self.play(&file);
        }
    }

    /// `false` یعنی فیلم دیگری در فهرست نیست.
    pub fn play_next(&self) -> bool {
        let more = self.playlist.borrow().has_next();
        self.go(|list| list.go_next().is_some());
        more
    }

    fn play(&self, file: &Path) {
        self.show_playlist();
        if self.video.borrow().is_none() {
            self.pending.replace(Some(file.to_path_buf()));
            return;
        }
        self.remember();
        self.end_replay();
        self.forget_film();
        self.forget_smoothing();
        self.forget_health();
        let Some(address) = file.to_str() else {
            self.notify(&PlayerError::InvalidPath.to_string());
            return;
        };
        address.clone_into(&mut self.address.borrow_mut());
        self.suggest();
        self.was_ended.set(false);

        let memory = app::film(address);
        if let Some(memory) = &memory
            && !memory.tuning.is_empty()
        {
            self.tune(|t| *t = Tuning::from_changes(&memory.tuning));
        }
        let start = memory.as_ref().and_then(Memory::resume_at).unwrap_or(0.0);
        self.offer_recap(start, memory.map_or(0, |m| m.seen), address);
        self.build_sound();
        if is_web(address) {
            self.open_from_web(address, start);
        } else {
            self.web.leave();
            self.show_qualities();
            self.run(|p| p.open_address(address, start));
        }
        if start > 0.0 {
            let from_start = self
                .input
                .bindings
                .borrow()
                .inputs(Action::FromStart)
                .first()
                .map(|i| format!("، {}: از اول", input_label(i)))
                .unwrap_or_default();
            self.notify(&format!("ادامه از {}{from_start}", clock(start)));
        }
    }

    // --- شناخت فیلم ---

    fn forget_film(&self) {
        self.keep_study();
        self.studied.set(false);
        self.analysis.take();
        self.reading.borrow().store(true, Ordering::Relaxed);
        self.generation.set(self.generation.get() + 1);
        self.film.replace(Film::default());
        self.dialogue_tracks.set((None, None));
        self.forget_sync();
        self.forget_titles();
        self.forget_talk();
        self.forget_dub();
        self.forget_captions();
        self.tracks.borrow_mut().clear();
        self.hits.borrow_mut().clear();
        self.query.borrow_mut().clear();
        self.map_key.take();
        self.model().set_position(0.0);
        self.model().set_duration(0.0);
        self.show_map();
    }

    /// خواندن جمله‌های زیرنویس انتخاب‌شده (یا اولین زیرنویس) و یک زبان دیگر.
    fn read_dialogue(&self) {
        // زیرنویسی که «چی گفت؟» موقتاً روشن کرده است چیزی را عوض نمی‌کند.
        if self.replay.borrow().is_some() {
            return;
        }
        let tracks = self.tracks.borrow();
        let subtitles: Vec<_> = tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Subtitle)
            .collect();
        let main = subtitles
            .iter()
            .find(|t| t.selected)
            .or(subtitles.iter().find(|t| !t.forced))
            .or(subtitles.first())
            .copied();
        let other = main.and_then(|main| {
            subtitles
                .iter()
                .find(|t| t.id != main.id && t.language != main.language)
                .copied()
        });
        let ids = (main.map(|t| t.id), other.map(|t| t.id));
        let old = self.dialogue_tracks.replace(ids);
        let grown = self.dialogue_grown.take();
        if old == ids && !grown {
            // شاید همان زیرنویس تازه روشن شده باشد.
            self.sync_soon();
            return;
        }
        if old.0 == ids.0 || self.same_words(old.0, ids.0) {
            self.subtitle_renewed(ids.0);
        } else if old.0 != ids.0 {
            self.subtitle_changed();
        }
        let sources = [main, other].map(|t| t.map(|t| self.source_of(t)));
        self.reading.borrow().store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.reading.replace(cancel.clone());
        let id = self.id;
        std::thread::spawn(move || {
            for (i, source) in sources.into_iter().enumerate() {
                let dialogue = source.map(|s| s.read(&cancel)).unwrap_or_default();
                let cancel = cancel.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    let Some(this) = app::window(id) else { return };
                    let mut loaded = false;
                    {
                        let mut film = this.film.borrow_mut();
                        if i == 0 {
                            film.dialogue = dialogue;
                            loaded = true;
                        } else {
                            film.translation = dialogue;
                        }
                    }
                    this.map_key.take();
                    if loaded {
                        this.subtitle_loaded(ids.0);
                    }
                    if this.ui.get_panel() == Panel::Find {
                        let query = this.query.borrow().clone();
                        this.find(&query);
                    }
                });
            }
        });
    }

    /// فایل زیرنویس کامل‌تر شده است. mpv شاید همان شماره را به نسخهٔ تازه بدهد.
    pub fn reread_dialogue(&self) {
        self.dialogue_grown.set(true);
        self.read_dialogue();
    }

    /// جایی که متن این زیرنویس از آن خوانده می‌شود.
    pub fn source_of(&self, track: &Track) -> Source {
        if let Some(file) = &track.external_file {
            return Source::File(PathBuf::from(file));
        }
        // شماره بین زیرنویس‌های داخل خود ویدئوست.
        let tracks = self.tracks.borrow();
        let inside = tracks.iter().filter(|t| {
            t.kind == TrackKind::Subtitle && t.external_file.is_none() && t.id <= track.id
        });
        Source::Inside(PathBuf::from(&*self.address.borrow()), inside.count())
    }

    pub fn redraw_map(&self) {
        self.map_key.take();
    }

    pub fn is_replaying(&self) -> bool {
        self.replay.borrow().is_some()
    }

    fn show_map(&self) {
        let Some(player) = &self.player else { return };
        let status = player.status();
        let scale = self.ui.window().scale_factor() * self.zoom_of_ui();
        let width = (self.ui.get_map_width() * self.ui.window().scale_factor()) as u32;
        if width == 0 {
            return;
        }
        let tuning = *self.tuning.borrow();
        let (level, vivid) = if self.holding.get() {
            (0.0, 0.0)
        } else {
            (
                tuning.sound.level,
                tuning.look.vivid + tuning.look.saturation,
            )
        };
        let chapters: Vec<f64> = self.chapters().iter().map(|c| c.start).collect();
        let key = MapKey {
            size: (width, (92.0 * scale) as u32),
            duration: status.duration.to_bits(),
            // هر خط نقشه چند پیکسل است؛ حرکت کمتر از آن دیده نمی‌شود.
            played: (status.position / status.duration.max(1.0) * f64::from(width) / 4.0) as u64,
            hover: self.hover.get().map(f32::to_bits),
            level: level.to_bits(),
            vivid: vivid.to_bits(),
            delay: (status.subtitle_delay * 1000.0) as i64,
            chapters: chapters.len(),
        };
        if self.map_key.borrow().as_ref() == Some(&key) {
            return;
        }
        let hits = self.hits.borrow();
        let film = self.film.borrow();
        // جای گفتار فقط وقتی کشیده می‌شود که جمله‌ای برای کشیدن نباشد.
        let speech = if film.dialogue.is_empty() {
            self.with_speech(spoken)
        } else {
            Vec::new()
        };
        let map = film.draw_map(&MapView {
            width: key.size.0,
            height: key.size.1,
            scale,
            duration: status.duration,
            position: status.position,
            hover: self.hover.get(),
            hits: (!self.query.borrow().is_empty()).then_some(hits.as_slice()),
            level,
            vivid,
            subtitle_delay: status.subtitle_delay,
            titles: &self.title_ranges(),
            chapters: &chapters,
            speech: &speech,
        });
        self.model().set_map(Image::from_rgba8(map));
        self.map_key.replace(Some(key));
    }

    fn show_preview(&self) {
        let Some(at) = self.hover.get() else { return };
        let film = self.film.borrow();
        let duration = self.player.as_ref().map_or(0.0, |p| p.status().duration);
        let time = f64::from(at) * duration - self.subtitle_delay();
        let line = film.dialogue.at(time).map(|l| l.text.clone());
        let scene = film.scene(at.into()).map(Image::from_rgba8);
        self.model().set_preview(scene.unwrap_or_default());
        self.model()
            .set_preview_line(line.unwrap_or_default().into());
        self.model()
            .set_preview_part(self.part_name(f64::from(at) * duration).into());
    }

    // --- یاد فیلم‌ها ---

    fn remember(&self) {
        let Some(player) = &self.player else { return };
        self.remembered.set(Instant::now());
        let status = player.status();
        let volume = status.volume.round() as u32;
        if volume != settings().volume {
            app::save_quietly(|s| s.volume = volume);
        }
        let address = self.address.borrow().clone();
        if self.web.is_live()
            || address.is_empty()
            || status.duration <= 0.0
            || status.error.is_some()
        {
            return;
        }
        let at = status.position / status.duration;
        if let Some(scene) = self.film.borrow().scene(at)
            && let Err(e) = save_frame(&address, &scene)
        {
            eprintln!("history: {e}");
        }
        let mark = app::mark(&address);
        app::remember(Memory {
            address,
            position: self.recap.home().unwrap_or(status.position),
            duration: status.duration,
            seen: today(),
            tuning: self.tuning.borrow().changes(),
            mark,
        });
    }

    fn show_films(&self) {
        let entries: Vec<_> = recent_films()
            .into_iter()
            .map(|film| {
                let name = Path::new(&film.address)
                    .file_name()
                    .map_or(film.address.clone(), |n| n.to_string_lossy().into_owned());
                let web = is_web(&film.address);
                let left = match film.resume_at() {
                    Some(at) => format!("{} مانده", clock(film.duration - at)),
                    None if film.position >= 1.0 && film.duration > 0.0 => "تمام شده".to_owned(),
                    None => String::new(),
                };
                FilmEntry {
                    name: if web { name } else { title_name(&name) }.into(),
                    picture: Image::load_from_path(&frame_file(&film.address)).unwrap_or_default(),
                    progress: (film.position / film.duration.max(1.0)).clamp(0.0, 1.0) as f32,
                    left: left.into(),
                    web,
                }
            })
            .collect();
        self.model()
            .set_films(ModelRc::new(VecModel::from(entries)));
    }

    // --- وضعیت پخش ---

    /// اجرای یک فرمان پخش و نشان دادن نتیجه یا خطای آن.
    pub fn run(&self, command: impl FnOnce(&Player) -> Result<(), PlayerError>) {
        let Some(player) = &self.player else { return };
        if let Err(e) = command(player) {
            self.notify(&e.to_string());
        }
        self.refresh();
    }

    /// رویدادهای تازهٔ mpv.
    fn poll(self: &Rc<Self>) {
        let Some(player) = &self.player else { return };
        let poll = player.poll();
        if poll.track_rejected {
            self.notify("این فایل اضافه نشد. زیرنویس یا صدای قابل استفاده‌ای در آن نیست.");
        }
        if !poll.picture_errors.is_empty() {
            self.picture_failed(&poll.picture_errors);
        }
        if let Some(picture) = poll.picture {
            self.picture_came(picture);
        }
        if poll.ready {
            // یک رندر فرصت دارد شیدرها را آماده کند؛ بعد زمان پخش جلو می‌رود.
            self.ui.window().request_redraw();
            let weak = Rc::downgrade(self);
            Timer::single_shot(Duration::from_millis(80), move || {
                if let Some(this) = weak.upgrade() {
                    this.run(Player::begin);
                    this.study();
                    let duration = this.player.as_ref().map_or(0.0, |p| p.status().duration);
                    this.look_for_titles(duration);
                    this.recall_captions();
                    this.mention_languages();
                }
            });
        }
        self.refresh();
        let ended = player.status().state == PlaybackState::Ended;
        if ended && !self.was_ended.replace(ended) {
            self.end_replay();
            // آخر فیلم را خود تلویزیون می‌گوید؛ چند ثانیه از آن بریده نشود.
            if !self.tv.is_on() {
                self.play_next();
            }
        } else {
            self.was_ended.set(ended);
        }
    }

    /// هماهنگ کردن رابط با وضعیت پخش. ویژگی‌های بدون تغییر باعث بازترسیم نمی‌شوند.
    fn refresh(&self) {
        let Some(player) = &self.player else { return };
        let mut status = player.status();
        if let Some((volume, muted)) = self.tv.volume() {
            (status.volume, status.muted) = (f64::from(volume), muted);
        }
        let model = self.model();
        let playing = status.state == PlaybackState::Playing;
        if playing && !model.get_playing() {
            self.pointer_moved();
        }
        model.set_playing(playing);
        model.set_volume(status.volume as f32);
        model.set_muted(status.muted);
        model.set_subtitle_delay(delay_label(status.subtitle_delay).into());
        model.set_audio_delay(delay_label(status.audio_delay).into());
        self.show_tracks(player.tracks());
        let message = if self.reconnect(&status) {
            String::new()
        } else {
            let address = self.address.borrow();
            let error = status.error.as_deref();
            error
                .map(|e| playback_error(e, &address))
                .unwrap_or_default()
        };
        self.ui.set_message(message.into());
        self.ui
            .set_on_top(always_on_top(settings().always_on_top, status.state));
        self.place_subtitles();
    }

    fn show_tracks(&self, tracks: Vec<Track>) {
        if *self.tracks.borrow() == tracks {
            return;
        }
        let entries = |kind| {
            let entries: Vec<_> = tracks
                .iter()
                .filter(|t| t.kind == kind)
                .enumerate()
                .map(|(i, track)| TrackEntry {
                    id: i32::try_from(track.id).unwrap_or_default(),
                    label: track_label(track, i + 1).into(),
                    note: track_note(track).into(),
                    selected: track.selected,
                })
                .collect();
            entries
        };
        let current = |kind| {
            let mut same = tracks.iter().filter(|t| t.kind == kind);
            let at = same.clone().position(|t| t.selected)?;
            Some(short_label(same.nth(at)?, at + 1))
        };
        let subtitles = entries(TrackKind::Subtitle);
        let model = self.model();
        model.set_subtitle_language(current(TrackKind::Subtitle).unwrap_or_default().into());
        model.set_audio_language(current(TrackKind::Audio).unwrap_or_default().into());
        model.set_subtitle_shown(subtitles.iter().any(|t| t.selected));
        model.set_subtitles(ModelRc::new(VecModel::from(subtitles)));
        model.set_audios(ModelRc::new(VecModel::from(entries(TrackKind::Audio))));
        self.tracks.replace(tracks);
        self.show_bar();
        self.read_dialogue();
        self.refresh_captions(false);
        self.subtitles_grew();
        self.show_captions();
    }

    fn tick(self: &Rc<Self>) {
        let Some(player) = &self.player else { return };
        let status = player.status();
        let model = self.model();
        model.set_position(status.position as f32);
        self.look_for_fonts();
        awake::keep();
        self.show_taskbar();
        self.watch_study();
        crate::log::keep_small();
        if model.get_duration() != status.duration as f32 {
            model.set_duration(status.duration as f32);
            self.show_bar();
        }
        let finished = self
            .replay
            .borrow()
            .as_ref()
            .is_some_and(|r| status.position - status.subtitle_delay > r.end + 0.25);
        // جای فیلم تا رسیدن پرش، جای قبلی است و تکرار را زود تمام می‌کرد.
        if finished && !player.is_jumping() {
            self.end_replay();
        }
        if self.ui.get_controls_shown() || self.hover.get().is_some() {
            self.show_map();
        }
        self.watch_titles(status.position, status.state == PlaybackState::Playing);
        self.tell_captions(self.recap.home().unwrap_or(status.position));
        self.watch_faces(status.position);
        self.place_subtitles();
        let stage = self.stage();
        let frame = self.film_frame(stage);
        let film_width = f64::from(frame[2] - frame[0]) * f64::from(stage.0);
        self.watch_ai(&status, film_width);
        self.watch_smoothing(&status);
        self.watch_health(&status);
        if self.ui.get_panel() == Panel::Enhance {
            self.show_smoothing();
        }
        self.refresh_ai();
        self.refresh_panel_state();
        if self.remembered.get().elapsed() > REMEMBER_EVERY && model.get_playing() {
            self.remember();
        }
        self.web.playing(&status);
        if status.buffering {
            self.notify("در حال گرفتن فیلم از وب");
        }
        if std::env::var_os("MAKA_STATS").is_some() {
            println!(
                "window={} state={:?} t={:.2} dropped={} top={} speed={:.2} lines={} vol={} muted={} panel={:?} ring={} typing={} osd={:?} full={} ai={} tuning={:?} titles={} recap={} skip={:?} captions={} translate={} smooth={} scenes={} who={} dub={}",
                self.id,
                status.state,
                status.position,
                status.dropped_frames,
                self.ui.get_on_top(),
                status.speed,
                self.film.borrow().dialogue.lines().len(),
                status.volume,
                status.muted,
                self.ui.get_panel(),
                self.ui.get_ring(),
                self.ui.get_typing(),
                if self.ui.get_osd_shown() {
                    self.ui.get_osd()
                } else {
                    Default::default()
                },
                self.ui.get_fullscreen(),
                self.ai.describe(),
                self.tuning.borrow().changes(),
                self.titles.describe(),
                self.recap.describe(),
                self.model().get_skip(),
                self.describe_captions(),
                self.describe_translation(),
                self.describe_smoothing(),
                self.describe_seeing(),
                self.describe_faces(),
                self.describe_dub(),
            );
        }
    }

    fn refresh_panel_state(&self) {
        let panel = self.ui.get_panel();
        if self.ui.get_comparing() != self.can_compare()
            || self.magnified.get() && panel != Panel::Enhance
            || !self.query.borrow().is_empty() && panel != Panel::Find
        {
            self.refresh_comparison();
        }
        if panel == Panel::Picture {
            self.want_histogram.set(true);
            self.ui.window().request_redraw();
        }
    }

    /// زیرنویس بالای کنترل‌ها بماند تا زیر آن‌ها پنهان نشود.
    fn place_subtitles(&self) {
        let window = self.ui.window();
        let height = window.size().height as f32 / window.scale_factor();
        let controls = 178.0 * self.zoom_of_ui();
        let position = if self.ui.get_controls_shown() && height > controls {
            f64::from(100.0 * (1.0 - controls / height)).round()
        } else {
            100.0
        };
        if let Some(player) = &self.player
            && self.subtitle_position.replace(position) != position
            && let Err(e) = player.set_subtitle_position(position)
        {
            eprintln!("subtitles: {e}");
        }
    }

    fn show_playlist(&self) {
        let playlist = self.playlist.borrow();
        let entries: Vec<_> = playlist
            .items()
            .iter()
            .enumerate()
            .map(|(index, item)| PlaylistEntry {
                name: display_name(&item.name).into(),
                current: index == playlist.current_index(),
            })
            .collect();
        let model = self.model();
        model.set_playlist(ModelRc::new(VecModel::from(entries)));
        model.set_has_previous(playlist.has_previous());
        model.set_has_next(playlist.has_next());
        model.set_has_file(playlist.current().is_some());
        let title = playlist
            .current()
            .map(|item| format!("{} — Maka Player", title_name(&item.name)));
        self.ui
            .set_window_title(title.unwrap_or_else(|| "Maka Player".to_owned()).into());
    }

    pub fn show_settings(&self) {
        let Settings {
            always_on_top,
            open_mode,
            auto_add_folder_videos,
            subtitle_size,
            fine_scaling,
            debanding,
            sites,
            sync_subtitles,
            skip_titles,
            clear_speech,
            ..
        } = settings();
        let model = self.model();
        let mode = AlwaysOnTop::ALL.iter().position(|m| *m == always_on_top);
        model.set_top_mode(mode.map_or(0, |i| i as i32));
        model.set_new_window(open_mode == OpenMode::NewWindow);
        model.set_auto_add(auto_add_folder_videos);
        model.set_subtitle_size(i32::try_from(subtitle_size).unwrap_or(100));
        model.set_fine_scaling(fine_scaling);
        model.set_debanding(debanding);
        model.set_sync_subtitles(sync_subtitles);
        model.set_skip_titles(skip_titles);
        model.set_clear_speech(clear_speech);
        self.refresh_talk();
        self.show_dub();
        self.show_look();
        self.show_bar_setup();
        self.show_refresh();
        self.show_keys();
        self.show_sites(sites);
        self.show_smoothing();
        self.ui.window().request_redraw();
        self.refresh_ai();
        self.run(|p| {
            p.set_subtitle_size(subtitle_size.into())?;
            p.set_fine_scaling(fine_scaling)?;
            p.set_debanding(debanding)
        });
    }

    pub fn show_key_entries(&self, bindings: &Bindings) {
        let entries: Vec<_> = Action::ALL
            .iter()
            .map(|action| {
                let label = |slot: usize| {
                    bindings
                        .inputs(*action)
                        .get(slot)
                        .map(|i: &String| input_label(i))
                        .unwrap_or_default()
                };
                KeyEntry {
                    title: action.title().into(),
                    first: label(0).into(),
                    second: label(1).into(),
                }
            })
            .collect();
        self.model().set_keys(ModelRc::new(VecModel::from(entries)));
    }

    /// نشان دادن کنترل‌ها و پنهان کردن دوباره پس از چند ثانیه بی‌حرکتی.
    pub fn pointer_moved(&self) {
        self.ui.set_pointer_active(true);
        if self.magnified.get() {
            self.ui.window().request_redraw();
        }
        self.place_subtitles();
        let ui = self.ui.as_weak();
        self.hide_timer
            .start(TimerMode::SingleShot, HIDE_CONTROLS_AFTER, move || {
                if let Some(ui) = ui.upgrade() {
                    ui.set_pointer_active(false);
                }
            });
    }

    /// بازخورد بزرگ و کوتاه یک کار.
    pub fn osd(&self, icon: &str, text: &str, bar: Option<f64>) {
        self.ui.set_osd_icon(icon.into());
        self.ui.set_osd(text.into());
        self.ui.set_osd_bar(bar.map_or(-1.0, |b| b as f32));
        self.ui.set_osd_shown(true);
        let ui = self.ui.as_weak();
        self.osd_timer
            .start(TimerMode::SingleShot, OSD_TIME, move || {
                if let Some(ui) = ui.upgrade() {
                    ui.set_osd_shown(false);
                }
            });
    }

    pub fn notify(&self, text: &str) {
        self.ui.set_notice(text.into());
        let ui = self.ui.as_weak();
        self.notice_timer
            .start(TimerMode::SingleShot, NOTICE_TIME, move || {
                if let Some(ui) = ui.upgrade() {
                    ui.set_notice("".into());
                }
            });
    }
}

/// جایی که جمله‌های یک زیرنویس از آن خوانده می‌شود.
pub enum Source {
    File(PathBuf),
    /// شماره بین زیرنویس‌های داخل ویدئو
    Inside(PathBuf, usize),
}

impl Source {
    pub fn read(self, cancel: &AtomicBool) -> Dialogue {
        let read = match &self {
            Self::File(file) => Dialogue::from_file(file),
            Self::Inside(video, _) if is_web(&video.to_string_lossy()) => {
                return Dialogue::default();
            }
            Self::Inside(video, number) => {
                Dialogue::from_video(video, *number, &|| cancel.load(Ordering::Relaxed))
            }
        };
        read.unwrap_or_else(|e| {
            eprintln!("dialogue: {e}");
            Dialogue::default()
        })
    }
}

/// فیلم‌هایی که هنوز باز شدنی‌اند، تازه‌ترین اول.
/// صدایی به زبانی جز زبان `own`؛ صدای هم‌زبان معمولاً توضیح کارگردان است.
fn other_voice<'a>(tracks: &'a [Track], own: &Track) -> Option<&'a Track> {
    let mut others = tracks.iter().filter(|t| t.id != own.id);
    others.find(|t| t.language.is_none() || t.language != own.language)
}

fn recent_films() -> Vec<Memory> {
    app::films()
        .into_iter()
        .filter(|f| is_web(&f.address) || Path::new(&f.address).is_file())
        .take(RECENT)
        .collect()
}

fn frames_folder() -> PathBuf {
    default_settings_path().with_file_name("frames")
}

fn frame_file(address: &str) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    address.hash(&mut hasher);
    frames_folder().join(format!("{:016x}.png", hasher.finish()))
}

/// آخرین صحنهٔ دیده‌شده، برای کارت «ادامهٔ تماشا».
fn save_frame(address: &str, picture: &SharedPixelBuffer<Rgba8Pixel>) -> std::io::Result<()> {
    std::fs::create_dir_all(frames_folder())?;
    let file = std::fs::File::create(frame_file(address))?;
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(file),
        picture.width(),
        picture.height(),
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(std::io::Error::other)?;
    writer
        .write_image_data(picture.as_bytes())
        .map_err(std::io::Error::other)
}

/// نمودار پخش نور در سه رنگ، از نمونهٔ کوچک تصویر نمایش‌داده‌شده.
fn draw_histogram(sample: &[u8]) -> Image {
    const COLUMNS: usize = 64;
    const SCALE: usize = 6;
    const HEIGHT: usize = 78;
    let mut counts = [[0f32; COLUMNS]; 3];
    for pixel in sample.as_chunks::<4>().0 {
        for (channel, value) in counts.iter_mut().zip(pixel) {
            channel[usize::from(*value) * COLUMNS / 256] += 1.0;
        }
    }
    let width = COLUMNS * SCALE;
    let mut picture = SharedPixelBuffer::<Rgba8Pixel>::new(width as u32, HEIGHT as u32);
    let pixels = picture.make_mut_slice();
    pixels.fill(Rgba8Pixel::new(0, 0, 0, 0));
    for x in 0..width {
        let at = x as f32 / width as f32 * (COLUMNS - 1) as f32;
        let (left, part) = (at as usize, at.fract());
        let tall = counts.map(|c| {
            let value = c[left] * (1.0 - part) + c[(left + 1).min(COLUMNS - 1)] * part;
            (value.sqrt() * 3.0).min(HEIGHT as f32 - 6.0)
        });
        for y in 0..HEIGHT {
            let on = tall.map(|t| (HEIGHT - y) as f32 <= t);
            if on.contains(&true) {
                let level = |on: bool| if on { 226 } else { 58 };
                pixels[y * width + x] =
                    Rgba8Pixel::new(level(on[0]), level(on[1]), level(on[2]), 205);
            }
        }
    }
    Image::from_rgba8(picture)
}

/// تأخیر بعدی؛ گام صفر یعنی بدون تأخیر.
fn next_delay(current: f64, step: i32) -> f64 {
    if step == 0 {
        return 0.0;
    }
    // گرد کردن، تا خطای جمع اعشاری روی هم جمع نشود.
    ((current / DELAY_STEP).round() + f64::from(step)) * DELAY_STEP
}

fn next_size(current: u32, step: i32) -> u32 {
    if step == 0 {
        return 100;
    }
    current
        .saturating_add_signed(step * SIZE_STEP)
        .clamp(*SUBTITLE_SIZES.start(), *SUBTITLE_SIZES.end())
}

fn place_window(window: &WinitWindow, id: WindowId) {
    let Some(monitor) = window
        .current_monitor()
        .or_else(|| window.primary_monitor())
    else {
        return;
    };
    let scale = monitor.scale_factor();
    let screen = monitor.size().to_logical::<f64>(scale);
    let origin = monitor.position().to_logical::<f64>(scale);
    let (x, y, width, height) = initial_place((screen.width, screen.height), id);
    let _ = window.request_inner_size(LogicalSize::new(width, height));
    window.set_outer_position(LogicalPosition::new(origin.x + x, origin.y + y));
}

/// جا و اندازهٔ آغازین پنجره در نمایشگر: وسط، با جابه‌جایی کوچک برای پنجره‌های بعدی.
fn initial_place((width, height): (f64, f64), id: WindowId) -> (f64, f64, f64, f64) {
    /// جای نوار عنوان و نوار وظیفه.
    const RESERVED: f64 = 100.0;
    const STEP: f64 = 28.0;
    const STEPS: u64 = 3;
    let room = height - RESERVED - STEP * (STEPS - 1) as f64;
    let h = room.min(700.0).min(width * 0.85 / 1.7).max(360.0);
    let w = (h * 1.7).max(640.0);
    let offset = ((id - 1) % STEPS) as f64 * STEP;
    let x = ((width - w) / 2.0).max(0.0) + offset;
    let y = ((room - h) / 2.0).max(0.0) + offset;
    (x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::{initial_place, next_delay, next_size};

    #[test]
    fn delay_and_size_steps_stay_exact_and_in_range() {
        let mut delay = 0.0;
        for _ in 0..30 {
            delay = next_delay(delay, 1);
        }
        assert!((delay - 3.0_f64).abs() < 1e-9);
        assert_eq!(next_delay(delay, 0), 0.0);
        assert_eq!(next_size(200, 1), 200);
        assert_eq!(next_size(50, -1), 50);
        assert_eq!(next_size(150, 0), 100);
        assert_eq!(next_size(100, -1), 90);
    }

    #[test]
    fn windows_open_above_the_taskbar() {
        // 2560x1440 با بزرگ‌نمایی ۲۰۰٪، 1920x1080 با ۱۰۰٪ و 1366x768.
        for screen in [(1280.0, 720.0), (1920.0, 1080.0), (1366.0, 768.0)] {
            for id in 1..=4 {
                let (x, y, w, h) = initial_place(screen, id);
                let title_and_taskbar = 32.0 + 48.0;
                assert!(x >= 0.0 && x + w <= screen.0, "{screen:?} {id}");
                assert!(
                    y >= 0.0 && y + h + title_and_taskbar <= screen.1,
                    "{screen:?} {id}"
                );
            }
        }
    }
}
