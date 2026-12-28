//! پیدا کردن صحنه با توصیف: برنامه فیلم را یک بار در پس‌زمینه می‌بیند و بعد، هر چه بیننده
//! توصیف کند با همهٔ آن تصویرها مقایسه می‌شود.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use maka_player::{Player, Thumbnail, coarse_to_fine, glimpses};
use maka_scene::{Describer, Eye, SIDE, Scene, Sight};
use maka_settings::default_settings_path;
use maka_translate::{Pair, Translator, is_written_in, route};
use slint::{Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

use crate::app;
use crate::captions::{SPEED, Speed, measure, megabytes, percent, waiting_time};
use crate::labels::persian;
use crate::translate::{hands, models};
use crate::web::is_web;
use crate::window::{ModelOffer, PlayerWindow, SceneEntry};

/// هر چند ثانیه یک تصویر، در فیلم‌هایی که از [`MOST_LOOKS`] تصویر بیشتر نشود
const EVERY: f64 = 3.0;
const MOST_LOOKS: usize = 1800;
/// تعداد جواب‌ها
const ANSWERS: usize = 12;
/// پایین‌تر از این، صحنه به توصیف چندان شبیه نیست.
const ALIKE: f32 = 0.09;
const PICTURE: (usize, usize) = (320, 180);
const SAVE_EVERY: Duration = Duration::from_secs(60);
const TELL_EVERY: Duration = Duration::from_millis(1500);
/// بعد از آخرین حرف، این‌قدر صبر می‌شود تا نوشتن تمام شود.
const PAUSE: Duration = Duration::from_millis(350);
/// مدلی که توصیف را می‌فهمد بعد از این مدت از حافظه بیرون می‌رود.
const FORGET_AFTER: Duration = Duration::from_secs(90);

type Shared = Arc<Mutex<Sight>>;
type Picture = SharedPixelBuffer<Rgba8Pixel>;

#[derive(Default)]
pub struct Seeing {
    /// جست‌وجو در تصویر است، نه در جمله‌ها.
    on: Cell<bool>,
    sight: RefCell<Option<Shared>>,
    /// دیدن فیلم؛ با `true` شدن می‌ایستد.
    job: RefCell<Option<Arc<AtomicBool>>>,
    query: RefCell<String>,
    /// توصیفی که فهمیده شده و بردارش
    wanted: RefCell<Option<(String, Vec<f32>)>>,
    mind: RefCell<Option<Arc<Mind>>>,
    thinking: Cell<bool>,
    typing: slint::Timer,
    rest: slint::Timer,
    found: RefCell<Vec<Scene>>,
    pictures: RefCell<HashMap<u64, Picture>>,
    /// گرفتن تصویر جواب‌ها
    peek: RefCell<Option<Arc<AtomicBool>>>,
    asking: Cell<bool>,
    problem: RefCell<Option<&'static str>>,
}

/// بخشی که توصیف را می‌فهمد
struct Mind {
    describer: Describer,
    /// تا مدل ترجمه نرسیده، فقط توصیف انگلیسی فهمیده می‌شود.
    translator: Option<Translator>,
}

impl Mind {
    fn load() -> io::Result<Self> {
        Ok(Self {
            describer: Describer::load(&models())?,
            translator: (words_missing() == 0)
                .then(|| Translator::load(&to_english(), &models()))
                .transpose()?,
        })
    }

    fn is_enough_for(&self, words: &str) -> bool {
        self.translator.is_some() || is_written_in(words, "en")
    }

    fn understand(&self, words: &str) -> io::Result<Vec<f32>> {
        // مدل تصویر با جمله‌های انگلیسی یاد گرفته است.
        match &self.translator {
            Some(translator) if !is_written_in(words, "en") => {
                let english = translator.translate(&plain(words));
                self.describer.understand(english.trim())
            }
            _ => self.describer.understand(words),
        }
    }
}

/// «سفینهٔ» و «سفینه» برای مترجم یکی نیستند و دومی را بهتر می‌شناسد.
fn plain(words: &str) -> String {
    words.replace(['\u{654}', '\u{64c}', '\u{64f}', '\u{64e}', '\u{650}'], "")
}

fn to_english() -> Vec<&'static Pair> {
    route("fa", "en").unwrap_or_default()
}

thread_local! {
    /// بایت‌های دانلودشده و کل دانلود؛ فقط در نخ رابط.
    static LOADING: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
}

/// دانلود ادامه پیدا کند.
static WANTED: AtomicBool = AtomicBool::new(false);

fn eyes_missing() -> u64 {
    let eyes = maka_scene::pieces(&models());
    eyes.iter().map(maka_scene::Piece::missing).sum()
}

fn words_missing() -> u64 {
    let words = maka_translate::pieces(&to_english(), &models());
    words.iter().map(maka_translate::Piece::missing).sum()
}

fn missing() -> u64 {
    eyes_missing() + words_missing()
}

/// مدلی که برای فهمیدن همین توصیف لازم است هنوز نرسیده.
fn lacks_model_for(words: &str) -> bool {
    eyes_missing() > 0 || (!is_written_in(words, "en") && words_missing() > 0)
}

/// جایی که دیده‌های این فیلم می‌ماند
fn sight_file(film: &str) -> Option<PathBuf> {
    let name = crate::captions::draft_file(film)?;
    let name = Path::new(name.file_name()?).with_extension("bin");
    Some(sights_folder().join(name))
}

/// با پاک شدن فهرست فیلم‌ها این هم پاک می‌شود.
pub fn sights_folder() -> PathBuf {
    default_settings_path().with_file_name("scenes")
}

fn lock(sight: &Shared) -> std::sync::MutexGuard<'_, Sight> {
    sight.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PlayerWindow {
    pub fn forget_seeing(&self) {
        let s = &self.seeing;
        for job in [&s.job, &s.peek] {
            if let Some(job) = job.take() {
                job.store(true, Ordering::Relaxed);
            }
        }
        s.sight.take();
        s.wanted.take();
        s.query.take();
        s.found.take();
        s.pictures.take();
        s.problem.take();
        self.show_scenes();
        // صفحه شاید باز مانده باشد و فیلم بعدی هم باید دیده شود.
        if s.on.get() {
            let window = self.id;
            slint::Timer::single_shot(Duration::from_millis(800), move || {
                if let Some(this) = app::window(window) {
                    this.start_seeing();
                }
            });
        }
    }

    /// جست‌وجو در جمله‌ها یا در تصویر
    pub fn search_scenes(&self, on: bool) {
        self.seeing.on.set(on);
        self.model().set_scene_search(on);
        if on {
            self.start_seeing();
        }
        self.show_seeing();
    }

    fn start_seeing(&self) {
        let s = &self.seeing;
        let address = self.address.borrow().clone();
        if !s.on.get() || s.job.borrow().is_some() || address.is_empty() || is_web(&address) {
            return self.show_seeing();
        }
        let duration = self.player.as_ref().map_or(0.0, |p| p.status().duration);
        if eyes_missing() > 0 || duration <= 0.0 {
            return self.show_seeing();
        }
        let count = ((duration / EVERY) as usize).clamp(1, MOST_LOOKS);
        let file = sight_file(&address);
        let known = file.as_ref().and_then(|f| Sight::read(f).ok());
        let known = known.filter(|k| k.count() == count);
        let sight: Shared = Arc::new(Mutex::new(known.unwrap_or_else(|| Sight::new(count))));
        s.sight.replace(Some(sight.clone()));
        let cancel = Arc::new(AtomicBool::new(false));
        s.job.replace(Some(cancel.clone()));
        let window = self.id;
        let task = Watch {
            film: PathBuf::from(address),
            file,
            duration,
            sight,
            cancel,
        };
        std::thread::spawn(move || {
            let cancel = task.cancel.clone();
            let tell = move |problem: Option<&'static str>| {
                let cancel = cancel.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(this) = app::window(window)
                        && !cancel.load(Ordering::Relaxed)
                    {
                        if problem.is_some() {
                            this.seeing.problem.replace(problem);
                        }
                        this.answer_scenes();
                    }
                });
            };
            if let Err(e) = task.run(&tell) {
                eprintln!("scenes: {e}");
                tell(Some("دیدن این فیلم ناتمام ماند."));
            }
        });
        self.answer_scenes();
    }

    /// توصیف بیننده، هر بار که عوض شود
    pub fn describe_scene(&self, words: &str) {
        let s = &self.seeing;
        words.trim().clone_into(&mut s.query.borrow_mut());
        if s.query.borrow().is_empty() {
            s.wanted.take();
            return self.answer_scenes();
        }
        let window = self.id;
        s.typing
            .start(slint::TimerMode::SingleShot, PAUSE, move || {
                if let Some(this) = app::window(window) {
                    this.think();
                }
            });
        self.show_seeing();
    }

    fn think(&self) {
        let s = &self.seeing;
        let words = s.query.borrow().clone();
        let known = s.wanted.borrow().as_ref().is_some_and(|w| w.0 == words);
        if words.is_empty() || known || lacks_model_for(&words) || s.thinking.replace(true) {
            return;
        }
        let mind = s.mind.borrow().clone();
        let mind = mind.filter(|m| m.is_enough_for(&words));
        let window = self.id;
        std::thread::spawn(move || {
            let mind = mind.map_or_else(|| Mind::load().map(Arc::new), Ok);
            let result = mind.and_then(|mind| Ok((mind.understand(&words)?, mind)));
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(this) = app::window(window) {
                    this.understood(words, result);
                }
            });
        });
        self.show_seeing();
    }

    fn understood(&self, words: String, result: io::Result<(Vec<f32>, Arc<Mind>)>) {
        let s = &self.seeing;
        s.thinking.set(false);
        match result {
            Ok((vector, mind)) => {
                s.mind.replace(Some(mind));
                // تا وقتی بیننده می‌نویسد، جواب جملهٔ نیمه‌کاره نشان داده نمی‌شود.
                if *s.query.borrow() == words {
                    s.wanted.replace(Some((words, vector)));
                }
            }
            Err(e) => {
                eprintln!("scenes: {e}");
                s.problem.replace(Some("مدل خوانده نشد."));
                s.query.borrow_mut().clear();
            }
        }
        let window = self.id;
        s.rest
            .start(slint::TimerMode::SingleShot, FORGET_AFTER, move || {
                if let Some(this) = app::window(window) {
                    this.seeing.mind.take();
                }
            });
        self.think();
        self.answer_scenes();
    }

    /// تازه کردن جواب‌ها با هر چه تا الان از فیلم دیده شده است
    fn answer_scenes(&self) {
        let s = &self.seeing;
        let found = match (&*s.sight.borrow(), &*s.wanted.borrow()) {
            (Some(sight), Some((_, wanted))) => lock(sight).find(wanted, ANSWERS),
            _ => Vec::new(),
        };
        let changed = *s.found.borrow() != found;
        if changed {
            s.found.replace(found);
            self.fetch_pictures();
            self.show_scenes();
        }
        self.show_seeing();
    }

    /// تصویر جواب‌ها از خود فیلم گرفته می‌شود تا همان لحظه را نشان دهد.
    fn fetch_pictures(&self) {
        let s = &self.seeing;
        if let Some(old) = s.peek.take() {
            old.store(true, Ordering::Relaxed);
        }
        let pictures = s.pictures.borrow();
        let times: Vec<f64> = s.found.borrow().iter().map(|f| f.time).collect();
        let left: Vec<f64> = times
            .into_iter()
            .filter(|t| !pictures.contains_key(&t.to_bits()))
            .collect();
        if left.is_empty() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        s.peek.replace(Some(cancel.clone()));
        let film = PathBuf::from(&*self.address.borrow());
        let window = self.id;
        std::thread::spawn(move || {
            // کمی جلوتر، تا گرد شدن عدد به فریم کلیدی قبلی نبرد.
            let asked = left.iter().map(|t| t + 0.02).enumerate();
            let mut last: Option<Thumbnail> = None;
            let result = glimpses(&film, PICTURE, false, asked, &cancel, |i, seen| {
                if let Some((_, picture)) = seen {
                    last = Some(picture);
                }
                let Some(picture) = &last else { return };
                let picture =
                    Picture::clone_from_slice(&picture.rgba, picture.width, picture.height);
                let (time, cancel) = (left[i], cancel.clone());
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(this) = app::window(window)
                        && !cancel.load(Ordering::Relaxed)
                    {
                        let mut pictures = this.seeing.pictures.borrow_mut();
                        pictures.insert(time.to_bits(), picture);
                        drop(pictures);
                        this.show_scenes();
                    }
                });
            });
            if let Err(e) = result {
                eprintln!("scenes: {e}");
            }
        });
    }

    fn show_scenes(&self) {
        let s = &self.seeing;
        let pictures = s.pictures.borrow();
        let entry = |scene: &Scene| SceneEntry {
            time: scene.time as f32,
            picture: pictures
                .get(&scene.time.to_bits())
                .cloned()
                .map(Image::from_rgba8)
                .unwrap_or_default(),
        };
        let entries: Vec<_> = s.found.borrow().iter().map(entry).collect();
        // دو تا در هر ردیف
        let rows: Vec<_> = entries
            .chunks(2)
            .map(|row| ModelRc::new(VecModel::from(row.to_vec())))
            .collect();
        self.model().set_scenes(ModelRc::new(VecModel::from(rows)));
    }

    /// رفتن به جواب شمارهٔ `index`
    pub fn choose_scene(&self, index: i32) {
        let found = self.seeing.found.borrow();
        let scene = usize::try_from(index).ok().and_then(|i| found.get(i));
        if let Some(scene) = scene {
            self.seek_and_play(scene.time);
        }
    }

    // --- نوشته‌ها ---

    pub fn show_seeing(&self) {
        self.show_scene_offer();
        let s = &self.seeing;
        if !s.on.get() {
            return;
        }
        let ui = self.model();
        let left = missing();
        let progress = s.sight.borrow().as_ref().map(|s| lock(s).progress());
        let best = s.found.borrow().first().map(|f| f.likeness);
        let query = s.query.borrow();
        let current = s.wanted.borrow().as_ref().is_some_and(|w| w.0 == *query);
        let on_disk = !self.is_empty() && !is_web(&self.address.borrow());

        let title = if query.is_empty() || lacks_model_for(&query) {
            ""
        } else if !current {
            "در حال گشتن…"
        } else {
            match best {
                Some(best) if best >= ALIKE => "نزدیک‌ترین صحنه‌ها",
                Some(_) => "شاید چنین صحنه‌ای در فیلم نباشد. نزدیک‌ترین‌ها:",
                None => "هنوز چیزی از فیلم دیده نشده است.",
            }
        };
        let mut button = String::new();
        let note = if let Some((have, all)) = LOADING.with(Cell::get) {
            "نگه داشتن دانلود".clone_into(&mut button);
            let time = match SPEED.with(Cell::get) {
                Speed::Known(speed) => {
                    format!("، {} مانده", waiting_time(all.saturating_sub(have), speed))
                }
                _ => String::new(),
            };
            persian(&format!(
                "دانلود مدل: {} از {}{time}",
                have / 1_000_000,
                megabytes(all)
            ))
        } else if left > 0 {
            button = format!("دانلود مدل ({})", megabytes(left));
            match *s.problem.borrow() {
                Some(problem) => problem.to_owned(),
                None if eyes_missing() == 0 => "به انگلیسی بنویسید چه دیده‌اید. برای نوشتن به فارسی، مدل ترجمه هم باید دانلود شود.".to_owned(),
                None => "بنویسید چه دیده‌اید تا همان صحنه پیدا شود، حتی اگر کسی حرفی نزده باشد. برای این کار یک بار باید مدلی دانلود شود.".to_owned(),
            }
        } else if self.is_empty() {
            "یک فیلم باز کنید تا صحنه‌هایش دیده شود.".to_owned()
        } else if !on_disk {
            "این جست‌وجو فقط برای فیلم‌های روی کامپیوتر کار می‌کند.".to_owned()
        } else if let Some(problem) = *s.problem.borrow() {
            problem.to_owned()
        } else {
            match progress {
                Some(part) if part >= 1.0 => "همهٔ فیلم دیده شده است.".to_owned(),
                Some(part) => format!(
                    "{} از فیلم دیده شده است. هر چه بیشتر دیده شود، جواب‌ها کامل‌تر می‌شود.",
                    percent(part)
                ),
                None => "آماده می‌شود…".to_owned(),
            }
        };
        ui.set_scene_title(title.into());
        ui.set_scene_note(note.into());
        ui.set_scene_button(button.into());
        ui.set_scene_progress(progress.filter(|p| *p < 1.0).unwrap_or(1.0) as f32);
    }

    /// خلاصه برای `MAKA_STATS`
    /// پیشرفت دیدن صحنه‌ها، اگر همین حالا در حال انجام باشد
    pub fn sights_progress(&self) -> Option<f64> {
        let s = &self.seeing;
        s.job.borrow().as_ref()?;
        s.sight.borrow().as_ref().map(|s| lock(s).progress())
    }

    pub fn describe_seeing(&self) -> String {
        let s = &self.seeing;
        let progress = s.sight.borrow().as_ref().map(|s| lock(s).progress());
        let found = s.found.borrow();
        let times: Vec<String> = found
            .iter()
            .map(|f| format!("{:.0}:{:.3}", f.time, f.likeness))
            .collect();
        format!("{progress:.2?}/{}", times.join(","))
    }

    // --- دانلود مدل ---

    /// دکمهٔ صفحه: دانلود، یا نگه داشتن آن
    pub fn scene_button(&self) {
        if LOADING.with(Cell::get).is_some() {
            WANTED.store(false, Ordering::Relaxed);
            return;
        }
        self.seeing.asking.set(true);
        self.seeing.problem.take();
        if let Some(piece) = maka_scene::pieces(&models()).first() {
            measure(&piece.address, 4_000_000);
        }
        self.show_seeing();
    }

    pub fn is_offering_scenes(&self) -> bool {
        self.seeing.asking.get()
    }

    pub fn answer_scene_offer(&self, yes: bool) {
        self.seeing.asking.set(false);
        if yes {
            download();
        }
        // پرسش بسته می‌شود.
        self.show_captions();
        self.show_seeing();
    }

    fn show_scene_offer(&self) {
        if !self.seeing.asking.get() {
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
            name: "شناختن صحنه‌ها".into(),
            about: "برای همهٔ فیلم‌ها یکی است. فارسی و انگلیسی را می‌فهمد.".into(),
            size: megabytes(left).into(),
            time: time.into(),
        };
        let ui = self.model();
        ui.set_offer_kind(2);
        ui.set_offers(ModelRc::new(VecModel::from(vec![offer])));
        ui.set_offer_note(note.into());
        ui.set_offer_ready(false);
        ui.set_offering(true);
    }

    pub fn seek_and_play(&self, time: f64) {
        self.end_replay();
        self.run(|p| p.seek_to(time + 0.05));
        self.run(Player::play);
    }
}

/// دیدن کل فیلم در پس‌زمینه
struct Watch {
    film: PathBuf,
    file: Option<PathBuf>,
    duration: f64,
    sight: Shared,
    cancel: Arc<AtomicBool>,
}

type Look = (usize, Option<(f64, Thumbnail)>);

impl Watch {
    fn run(
        &self,
        tell: &(impl Fn(Option<&'static str>) + std::marker::Sync),
    ) -> Result<(), String> {
        let count = lock(&self.sight).count();
        let order: Vec<(usize, f64)> = coarse_to_fine(count)
            .into_iter()
            .filter(|i| !lock(&self.sight).is_visited(*i))
            .map(|i| (i, (i as f64 + 0.5) / count as f64 * self.duration))
            .collect();
        if order.is_empty() {
            return Ok(());
        }
        let eye = Eye::load(&models()).map_err(|e| e.to_string())?;
        let (give, take) = sync_channel::<Look>(4);
        let take = Mutex::new(take);
        let times = Mutex::new((Instant::now(), Instant::now()));
        std::thread::scope(|scope| {
            for _ in 0..hands() {
                scope.spawn(|| self.look(&eye, &take, &times, tell));
            }
            let size = (SIDE, SIDE);
            let result = glimpses(&self.film, size, true, order, &self.cancel, |i, seen| {
                // کارگرها تا آخر می‌مانند؛ بسته بودن کانال فقط یعنی لغو.
                let _ = give.send((i, seen));
            });
            drop(give);
            result
        })?;
        self.save();
        tell(None);
        Ok(())
    }

    fn look(
        &self,
        eye: &Eye,
        take: &Mutex<Receiver<Look>>,
        times: &Mutex<(Instant, Instant)>,
        tell: &impl Fn(Option<&'static str>),
    ) {
        loop {
            let next = take.lock().unwrap_or_else(PoisonError::into_inner).recv();
            let Ok((index, seen)) = next else { return };
            if self.cancel.load(Ordering::Relaxed) {
                // صف خالی می‌شود تا خوانندهٔ فیلم معطل نماند.
                continue;
            }
            let fresh = seen.filter(|(time, _)| !lock(&self.sight).knows(*time));
            let vector = fresh.and_then(|(time, image)| Some((time, eye.look(&image.rgba)?)));
            let seen = vector.as_ref().map(|(time, vector)| (*time, &vector[..]));
            lock(&self.sight).learn(index, seen);
            let mut times = times.lock().unwrap_or_else(PoisonError::into_inner);
            let told = times.0.elapsed() > TELL_EVERY;
            if told {
                times.0 = Instant::now();
            }
            let save = times.1.elapsed() > SAVE_EVERY;
            if save {
                times.1 = Instant::now();
            }
            drop(times);
            if told {
                tell(None);
            }
            if save {
                self.save();
            }
        }
    }

    fn save(&self) {
        if let Some(file) = &self.file
            && let Err(e) = lock(&self.sight).write(file)
        {
            eprintln!("scenes: {e}");
        }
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
                    window.show_seeing();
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
    for piece in maka_scene::pieces(&models()) {
        let left = piece.missing();
        if left == 0 && piece.file.is_file() {
            continue;
        }
        let had = piece.size - left;
        let range = (piece.from, piece.size);
        let to = &piece.file;
        maka_stream::download_piece(&piece.address, range, piece.sha256, to, wanted, |part| {
            let have = (piece.size as f64 * f64::from(part)) as u64;
            progress(before + have.saturating_sub(had));
        })?;
        before += left;
    }
    crate::translate::fetch(&to_english(), wanted, |have| progress(before + have))
}

fn downloaded(result: &io::Result<()>) {
    LOADING.set(None);
    let stopped = !WANTED.load(Ordering::Relaxed);
    let problem = result.as_ref().err().map(|e| {
        eprintln!("scenes: {e}");
        if stopped {
            "دانلود نگه داشته شد و از همین‌جا ادامه پیدا می‌کند."
        } else if e.kind() == io::ErrorKind::StorageFull {
            "جای خالی دیسک برای این مدل کافی نیست."
        } else if maka_stream::is_refused(e) {
            "سرور مدل به این شبکه اجازهٔ دانلود نمی‌دهد. با شبکهٔ دیگری امتحان کنید."
        } else {
            "مدل دانلود نشد. اینترنت را بررسی کنید و دوباره بزنید."
        }
    });
    for window in app::windows() {
        window.seeing.problem.replace(problem);
        window.start_seeing();
        window.think();
        window.show_seeing();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_lose_marks_the_translator_does_not_know() {
        assert_eq!(plain("سفینهٔ فضایی"), "سفینه فضایی");
        assert_eq!(to_english().len(), 1);
    }
}
