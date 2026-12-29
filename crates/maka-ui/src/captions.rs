//! ساختن زیرنویس از روی صدای فیلم، و نشان دادن آن همان‌طور که نوشته می‌شود.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use maka_caption::{Draft, Helper, Model, RATE, Stage, write};
use maka_player::{TrackKind, hear_voice};
use maka_settings::default_settings_path;
use slint::{ModelRc, VecModel};

use crate::app::{self, change_settings, settings};
use crate::labels::{OWN_SUBTITLE, language_name, persian};
use crate::web::is_web;
use crate::window::{ModelOffer, PlayerWindow};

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
    /// پرسش پیش از دانلود باز است.
    asking: Cell<bool>,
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

/// سرعت اینترنت برای گفتن زمان دانلود
#[derive(Clone, Copy, PartialEq)]
pub enum Speed {
    Unknown,
    Measuring,
    /// بایت در ثانیه
    Known(f64),
}

thread_local! {
    pub static SPEED: Cell<Speed> = const { Cell::new(Speed::Unknown) };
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

/// کار هر فیلم با محتوای فایل شناخته می‌شود، تا با عوض شدن نام و پوشه گم نشود.
pub fn draft_file(film: &str) -> Option<PathBuf> {
    let folder = default_settings_path().with_file_name("subtitles");
    // زیرنویس‌های پیش از نسخهٔ ۰٫۱۴ با مسیر و اندازهٔ فایل ذخیره شده‌اند.
    let old = old_draft_file(&folder, film)?;
    let mark = crate::app::mark(film);
    if old.exists() || mark.is_empty() {
        return Some(old);
    }
    Some(folder.join(format!("{mark}.json")))
}

fn old_draft_file(folder: &Path, film: &str) -> Option<PathBuf> {
    let size = fs::metadata(film).ok()?.len();
    let bytes = film.bytes().chain(size.to_le_bytes());
    let name = bytes.fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    Some(folder.join(format!("{name:016x}.json")))
}

pub fn megabytes(bytes: u64) -> String {
    persian(&format!("{} مگابایت", bytes.div_ceil(1_000_000)))
}

/// چیزی که هنوز دانلود نشده است
fn missing(model: Model) -> u64 {
    if is_ready(model) {
        return 0;
    }
    let part = fs::metadata(model_file(model).with_extension("part"));
    model.size().saturating_sub(part.map_or(0, |m| m.len()))
}

/// زمان تقریبی، رو به بالا تا بیننده کمتر از آنچه گفته‌ایم صبر کند.
pub fn waiting_time(bytes: u64, speed: f64) -> String {
    let minutes = (bytes as f64 / speed.max(1.0) / 60.0).ceil() as u64;
    persian(&match (minutes / 60, minutes % 60) {
        (0, 0 | 1) => "کمتر از یک دقیقه".to_owned(),
        (0, m) => format!("حدود {m} دقیقه"),
        (h, 0) => format!("حدود {h} ساعت"),
        (h, m) => format!("حدود {h} ساعت و {m} دقیقه"),
    })
}

pub fn percent(part: f64) -> String {
    persian(&format!("{:.0}٪", (part * 100.0).abs()))
}

impl PlayerWindow {
    pub fn forget_captions(&self) {
        self.stop_captions();
        self.captions.state.take();
        self.captions.stale.set(false);
        self.captions.waiting.set(false);
        self.captions.asking.set(false);
        self.show_captions();
        self.forget_translation();
        self.forget_seeing();
        self.forget_faces();
    }

    fn stop_captions(&self) {
        if let Some(job) = self.captions.job.take() {
            job.store(true, Ordering::Relaxed);
        }
    }

    /// جای تماشا (بیت‌های f64)، برای نخ‌هایی که از همان‌جا کار می‌کنند
    pub fn viewer(&self) -> Arc<AtomicU64> {
        self.captions.viewer.clone()
    }

    pub fn is_writing_captions(&self) -> bool {
        self.captions.job.borrow().is_some()
    }

    pub fn captions_language(&self) -> String {
        self.captions.state.borrow().language.clone()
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
        self.recall_translation();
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
            self.offer_models();
        } else if self.captions.state.borrow().finished && !self.wants_rewrite() {
            self.osd("subtitle", "زیرنویس این فیلم کامل است", None);
        } else {
            self.start_captions();
        }
        self.show_captions();
    }

    /// صدایی از خود فایل که الان پخش می‌شود
    pub fn voice(&self) -> Option<(i64, Option<String>)> {
        let voices = self.tracks_of(TrackKind::Audio);
        let own = voices.iter().filter(|t| t.external_file.is_none());
        let own = own.clone().find(|t| t.selected).or(own.clone().next())?;
        Some((own.id, own.language.clone()))
    }

    /// زیرنویس آماده با مدل یا صدای دیگری ساخته شده است.
    fn wants_rewrite(&self) -> bool {
        let draft = draft_file(&self.address.borrow()).and_then(|f| Draft::open(&f));
        let voice = self.voice().map(|(id, _)| id);
        draft.is_none_or(|d| d.model != model().key() || Some(d.voice) != voice || !d.is_current())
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
        let old = Draft::open(&file)
            .filter(|d| d.model == model.key() && d.voice == voice && d.is_current());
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
                if fresh || done {
                    self.captions_grew();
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
    pub fn own_track(&self) -> Option<(i64, bool)> {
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
        self.reread_dialogue();
    }

    /// پیش از دانلود، حجم و زمان گفته و پرسیده می‌شود.
    fn offer_models(&self) {
        self.captions.asking.set(true);
        measure(&Model::Quick.address(), 6_000_000);
        self.show_captions();
    }

    pub fn answer_offer(&self, yes: bool) {
        if self.is_offering_faces() {
            return self.answer_face_offer(yes);
        }
        if self.is_offering_dub() {
            return self.answer_dub_offer(yes);
        }
        if self.is_offering_scenes() {
            return self.answer_scene_offer(yes);
        }
        if !self.captions.asking.get() {
            return self.answer_translation_offer(yes);
        }
        self.captions.asking.set(false);
        if yes && is_ready(model()) {
            self.start_captions();
        } else if yes {
            self.captions.waiting.set(true);
            get_model(model());
            self.osd("subtitle", "مدل دانلود می‌شود", None);
        }
        self.show_captions();
    }

    fn show_offers(&self) {
        let ui = self.model();
        let asking = self.captions.asking.get();
        if !asking {
            if !self.is_offering_translation()
                && !self.is_offering_scenes()
                && !self.is_offering_faces()
                && !self.is_offering_dub()
            {
                ui.set_offering(false);
            }
            return;
        }
        ui.set_offer_kind(0);
        ui.set_offering(true);
        let speed = SPEED.with(Cell::get);
        let offer = |kind: Model, name: &str, about: &str| {
            let left = missing(kind);
            let (size, time) = if left == 0 {
                ("دانلود شده است".to_owned(), String::new())
            } else {
                let more = if left < kind.size() {
                    " مانده"
                } else {
                    ""
                };
                let time = match speed {
                    Speed::Known(speed) => waiting_time(left, speed),
                    Speed::Measuring => "…".to_owned(),
                    Speed::Unknown => "زمان نامعلوم".to_owned(),
                };
                (format!("{}{more}", megabytes(left)), time)
            };
            ModelOffer {
                name: name.into(),
                about: about.into(),
                size: size.into(),
                time: time.into(),
            }
        };
        let offers = [
            offer(
                Model::Quick,
                "سریع",
                "روی بیشتر کامپیوترها هم‌زمان با تماشا می‌نویسد.",
            ),
            offer(
                Model::Careful,
                "دقیق",
                "اشتباه کمتر، ولی نوشتنش چند برابر طول می‌کشد.",
            ),
        ];
        ui.set_offers(ModelRc::new(VecModel::from(offers.to_vec())));
        ui.set_offer_note(
            match speed {
                Speed::Measuring => "سرعت اینترنت سنجیده می‌شود…",
                Speed::Known(_) => "زمان با سرعت الان اینترنت شما حساب شده است.",
                Speed::Unknown => "سرعت اینترنت سنجیده نشد. شاید وصل نیستید.",
            }
            .into(),
        );
        ui.set_offer_ready(is_ready(model()));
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
        let language = if state.language.is_empty() {
            "und"
        } else {
            &state.language
        };
        self.save_beside(&from, language);
    }

    pub fn save_beside(&self, from: &Path, language: &str) {
        let film = PathBuf::from(&*self.address.borrow());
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
            .and_then(|to| fs::copy(from, &to).map(|_| to));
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
        self.show_offers();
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
                {
                    let have = (model.size() as f64 * f64::from(done)) as u64;
                    let left = model.size().saturating_sub(have);
                    let time = match SPEED.with(Cell::get) {
                        Speed::Known(speed) => format!("، {} مانده", waiting_time(left, speed)),
                        _ => String::new(),
                    };
                    persian(&format!(
                        "دانلود مدل: {} از {}{time}",
                        have / 1_000_000,
                        megabytes(model.size())
                    ))
                },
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
                    megabytes(missing(model))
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

    /// پیشرفت ساختن زیرنویس، اگر همین حالا در حال انجام باشد
    pub fn captions_progress(&self) -> Option<f64> {
        let running = self.captions.job.borrow().is_some();
        running.then(|| self.captions.state.borrow().progress)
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

/// سنجیدن سرعت اینترنت با شروع همان فایلی که قرار است دانلود شود.
pub fn measure(address: &str, most: usize) {
    if SPEED.with(Cell::get) == Speed::Measuring {
        return;
    }
    SPEED.set(Speed::Measuring);
    let address = address.to_owned();
    std::thread::spawn(move || {
        let speed = maka_stream::measure_speed(&address, most);
        let _ = slint::invoke_from_event_loop(move || {
            if let Err(e) = &speed {
                eprintln!("captions: {e}");
            }
            // دانلود شاید در این میان شروع شده و سرعت دقیق‌تری دارد.
            if SPEED.with(Cell::get) == Speed::Measuring {
                SPEED.set(speed.map_or(Speed::Unknown, Speed::Known));
            }
            for window in app::windows() {
                window.show_captions();
                window.show_translation();
                window.show_seeing();
                window.show_dub();
                window.show_face_offer();
            }
        });
    });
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
        // سرعت از ده ثانیهٔ آخر حساب می‌شود.
        let mut recent = VecDeque::new();
        let to = model_file(model);
        let result = fetch(model, &to, |progress| {
            let step = (progress * 400.0) as u32;
            if shown.replace(step) != step {
                let now = Instant::now();
                recent.push_back((now, progress));
                while recent.len() > 3 && now - recent[0].0 > Duration::from_secs(10) {
                    recent.pop_front();
                }
                let seconds = (now - recent[0].0).as_secs_f64();
                let bytes = f64::from(progress - recent[0].1) * model.size() as f64;
                let speed = (seconds > 1.0).then_some(bytes / seconds);
                let _ = slint::invoke_from_event_loop(move || {
                    PROGRESS.set(Some(progress));
                    if let Some(speed) = speed {
                        SPEED.set(Speed::Known(speed));
                    }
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
        let full = e.kind() == io::ErrorKind::StorageFull;
        PROBLEM.set(Some(if full {
            "جای خالی دیسک برای مدل کافی نیست.".into()
        } else {
            "مدل دانلود نشد. اینترنت را بررسی کنید؛ دانلود از همان‌جا ادامه پیدا می‌کند.".into()
        }));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_time_is_easy_to_read() {
        assert_eq!(waiting_time(190_000_000, 10_000_000.0), "کمتر از یک دقیقه");
        assert_eq!(waiting_time(190_000_000, 1_000_000.0), "حدود ۴ دقیقه");
        assert_eq!(
            waiting_time(575_000_000, 100_000.0),
            "حدود ۱ ساعت و ۳۶ دقیقه"
        );
    }
}
