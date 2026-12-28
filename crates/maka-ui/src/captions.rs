//! ساختن زیرنویس از روی صدای فیلم، و نشان دادن آن همان‌طور که نوشته می‌شود.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use maka_caption::{Draft, Helper, Model, RATE, Stage, write};
use maka_player::{TrackKind, hear_voice};
use maka_settings::default_settings_path;

use crate::app::{self, change_settings, settings};
use crate::labels::{OWN_SUBTITLE, language_name, persian};
use crate::web::is_web;
use crate::window::PlayerWindow;

#[derive(Default)]
pub struct Captions {
    /// کار در حال اجرا؛ با `true` شدن می‌ایستد.
    job: RefCell<Option<Arc<AtomicBool>>>,
    /// جای تماشا (بیت‌های f64) برای نخی که می‌نویسد
    viewer: Arc<AtomicU64>,
    state: RefCell<State>,
    /// فایل زیرنویس از آنچه روی تصویر است جلوتر رفته است.
    stale: Cell<bool>,
    /// بیننده منتظر تمام شدن دانلود مدل است.
    waiting: Cell<bool>,
}

#[derive(Default, Clone)]
struct State {
    subtitle: Option<PathBuf>,
    language: String,
    progress: f64,
    finished: bool,
    empty: bool,
    problem: Option<String>,
}

impl State {
    fn of(draft: &Draft, subtitle: PathBuf) -> Self {
        Self {
            subtitle: Some(subtitle),
            language: draft.language.clone(),
            progress: draft.progress(),
            finished: draft.is_finished(),
            empty: draft.is_empty(),
            problem: None,
        }
    }
}

thread_local! {
    /// پیشرفت دانلود مدل، از ۰ تا ۱؛ فقط در نخ رابط.
    static PROGRESS: Cell<Option<f32>> = const { Cell::new(None) };
    static PROBLEM: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// دانلود ادامه پیدا کند.
static WANTED: AtomicBool = AtomicBool::new(false);

fn model() -> Model {
    Model::from_key(&settings().caption_model)
}

fn model_file(model: Model) -> PathBuf {
    let folder = default_settings_path().with_file_name("models");
    folder.join(model.file_name())
}

fn is_ready(model: Model) -> bool {
    fs::metadata(model_file(model)).is_ok_and(|m| m.len() == model.size())
}

/// کار هر فیلم با مسیر و اندازهٔ فایل شناخته می‌شود.
fn draft_file(film: &str) -> Option<PathBuf> {
    let size = fs::metadata(film).ok()?.len();
    let bytes = film.bytes().chain(size.to_le_bytes());
    let name = bytes.fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let folder = default_settings_path().with_file_name("subtitles");
    Some(folder.join(format!("{name:016x}.json")))
}

fn megabytes(model: Model) -> String {
    persian(&format!("{} مگابایت", model.size().div_ceil(1_000_000)))
}

fn percent(part: f64) -> String {
    persian(&format!("{:.0}٪", (part * 100.0).abs()))
}

impl PlayerWindow {
    pub fn forget_captions(&self) {
        self.stop_captions();
        self.captions.state.take();
        self.captions.stale.set(false);
        self.captions.waiting.set(false);
        self.show_captions();
    }

    fn stop_captions(&self) {
        if let Some(job) = self.captions.job.take() {
            job.store(true, Ordering::Relaxed);
        }
    }

    pub fn tell_captions(&self, position: f64) {
        self.captions
            .viewer
            .store(position.to_bits(), Ordering::Relaxed);
    }

    /// زیرنویسی که پیش‌تر برای همین فیلم ساخته شده، دوباره پیدا می‌شود.
    pub fn recall_captions(&self) {
        let address = self.address.borrow().clone();
        let found = (!is_web(&address)).then(|| draft_file(&address)).flatten();
        if let Some(file) = found
            && let Some(draft) = Draft::open(&file)
            && !draft.is_empty()
        {
            let subtitle = file.with_extension("srt");
            self.captions
                .state
                .replace(State::of(&draft, subtitle.clone()));
            // زیرنویس خود فیلم، اگر باشد، مقدم است.
            let alone = self.tracks_of(TrackKind::Subtitle).is_empty();
            self.run(|p| p.add_own_subtitle(&subtitle, OWN_SUBTITLE, &draft.language, alone));
        }
        self.show_captions();
    }

    /// کلید یا دکمهٔ ساختن زیرنویس: شروع، توقف یا لغو دانلود
    pub fn toggle_captions(&self) {
        if self.captions.waiting.take() {
            WANTED.store(false, Ordering::Relaxed);
            self.osd("subtitle", "دانلود متوقف شد", None);
        } else if self.captions.job.borrow().is_some() {
            self.stop_captions();
            self.osd("subtitle", "ساختن زیرنویس متوقف شد", None);
        } else if is_web(&self.address.borrow()) {
            self.notify("ساختن زیرنویس فقط برای فیلم‌های روی کامپیوتر کار می‌کند.");
        } else if !maka_caption::is_possible() {
            self.notify("پردازندهٔ این کامپیوتر برای ساختن زیرنویس قدیمی است.");
        } else if self.tracks_of(TrackKind::Audio).is_empty() {
            self.notify("این فیلم صدا ندارد.");
        } else if !is_ready(model()) {
            self.captions.waiting.set(true);
            get_model(model());
            self.osd("subtitle", "اول مدل دانلود می‌شود", None);
        } else if self.captions.state.borrow().finished && !self.wants_rewrite() {
            self.osd("subtitle", "زیرنویس این فیلم کامل است", None);
        } else {
            self.start_captions();
        }
        self.show_captions();
    }

    /// صدایی از خود فایل که الان پخش می‌شود
    fn voice(&self) -> Option<(i64, Option<String>)> {
        let voices = self.tracks_of(TrackKind::Audio);
        let own = voices.iter().filter(|t| t.external_file.is_none());
        let own = own.clone().find(|t| t.selected).or(own.clone().next())?;
        Some((own.id, own.language.clone()))
    }

    /// زیرنویس آماده با مدل یا صدای دیگری ساخته شده است.
    fn wants_rewrite(&self) -> bool {
        let draft = draft_file(&self.address.borrow()).and_then(|f| Draft::open(&f));
        let voice = self.voice().map(|(id, _)| id);
        draft.is_none_or(|d| d.model != model().key() || Some(d.voice) != voice)
    }

    fn start_captions(&self) {
        let film = self.address.borrow().clone();
        let duration = self.player.as_ref().map_or(0.0, |p| p.status().duration);
        let Some(((voice, language), file)) = self.voice().zip(draft_file(&film)) else {
            self.notify("صدای این فیلم برای ساختن زیرنویس خوانده نشد.");
            return;
        };
        if duration <= 0.0 {
            return;
        }
        let model = model();
        let old = Draft::open(&file).filter(|d| d.model == model.key() && d.voice == voice);
        let mut draft = old.unwrap_or_else(|| Draft::new(model, voice, duration));
        let cancel = Arc::new(AtomicBool::new(false));
        self.captions.job.replace(Some(cancel.clone()));
        self.captions
            .state
            .replace(State::of(&draft, file.with_extension("srt")));
        self.osd("subtitle", "زیرنویس نوشته می‌شود", None);
        let viewer = self.captions.viewer.clone();
        let hint = language.as_deref().and_then(short_code);
        let window = self.id;
        std::thread::spawn(move || {
            let tell = |job: &Arc<AtomicBool>, state: Result<State, String>, fresh: bool| {
                let job = job.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(this) = app::window(window)
                        && !job.load(Ordering::Relaxed)
                    {
                        this.captions_moved(state, fresh);
                    }
                });
            };
            let result = std::env::current_exe()
                .and_then(|program| Helper::start(&program, &model_file(model)))
                .map_err(|e| e.to_string())
                .and_then(|mut helper| {
                    write(
                        &mut draft,
                        &mut helper,
                        hint,
                        |at, seconds| {
                            let film = Path::new(&film);
                            hear_voice(film, Some(voice), RATE, at, seconds, &cancel)
                        },
                        || f64::from_bits(viewer.load(Ordering::Relaxed)),
                        |draft, stage| {
                            if cancel.load(Ordering::Relaxed) {
                                return false;
                            }
                            let fresh = matches!(stage, Stage::Wrote { fresh: true });
                            let saved = draft.save(&file).map_err(|e| e.to_string());
                            let failed = saved.is_err();
                            tell(&cancel, saved.map(|s| State::of(draft, s)), fresh);
                            !failed
                        },
                    )
                });
            if let Err(e) = result {
                eprintln!("captions: {e}");
                tell(&cancel, Err(e), false);
            }
        });
    }

    fn captions_moved(&self, state: Result<State, String>, fresh: bool) {
        match state {
            Ok(state) => {
                let done = state.finished;
                self.captions.state.replace(state);
                if fresh {
                    self.captions.stale.set(true);
                    self.refresh_captions(true);
                }
                if done {
                    self.stop_captions();
                    self.notify("زیرنویس این فیلم کامل شد.");
                }
            }
            Err(_) => {
                self.stop_captions();
                self.captions.state.borrow_mut().problem = Some(
                    "ساختن زیرنویس ناتمام ماند. دوباره دکمه را بزنید تا ادامه پیدا کند.".into(),
                );
            }
        }
        self.show_captions();
    }

    /// زیرنویسی که خود برنامه ساخته است، و روشن بودن آن
    fn own_track(&self) -> Option<(i64, bool)> {
        let state = self.captions.state.borrow();
        let name = state.subtitle.as_ref()?.file_name()?.to_str()?;
        let tracks = self.tracks_of(TrackKind::Subtitle);
        let own = tracks.iter().find(|t| {
            t.external_file
                .as_deref()
                .is_some_and(|f| f.ends_with(name))
        })?;
        Some((own.id, own.selected))
    }

    pub fn is_own_subtitle(&self, id: i64) -> bool {
        self.own_track().is_some_and(|(own, _)| own == id)
    }

    /// جمله‌های تازه روی تصویر بیاید؛ زیرنویسی که بیننده خاموش کرده روشن نمی‌شود.
    pub fn refresh_captions(&self, add: bool) {
        if !self.captions.stale.get() || self.is_replaying() {
            return;
        }
        let old = match self.own_track() {
            Some((_, false)) => return,
            None if !add => return,
            old => old,
        };
        self.captions.stale.set(false);
        let state = self.captions.state.borrow().clone();
        let Some(file) = state.subtitle else { return };
        // اول تازه می‌آید و بعد قبلی می‌رود، تا جمله‌ای که روی تصویر است نپرد.
        self.run(|p| {
            p.add_own_subtitle(&file, OWN_SUBTITLE, &state.language, true)?;
            old.map_or(Ok(()), |(id, _)| p.remove_subtitle(id))
        });
    }

    pub fn choose_caption_model(&self, index: i32) {
        let model = if index == 1 {
            Model::Careful
        } else {
            Model::Quick
        };
        if model != self::model() {
            // کار نیمه‌تمام با مدل قبلی نگه داشته نمی‌شود؛ دانلودش می‌ماند.
            self.stop_captions();
            self.captions.waiting.set(false);
            WANTED.store(false, Ordering::Relaxed);
            change_settings(|s| s.caption_model = model.key().into());
        }
        self.show_captions();
    }

    /// نسخه‌ای کنار فیلم، تا روی دستگاه‌های دیگر هم باشد؛ فایل موجود دست نمی‌خورد.
    pub fn save_captions(&self) {
        let state = self.captions.state.borrow().clone();
        let Some(from) = state.subtitle else { return };
        let film = PathBuf::from(&*self.address.borrow());
        let language = if state.language.is_empty() {
            "und"
        } else {
            &state.language
        };
        let place = |i: u32| {
            let number = if i == 0 {
                String::new()
            } else {
                format!("-{i}")
            };
            film.with_extension(format!("maka{number}.{language}.srt"))
        };
        let to = (0..100).map(place).find(|p| !p.exists());
        let copied = to
            .ok_or_else(|| io::Error::other("too many copies"))
            .and_then(|to| fs::copy(&from, &to).map(|_| to));
        match copied {
            Ok(to) => {
                let name = to.file_name().unwrap_or_default().to_string_lossy();
                self.notify(&format!("کنار فیلم ذخیره شد: {name}"));
            }
            Err(e) => {
                eprintln!("captions: {e}");
                self.notify("کنار فیلم ذخیره نشد. شاید اجازهٔ نوشتن در آن پوشه نیست.");
            }
        }
    }

    pub fn show_captions(&self) {
        let ui = self.model();
        let model = model();
        let state = self.captions.state.borrow().clone();
        let running = self.captions.job.borrow().is_some();
        let loading = PROGRESS.with(Cell::get);
        let possible = !is_web(&self.address.borrow());
        let written = || {
            let language = Some(state.language.as_str()).filter(|l| !l.is_empty());
            let language = language.map_or(String::new(), |l| format!("{}، ", language_name(l)));
            format!("{language}{} نوشته شده است", percent(state.progress))
        };
        let (note, button) = if !possible {
            ("فقط برای فیلم‌های روی کامپیوتر.".to_owned(), "ساختن زیرنویس")
        } else if let Some(done) = loading.filter(|_| self.captions.waiting.get()) {
            (
                format!(
                    "مدل دانلود می‌شود، {}. فقط همین یک بار.",
                    percent(done.into())
                ),
                "توقف دانلود",
            )
        } else if running {
            (written(), "توقف")
        } else if let Some(problem) = state.problem.clone().or(PROBLEM.with_borrow(Clone::clone)) {
            (problem, "دوباره")
        } else if state.finished && !self.wants_rewrite() {
            let note = if state.empty {
                "گفت‌وگویی در این فیلم پیدا نشد.".to_owned()
            } else {
                "کامل است و دفعهٔ بعد هم می‌ماند.".to_owned()
            };
            (note, "")
        } else if !is_ready(model) {
            (
                format!(
                    "از صدای فیلم، به همان زبان فیلم. یک بار {} دانلود می‌شود و بعد اینترنت لازم نیست.",
                    megabytes(model)
                ),
                "دانلود و ساختن زیرنویس",
            )
        } else if state.progress > 0.0 && !self.wants_rewrite() {
            (written(), "ادامه")
        } else {
            let note = match model {
                Model::Quick => "از صدای فیلم، به همان زبان فیلم. هم‌زمان با تماشا نوشته می‌شود.",
                Model::Careful => {
                    "دقیق‌تر، ولی شاید از پخش کندتر باشد. بهتر است فیلم را مدتی نگه دارید."
                }
            };
            (note.to_owned(), "ساختن زیرنویس")
        };
        ui.set_caption_possible(possible);
        ui.set_caption_note(note.into());
        ui.set_caption_button(button.into());
        ui.set_caption_model(i32::from(model == Model::Careful));
        ui.set_caption_savable(state.subtitle.is_some() && !state.empty);
    }

    pub fn describe_captions(&self) -> String {
        let state = self.captions.state.borrow();
        format!(
            "{:.2}/{}/{}",
            state.progress,
            state.language,
            self.captions.job.borrow().is_some()
        )
    }
}

/// زبان نوشته‌شده در فایل، به شکلی که مدل می‌شناسد.
fn short_code(language: &str) -> Option<&'static str> {
    const CODES: [(&str, &[&str]); 16] = [
        ("fa", &["fa", "fas", "per"]),
        ("en", &["en", "eng"]),
        ("ar", &["ar", "ara"]),
        ("tr", &["tr", "tur"]),
        ("fr", &["fr", "fra", "fre"]),
        ("de", &["de", "deu", "ger"]),
        ("es", &["es", "spa"]),
        ("it", &["it", "ita"]),
        ("ru", &["ru", "rus"]),
        ("ja", &["ja", "jpn"]),
        ("ko", &["ko", "kor"]),
        ("zh", &["zh", "zho", "chi"]),
        ("hi", &["hi", "hin"]),
        ("ur", &["ur", "urd"]),
        ("pt", &["pt", "por"]),
        ("nl", &["nl", "nld", "dut"]),
    ];
    let main = language.split('-').next()?.to_ascii_lowercase();
    let known = CODES.iter().find(|(_, all)| all.contains(&main.as_str()));
    known.map(|(code, _)| *code)
}

fn get_model(model: Model) {
    WANTED.store(true, Ordering::Relaxed);
    if PROGRESS.with(Cell::get).is_some() {
        return;
    }
    PROGRESS.set(Some(0.0));
    PROBLEM.take();
    std::thread::spawn(move || {
        let shown = Cell::new(0);
        let to = model_file(model);
        let result = fetch(model, &to, |progress| {
            let permille = (progress * 200.0) as u32;
            if shown.replace(permille) != permille {
                let _ = slint::invoke_from_event_loop(move || {
                    PROGRESS.set(Some(progress));
                    for window in app::windows() {
                        window.show_captions();
                    }
                });
            }
        });
        let _ = slint::invoke_from_event_loop(move || got_model(model, &result));
    });
}

fn fetch(model: Model, to: &Path, progress: impl FnMut(f32)) -> io::Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    let part = to.with_extension("part");
    let have = fs::metadata(&part).map_or(0, |m| m.len());
    if have > model.size() {
        fs::remove_file(&part)?;
    } else if have == model.size() {
        // برنامه درست پیش از تغییر نام بسته شده است.
        return fs::rename(part, to);
    }
    let wanted = || WANTED.load(Ordering::Relaxed);
    maka_stream::resume_download(&model.address(), to, wanted, progress)?;
    if fs::metadata(to)?.len() == model.size() {
        return Ok(());
    }
    fs::remove_file(to)?;
    Err(io::Error::other("unexpected size"))
}

fn got_model(got: Model, result: &io::Result<()>) {
    PROGRESS.set(None);
    let stopped = !WANTED.load(Ordering::Relaxed);
    if let Err(e) = result
        && !stopped
    {
        eprintln!("captions: {e}");
        PROBLEM.set(Some(
            "مدل دانلود نشد. اینترنت را بررسی کنید؛ دانلود از همان‌جا ادامه پیدا می‌کند.".into(),
        ));
    }
    for window in app::windows() {
        let waiting = window.captions.waiting.take();
        // شاید وسط دانلود، مدل دیگری انتخاب شده باشد.
        if waiting && got == model() && result.is_ok() {
            window.start_captions();
        } else if waiting && got != model() {
            window.toggle_captions();
        }
        window.show_captions();
    }
}

/// برنامه با این آرگومان فقط می‌نویسد و پنجره‌ای ندارد.
pub fn serve_if_asked() -> bool {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != maka_caption::helper::FLAG) {
        return false;
    }
    let result = args
        .next()
        .map(|m| maka_caption::helper::serve(Path::new(&m)));
    if let Some(Err(e)) = result {
        eprintln!("captions: {e}");
        std::process::exit(1);
    }
    true
}
