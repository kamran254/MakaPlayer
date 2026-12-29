//! «این کی بود؟»: فیلم می‌ایستد و نام بازیگر کنار هر چهره نوشته می‌شود.
//!
//! چهره‌ها فقط با بازیگران همین فیلم سنجیده می‌شوند. فهرست بازیگران همراه برنامه است، تصویرشان
//! از ویکی‌انبار می‌آید و سنجیدن روی همین کامپیوتر است؛ تصویر فیلم به جایی فرستاده نمی‌شود.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{FilterType, crop_imm, resize};
use image::{DynamicImage, ImageFormat, ImageReader, RgbaImage};
use maka_face::{Face, Finder, Knower, Model, Picture, Print, likeness};
use maka_films::Person;
use maka_player::{Player, Thumbnail, glimpses};
use maka_settings::default_settings_path;
use md5::{Digest, Md5};
use slint::{Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

use crate::app;
use crate::captions::{SPEED, Speed, measure, megabytes, waiting_time};
use crate::labels::persian;
use crate::suggest::{films, titled};
use crate::translate::models;
use crate::web::is_web;
use crate::window::{CastEntry, FaceEntry, ModelOffer, Panel, PlayerWindow};

/// از این شبیه‌تر، نام بی‌تردید نوشته می‌شود.
const SURE: f32 = 0.42;
/// کمتر از این، برنامه می‌گوید نشناخته است.
const MAYBE: f32 = 0.34;
/// دو بازیگر که به یک چهره تقریباً به یک اندازه شبیه‌اند، نام را نامطمئن می‌کنند.
const APART: f32 = 0.06;
/// دو چهره از دو لحظهٔ نزدیک فیلم که حتماً یک نفرند
const SAME: f32 = 0.55;
/// چهرهٔ کوچک‌تر از این جزئیاتی برای شناختن ندارد.
const SMALLEST: f32 = 30.0;
const MOST_FACES: usize = 10;
/// لحظه‌های دور و بر، وقتی چهره در خود صحنه خوب دیده نمی‌شود
const NEAR: [f64; 6] = [-1.0, 1.0, -2.5, 2.5, -5.0, 5.0];
const LARGEST_PORTRAIT: u64 = 12_000_000;
const PORTRAIT: u32 = 112;
/// چند تصویر با هم گرفته می‌شود؛ ویکی‌انبار بیشتر از این را دوست ندارد.
const TOGETHER: usize = 3;
const PRINT: usize = 128;

/// ویکی‌مدیا از هر برنامه نشانی تماس می‌خواهد.
pub const HOME: &str = "https://github.com/kamran254/makaplayer";

type Pixels = SharedPixelBuffer<Rgba8Pixel>;

#[derive(Default)]
pub struct Who {
    on: Cell<bool>,
    /// فیلم پیش از این پخش می‌شد و بعد هم باید ادامه پیدا کند.
    resume: Cell<bool>,
    time: Cell<f64>,
    picture: RefCell<Option<Arc<Thumbnail>>>,
    job: RefCell<Option<Arc<AtomicBool>>>,
    /// بازیگران این فیلم؛ `None` یعنی هنوز معلوم نشده کدام فیلم است.
    film: RefCell<Option<Known>>,
    faces: RefCell<Vec<Seen>>,
    step: Cell<Step>,
    chosen: Cell<Option<usize>>,
    /// بازیگر هر ردیف منو
    rows: RefCell<Vec<usize>>,
    asking: Cell<bool>,
    problem: Cell<Option<&'static str>>,
}

struct Known {
    title: String,
    people: Arc<Vec<Person>>,
    portraits: Vec<Option<Pixels>>,
}

struct Seen {
    /// چپ، بالا، پهنا و بلندی، نسبت به خود فیلم
    place: [f32; 4],
    print: Print,
    guess: Option<Guess>,
    /// شباهت به هر بازیگر
    scores: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Guess {
    person: usize,
    sure: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Step {
    #[default]
    Looking,
    /// گرفتن تصویر بازیگران
    Fetching(usize, usize),
    /// گشتن دور و بر همین لحظه
    Around,
    Done {
        fetched: bool,
    },
}

/// خبرهای کار پس‌زمینه
enum News {
    Faces(Vec<Seen>),
    Portrait(usize, Pixels),
    Names(Vec<(Option<Guess>, Vec<f32>)>, Step),
    Failed(&'static str),
}

thread_local! {
    /// بایت‌های دانلودشدهٔ مدل
    static LOADING: Cell<Option<u64>> = const { Cell::new(None) };
}

static WANTED: AtomicBool = AtomicBool::new(false);

fn model() -> Model {
    maka_face::model(&models())
}

/// تصویر بازیگران و چیزهایی که بیننده یاد داده است
pub fn folder() -> PathBuf {
    default_settings_path().with_file_name("faces")
}

/// نامی که بیننده برای یک فیلم ناشناس نوشته است
pub fn name_file(address: &str) -> Option<PathBuf> {
    let mark = app::mark(address);
    (!mark.is_empty()).then(|| folder().join(format!("{mark}.film")))
}

impl PlayerWindow {
    pub fn is_naming_faces(&self) -> bool {
        self.who.on.get()
    }

    pub fn forget_faces(&self) {
        self.leave_faces(false);
        self.who.film.take();
        self.who.problem.set(None);
        self.show_cast();
    }

    /// همان کلید، نام‌ها را هم می‌بندد.
    pub fn who_is_this(self: &Rc<Self>) {
        let who = &self.who;
        if who.on.get() {
            self.leave_faces(true);
        } else if self.tv.is_on() {
            self.notify("این کار وقتی فیلم روی تلویزیون است انجام نمی‌شود.");
        } else if let Some(have) = LOADING.with(Cell::get) {
            let part = have as f64 / model().size as f64;
            let part = crate::captions::percent(part);
            self.notify(&format!("مدل چهره‌ها هنوز دانلود می‌شود، {part}"));
        } else if model().missing() > 0 {
            who.asking.set(true);
            measure(model().address, 4_000_000);
            self.show_face_offer();
        } else {
            self.start_naming();
        }
    }

    fn start_naming(self: &Rc<Self>) {
        let who = &self.who;
        who.resume.set(self.model().get_playing());
        who.on.set(true);
        who.step.set(Step::Looking);
        who.problem.set(None);
        self.magnified.set(false);
        self.end_replay();
        if who.resume.get() {
            self.run(Player::toggle_pause);
        }
        self.run(Player::ask_picture);
        self.show_faces();
    }

    /// تصویر همین لحظه از پخش‌کننده رسید.
    pub fn picture_came(&self, picture: Option<Thumbnail>) {
        let who = &self.who;
        if !who.on.get() {
            return;
        }
        let Some(picture) = picture else {
            who.problem.set(Some("تصویر این لحظه گرفته نشد."));
            return self.show_faces();
        };
        let time = self.player.as_ref().map_or(0.0, |p| p.status().position);
        who.time.set(time);
        who.picture.replace(Some(Arc::new(picture)));
        self.look_at_faces();
    }

    fn look_at_faces(&self) {
        let who = &self.who;
        let Some(picture) = who.picture.borrow().clone() else {
            return;
        };
        self.find_film();
        let address = self.address.borrow().clone();
        let people = who.film.borrow().as_ref().map(|f| f.people.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        if let Some(old) = who.job.replace(Some(cancel.clone())) {
            old.store(true, Ordering::Relaxed);
        }
        who.step.set(Step::Looking);
        let look = Look {
            film: (!is_web(&address)).then(|| address.into()),
            time: who.time.get(),
            picture,
            people: people.unwrap_or_default(),
            cancel: cancel.clone(),
            window: self.id,
        };
        std::thread::spawn(move || {
            if let Err(e) = look.run() {
                eprintln!("faces: {e}");
                look.tell(News::Failed("مدل چهره‌ها خوانده نشد."));
            }
        });
        self.show_faces();
    }

    /// فیلم از نام فایل شناخته می‌شود، یا از نامی که بیننده پیش‌تر نوشته است.
    fn find_film(&self) {
        if self.who.film.borrow().is_some() {
            return;
        }
        let Some(films) = films() else { return };
        if let Some(number) = self.film_number(&films) {
            self.know_film(&films, number);
        }
    }

    fn know_film(&self, films: &maka_films::Films, number: usize) {
        let people = Arc::new(films.cast(number));
        self.who.film.replace(Some(Known {
            title: titled(&films.get(number)),
            portraits: people.iter().map(saved_portrait).collect(),
            people,
        }));
        self.show_cast();
    }

    /// فهرست فیلم‌ها تازه باز شد.
    pub fn films_ready(&self) {
        let who = &self.who;
        if who.on.get() && who.picture.borrow().is_some() && who.film.borrow().is_none() {
            self.look_at_faces();
        }
    }

    /// بیننده گفت این چه فیلمی است.
    /// نامی که بیننده برای این فیلم نوشته یا انتخاب کرده است
    pub fn keep_film_name(&self, name: &str) {
        if let Some(file) = name_file(&self.address.borrow()) {
            keep(&file, name.trim().as_bytes());
        }
    }

    pub fn name_film(&self, words: &str) {
        let Some(films) = films() else { return };
        let Some(number) = films.search(words) else {
            self.notify("فیلمی با این نام در فهرست نیست. در «پیشنهاد فیلم» می‌توانید آن را در اینترنت پیدا کنید.");
            return;
        };
        self.keep_film_name(words);
        self.know_film(&films, number);
        self.look_at_faces();
    }

    pub fn leave_faces(&self, go_on: bool) {
        let who = &self.who;
        if let Some(job) = who.job.take() {
            job.store(true, Ordering::Relaxed);
        }
        who.picture.take();
        who.faces.take();
        who.chosen.set(None);
        if who.on.replace(false) {
            if self.ui.get_panel() == Panel::Who {
                self.show_panel(Panel::Who);
            }
            if go_on && who.resume.get() {
                self.run(Player::play);
            }
        }
        self.show_faces();
    }

    /// با ادامهٔ فیلم، نام‌ها دیگر سر جایشان نیستند.
    pub fn watch_faces(&self, position: f64) {
        let who = &self.who;
        let moved = who.picture.borrow().is_some()
            && (self.model().get_playing() || (position - who.time.get()).abs() > 0.1);
        if who.on.get() && moved {
            self.leave_faces(false);
        }
    }

    fn face_news(&self, news: News) {
        let who = &self.who;
        match news {
            News::Faces(faces) => {
                who.faces.replace(faces);
                who.chosen.set(None);
            }
            News::Portrait(person, picture) => {
                if let Some(film) = &mut *who.film.borrow_mut()
                    && let Some(place) = film.portraits.get_mut(person)
                {
                    *place = Some(picture);
                }
            }
            News::Names(names, step) => {
                for (face, (guess, scores)) in who.faces.borrow_mut().iter_mut().zip(names) {
                    (face.guess, face.scores) = (guess, scores);
                }
                who.step.set(step);
            }
            News::Failed(problem) => who.problem.set(Some(problem)),
        }
        self.show_faces();
        self.show_cast();
    }

    /// کلیک روی یک چهره، فهرست بازیگران را باز می‌کند تا نامش درست یا کامل شود.
    pub fn choose_face(&self, face: i32) {
        self.who.chosen.set(usize::try_from(face).ok());
        if self.ui.get_panel() != Panel::Who {
            self.show_panel(Panel::Who);
        }
        self.show_faces();
        self.show_cast();
    }

    /// بیننده نام درست را گفت؛ از این به بعد همین چهره شناخته می‌شود.
    pub fn choose_actor(&self, row: i32) {
        let who = &self.who;
        let person = usize::try_from(row)
            .ok()
            .and_then(|row| who.rows.borrow().get(row).copied());
        let (Some(person), Some(face)) = (person, who.chosen.get()) else {
            return;
        };
        let people = who.film.borrow().as_ref().map(|f| f.people.clone());
        let Some(people) = people else { return };
        if let Some(seen) = who.faces.borrow_mut().get_mut(face) {
            for (i, one) in people.iter().enumerate() {
                let mut prints = Prints::read(one).unwrap_or_default();
                let before = prints.taught.len();
                prints.taught.retain(|p| likeness(p, &seen.print) < SAME);
                if i == person {
                    prints.taught.push(seen.print.clone());
                } else if prints.taught.len() == before {
                    continue;
                }
                prints.write(one);
            }
            seen.guess = Some(Guess { person, sure: true });
        }
        let name = shown(&people[person]);
        self.notify(&format!("یاد گرفتم. این {name} است."));
        self.show_faces();
        self.show_cast();
    }

    pub fn name_copied(&self, name: &str) {
        self.notify(&format!("\u{2068}{name}\u{2069} کپی شد."));
    }

    /// جست‌وجوی نام بازیگر در مرورگر؛ فقط با خواست خود بیننده.
    pub fn search_actor(&self, name: &str) {
        // مرورگر پشت فیلم تمام‌صفحه پنهان نماند.
        if self.ui.get_fullscreen() {
            self.set_fullscreen(false);
        }
        let address = format!(
            "https://www.google.com/search?q={}",
            escaped(&format!("{name} actor"))
        );
        if let Err(e) = browse(&address) {
            eprintln!("faces: {e}");
            self.notify("مرورگر باز نشد.");
        }
    }

    // --- نوشته‌ها ---

    pub fn show_faces(&self) {
        let who = &self.who;
        let ui = self.model();
        let faces = who.faces.borrow();
        let film = who.film.borrow();
        let done = matches!(who.step.get(), Step::Done { .. });
        let entry = |(i, face): (usize, &Seen)| {
            let person = face
                .guess
                .and_then(|g| Some((g, film.as_ref()?.people.get(g.person)?)));
            let (name, note, known) = match person {
                Some((guess, person)) if guess.sure => (shown(person).to_owned(), "", true),
                Some((_, person)) if done => (shown(person).to_owned(), "شاید", false),
                _ if done => ("نشناختم".to_owned(), "", false),
                _ => ("…".to_owned(), "", false),
            };
            let [x, y, width, height] = face.place;
            FaceEntry {
                x,
                y,
                width,
                height,
                name: name.into(),
                note: note.into(),
                known,
                chosen: who.chosen.get() == Some(i),
            }
        };
        let entries: Vec<_> = faces.iter().enumerate().map(entry).collect();
        ui.set_faces(ModelRc::new(VecModel::from(entries)));
        let has_film = film.is_some();
        let has_cast = film.as_ref().is_some_and(|f| !f.people.is_empty());
        let note = if let Some(problem) = who.problem.get() {
            problem.to_owned()
        } else {
            match who.step.get() {
                Step::Looking => "در حال نگاه کردن به چهره‌ها…".to_owned(),
                _ if faces.is_empty() => {
                    "در این صحنه چهره‌ای پیدا نکردم. یک لحظهٔ دیگر را امتحان کنید.".to_owned()
                }
                Step::Fetching(have, all) => persian(&format!(
                    "تصویر بازیگران برای مقایسه گرفته می‌شود، {have} از {all}"
                )),
                Step::Around => "چند لحظه پیش و پس را هم نگاه می‌کنم…".to_owned(),
                Step::Done { .. } if !has_film => "این فیلم را از نام فایلش نشناختم.".to_owned(),
                Step::Done { .. } if !has_cast => {
                    "بازیگران این فیلم در فهرست نوشته نشده‌اند.".to_owned()
                }
                Step::Done { fetched: false } => {
                    "تصویر بازیگران از ویکی‌انبار نرسید. اینترنت را بررسی کنید.".to_owned()
                }
                Step::Done { .. } if faces.iter().any(|f| f.guess.is_none_or(|g| !g.sure)) => {
                    "اگر کسی را می‌شناسید، روی چهره‌اش بزنید و نامش را نشان دهید.".to_owned()
                }
                Step::Done { .. } => String::new(),
            }
        };
        ui.set_who_note(note.into());
        ui.set_who_ask(done && !has_film && !faces.is_empty());
        ui.set_who(who.on.get());
    }

    pub fn show_cast(&self) {
        let who = &self.who;
        let film = who.film.borrow();
        let faces = who.faces.borrow();
        let face = who.chosen.get().and_then(|f| faces.get(f));
        let ui = self.model();
        let Some(film) = &*film else {
            who.rows.take();
            ui.set_cast_title("".into());
            ui.set_cast(ModelRc::default());
            return;
        };
        let mut rows: Vec<usize> = (0..film.people.len()).collect();
        if let Some(face) = face.filter(|f| f.scores.len() == rows.len()) {
            rows.sort_by(|a, b| face.scores[*b].total_cmp(&face.scores[*a]));
        }
        let guess = face.and_then(|f| f.guess).map(|g| g.person);
        let entry = |i: &usize| {
            let person = &film.people[*i];
            let picture = film.portraits[*i].clone().map(Image::from_rgba8);
            CastEntry {
                name: shown(person).into(),
                note: if person.persian.is_empty() {
                    "".into()
                } else {
                    person.name.as_str().into()
                },
                latin: person.name.as_str().into(),
                picture: picture.unwrap_or_default(),
                selected: guess == Some(*i),
            }
        };
        let entries: Vec<_> = rows.iter().map(entry).collect();
        ui.set_cast_title(film.title.as_str().into());
        ui.set_choosing_face(face.is_some());
        ui.set_cast(ModelRc::new(VecModel::from(entries)));
        who.rows.replace(rows);
    }

    pub fn describe_faces(&self) -> String {
        let who = &self.who;
        let film = who.film.borrow();
        let faces = who.faces.borrow();
        let best = |f: &Seen| f.scores.iter().copied().fold(-1.0, f32::max);
        let name = |f: &Seen| {
            let person = film.as_ref()?.people.get(f.guess?.person)?;
            Some(person.name.clone())
        };
        let faces: Vec<_> = faces.iter().map(|f| (name(f), best(f))).collect();
        format!("{}/{:?}/{faces:?}", who.on.get(), who.step.get())
    }

    // --- دانلود مدل ---

    pub fn is_offering_faces(&self) -> bool {
        self.who.asking.get()
    }

    pub fn answer_face_offer(&self, yes: bool) {
        self.who.asking.set(false);
        if yes {
            download();
            self.notify("مدل چهره‌ها دانلود می‌شود. تمام که شد خبر می‌دهم.");
        }
        // پرسش بسته می‌شود.
        self.show_captions();
    }

    pub fn show_face_offer(&self) {
        if !self.who.asking.get() {
            return;
        }
        let left = model().missing();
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
            name: "شناختن چهره‌ها".into(),
            about: "برای همهٔ فیلم‌ها یکی است.".into(),
            size: megabytes(left).into(),
            time: time.into(),
        };
        let ui = self.model();
        ui.set_offer_kind(3);
        ui.set_offers(ModelRc::new(VecModel::from(vec![offer])));
        ui.set_offer_note(note.into());
        ui.set_offer_ready(false);
        ui.set_offering(true);
    }
}

fn shown(person: &Person) -> &str {
    if person.persian.is_empty() {
        &person.name
    } else {
        &person.persian
    }
}

/// کار پس‌زمینه برای یک صحنه
struct Look {
    film: Option<PathBuf>,
    time: f64,
    picture: Arc<Thumbnail>,
    people: Arc<Vec<Person>>,
    cancel: Arc<AtomicBool>,
    window: maka_core::WindowId,
}

fn view(picture: &Thumbnail) -> Option<Picture<'_>> {
    Picture::new(
        picture.width as usize,
        picture.height as usize,
        &picture.rgba,
    )
}

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Look {
    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn tell(&self, news: News) {
        let (window, cancel) = (self.window, self.cancel.clone());
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(this) = app::window(window)
                && !cancel.load(Ordering::Relaxed)
            {
                this.face_news(news);
            }
        });
    }

    fn run(&self) -> io::Result<()> {
        let finder = Finder::default();
        let picture = view(&self.picture).ok_or(io::ErrorKind::InvalidData)?;
        let mut faces = finder.find(&picture);
        faces.retain(|f| f.width >= SMALLEST);
        faces.sort_by(|a, b| b.width.total_cmp(&a.width));
        faces.truncate(MOST_FACES);
        let knower = Knower::load(&models())?;
        let prints: Vec<Print> = faces.iter().map(|f| knower.know(&picture, f)).collect();
        let (width, height) = (self.picture.width as f32, self.picture.height as f32);
        let seen = faces.iter().zip(&prints).map(|(f, print)| Seen {
            place: [
                f.x / width,
                f.y / height,
                f.width / width,
                f.height / height,
            ],
            print: print.clone(),
            guess: None,
            scores: Vec::new(),
        });
        self.tell(News::Faces(seen.collect()));

        let mut evidence: Vec<Vec<Print>> = prints.into_iter().map(|p| vec![p]).collect();
        let (gallery, fetched) = if evidence.is_empty() {
            (Vec::new(), true)
        } else {
            self.gather(&finder, &knower, &evidence)
        };
        let done = Step::Done { fetched };
        let names = name_faces(&evidence, &gallery);
        let unsure = names.iter().any(|(g, _)| g.is_none_or(|g| !g.sure));
        if unsure && !self.people.is_empty() && self.film.is_some() && !self.is_cancelled() {
            self.tell(News::Names(names, Step::Around));
            self.look_around(&finder, &knower, &mut evidence);
            self.tell(News::Names(name_faces(&evidence, &gallery), done));
        } else {
            self.tell(News::Names(names, done));
        }
        Ok(())
    }

    /// چهرهٔ همهٔ بازیگران، از دیسک یا از ویکی‌انبار؛ با رسیدن هر کدام نام‌ها تازه می‌شود.
    fn gather(
        &self,
        finder: &Finder,
        knower: &Knower,
        evidence: &[Vec<Print>],
    ) -> (Vec<Vec<Print>>, bool) {
        let all = self.people.len();
        let gallery = Mutex::new(vec![Vec::new(); all]);
        let mut left = Vec::new();
        for (i, person) in self.people.iter().enumerate() {
            match Prints::read(person) {
                Some(prints) if prints.tried || person.picture.is_none() => {
                    lock(&gallery)[i] = prints.all();
                }
                prints => {
                    lock(&gallery)[i] = prints.unwrap_or_default().all();
                    if person.picture.is_some() {
                        left.push(i);
                    }
                }
            }
        }
        let wanted = left.len();
        let (next, got, failed) = (
            AtomicUsize::new(0),
            AtomicUsize::new(0),
            AtomicUsize::new(0),
        );
        let work = || {
            while let Some(i) = left.get(next.fetch_add(1, Ordering::Relaxed)) {
                // بی‌اینترنت، برای همه یکی یکی صبر نمی‌شود.
                let offline =
                    failed.load(Ordering::Relaxed) >= TOGETHER && got.load(Ordering::Relaxed) == 0;
                if self.is_cancelled() || offline {
                    return;
                }
                let person = &self.people[*i];
                match portrait(person, finder, knower) {
                    Ok((prints, picture)) => {
                        got.fetch_add(1, Ordering::Relaxed);
                        self.tell(News::Portrait(*i, picture));
                        lock(&gallery)[*i] = prints.all();
                    }
                    Err(e) => {
                        failed.fetch_add(1, Ordering::Relaxed);
                        eprintln!("faces: {}: {e}", person.name);
                    }
                }
                let have = got.load(Ordering::Relaxed) + failed.load(Ordering::Relaxed);
                let names = name_faces(evidence, &lock(&gallery));
                self.tell(News::Names(names, Step::Fetching(have, wanted)));
            }
        };
        if wanted > 0 {
            let names = name_faces(evidence, &lock(&gallery));
            self.tell(News::Names(names, Step::Fetching(0, wanted)));
        }
        std::thread::scope(|scope| {
            for _ in 0..TOGETHER.min(wanted) {
                scope.spawn(work);
            }
        });
        let fetched = wanted == 0 || got.load(Ordering::Relaxed) > 0;
        let gallery = gallery.into_inner().unwrap_or_else(PoisonError::into_inner);
        (gallery, fetched)
    }

    /// همان آدم‌ها در چند لحظهٔ نزدیک، شاید از روبه‌رو
    fn look_around(&self, finder: &Finder, knower: &Knower, evidence: &mut [Vec<Print>]) {
        let Some(film) = &self.film else { return };
        let (width, height) = (self.picture.width as usize, self.picture.height as usize);
        let scale = (width as f32 / 1280.0).max(1.0);
        let size = |v: usize| ((v as f32 / scale) as usize).max(16) / 2 * 2;
        let times = NEAR.iter().map(|n| (self.time + n).max(0.0)).enumerate();
        let size = (size(width), size(height));
        let result = glimpses(film, size, true, times, &self.cancel, |_, seen| {
            let Some((_, picture)) = &seen else { return };
            let Some(picture) = view(picture) else { return };
            for face in finder.find(&picture) {
                if face.width < SMALLEST {
                    continue;
                }
                let print = knower.know(&picture, &face);
                let best = evidence
                    .iter_mut()
                    .map(|e| (closest(&print, e), e))
                    .max_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((alike, same)) = best
                    && alike >= SAME
                {
                    same.push(print);
                }
            }
        });
        if let Err(e) = result {
            eprintln!("faces: {e}");
        }
    }
}

fn closest(print: &Print, others: &[Print]) -> f32 {
    let each = others.iter().map(|o| likeness(print, o));
    each.fold(-1.0, f32::max)
}

/// نام هر چهره و شباهتش به همهٔ بازیگرها. دو چهرهٔ یک صحنه نمی‌توانند یک نفر باشند.
fn name_faces(faces: &[Vec<Print>], people: &[Vec<Print>]) -> Vec<(Option<Guess>, Vec<f32>)> {
    let score = |face: &[Print], person: &[Print]| {
        let each = face.iter().map(|f| closest(f, person));
        each.fold(-1.0, f32::max)
    };
    let scores: Vec<Vec<f32>> = faces
        .iter()
        .map(|face| people.iter().map(|person| score(face, person)).collect())
        .collect();
    let mut pairs: Vec<(f32, usize, usize)> = scores
        .iter()
        .enumerate()
        .flat_map(|(f, row)| row.iter().enumerate().map(move |(p, s)| (*s, f, p)))
        .filter(|(s, ..)| *s >= MAYBE)
        .collect();
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut guesses = vec![None; faces.len()];
    let mut taken = vec![false; people.len()];
    for (alike, face, person) in pairs {
        if guesses[face].is_some() || taken[person] {
            continue;
        }
        let others = scores[face]
            .iter()
            .enumerate()
            .filter(|(p, _)| *p != person);
        let second = others.map(|(_, s)| *s).fold(-1.0, f32::max);
        taken[person] = true;
        guesses[face] = Some(Guess {
            person,
            sure: alike >= SURE && alike - second >= APART,
        });
    }
    guesses.into_iter().zip(scores).collect()
}

// --- تصویر بازیگران ---

/// آنچه از چهرهٔ یک بازیگر روی دیسک است
#[derive(Debug, Default, PartialEq)]
struct Prints {
    /// تصویرش پیش‌تر دیده شده است، حتی اگر چهرهٔ روشنی نداشته
    tried: bool,
    portrait: Option<Print>,
    /// چهره‌هایی که بیننده نشان داده است
    taught: Vec<Print>,
}

/// نام فایلی که با عوض شدن ترتیب فهرست در نسخهٔ بعد عوض نمی‌شود (FNV-1a)
fn file_of(person: &Person) -> PathBuf {
    let hash = person.name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    folder().join(format!("{hash:016x}.bin"))
}

fn keep(file: &Path, data: &[u8]) {
    let folder = file.parent().unwrap_or(Path::new("."));
    if let Err(e) = fs::create_dir_all(folder).and_then(|()| fs::write(file, data)) {
        eprintln!("faces: {e}");
    }
}

impl Prints {
    fn read(person: &Person) -> Option<Self> {
        Self::parse(&fs::read(file_of(person)).ok()?)
    }

    fn write(&self, person: &Person) {
        keep(&file_of(person), &self.bytes());
    }

    /// بایت اول می‌گوید تصویر دیده شده و چهره داشته است یا نه.
    fn bytes(&self) -> Vec<u8> {
        let mut data = vec![u8::from(self.tried) + 2 * u8::from(self.portrait.is_some())];
        let prints = self.portrait.iter().chain(&self.taught);
        data.extend(prints.flatten().flat_map(|v| v.to_le_bytes()));
        data
    }

    fn parse(data: &[u8]) -> Option<Self> {
        let (first, rest) = data.split_first()?;
        let numbers = rest
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b));
        let numbers: Vec<f32> = numbers.collect();
        let mut prints = numbers.as_chunks::<PRINT>().0.iter().map(|p| p.to_vec());
        let portrait = if first & 2 != 0 { prints.next() } else { None };
        Some(Self {
            tried: first & 1 != 0,
            portrait,
            taught: prints.collect(),
        })
    }

    fn all(self) -> Vec<Print> {
        self.portrait.into_iter().chain(self.taught).collect()
    }
}

/// تصویر کوچک‌شدهٔ آماده، بی‌واسطه. ویکی‌انبار پوشه را از MD5 نام می‌سازد.
fn ready_picture(name: &str) -> String {
    let name = name.replace(' ', "_");
    let folder = format!("{:02x}", Md5::digest(&name)[0]);
    let (first, name) = (&folder[..1], escaped(&name));
    format!(
        "https://upload.wikimedia.org/wikipedia/commons/thumb/{first}/{folder}/{name}/500px-{name}"
    )
}

/// همان تصویر از راه کندتر، وقتی کوچک‌تر از این اندازه است یا قالب دیگری دارد
fn any_picture(name: &str) -> String {
    let name = escaped(name);
    format!("https://commons.wikimedia.org/wiki/Special:FilePath/{name}?width=500")
}

pub fn escaped(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// باز کردن یک نشانی در مرورگر خود بیننده
fn browse(address: &str) -> io::Result<()> {
    let program = if cfg!(windows) {
        "explorer.exe"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(address)
        .spawn()
        .map(drop)
}

fn portrait(person: &Person, finder: &Finder, knower: &Knower) -> io::Result<(Prints, Pixels)> {
    let name = person.picture.as_deref().unwrap_or_default();
    let get = |address: String| maka_stream::fetch(&address, LARGEST_PORTRAIT, HOME);
    let data = get(ready_picture(name)).or_else(|_| get(any_picture(name)))?;
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(200_000_000);
    reader.limits(limits);
    let picture = reader.decode().map_err(io::Error::other)?.into_rgba8();
    let (print, small) = study_portrait(&picture, finder, knower);
    let mut prints = Prints::read(person).unwrap_or_default();
    (prints.tried, prints.portrait) = (true, print);
    prints.write(person);
    let mut jpeg = Vec::new();
    let rgb = DynamicImage::from(small.clone()).into_rgb8();
    let encoder = JpegEncoder::new_with_quality(&mut jpeg, 85);
    match rgb.write_with_encoder(encoder) {
        Ok(()) => keep(&file_of(person).with_extension("jpg"), &jpeg),
        Err(e) => eprintln!("faces: {e}"),
    }
    Ok((prints, pixels(&small)))
}

/// چهرهٔ اصلی تصویر و برشی از دور آن. وقتی دو نفر به یک اندازه در تصویرند، معلوم نیست کدام
/// بازیگر است و چهره‌ای یاد گرفته نمی‌شود.
fn study_portrait(
    picture: &RgbaImage,
    finder: &Finder,
    knower: &Knower,
) -> (Option<Print>, RgbaImage) {
    let (width, height) = picture.dimensions();
    let whole = Picture::new(width as usize, height as usize, picture.as_raw());
    let mut faces: Vec<Face> = whole.as_ref().map_or(Vec::new(), |p| finder.find(p));
    faces.sort_by(|a, b| b.width.total_cmp(&a.width));
    let alone = faces.get(1).is_none_or(|f| f.width < faces[0].width * 0.7);
    let print = whole
        .zip(faces.first().filter(|_| alone))
        .map(|(picture, face)| knower.know(&picture, face));
    let least = width.min(height);
    let (middle, top, side) = match faces.first() {
        Some(f) => {
            let side = ((f.height * 1.7) as u32).clamp(1, least);
            let middle = (f.x + f.width / 2.0).max(0.0) as u32;
            let top = (f.y + f.height / 2.0).max(0.0) as u32;
            (middle, top.saturating_sub(side / 2), side)
        }
        None => (width / 2, 0, least),
    };
    let left = middle.saturating_sub(side / 2).min(width - side);
    let part = crop_imm(picture, left, top.min(height - side), side, side).to_image();
    let small = resize(&part, PORTRAIT, PORTRAIT, FilterType::Triangle);
    (print, small)
}

fn pixels(image: &RgbaImage) -> Pixels {
    Pixels::clone_from_slice(image.as_raw(), image.width(), image.height())
}

fn saved_portrait(person: &Person) -> Option<Pixels> {
    let data = fs::read(file_of(person).with_extension("jpg")).ok()?;
    let image = image::load_from_memory_with_format(&data, ImageFormat::Jpeg).ok()?;
    Some(pixels(&image.into_rgba8()))
}

// --- دانلود مدل ---

fn download() {
    WANTED.store(true, Ordering::Relaxed);
    if LOADING.with(Cell::get).is_some() {
        return;
    }
    LOADING.set(Some(0));
    std::thread::spawn(|| {
        let model = model();
        let told = Cell::new(Instant::now());
        let progress = |part: f32| {
            if told.get().elapsed() < Duration::from_millis(500) {
                return;
            }
            told.set(Instant::now());
            let have = (model.size as f64 * f64::from(part)) as u64;
            let _ = slint::invoke_from_event_loop(move || LOADING.set(Some(have)));
        };
        let wanted = || WANTED.load(Ordering::Relaxed);
        let result = fs::create_dir_all(models()).and_then(|()| {
            let whole = (0, model.size);
            let (address, sha256) = (model.address, model.sha256);
            maka_stream::download_piece(address, whole, sha256, &model.file, wanted, progress)
        });
        let _ = slint::invoke_from_event_loop(move || downloaded(&result));
    });
}

fn downloaded(result: &io::Result<()>) {
    LOADING.set(None);
    let news = match result {
        Ok(()) => "مدل چهره‌ها آماده است. حالا روی یک چهره بپرسید «این کی بود؟»",
        Err(e) if e.kind() == io::ErrorKind::StorageFull => {
            "جای خالی دیسک برای مدل چهره‌ها کافی نیست."
        }
        Err(e) => {
            eprintln!("faces: {e}");
            "مدل چهره‌ها دانلود نشد. اینترنت را بررسی کنید و دوباره بپرسید."
        }
    };
    for window in app::windows() {
        window.notify(news);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn towards(angle: f32) -> Print {
        let mut print = vec![0.0; PRINT];
        (print[0], print[1]) = (angle.to_radians().cos(), angle.to_radians().sin());
        print
    }

    #[test]
    fn each_actor_is_in_the_scene_once() {
        let people = [vec![towards(0.0)], vec![towards(90.0)], vec![]];
        // دو چهره شبیه نفر اول‌اند؛ آن که شبیه‌تر است نام را می‌گیرد.
        let faces = [
            vec![towards(20.0)],
            vec![towards(-5.0)],
            vec![towards(180.0)],
        ];
        let names = name_faces(&faces, &people);
        let first = Guess {
            person: 0,
            sure: true,
        };
        assert_eq!(names[1].0, Some(first));
        assert_eq!(names[0].0.map(|g| (g.person, g.sure)), Some((1, false)));
        assert_eq!(names[2].0, None);
        assert_eq!(name_faces(&faces, &[])[0], (None, vec![]));
    }

    #[test]
    fn two_equally_alike_actors_leave_a_doubt() {
        let people = [vec![towards(45.0)], vec![towards(-46.0)]];
        let names = name_faces(&[vec![towards(0.0)]], &people);
        assert!(names[0].0.is_some_and(|g| g.person == 0 && !g.sure));
    }

    #[test]
    fn what_was_learned_survives_the_disk() {
        for portrait in [None, Some(towards(3.0))] {
            let prints = Prints {
                tried: true,
                portrait,
                taught: vec![towards(7.0), towards(9.0)],
            };
            assert_eq!(Prints::parse(&prints.bytes()), Some(prints));
        }
        assert_eq!(Prints::parse(&[]), None);
    }

    #[test]
    fn addresses_of_pictures_are_escaped() {
        let ready = "https://upload.wikimedia.org/wikipedia/commons/thumb/6/64/Derek-de-lint-1340646708.jpg/500px-Derek-de-lint-1340646708.jpg";
        assert_eq!(ready_picture("Derek-de-lint-1340646708.jpg"), ready);
        let address = any_picture("Leila Hatami 3 (زن).jpg");
        assert!(address.ends_with("/Leila%20Hatami%203%20%28%D8%B2%D9%86%29.jpg?width=500"));
    }
}
