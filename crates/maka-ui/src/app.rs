//! پنجره‌های پخش و هماهنگی آن‌ها با تنظیمات.
//!
//! هر پنجره موتور پخش و فهرست خودش را دارد. وضعیت مشترک (تنظیمات و فهرست
//! پنجره‌ها) فقط در نخ رابط و در [`APP`] نگه‌داری می‌شود.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

use maka_core::{
    OpenDecision, OpenSource, PlaybackState, WindowContext, WindowId, always_on_top, decide_open,
};
use maka_library::{Playlist, VIDEO_EXTENSIONS, display_name, title_name};
use maka_player::{Player, PlayerError, Track, TrackKind};
use maka_settings::{AlwaysOnTop, OpenMode, SUBTITLE_SIZES, Settings, SettingsStore};
use slint::winit_030::winit::dpi::{LogicalPosition, LogicalSize};
use slint::winit_030::winit::event::{ElementState, KeyEvent, WindowEvent};
use slint::winit_030::winit::keyboard::{Key, KeyCode, PhysicalKey};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::window::Window as WinitWindow};
use slint::{
    CloseRequestResponse, ComponentHandle, ModelRc, PlatformError, RenderingState, Timer,
    TimerMode, VecModel,
};

use crate::labels::{delay_label, track_label};
use crate::video::Video;

slint::include_modules!();

const HIDE_CONTROLS_AFTER: Duration = Duration::from_secs(3);
const NOTICE_TIME: Duration = Duration::from_secs(4);
/// ارتفاع نوار کنترل؛ با `Theme.bar-height` یکی است.
const BAR_HEIGHT: f32 = 92.0;

const DELAY_STEP: f64 = 0.1;
const SIZE_STEP: i32 = 10;

const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "smi"];
const AUDIO_EXTENSIONS: &[&str] = &[
    "mka", "mp3", "aac", "m4a", "ac3", "eac3", "dts", "flac", "ogg", "opus", "wav",
];

struct App {
    settings: SettingsStore,
    windows: BTreeMap<WindowId, Rc<PlayerWindow>>,
    context: WindowContext,
    next_id: WindowId,
    /// آخرین پنجره بسته شده و برنامه در حال پایان است.
    quitting: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// دسترسی کوتاه به وضعیت مشترک؛ درون `f` نباید تابع دیگری از این ماژول صدا زده شود.
fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> T {
    APP.with_borrow_mut(|app| f(app.as_mut().expect("app::init runs first")))
}

pub fn init(settings: SettingsStore) {
    APP.set(Some(App {
        settings,
        windows: BTreeMap::new(),
        context: WindowContext::default(),
        next_id: 1,
        quitting: false,
    }));
}

/// بستن همهٔ پنجره‌ها و موتورهای پخش، پس از پایان حلقهٔ رویداد.
///
/// اگر این کار به پاک‌سازی خودکار پایان نخ سپرده شود، mpv زیر قفل بارگذار ویندوز
/// منتظر پایان نخ‌های خودش می‌ماند و برنامه گاهی بسته نمی‌شود.
pub fn shut_down() {
    let app = APP.take();
    if std::env::var_os("MAKA_STATS").is_some() {
        let open = app.as_ref().map_or(0, |app| app.windows.len());
        println!("shut_down: {open} open");
    }
    drop(app);
}

fn settings() -> Settings {
    with_app(|app| app.settings.get().clone())
}

fn window(id: WindowId) -> Option<Rc<PlayerWindow>> {
    with_app(|app| app.windows.get(&id).cloned())
}

/// برنامه در حال پایان است و فایل تازه را باید نسخهٔ بعدی باز کند.
pub fn is_quitting() -> bool {
    with_app(|app| app.quitting)
}

/// درخواست از طرف ویندوز؛ بدون فایل، پنجرهٔ موجود جلو می‌آید یا پنجرهٔ خالی باز می‌شود.
pub fn open_from_os(files: &[PathBuf]) -> Result<(), PlatformError> {
    open(files, OpenSource::Os)
}

fn open(files: &[PathBuf], source: OpenSource) -> Result<(), PlatformError> {
    let decision = with_app(|app| {
        let mode = app.settings.get().open_mode;
        decide_open(mode, source, app.context)
    });
    let existing = match decision {
        OpenDecision::Replace { target } => window(target),
        // پنجره‌ای که هنوز فایلی ندارد بی‌دلیل خالی نماند.
        OpenDecision::NewWindow => match source {
            OpenSource::Window { sender } => window(sender).filter(|w| w.is_empty()),
            OpenSource::Os => with_app(|app| app.windows.values().find(|w| w.is_empty()).cloned()),
        },
    };
    let target = match existing {
        Some(window) => {
            window.bring_to_front();
            window
        }
        None => PlayerWindow::create()?,
    };
    if !files.is_empty() {
        target.load(Playlist::open(files, settings().auto_add_folder_videos));
    }
    Ok(())
}

fn change_settings(change: impl FnOnce(&mut Settings)) {
    let (saved, windows) = with_app(|app| {
        let saved = app.settings.update(change);
        (saved, app.windows.values().cloned().collect::<Vec<_>>())
    });
    for window in windows {
        window.show_settings();
        if let Err(e) = &saved {
            window.notify(&format!("تنظیمات ذخیره نشد: {e}"));
        }
    }
}

struct PlayerWindow {
    id: WindowId,
    ui: Main,
    player: Option<Player>,
    video: RefCell<Option<Video>>,
    playlist: RefCell<Playlist>,
    /// فایلی که پیش از آماده شدن OpenGL خواسته شده است.
    pending: RefCell<Option<PathBuf>>,
    subtitle_position: Cell<f64>,
    /// ترک‌هایی که اکنون در پنل نشان داده شده‌اند.
    tracks: RefCell<Vec<Track>>,
    hide_timer: Timer,
    notice_timer: Timer,
    clock_timer: Timer,
}

impl PlayerWindow {
    fn create() -> Result<Rc<Self>, PlatformError> {
        let ui = Main::new()?;
        let id = with_app(|app| {
            let id = app.next_id;
            app.next_id += 1;
            id
        });
        let player = Player::new(move || {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(window) = window(id) {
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
            playlist: RefCell::default(),
            pending: RefCell::new(None),
            subtitle_position: Cell::new(100.0),
            tracks: RefCell::default(),
            hide_timer: Timer::default(),
            notice_timer: Timer::default(),
            clock_timer: Timer::default(),
        });
        if let Some(error) = error {
            this.ui.set_message(error.into());
        }
        this.connect_rendering();
        this.connect_controls();
        this.connect_window_events();
        this.show_settings();
        this.refresh();
        with_app(|app| {
            app.windows.insert(id, this.clone());
            app.context.last_active = Some(id);
        });
        if let Err(e) = this.ui.show() {
            drop(forget(id));
            return Err(e);
        }
        this.fit_to_screen();
        Ok(this)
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

    fn draw(&self) {
        let size = self.ui.window().size();
        let drawn = match &mut *self.video.borrow_mut() {
            Some(video) => video.draw((size.width, size.height)),
            None => return,
        };
        match drawn {
            Ok(Some(frame)) => self.ui.set_frame(frame),
            Ok(None) => {}
            Err(e) => eprintln!("draw: {e}"),
        }
    }

    fn connect_controls(self: &Rc<Self>) {
        /// وصل کردن یک callback بدون ساختن چرخهٔ Rc.
        macro_rules! on {
            ($method:ident, |$this:ident $(, $arg:ident)*| $body:expr) => {{
                let weak: Weak<Self> = Rc::downgrade(self);
                self.ui.$method(move |$($arg),*| {
                    if let Some($this) = weak.upgrade() {
                        $body
                    }
                });
            }};
        }
        on!(on_open_file, |this| this.ask_for_files());
        on!(on_toggle_pause, |this| this.run(Player::toggle_pause));
        on!(on_seek, |this, to| this.run(|p| p.seek_to(to.into())));
        on!(on_seek_by, |this, by| this.run(|p| p.seek_by(by.into())));
        on!(on_set_volume, |this, volume| {
            this.run(|p| {
                p.set_volume(volume.into())?;
                p.set_muted(false)
            })
        });
        on!(on_toggle_mute, |this| {
            this.run(|p| p.set_muted(!p.status().muted))
        });
        on!(on_previous, |this| {
            this.go(|list| list.go_previous().is_some())
        });
        on!(on_next, |this| this.go(|list| list.go_next().is_some()));
        on!(on_select, |this, index| {
            this.go(|list| usize::try_from(index).is_ok_and(|i| list.select(i).is_some()))
        });
        on!(on_toggle_fullscreen, |this| {
            this.set_fullscreen(!this.ui.window().is_fullscreen())
        });
        on!(on_leave_fullscreen, |this| this.set_fullscreen(false));
        on!(on_choose_subtitle, |this, id| {
            let id = (id > 0).then_some(i64::from(id));
            this.run(|p| p.select_track(TrackKind::Subtitle, id))
        });
        on!(on_choose_audio, |this, id| {
            this.run(|p| p.select_track(TrackKind::Audio, Some(id.into())))
        });
        on!(on_add_subtitle, |this| {
            this.ask_for_track(TrackKind::Subtitle)
        });
        on!(on_add_audio, |this| this.ask_for_track(TrackKind::Audio));
        on!(on_step_subtitle_delay, |this, step| {
            this.run(|p| p.set_subtitle_delay(next_delay(p.status().subtitle_delay, step)))
        });
        on!(on_step_audio_delay, |this, step| {
            this.run(|p| p.set_audio_delay(next_delay(p.status().audio_delay, step)))
        });
        self.ui.on_step_subtitle_size(|step| {
            change_settings(|s| s.subtitle_size = next_size(s.subtitle_size, step));
        });
        self.ui.on_clock(|seconds| clock(seconds.into()).into());
        self.ui.on_choose_top_mode(|mode| {
            change_settings(|s| {
                s.always_on_top = match mode {
                    TopMode::Off => AlwaysOnTop::Off,
                    TopMode::Playing => AlwaysOnTop::Playing,
                    TopMode::Always => AlwaysOnTop::Always,
                }
            });
        });
        self.ui.on_choose_new_window(|new_window| {
            change_settings(|s| {
                s.open_mode = if new_window {
                    OpenMode::NewWindow
                } else {
                    OpenMode::Replace
                }
            });
        });
        self.ui
            .on_choose_auto_add(|on| change_settings(|s| s.auto_add_folder_videos = on));

        // جای پخش با هر فریم عوض می‌شود؛ چند بار در ثانیه برای نمایش کافی است.
        let weak = Rc::downgrade(self);
        self.clock_timer
            .start(TimerMode::Repeated, Duration::from_millis(250), move || {
                if let Some(this) = weak.upgrade() {
                    this.show_position();
                }
            });
    }

    fn connect_window_events(self: &Rc<Self>) {
        let id = self.id;
        self.ui.window().on_close_requested(move || {
            // از همین لحظه فایل تازه‌ای به این پنجره نرسد؛ خودش پس از پنهان شدن
            // آزاد شود، نه وسط رویداد خودش.
            let closed = forget(id);
            Timer::single_shot(Duration::ZERO, move || {
                drop(closed);
                quit_after_last_window();
            });
            CloseRequestResponse::HideWindow
        });

        let weak = Rc::downgrade(self);
        // چند فایلی که با هم رها شوند، جدا جدا ولی پشت سر هم می‌رسند.
        let control = Cell::new(false);
        let dropped = Rc::new(RefCell::new(Vec::<PathBuf>::new()));
        self.ui.window().on_winit_window_event(move |_, event| {
            let Some(this) = weak.upgrade() else {
                return EventResult::Propagate;
            };
            match event {
                WindowEvent::Focused(focused) => with_app(|app| {
                    if *focused {
                        app.context.focused = Some(id);
                        app.context.last_active = Some(id);
                    } else if app.context.focused == Some(id) {
                        app.context.focused = None;
                    }
                }),
                WindowEvent::ModifiersChanged(modifiers) => {
                    control.set(modifiers.state().control_key());
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    this.pointer_moved();
                    if this.letter_shortcut(event, control.get()) {
                        return EventResult::PreventDefault;
                    }
                }
                WindowEvent::CursorMoved { .. } | WindowEvent::MouseInput { .. } => {
                    this.pointer_moved()
                }
                WindowEvent::Resized(_) => this.place_subtitles(),
                WindowEvent::DroppedFile(path) => {
                    let first = dropped.borrow().is_empty();
                    dropped.borrow_mut().push(path.clone());
                    if first {
                        let dropped = dropped.clone();
                        Timer::single_shot(Duration::from_millis(50), move || {
                            let files: Vec<_> =
                                dropped.take().into_iter().filter(|f| f.is_file()).collect();
                            this.receive_dropped(files);
                        });
                    }
                }
                _ => {}
            }
            EventResult::Propagate
        });
        self.pointer_moved();
    }

    /// میان‌برهای حرفی وقتی صفحه‌کلید فارسی یا هر خط غیرلاتین دیگری است.
    ///
    /// با صفحه‌کلید لاتین، خود رابط حرف را می‌شناسد و این تابع کاری نمی‌کند.
    fn letter_shortcut(&self, event: &KeyEvent, control: bool) -> bool {
        if event.state != ElementState::Pressed || event.repeat || is_latin(&event.logical_key) {
            return false;
        }
        match (event.physical_key, control) {
            (PhysicalKey::Code(KeyCode::KeyO), true) => self.ui.invoke_open_file(),
            (PhysicalKey::Code(KeyCode::KeyF), false) => self.ui.invoke_toggle_fullscreen(),
            (PhysicalKey::Code(KeyCode::KeyM), false) => self.ui.invoke_toggle_mute(),
            (PhysicalKey::Code(KeyCode::KeyS), false) => self.ui.invoke_show_panel(Panel::Tracks),
            (PhysicalKey::Code(KeyCode::KeyL), false) => self.ui.invoke_show_panel(Panel::Playlist),
            _ => return false,
        }
        true
    }

    fn is_empty(&self) -> bool {
        self.playlist.borrow().current().is_none()
    }

    fn bring_to_front(&self) {
        self.ui.window().set_minimized(false);
        self.ui.window().with_winit_window(|w| w.focus_window());
    }

    /// باز کردن فایل از داخل همین پنجره، طبق تنظیم «باز کردن فایل جدید».
    fn open_here(&self, files: &[PathBuf]) {
        if files.is_empty() {
            return;
        }
        if let Err(e) = open(files, OpenSource::Window { sender: self.id }) {
            self.notify(&format!("پنجرهٔ جدید باز نشد: {e}"));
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

    fn load(&self, playlist: Playlist) {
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

    fn play(&self, file: &Path) {
        self.show_playlist();
        if self.video.borrow().is_none() {
            self.pending.replace(Some(file.to_path_buf()));
            return;
        }
        self.run(|p| p.open(file));
    }

    /// اجرای یک فرمان پخش و نشان دادن نتیجه یا خطای آن.
    fn run(&self, command: impl FnOnce(&Player) -> Result<(), PlayerError>) {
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
        if poll.ready {
            // یک رندر فرصت دارد شیدرها را آماده کند؛ بعد زمان پخش جلو می‌رود.
            self.ui.window().request_redraw();
            let weak = Rc::downgrade(self);
            Timer::single_shot(Duration::from_millis(80), move || {
                if let Some(this) = weak.upgrade() {
                    this.run(Player::begin);
                }
            });
        }
        self.refresh();
    }

    /// هماهنگ کردن رابط با وضعیت پخش. ویژگی‌های بدون تغییر باعث بازترسیم نمی‌شوند.
    fn refresh(&self) {
        let Some(player) = &self.player else { return };
        let status = player.status();
        let playing = status.state == PlaybackState::Playing;
        if playing && !self.ui.get_playing() {
            self.pointer_moved();
        }
        self.ui.set_playing(playing);
        self.ui.set_volume(status.volume as f32);
        self.ui.set_muted(status.muted);
        self.ui
            .set_subtitle_delay(delay_label(status.subtitle_delay).into());
        self.ui
            .set_audio_delay(delay_label(status.audio_delay).into());
        self.show_tracks(player.tracks());
        self.ui.set_message(
            status
                .error
                .as_deref()
                .map(playback_error)
                .unwrap_or_default()
                .into(),
        );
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
                    selected: track.selected,
                })
                .collect();
            entries
        };
        let subtitles = entries(TrackKind::Subtitle);
        self.ui
            .set_subtitle_shown(subtitles.iter().any(|t| t.selected));
        self.ui
            .set_subtitles(ModelRc::new(VecModel::from(subtitles)));
        self.ui
            .set_audios(ModelRc::new(VecModel::from(entries(TrackKind::Audio))));
        self.ui.set_has_tracks(!tracks.is_empty());
        self.tracks.replace(tracks);
    }

    fn show_position(&self) {
        let Some(player) = &self.player else { return };
        let status = player.status();
        self.ui.set_position(status.position as f32);
        self.ui.set_duration(status.duration as f32);
        self.place_subtitles();
        if std::env::var_os("MAKA_STATS").is_some() {
            println!(
                "window={} state={:?} t={:.2} dropped={} top={}",
                self.id,
                status.state,
                status.position,
                status.dropped_frames,
                self.ui.get_on_top(),
            );
        }
    }

    /// زیرنویس بالای نوار کنترل بماند تا زیر آن پنهان نشود.
    fn place_subtitles(&self) {
        let window = self.ui.window();
        let height = window.size().height as f32 / window.scale_factor();
        let position = if self.ui.get_controls_shown() && height > BAR_HEIGHT {
            f64::from(100.0 * (1.0 - BAR_HEIGHT / height)).round()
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
        self.ui.set_playlist(ModelRc::new(VecModel::from(entries)));
        self.ui.set_has_previous(playlist.has_previous());
        self.ui.set_has_next(playlist.has_next());
        self.ui.set_has_file(playlist.current().is_some());
        self.ui.set_title_name(
            playlist
                .current()
                .map(|item| title_name(&item.name))
                .unwrap_or_default()
                .into(),
        );
        self.ui.set_name(
            playlist
                .current()
                .map(|item| display_name(&item.name))
                .unwrap_or_default()
                .into(),
        );
    }

    fn show_settings(&self) {
        let settings = settings();
        self.ui.set_top_mode(match settings.always_on_top {
            AlwaysOnTop::Off => TopMode::Off,
            AlwaysOnTop::Playing => TopMode::Playing,
            AlwaysOnTop::Always => TopMode::Always,
        });
        self.ui
            .set_open_in_new_window(settings.open_mode == OpenMode::NewWindow);
        self.ui.set_auto_add(settings.auto_add_folder_videos);
        self.ui
            .set_subtitle_size(i32::try_from(settings.subtitle_size).unwrap_or(100));
        if let Some(player) = &self.player
            && let Err(e) = player.set_subtitle_size(settings.subtitle_size.into())
        {
            eprintln!("subtitles: {e}");
        }
        self.refresh();
    }

    fn set_fullscreen(&self, on: bool) {
        self.ui.window().set_fullscreen(on);
        self.ui.set_fullscreen(on);
    }

    /// نشان دادن کنترل‌ها و پنهان کردن دوباره پس از چند ثانیه بی‌حرکتی.
    fn pointer_moved(&self) {
        self.ui.set_pointer_active(true);
        self.place_subtitles();
        let ui = self.ui.as_weak();
        self.hide_timer
            .start(TimerMode::SingleShot, HIDE_CONTROLS_AFTER, move || {
                if let Some(ui) = ui.upgrade() {
                    ui.set_pointer_active(false);
                }
            });
    }

    fn notify(&self, text: &str) {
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

/// بیرون آوردن پنجرهٔ بسته‌شده از فهرست. با آزاد شدن نتیجه، موتور پخش آن بسته می‌شود؛
/// این کار باید بیرون از `with_app` باشد، چون بستن موتور ممکن است رویداد بفرستد.
#[must_use]
fn forget(id: WindowId) -> Option<Rc<PlayerWindow>> {
    with_app(|app| {
        if app.context.focused == Some(id) {
            app.context.focused = None;
        }
        let closed = app.windows.remove(&id);
        if app.context.last_active == Some(id) {
            app.context.last_active = app.windows.keys().next_back().copied();
        }
        closed
    })
}

fn quit_after_last_window() {
    let last = with_app(|app| {
        app.quitting = app.windows.is_empty();
        app.quitting
    });
    if last && let Err(e) = slint::quit_event_loop() {
        eprintln!("quit: {e}");
    }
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

fn is_latin(key: &Key) -> bool {
    match key {
        Key::Character(text) => text.is_ascii(),
        Key::Named(_) => true,
        _ => false,
    }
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
    let h = room.min(600.0).min(width * 0.85 / 1.6).max(360.0);
    let w = (h * 1.6).max(620.0);
    let offset = ((id - 1) % STEPS) as f64 * STEP;
    let x = ((width - w) / 2.0).max(0.0) + offset;
    let y = ((room - h) / 2.0).max(0.0) + offset;
    (x, y, w, h)
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (s / 3600, s / 60 % 60, s % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// The reason a file did not play, in words a viewer can act on.
fn playback_error(reason: &str) -> String {
    match reason {
        "unrecognized file format" => "این فایل ویدئو نیست یا قالب آن شناخته نشد.".into(),
        "no audio or video data played" => "در این فایل صدا یا تصویر قابل پخشی پیدا نشد.".into(),
        "loading failed" => "این فایل باز نشد. شاید جابه‌جا یا حذف شده باشد.".into(),
        other => format!("این فایل پخش نشد: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{clock, initial_place, next_delay, next_size};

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

    #[test]
    fn clock_shows_hours_only_when_needed() {
        assert_eq!(clock(0.0), "00:00");
        assert_eq!(clock(-1.0), "00:00");
        assert_eq!(clock(65.9), "01:05");
        assert_eq!(clock(3661.0), "1:01:01");
    }
}
