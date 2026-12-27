//! گوشی به‌جای کنترل تلویزیون: پیوند صفحهٔ `maka-remote` با پنجرهٔ فعال.

use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use maka_input::Action;
use maka_player::TrackKind;
use maka_remote::Server;
use serde_json::{Value, json};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};

use crate::app::{self, change_settings, save_quietly, settings};
use crate::labels::persian;
use crate::window::PlayerWindow;

const TICK: Duration = Duration::from_millis(250);
const LOOK_EVERY: Duration = Duration::from_secs(5);
const MAP_EVERY: Duration = Duration::from_secs(2);
/// گوشی خودش زمان را جلو می‌برد؛ فقط اختلاف بیشتر از این خبر داده می‌شود.
const DRIFT: f64 = 0.6;
const MOST_LINES: usize = 60;
/// حاشیهٔ سفید لازم دور کد QR، بر حسب خانه
const QUIET: usize = 3;

/// کارهایی که از گوشی معنی دارند؛ باز کردن فایل و منوها جزو آن‌ها نیست.
const ALLOWED: [Action; 15] = [
    Action::PlayPause,
    Action::Back,
    Action::Forward,
    Action::FarBack,
    Action::FarForward,
    Action::Mute,
    Action::WhatWasSaid,
    Action::PreviousLine,
    Action::NextLine,
    Action::Fullscreen,
    Action::NextMood,
    Action::NextSubtitle,
    Action::NextAudio,
    Action::PreviousVideo,
    Action::NextVideo,
];

struct Phone {
    server: Server,
    addresses: Vec<String>,
    /// نشانی‌ای که کدش نشان داده می‌شود.
    shown: usize,
    said: Said,
    connected: usize,
    looked: Instant,
    _timer: Timer,
}

/// آخرین چیزی که به گوشی گفته شده است.
struct Said {
    state: Value,
    at: f64,
    when: Instant,
    map: String,
    map_id: u64,
    map_when: Option<Instant>,
}

thread_local! {
    static PHONE: RefCell<Option<Phone>> = const { RefCell::new(None) };
}

/// هماهنگ کردن سرور با تنظیمات
pub fn refresh() {
    let on = settings().phone;
    let running = PHONE.with_borrow(Option::is_some);
    if on && !running {
        match start() {
            Ok(phone) => PHONE.set(Some(phone)),
            Err(e) => {
                eprintln!("phone: {e}");
                save_quietly(|s| s.phone = false);
                tell("کنترل با گوشی روشن نشد. شاید شبکه در دسترس نیست.");
            }
        }
    } else if !on && running {
        stop();
    }
    show();
}

pub fn stop() {
    drop(PHONE.take());
}

pub fn toggle() {
    change_settings(|s| s.phone = !s.phone);
}

/// کلید تازه؛ گوشی‌های قبلی دیگر وصل نمی‌شوند.
pub fn new_code() {
    stop();
    change_settings(|s| s.phone_key.clear());
}

pub fn next_address() {
    PHONE.with_borrow_mut(|phone| {
        if let Some(phone) = phone {
            phone.shown = (phone.shown + 1) % phone.addresses.len().max(1);
        }
    });
    show();
}

fn start() -> io::Result<Phone> {
    let mut key = settings().phone_key;
    if key.is_empty() {
        key = maka_remote::new_key()?;
        save_quietly(|s| s.phone_key.clone_from(&key));
    }
    let server = Server::start(&key, |command, answer| {
        // پنجره‌ها فقط در نخ رابط در دسترس‌اند.
        let _ = slint::invoke_from_event_loop(move || obey(&command, &answer));
    })?;
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, TICK, tick);
    Ok(Phone {
        addresses: server.addresses(),
        server,
        shown: 0,
        said: Said {
            state: Value::Null,
            at: 0.0,
            when: Instant::now(),
            map: String::new(),
            map_id: 0,
            map_when: None,
        },
        connected: 0,
        looked: Instant::now(),
        _timer: timer,
    })
}

fn tell(text: &str) {
    if let Some(window) = app::active() {
        window.notify(text);
    }
}

fn tick() {
    let window = app::active();
    let changed = PHONE.with_borrow_mut(|phone| {
        let phone = phone.as_mut()?;
        let connected = phone.server.phones();
        // وصل شدن به وای‌فای پس از روشن کردن هم دیده شود.
        let moved = phone.looked.elapsed() > LOOK_EVERY && phone.look();
        phone.publish(window.as_ref(), connected > 0);
        let before = std::mem::replace(&mut phone.connected, connected);
        (moved || before != connected).then_some((before, connected))
    });
    if let Some((before, now)) = changed {
        if before == 0 && now > 0 {
            tell("گوشی وصل شد.");
        }
        show();
    }
}

impl Phone {
    /// خواندن دوبارهٔ نشانی‌ها؛ `true` یعنی عوض شده‌اند.
    fn look(&mut self) -> bool {
        self.looked = Instant::now();
        let addresses = self.server.addresses();
        let moved = addresses != self.addresses;
        if moved {
            (self.addresses, self.shown) = (addresses, 0);
        }
        moved
    }

    fn publish(&mut self, window: Option<&Rc<PlayerWindow>>, heard: bool) {
        let said = &mut self.said;
        let film = window.filter(|w| !w.is_empty());
        if heard
            && let Some(window) = film
            && said.map_when.is_none_or(|t| t.elapsed() > MAP_EVERY)
        {
            said.map_when = Some(Instant::now());
            let map = window.map_for_phone();
            if map != said.map {
                self.server.set_map(map.clone());
                said.map = map;
                said.map_id += 1;
            }
        }
        let (mut state, at, pace) = film.map_or_else(
            || (json!({ "film": false }), 0.0, 0.0),
            |w| w.state_for_phone(),
        );
        state["map"] = json!(said.map_id);
        let expected = said.at + said.when.elapsed().as_secs_f64() * pace;
        if state != said.state || (at - expected).abs() > DRIFT {
            said.state.clone_from(&state);
            state["at"] = json!(at);
            self.server.publish(state.to_string());
            (said.at, said.when) = (at, Instant::now());
        }
    }
}

/// اجرای فرمان گوشی؛ فرمان ناشناخته نادیده گرفته می‌شود.
fn obey(command: &str, answer: &Sender<String>) {
    let (Ok(command), Some(window)) = (serde_json::from_str::<Value>(command), app::active())
    else {
        return;
    };
    let number = |name: &str| command[name].as_f64().filter(|n| n.is_finite());
    match command["do"].as_str() {
        Some("run") => {
            let action = command["what"].as_str().and_then(Action::from_key);
            if let Some(action) = action.filter(|a| ALLOWED.contains(a)) {
                window.act(action);
            }
        }
        Some("seek") => {
            if let Some(to) = number("to") {
                window.seek_part(to.clamp(0.0, 1.0));
            }
        }
        Some("volume") => {
            if let Some(to) = number("to") {
                window.set_volume(to.clamp(0.0, 100.0));
            }
        }
        Some("audio") => {
            if let Some(id) = command["id"].as_i64() {
                window.choose_track(TrackKind::Audio, Some(id));
            }
        }
        Some("subtitle") => {
            if let Some(id) = command["id"].as_i64() {
                window.choose_track(TrackKind::Subtitle, (id > 0).then_some(id));
            }
        }
        Some("find") => {
            let (title, lines) = window.lines_like(command["text"].as_str().unwrap_or_default());
            let lines: Vec<_> = lines
                .into_iter()
                .take(MOST_LINES)
                .map(|(index, line)| {
                    json!({ "index": index, "text": line.text, "time": line.start })
                })
                .collect();
            let _ = answer.send(json!({ "title": title, "lines": lines }).to_string());
            return;
        }
        Some("line") => {
            let index = command["index"]
                .as_u64()
                .and_then(|i| usize::try_from(i).ok());
            if let Some(index) = index {
                window.play_line(index);
            }
        }
        _ => {}
    }
    let _ = answer.send("true".to_owned());
}

/// آنچه در منوی گوشی همهٔ پنجره‌ها دیده می‌شود.
pub fn show() {
    let (on, code, address, count, connected) = PHONE.with_borrow(|phone| match phone {
        Some(phone) => {
            let full = phone.addresses.get(phone.shown);
            let code = full.and_then(|a| draw_code(a)).unwrap_or_default();
            let address = full.map(|a| a.split("/#").next().unwrap_or(a).to_owned());
            let count = phone.addresses.len();
            (true, code, address, count, phone.connected)
        }
        None => (false, Image::default(), None, 0, 0),
    });
    let note = match (on, &address, connected) {
        (false, ..) => "گوشی و کامپیوتر باید به یک وای‌فای وصل باشند. نصب برنامه لازم نیست.".to_owned(),
        (_, None, _) => "این کامپیوتر به شبکهٔ خانه وصل نیست. وقتی وصل شود، کد همین‌جا می‌آید.".to_owned(),
        (_, _, 0) => "دوربین گوشی را روی کد بگیرید و پیوند را باز کنید. اگر ویندوز دربارهٔ شبکه پرسید، اجازه بدهید.".to_owned(),
        (_, _, n) => persian(&format!("{n} گوشی وصل است.")),
    };
    for window in app::windows() {
        window.show_phone(
            on,
            code.clone(),
            address.as_deref().unwrap_or_default(),
            count > 1,
            &note,
        );
    }
}

fn draw_code(text: &str) -> Option<Image> {
    let (width, cells) = maka_remote::qr(text)?;
    let side = width + 2 * QUIET;
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(side as u32, side as u32);
    let pixels = buffer.make_mut_slice();
    pixels.fill(Rgba8Pixel::new(255, 255, 255, 255));
    for (i, _) in cells.iter().enumerate().filter(|(_, dark)| **dark) {
        let (x, y) = (i % width + QUIET, i / width + QUIET);
        pixels[y * side + x] = Rgba8Pixel::new(0, 0, 0, 255);
    }
    Some(Image::from_rgba8(buffer))
}
