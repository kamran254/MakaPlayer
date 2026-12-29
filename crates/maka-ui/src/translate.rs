//! ترجمهٔ زیرنویس به فارسی یا انگلیسی، همان‌طور که فیلم پخش می‌شود.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use maka_player::{Track, TrackKind};
use maka_settings::default_settings_path;
use maka_subtitle::{Dialogue, Line, to_srt};
use maka_translate::{Pair, Translator, guess, is_written_in, known, pieces, route};
use slint::{ModelRc, VecModel};

use crate::app::{self, change_settings, settings};
use crate::captions::{SPEED, Speed, measure, megabytes, percent, waiting_time};
use crate::labels::{TRANSLATED_SUBTITLE, is_picture, language_name, persian};
use crate::window::{ModelOffer, PlayerWindow, Source};

/// زبان‌هایی که در منو هست
const TARGETS: [&str; 2] = ["fa", "en"];
/// ترجمهٔ روی تصویر با این فاصله تازه می‌شود.
const RENEW: Duration = Duration::from_secs(4);

type Route = Vec<&'static Pair>;

#[derive(Default)]
pub struct Translation {
    target: Cell<Option<&'static str>>,
    /// کار در حال اجرا؛ با `true` شدن می‌ایستد.
    job: RefCell<Option<Arc<AtomicBool>>>,
    /// زیرنویس اصلی، و همهٔ شماره‌هایی که ترجمه‌اش داشته است
    family: RefCell<Vec<i64>>,
    /// از روی زیرنویسی که خود برنامه از صدا می‌سازد
    from_sound: Cell<bool>,
    engine: RefCell<Option<(Route, Arc<Translator>)>>,
    file: RefCell<Option<PathBuf>>,
    language: RefCell<String>,
    progress: Cell<f64>,
    finished: Cell<bool>,
    /// ترجمه یک بار روی تصویر آمده است و از این به بعد انتخاب با بیننده است.
    seen: Cell<bool>,
    /// وسط کار، جمله‌های تازه‌ای به زیرنویس اصلی اضافه شده است.
    behind: Cell<bool>,
    /// ترجمهٔ تازه منتظر تمام شدن تکرار جمله است.
    late: Cell<bool>,
    /// نسخهٔ تازه هنوز جای این یکی را نگرفته است. دو جایگزینی هم‌زمان، دو ردیف به جا می‌گذاشت.
    replacing: Cell<Option<Option<i64>>>,
    /// بیننده ترجمه خواسته ولی زیرنویسی هنوز نیست.
    hoping: Cell<bool>,
    problem: RefCell<Option<String>>,
    /// مدل‌هایی که دربارهٔ دانلودشان پرسیده شده است
    asking: RefCell<Option<Route>>,
    waiting: Cell<bool>,
}

/// آنچه نخ ترجمه خبر می‌دهد.
enum News {
    Language(&'static str),
    /// این زبان به زبان خواسته‌شده نمی‌رسد؛ `None` یعنی شناخته نشد.
    NoWay(Option<String>),
    SameLanguage,
    NoText,
    NeedsModels(Route),
    Loaded(Route, Arc<Translator>),
    Wrote(f64),
    Failed(String),
}

thread_local! {
    /// بایت‌های دانلودشده و کل دانلود؛ فقط در نخ رابط.
    static LOADING: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
}

/// دانلود ادامه پیدا کند.
static WANTED: AtomicBool = AtomicBool::new(false);

pub fn models() -> PathBuf {
    default_settings_path().with_file_name("models")
}

fn missing(route: &[&Pair]) -> u64 {
    pieces(route, &models()).iter().map(|p| p.missing()).sum()
}

pub fn hands() -> usize {
    // نیمی از پردازنده برای خود فیلم می‌ماند.
    let cores = std::thread::available_parallelism().map_or(2, usize::from);
    (cores / 2).clamp(1, 4)
}

/// زبان نوشته‌شده در فایل، و اگر نبود حدس از روی متن
fn language_of(label: Option<&str>, lines: &[Line]) -> Option<String> {
    let marked = label.filter(|l| !l.is_empty() && *l != "und");
    marked.map(str::to_owned).or_else(|| {
        let step = (lines.len() / 200).max(1);
        let some: Vec<&str> = lines.iter().step_by(step).map(|l| &*l.text).collect();
        guess(&some.join(" ")).map(str::to_owned)
    })
}

/// کاری که به نخ ترجمه داده می‌شود.
struct Task {
    source: Source,
    label: Option<String>,
    to: &'static str,
    file: PathBuf,
    engine: Option<(Route, Arc<Translator>)>,
}

impl Task {
    fn run(self, cancel: &AtomicBool, viewer: impl Fn() -> f64, tell: impl Fn(News)) {
        let dialogue: Dialogue = self.source.read(cancel);
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if dialogue.is_empty() {
            return tell(News::NoText);
        }
        let Some(from) = language_of(self.label.as_deref(), dialogue.lines()) else {
            return tell(News::NoWay(None));
        };
        // در فیلم دوزبانه فقط حرف‌هایی که به خط دیگری است ترجمه می‌شود.
        let from = if known(&from) == Some(self.to) {
            let foreign = dialogue.lines().iter().map(|l| l.text.as_str());
            let foreign: Vec<&str> = foreign.filter(|t| !is_written_in(t, self.to)).collect();
            match guess(&foreign.join(" ")).filter(|l| *l != self.to) {
                Some(from) => from.to_owned(),
                None => return tell(News::SameLanguage),
            }
        } else {
            from
        };
        let Some(route) = route(&from, self.to) else {
            return tell(News::NoWay(Some(from)));
        };
        tell(News::Language(route[0].from));
        if missing(&route) > 0 {
            return tell(News::NeedsModels(route));
        }
        let ready = self.engine.filter(|(r, _)| *r == route).map(|(_, e)| e);
        let engine =
            match ready.map_or_else(|| Translator::load(&route, &models()).map(Arc::new), Ok) {
                Ok(engine) => engine,
                Err(e) => return tell(News::Failed(e.to_string())),
            };
        tell(News::Loaded(route, engine.clone()));
        let mut shown: Option<Instant> = None;
        engine.lines(dialogue.lines(), hands(), viewer, |lines, part| {
            if cancel.load(Ordering::Relaxed) {
                return false;
            }
            if part < 1.0 && shown.is_some_and(|t| t.elapsed() < RENEW) {
                return true;
            }
            shown = Some(Instant::now());
            match write(&self.file, &lines) {
                Ok(()) => tell(News::Wrote(part)),
                Err(e) => {
                    tell(News::Failed(e.to_string()));
                    return false;
                }
            }
            true
        });
    }
}

fn write(file: &Path, lines: &[Line]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let part = file.with_extension("part");
    fs::write(&part, to_srt(lines))?;
    fs::rename(&part, file)
}

impl PlayerWindow {
    pub fn forget_translation(&self) {
        self.stop_translation();
        let t = &self.translation;
        t.target.set(None);
        t.family.borrow_mut().clear();
        t.engine.take();
        t.file.take();
        t.language.borrow_mut().clear();
        t.hoping.set(false);
        t.problem.take();
        t.asking.take();
        t.waiting.set(false);
        self.show_translation();
    }

    fn stop_translation(&self) {
        let t = &self.translation;
        if let Some(job) = t.job.take() {
            job.store(true, Ordering::Relaxed);
        }
        t.behind.set(false);
        t.progress.set(0.0);
        t.finished.set(false);
        t.seen.set(false);
        t.late.set(false);
        t.replacing.set(None);
    }

    /// `subtitles/<فیلم>.<زبان>.srt`
    fn translation_file(&self, to: &str) -> Option<PathBuf> {
        let film = crate::captions::draft_file(&self.address.borrow())?;
        Some(film.with_extension(format!("{to}.srt")))
    }

    /// ترجمه‌ای که پیش‌تر برای همین فیلم ساخته شده است.
    pub fn recall_translation(&self) {
        for to in TARGETS {
            let Some(file) = self.translation_file(to).filter(|f| f.is_file()) else {
                continue;
            };
            let subtitles = self.tracks_of(TrackKind::Subtitle);
            let already = subtitles
                .iter()
                .any(|t| t.selected && t.language.as_deref().and_then(known) == Some(to));
            let show = settings().translate_to == to && !already;
            self.run(|p| p.add_own_subtitle(&file, TRANSLATED_SUBTITLE, to, show));
        }
    }

    /// ترجمه‌ای که الان ساخته می‌شود یا کامل شده است.
    fn translated_track(&self) -> Option<Track> {
        let file = self.translation.file.borrow();
        let name = file.as_ref()?.file_name()?.to_str()?;
        let tracks = self.tracks_of(TrackKind::Subtitle);
        tracks.into_iter().find(|t| {
            t.external_file
                .as_deref()
                .is_some_and(|f| f.ends_with(name))
        })
    }

    /// زبان ترجمه‌ای که روی تصویر است، حتی اگر دفعهٔ قبل ساخته شده باشد.
    fn shown_translation(&self) -> Option<&'static str> {
        let tracks = self.tracks_of(TrackKind::Subtitle);
        let shown = tracks
            .iter()
            .find(|t| t.selected && t.title.as_deref() == Some(TRANSLATED_SUBTITLE))?;
        let language = shown.language.as_deref().and_then(known)?;
        TARGETS.iter().find(|to| **to == language).copied()
    }

    /// زیرنویس زمان‌هایش را از صدای همین فیلم گرفته است و هماهنگی نمی‌خواهد.
    pub fn is_sound_translation(&self, id: i64) -> bool {
        self.translation.from_sound.get() && self.translated_track().is_some_and(|t| t.id == id)
    }

    /// هر دو یک زیرنویس‌اند: اصل و ترجمه، یا ترجمه و نسخهٔ تازه‌ترش.
    pub fn same_words(&self, old: Option<i64>, new: Option<i64>) -> bool {
        let (Some(old), Some(new)) = (old, new) else {
            return false;
        };
        let translated = self.translated_track().is_some_and(|t| t.id == new);
        let mut family = self.translation.family.borrow_mut();
        if translated && !family.contains(&new) {
            family.push(new);
        }
        family.contains(&old) && family.contains(&new)
    }

    pub fn is_translating_to_persian(&self) -> bool {
        self.translation.target.get() == Some("fa")
    }

    /// انتخاب در منو: ۰ بدون ترجمه، ۱ فارسی، ۲ انگلیسی
    pub fn choose_translation(&self, index: i32) {
        let index = usize::try_from(index).unwrap_or(0);
        let to = index.checked_sub(1).and_then(|i| TARGETS.get(i).copied());
        change_settings(|s| s.translate_to = to.unwrap_or_default().to_owned());
        let shown = self.shown_translation().is_some();
        self.stop_translation();
        let t = &self.translation;
        if t.waiting.take() {
            WANTED.store(false, Ordering::Relaxed);
        }
        t.problem.take();
        t.hoping.set(false);
        t.target.set(to);
        match to {
            Some(_) => self.start_translation(),
            None if shown => {
                // زیرنویس اصلی برمی‌گردد.
                let family = t.family.borrow().clone();
                let tracks = self.tracks_of(TrackKind::Subtitle);
                let own = family
                    .first()
                    .filter(|id| tracks.iter().any(|t| t.id == **id));
                let own = own.copied().or_else(|| self.text_track().map(|t| t.id));
                self.choose_track(TrackKind::Subtitle, own);
            }
            None => {}
        }
        self.show_translation();
    }

    /// زیرنویسی که ترجمه می‌شود: همان که دیده می‌شود، یا اولین زیرنویس متنی.
    fn text_track(&self) -> Option<Track> {
        let mut tracks = self.tracks_of(TrackKind::Subtitle);
        tracks.retain(|t| t.title.as_deref() != Some(TRANSLATED_SUBTITLE) && !is_picture(t));
        let to = self.translation.target.get();
        let first = self.translation.family.borrow().first().copied();
        let foreign = |t: &&Track| t.language.as_deref().and_then(known) != to || to.is_none();
        let own = self.own_track().map(|(id, _)| id);
        let pick = tracks
            .iter()
            .find(|t| t.selected)
            .or_else(|| tracks.iter().find(|t| Some(t.id) == first))
            .or_else(|| tracks.iter().find(|t| Some(t.id) == own))
            .or_else(|| tracks.iter().find(foreign));
        pick.or(tracks.first()).cloned()
    }

    fn start_translation(&self) {
        let t = &self.translation;
        let Some(to) = t.target.get() else { return };
        if t.job.borrow().is_some() {
            t.behind.set(true);
            return;
        }
        let Some(track) = self.text_track() else {
            let pictures = self.tracks_of(TrackKind::Subtitle).iter().any(is_picture);
            let writing = self.is_writing_captions();
            t.hoping.set(true);
            t.problem.replace((!writing).then(|| {
                if pictures {
                    "زیرنویس این فیلم عکس است و متن ندارد. اول از صدای فیلم زیرنویس بسازید؛ بعد خودش ترجمه می‌شود."
                } else {
                    "این فیلم زیرنویس ندارد. اول از صدای فیلم زیرنویس بسازید؛ بعد خودش ترجمه می‌شود."
                }
                .to_owned()
            }));
            return self.show_translation();
        };
        t.hoping.set(false);
        t.behind.set(false);
        let Some(file) = self.translation_file(to) else {
            t.problem.replace(Some(
                "ترجمه فقط برای فیلم‌های روی کامپیوتر کار می‌کند.".into(),
            ));
            return self.show_translation();
        };
        t.from_sound.set(self.is_own_subtitle(track.id));
        {
            let mut family = t.family.borrow_mut();
            if family.first() != Some(&track.id) {
                // زیرنویس ساخته‌شده از صدا با هر تازه شدن شمارهٔ دیگری می‌گیرد.
                if !t.from_sound.get() {
                    family.clear();
                }
                family.insert(0, track.id);
            }
        }
        t.file.replace(Some(file.clone()));
        let task = Task {
            source: self.source_of(&track),
            label: track.language.clone(),
            to,
            file,
            engine: t.engine.borrow().clone(),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        t.job.replace(Some(cancel.clone()));
        let viewer = self.viewer();
        let window = self.id;
        std::thread::spawn(move || {
            let tell = |news: News| {
                let job = cancel.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(this) = app::window(window)
                        && !job.load(Ordering::Relaxed)
                    {
                        this.translation_news(news);
                    }
                });
            };
            let viewer = || f64::from_bits(viewer.load(Ordering::Relaxed));
            task.run(&cancel, viewer, tell);
        });
        self.show_translation();
    }

    fn translation_news(&self, news: News) {
        let t = &self.translation;
        let problem = |text: String| {
            t.problem.replace(Some(text));
            t.job.take();
        };
        match news {
            News::Language(from) => {
                t.language.replace(from.to_owned());
            }
            News::NoText => problem("متن این زیرنویس خوانده نشد.".into()),
            News::SameLanguage => problem("این زیرنویس از قبل به همین زبان است.".into()),
            News::NoWay(None) => problem("زبان این زیرنویس شناخته نشد.".into()),
            News::NoWay(Some(code)) => {
                problem(format!("ترجمه از {} هنوز ممکن نیست.", language_name(&code)))
            }
            News::NeedsModels(route) => {
                t.job.take();
                t.asking.replace(Some(route.clone()));
                let largest = pieces(&route, &models());
                if let Some(piece) = largest.iter().max_by_key(|p| p.size) {
                    measure(&piece.addresses[0], 1_500_000);
                }
            }
            News::Loaded(route, engine) => {
                t.engine.replace(Some((route, engine)));
                self.osd("subtitle", "زیرنویس ترجمه می‌شود", None);
            }
            News::Wrote(part) => {
                t.progress.set(part);
                self.renew_translation();
                if part >= 1.0 {
                    t.job.take();
                    if t.behind.take() {
                        self.start_translation();
                    } else if !self.is_writing_captions() {
                        t.finished.set(true);
                        // مدل تا وقتی لازم است در حافظه می‌ماند.
                        t.engine.take();
                    }
                }
            }
            News::Failed(e) => {
                eprintln!("translate: {e}");
                problem("ترجمه ناتمام ماند. زبان را دوباره انتخاب کنید.".into());
            }
        }
        self.show_translation();
    }

    /// آخرین ترجمه روی تصویر بیاید. زیرنویسی که بیننده خودش عوض کرده دست نمی‌خورد.
    fn renew_translation(&self) {
        let t = &self.translation;
        let (Some(file), Some(to)) = (t.file.borrow().clone(), t.target.get()) else {
            return;
        };
        if self.is_replaying() || t.replacing.get().is_some() {
            t.late.set(true);
            return;
        }
        let old = self.translated_track();
        let tracks = self.tracks_of(TrackKind::Subtitle);
        let shown = tracks.iter().find(|t| t.selected).map(|t| t.id);
        let show = if t.seen.replace(true) {
            old.as_ref().is_some_and(|t| t.selected)
        } else {
            shown.is_none_or(|id| t.family.borrow().contains(&id) || self.is_own_subtitle(id))
        };
        t.replacing.set(Some(old.as_ref().map(|t| t.id)));
        self.run(|p| {
            p.add_own_subtitle(&file, TRANSLATED_SUBTITLE, to, show)?;
            old.map_or(Ok(()), |old| p.remove_subtitle(old.id))
        });
        self.reread_dialogue();
    }

    /// ترجمه‌ای که وسط «چی گفت؟» یا وسط جایگزینی قبلی رسیده بود
    pub fn catch_up_translation(&self) {
        let t = &self.translation;
        if let Some(old) = t.replacing.get()
            && self.translated_track().is_some_and(|t| Some(t.id) != old)
        {
            t.replacing.set(None);
        }
        if t.late.take() {
            self.renew_translation();
        }
    }

    /// زیرنویسی که منتظرش بودیم شاید همین حالا اضافه شده باشد.
    pub fn subtitles_grew(&self) {
        if self.translation.hoping.get() && self.text_track().is_some() {
            self.translation.problem.take();
            self.start_translation();
        }
        self.catch_up_translation();
        self.show_translation();
    }

    /// جمله‌های تازه‌ای از صدا نوشته شد.
    pub fn captions_grew(&self) {
        let t = &self.translation;
        if t.target.get().is_none() {
            // زبان دلخواه از فیلم قبلی، اگر مدلش هست، بی‌پرسش به کار می‌رود.
            let wish = settings().translate_to;
            let Some(to) = TARGETS.iter().find(|to| **to == wish) else {
                return;
            };
            let language = self.captions_language();
            if !route(&language, to).is_some_and(|r| missing(&r) == 0) {
                return;
            }
            t.target.set(Some(to));
            t.from_sound.set(true);
        }
        let sleeping = t.asking.borrow().is_some() || t.waiting.get();
        let stuck = t.problem.borrow().is_some() && !t.hoping.get();
        if (t.from_sound.get() || t.hoping.get()) && !sleeping && !stuck {
            t.problem.take();
            self.start_translation();
        }
    }

    // --- دانلود مدل ---

    pub fn is_offering_translation(&self) -> bool {
        self.translation.asking.borrow().is_some()
    }

    pub fn answer_translation_offer(&self, yes: bool) {
        let t = &self.translation;
        let Some(route) = t.asking.take() else { return };
        if yes {
            t.waiting.set(true);
            download(route);
            self.osd("subtitle", "مدل ترجمه دانلود می‌شود", None);
        } else {
            t.target.set(None);
            change_settings(|s| s.translate_to.clear());
        }
        self.show_captions();
        self.show_translation();
    }

    fn show_translation_offer(&self) {
        let asking = self.translation.asking.borrow();
        let Some(route) = asking.as_ref() else { return };
        let ui = self.model();
        let left = missing(route);
        let time = match SPEED.with(Cell::get) {
            Speed::Known(speed) => waiting_time(left, speed),
            Speed::Measuring => "…".to_owned(),
            Speed::Unknown => "زمان نامعلوم".to_owned(),
        };
        let (from, to) = (route[0].from, route[route.len() - 1].to);
        let about = if route.len() > 1 {
            "از راه انگلیسی، با دو مدل. انگلیسی به فارسی برای زبان‌های دیگر هم به کار می‌آید."
        } else {
            "با همهٔ فیلم‌های این زبان کار می‌کند."
        };
        let offer = ModelOffer {
            name: format!("{} به {}", language_name(from), language_name(to)).into(),
            about: about.into(),
            size: megabytes(left).into(),
            time: time.into(),
        };
        ui.set_offer_kind(1);
        ui.set_offers(ModelRc::new(VecModel::from(vec![offer])));
        ui.set_offer_ready(false);
        ui.set_offering(true);
    }

    pub fn show_translation(&self) {
        self.show_translation_offer();
        let t = &self.translation;
        let ui = self.model();
        let to = t.target.get();
        let earlier = self.shown_translation().filter(|_| to.is_none());
        let index = to
            .or(earlier)
            .and_then(|to| TARGETS.iter().position(|t| *t == to));
        ui.set_translate_to(index.map_or(0, |i| i as i32 + 1));
        let from = t.language.borrow().clone();
        let loading = LOADING.with(Cell::get).filter(|_| t.waiting.get());
        let note = if let Some((have, all)) = loading {
            let left = all.saturating_sub(have);
            let time = match SPEED.with(Cell::get) {
                Speed::Known(speed) => format!("، {} مانده", waiting_time(left, speed)),
                _ => String::new(),
            };
            persian(&format!(
                "دانلود مدل ترجمه: {} از {}{time}",
                have / 1_000_000,
                megabytes(all)
            ))
        } else if let Some(problem) = t.problem.borrow().clone() {
            problem
        } else if earlier.is_some() {
            "این ترجمه پیش‌تر ساخته شده است.".to_owned()
        } else if to.is_none() {
            "زیرنویسی که انتخاب کرده‌اید، روی همین کامپیوتر ترجمه می‌شود.".to_owned()
        } else if t.asking.borrow().is_some() {
            "اول باید مدل ترجمه دانلود شود.".to_owned()
        } else if t.hoping.get() {
            "هر جمله که از صدا نوشته شود، ترجمه هم می‌شود.".to_owned()
        } else if t.finished.get() {
            format!("ترجمه از {} کامل است.", language_name(&from))
        } else if t.job.borrow().is_some() && t.progress.get() == 0.0 {
            "آماده می‌شود…".to_owned()
        } else if t.from_sound.get() && self.is_writing_captions() {
            "هم‌زمان با نوشته شدن زیرنویس ترجمه می‌شود.".to_owned()
        } else {
            format!(
                "{} از {} ترجمه شده است",
                percent(t.progress.get()),
                language_name(&from)
            )
        };
        ui.set_translate_note(note.into());
        ui.set_translation_savable(t.progress.get() > 0.0 && t.job.borrow().is_none());
    }

    /// نسخه‌ای کنار فیلم، برای دستگاه‌های دیگر
    pub fn save_translation(&self) {
        let t = &self.translation;
        if let (Some(file), Some(to)) = (t.file.borrow().clone(), t.target.get()) {
            self.save_beside(&file, to);
        }
    }

    pub fn describe_translation(&self) -> String {
        let t = &self.translation;
        format!(
            "{}/{:.2}/{}/{}",
            t.target.get().unwrap_or("-"),
            t.progress.get(),
            t.language.borrow(),
            t.job.borrow().is_some()
        )
    }
}

fn download(route: Route) {
    WANTED.store(true, Ordering::Relaxed);
    if LOADING.with(Cell::get).is_some() {
        return;
    }
    let all = missing(&route);
    LOADING.set(Some((0, all)));
    std::thread::spawn(move || {
        let shown = Cell::new((Instant::now(), 0));
        let wanted = || WANTED.load(Ordering::Relaxed);
        let result = fetch(&route, wanted, |have| {
            let (when, before) = shown.get();
            let seconds = when.elapsed().as_secs_f64();
            if seconds < 0.4 {
                return;
            }
            shown.set((Instant::now(), have));
            let speed = have.saturating_sub(before) as f64 / seconds;
            let _ = slint::invoke_from_event_loop(move || {
                LOADING.set(Some((have, all)));
                SPEED.set(Speed::Known(speed));
                for window in app::windows() {
                    window.show_translation();
                }
            });
        });
        let _ = slint::invoke_from_event_loop(move || downloaded(&result));
    });
}

pub fn fetch(
    route: &[&Pair],
    wanted: impl Fn() -> bool + Copy,
    progress: impl Fn(u64),
) -> io::Result<()> {
    fs::create_dir_all(models())?;
    let mut before = 0;
    for piece in pieces(route, &models()) {
        let left = piece.missing();
        if left == 0 {
            continue;
        }
        let had = piece.size - left;
        let mut first = None;
        let mut done = false;
        for address in &piece.addresses {
            let whole = (0, piece.size);
            let (sha256, to) = (piece.sha256, &piece.file);
            let result = maka_stream::download_piece(address, whole, sha256, to, wanted, |part| {
                let have = (piece.size as f64 * f64::from(part)) as u64;
                progress(before + have.saturating_sub(had));
            });
            let Err(e) = result else {
                done = true;
                break;
            };
            if !wanted() || e.kind() == io::ErrorKind::StorageFull {
                return Err(e);
            }
            eprintln!("translate: {address}: {e}");
            // نشانی دوم در بعضی کشورها همیشه بسته است؛ دلیل اصلی را نشانی اول می‌گوید.
            first.get_or_insert(e);
        }
        if !done {
            return Err(first.unwrap_or_else(|| io::ErrorKind::NotFound.into()));
        }
        before += left;
    }
    Ok(())
}

fn downloaded(result: &io::Result<()>) {
    LOADING.set(None);
    let stopped = !WANTED.load(Ordering::Relaxed);
    let problem = result.as_ref().err().filter(|_| !stopped).map(|e| {
        eprintln!("translate: {e}");
        if e.kind() == io::ErrorKind::StorageFull {
            "جای خالی دیسک برای مدل ترجمه کافی نیست."
        } else if maka_stream::is_refused(e) {
            "سرور مدل به این شبکه اجازهٔ دانلود نمی‌دهد. با شبکهٔ دیگری امتحان کنید."
        } else {
            "مدل ترجمه دانلود نشد. اینترنت را بررسی کنید و زبان را دوباره انتخاب کنید."
        }
    });
    for window in app::windows() {
        if window.translation.waiting.take() {
            window
                .translation
                .problem
                .replace(problem.map(str::to_owned));
            if problem.is_none() {
                window.start_translation();
            }
        }
        window.show_translation();
    }
}
