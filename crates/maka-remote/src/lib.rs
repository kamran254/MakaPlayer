//! سرور کوچکی که صفحهٔ کنترل را به گوشی می‌دهد.
//!
//! فقط به دستگاه‌های همان شبکهٔ خانه جواب می‌دهد و هر درخواست باید کلیدی را داشته باشد که
//! در کد QR است. کلید بعد از `#` نشانی می‌آید؛ مرورگر آن بخش را به سرور نمی‌فرستد و
//! صفحه خودش آن را در سربرگ می‌گذارد. چون سربرگ غیرعادی است، صفحهٔ سایت‌های دیگر هم
//! نمی‌توانند از طرف گوشی فرمان بدهند.
//!
//! این crate چیزی از پخش نمی‌داند: وضعیت را به شکل متن آماده می‌گیرد و فرمان‌ها را
//! همان‌طور که رسیده‌اند تحویل می‌دهد.

mod http;
mod place;

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use http::{Request, respond};
pub use place::{Host, look_around};

/// در اجرای بعدی هم همین درگاه است تا صفحه‌ای که در گوشی مانده کار کند.
const PORT: u16 = 47_821;
const MORE_PORTS: u16 = 10;
/// گوشی تا این مدت منتظر خبر تازه می‌ماند و بعد دوباره می‌پرسد.
const WAIT: Duration = Duration::from_secs(20);
const ANSWER: Duration = Duration::from_secs(3);
/// گوشی‌ای که در این مدت چیزی نپرسیده، رفته است.
const GONE: Duration = Duration::from_secs(30);
const MOST_CONNECTIONS: usize = 24;
const LONGEST_NAME: usize = 32;

const PAGE: &str = include_str!("page.html");
const FONT: &[u8] = include_bytes!("../../maka-ui/ui/fonts/Vazirmatn-Medium.ttf");

/// فرمان گوشی و راه جواب دادن به آن؛ از نخ دیگری صدا زده می‌شود.
type Handler = dyn Fn(String, Sender<String>) + Send + Sync;

/// صدایی که گوشی به‌جای بلندگو پخش می‌کند؛ از نخ‌های سرور صدا زده می‌شود.
pub trait Sound: Send + Sync {
    /// همین لحظه کجای فیلم است، به شکل JSON
    fn clock(&self) -> String;
    /// یک تکه صدا از روی آنچه بعد از `?` آمده است؛ `None` یعنی این صدا نیست.
    fn piece(&self, query: &HashMap<&str, &str>) -> Option<Vec<u8>>;
    /// شروع ساختن تصویر برای این گوشی، به شکل JSON؛ `None` یعنی این فیلم دیگر باز نیست.
    fn watch(&self, query: &HashMap<&str, &str>) -> Option<String>;
    /// ادامهٔ همان تصویر؛ `None` یعنی تمام شده است و خالی یعنی هنوز چیزی آماده نیست.
    fn reel(&self, query: &HashMap<&str, &str>) -> Option<Vec<u8>>;
}

struct Shared {
    key: String,
    handler: Box<Handler>,
    sound: Box<dyn Sound>,
    /// گوشی‌هایی که صدا را پخش می‌کنند و آخرین خبر از هر کدام
    listeners: Mutex<HashMap<String, Instant>>,
    news: Mutex<News>,
    changed: Condvar,
    phones: Mutex<HashMap<IpAddr, Instant>>,
    connections: AtomicUsize,
    /// نشانی‌های این کامپیوتر که گوشی اجازه دارد از راه آن‌ها بیاید
    doors: Mutex<Vec<Ipv4Addr>>,
    stopped: AtomicBool,
}

#[derive(Default)]
struct News {
    version: u64,
    state: String,
    map: String,
}

/// با رها شدن بسته می‌شود.
pub struct Server {
    shared: Arc<Shared>,
    port: u16,
}

impl Server {
    pub fn start(
        key: &str,
        sound: impl Sound + 'static,
        handler: impl Fn(String, Sender<String>) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        Self::start_on(PORT, key, sound, handler)
    }

    fn start_on(
        port: u16,
        key: &str,
        sound: impl Sound + 'static,
        handler: impl Fn(String, Sender<String>) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let bind = |port| TcpListener::bind((Ipv4Addr::UNSPECIFIED, port));
        let listener = (port..=port.saturating_add(MORE_PORTS))
            .find_map(|port| bind(port).ok())
            .map_or_else(|| bind(0), Ok)?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared {
            key: key.to_owned(),
            handler: Box::new(handler),
            news: Mutex::default(),
            changed: Condvar::new(),
            sound: Box::new(sound),
            listeners: Mutex::default(),
            phones: Mutex::default(),
            connections: AtomicUsize::new(0),
            doors: Mutex::default(),
            stopped: AtomicBool::new(false),
        });
        let server = Arc::clone(&shared);
        thread::spawn(move || listen(&listener, &server));
        Ok(Self { shared, port })
    }

    /// وضعیت تازه؛ گوشی‌هایی که منتظرند همان لحظه آن را می‌گیرند.
    pub fn publish(&self, state: String) {
        let mut news = lock(&self.shared.news);
        news.version += 1;
        news.state = state;
        drop(news);
        self.shared.changed.notify_all();
    }

    /// نقشهٔ فیلم جداست، چون بزرگ است و به‌ندرت عوض می‌شود.
    pub fn set_map(&self, map: String) {
        lock(&self.shared.news).map = map;
    }

    pub fn phones(&self) -> usize {
        let mut phones = lock(&self.shared.phones);
        phones.retain(|_, seen| seen.elapsed() < GONE);
        phones.len()
    }

    /// از آخرین خبر هر شنونده چقدر گذشته است
    pub fn listeners(&self) -> Vec<Duration> {
        let listeners = lock(&self.shared.listeners);
        listeners.values().map(Instant::elapsed).collect()
    }

    /// گوشی خودش گفته که دیگر صدا را پخش نمی‌کند.
    pub fn forget_listener(&self, who: &str) {
        lock(&self.shared.listeners).remove(who);
    }

    /// شنونده‌هایی که این مدت خبری از آن‌ها نیست کنار گذاشته می‌شوند.
    pub fn forget_silent(&self, silence: Duration) {
        lock(&self.shared.listeners).retain(|_, seen| seen.elapsed() < silence);
    }

    /// پیوندی که گوشی با آن از راه `ip` وصل می‌شود.
    pub fn link(&self, ip: Ipv4Addr) -> String {
        format!("http://{ip}:{}/#{}", self.port, self.shared.key)
    }

    /// فقط از راه این نشانی‌ها جواب داده می‌شود؛ فهرست خالی یعنی به هیچ گوشی‌ای.
    pub fn answer_on(&self, ips: Vec<Ipv4Addr>) {
        *lock(&self.shared.doors) = ips;
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Relaxed);
        self.shared.changed.notify_all();
        // شنونده با یک اتصال از انتظار بیرون می‌آید.
        let own = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let _ = TcpStream::connect_timeout(&own, Duration::from_millis(200));
    }
}

/// ۱۰۰ بیت تصادفی، بدون حرف‌های شبیه هم.
pub fn new_key() -> io::Result<String> {
    const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut bytes = [0u8; 20];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    let letters = bytes.iter().map(|b| LETTERS[usize::from(b % 32)]);
    Ok(letters.map(char::from).collect())
}

/// خانه‌های کد QR، سطر به سطر؛ `true` یعنی تیره.
pub fn qr(text: &str) -> Option<(usize, Vec<bool>)> {
    let code = qrcode::QrCode::new(text).ok()?;
    let cells = code
        .to_colors()
        .into_iter()
        .map(|c| c == qrcode::Color::Dark);
    Some((code.width(), cells.collect()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn listen(listener: &TcpListener, shared: &Arc<Shared>) {
    for stream in listener.incoming() {
        if shared.stopped.load(Ordering::Relaxed) {
            return;
        }
        let Ok(stream) = stream else {
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        let near = stream.peer_addr().is_ok_and(|a| is_near(a.ip()));
        let open = stream
            .local_addr()
            .is_ok_and(|a| is_open(a.ip(), &lock(&shared.doors)));
        if !near || !open {
            continue;
        }
        if shared.connections.fetch_add(1, Ordering::Relaxed) >= MOST_CONNECTIONS {
            shared.connections.fetch_sub(1, Ordering::Relaxed);
            continue;
        }
        let shared = Arc::clone(shared);
        thread::spawn(move || {
            // قطع شدن گوشی خطای برنامه نیست.
            let _ = serve(&stream, &shared);
            shared.connections.fetch_sub(1, Ordering::Relaxed);
        });
    }
}

fn is_near(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        IpAddr::V6(_) => false,
    }
}

fn is_open(ip: IpAddr, doors: &[Ipv4Addr]) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || doors.contains(&ip),
        IpAddr::V6(_) => false,
    }
}

fn serve(stream: &TcpStream, shared: &Shared) -> io::Result<()> {
    let request = Request::read(stream)?;
    let route = (request.method.as_str(), request.path.as_str());
    match route {
        ("GET", "/") => {
            return respond(stream, 200, "text/html; charset=utf-8", PAGE.as_bytes());
        }
        ("GET", "/font.ttf") => return respond(stream, 200, "font/ttf", FONT),
        _ => {}
    }
    if !same(&request.key, &shared.key) {
        return respond(stream, 403, "text/plain", b"");
    }
    if let Ok(address) = stream.peer_addr() {
        lock(&shared.phones).insert(address.ip(), Instant::now());
    }
    let json = "application/json; charset=utf-8";
    match route {
        ("GET", "/state") => {
            let known = request.query.parse::<u64>().unwrap_or(0);
            let news = lock(&shared.news);
            let waiting =
                |news: &mut News| news.version == known && !shared.stopped.load(Ordering::Relaxed);
            let (news, _) = shared
                .changed
                .wait_timeout_while(news, WAIT, waiting)
                .unwrap_or_else(PoisonError::into_inner);
            let state = if news.state.is_empty() {
                "null"
            } else {
                &news.state
            };
            let body = format!("{{\"version\":{},\"state\":{state}}}", news.version);
            drop(news);
            respond(stream, 200, json, body.as_bytes())
        }
        ("GET", "/map") => {
            let map = lock(&shared.news).map.clone();
            let map = if map.is_empty() { "[]" } else { &map };
            respond(stream, 200, json, map.as_bytes())
        }
        ("GET", "/clock" | "/sound") => {
            let query = request.answers();
            if let Some(who) = query.get("who").filter(|w| w.len() <= LONGEST_NAME) {
                let mut listeners = lock(&shared.listeners);
                if listeners.len() < MOST_CONNECTIONS || listeners.contains_key(*who) {
                    listeners.insert((*who).to_owned(), Instant::now());
                }
            }
            if request.path == "/clock" {
                return respond(stream, 200, json, shared.sound.clock().as_bytes());
            }
            match shared.sound.piece(&query) {
                Some(piece) => respond(stream, 200, "application/octet-stream", &piece),
                None => respond(stream, 404, "text/plain", b""),
            }
        }
        ("GET", "/watch" | "/reel") => {
            // تصویر، برخلاف صدا، کامپیوتر را ساکت نمی‌کند؛ پس شنونده حساب نمی‌شود.
            let query = request.answers();
            let found = if request.path == "/watch" {
                let watch = shared.sound.watch(&query);
                watch.map(|text| (json, text.into_bytes()))
            } else {
                let reel = shared.sound.reel(&query);
                reel.map(|bytes| ("application/octet-stream", bytes))
            };
            match found {
                Some((kind, body)) => respond(stream, 200, kind, &body),
                None => respond(stream, 404, "text/plain", b""),
            }
        }
        ("POST", "/do") => {
            let (answer, answered) = channel();
            (shared.handler)(request.body, answer);
            // فرمانی که جوابی ندارد، فرستنده را رها می‌کند.
            let body = answered.recv_timeout(ANSWER).unwrap_or("null".to_owned());
            respond(stream, 200, json, body.as_bytes())
        }
        _ => respond(stream, 404, "text/plain", b""),
    }
}

/// مقایسه‌ای که زمانش چیزی از کلید لو نمی‌دهد.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0, |all, (a, b)| all | (a ^ b))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn ask(server: &Server, text: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).unwrap();
        stream.write_all(text.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    struct Beep;

    impl Sound for Beep {
        fn clock(&self) -> String {
            "{\"at\":7}".to_owned()
        }

        fn piece(&self, query: &HashMap<&str, &str>) -> Option<Vec<u8>> {
            query.get("at").map(|at| format!("sound {at}").into())
        }

        fn watch(&self, query: &HashMap<&str, &str>) -> Option<String> {
            query.get("who").map(|who| format!("{{\"id\":\"{who}\"}}"))
        }

        fn reel(&self, query: &HashMap<&str, &str>) -> Option<Vec<u8>> {
            query.get("from").map(|from| format!("film {from}").into())
        }
    }

    fn echo() -> Server {
        Server::start_on(0, "right", Beep, |body, answer| {
            answer.send(format!("[{body}]")).unwrap();
        })
        .unwrap()
    }

    #[test]
    fn the_page_is_open_but_the_rest_needs_the_key() {
        let server = echo();
        assert!(ask(&server, "GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 200"));
        for (method, path) in [
            ("GET", "/state"),
            ("GET", "/map"),
            ("GET", "/clock"),
            ("GET", "/sound"),
            ("POST", "/do"),
        ] {
            for key in ["", "x-maka-key: wrong\r\n", "x-maka-key: righ\r\n"] {
                let answer = ask(&server, &format!("{method} {path} HTTP/1.1\r\n{key}\r\n"));
                assert!(answer.starts_with("HTTP/1.1 403"), "{path} {key}");
            }
        }
        assert_eq!(server.phones(), 0);
    }

    #[test]
    fn a_command_reaches_the_handler_and_is_answered() {
        let server = echo();
        let answer = ask(
            &server,
            "POST /do HTTP/1.1\r\nX-Maka-Key: right\r\nContent-Length: 4\r\n\r\nplay",
        );
        assert!(answer.ends_with("[play]"), "{answer}");
        assert_eq!(server.phones(), 1);
    }

    #[test]
    fn a_listener_is_known_until_it_says_goodbye() {
        let server = echo();
        let get = |path: &str| {
            ask(
                &server,
                &format!("GET {path} HTTP/1.1\r\nX-Maka-Key: right\r\n\r\n"),
            )
        };
        assert!(get("/clock").ends_with("{\"at\":7}"));
        assert!(server.listeners().is_empty());
        assert!(get("/sound?who=a&at=3").ends_with("sound 3"));
        assert!(get("/sound?who=b").starts_with("HTTP/1.1 404"));
        assert!(get("/clock?who=b").contains("200"));
        assert_eq!(server.listeners().len(), 2);
        // بیننده‌ای که فقط تصویر می‌خواهد، شنونده نیست.
        assert!(get("/watch?who=c&at=3").ends_with("{\"id\":\"c\"}"));
        assert!(get("/reel?id=1&from=9").ends_with("film 9"));
        assert!(get("/reel?id=1").starts_with("HTTP/1.1 404"));
        assert_eq!(server.listeners().len(), 2);
        server.forget_listener("a");
        assert_eq!(server.listeners().len(), 1);
        server.forget_silent(Duration::ZERO);
        assert!(server.listeners().is_empty());
    }

    #[test]
    fn a_waiting_phone_hears_at_once() {
        let server = echo();
        server.publish("1".into());
        thread::scope(|scope| {
            let waiting = scope.spawn(|| {
                ask(
                    &server,
                    "GET /state?1 HTTP/1.1\r\nX-Maka-Key: right\r\n\r\n",
                )
            });
            thread::sleep(Duration::from_millis(100));
            let start = Instant::now();
            server.publish("2".into());
            let answer = waiting.join().unwrap();
            assert!(answer.ends_with("{\"version\":2,\"state\":2}"), "{answer}");
            assert!(start.elapsed() < Duration::from_secs(2));
        });
    }

    #[test]
    fn a_dropped_server_frees_its_port() {
        let server = echo();
        let port = server.port;
        drop(server);
        thread::sleep(Duration::from_millis(100));
        assert!(TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).is_ok());
    }

    #[test]
    fn a_huge_request_is_refused() {
        let server = echo();
        let text = format!(
            "POST /do HTTP/1.1\r\nX-Maka-Key: right\r\nContent-Length: 99999999\r\n\r\n{}",
            "a"
        );
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).unwrap();
        stream.write_all(text.as_bytes()).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        assert!(!answer.contains("200"), "{answer}");
    }

    #[test]
    fn only_chosen_doors_are_open() {
        let doors = [Ipv4Addr::new(192, 168, 1, 7)];
        assert!(is_open([192, 168, 1, 7].into(), &doors));
        assert!(is_open([127, 0, 0, 1].into(), &[]));
        assert!(!is_open([10, 0, 0, 5].into(), &doors));
        assert!(!is_open([192, 168, 1, 7].into(), &[]));
    }

    #[test]
    fn keys_differ_and_fit_a_small_code() {
        let (a, b) = (new_key().unwrap(), new_key().unwrap());
        assert!(a != b && a.len() == 20);
        let (width, cells) = qr(&format!("http://192.168.100.200:47821/#{a}")).unwrap();
        assert!(width <= 37 && cells.len() == width * width);
    }
}
