//! سرور کوچکی که فیلم را فقط به یک تلویزیون می‌دهد.
//!
//! تلویزیون نمی‌تواند کلید بفرستد؛ پس نشانی هر فایل خودش یک راز تصادفی است و درخواست
//! دستگاه‌های دیگر خانه حتی با آن نشانی هم جواب نمی‌گیرد.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

/// در اجرای بعدی هم همین درگاه است تا اجازه‌ای که بیننده در دیوار آتش داده به کار بیاید.
const PORT: u16 = 47_841;
const MORE_PORTS: u16 = 10;
const LONGEST_HEAD: u64 = 8 * 1024;
const PATIENCE: Duration = Duration::from_secs(5);
const PIECE: usize = 256 * 1024;

/// جریانی که همان لحظه ساخته می‌شود: بایت‌های از این‌جا به بعد. خالی یعنی فعلاً چیزی
/// آماده نیست و `None` یعنی تمام شد.
pub type Pour = Arc<dyn Fn(u64) -> Option<Vec<u8>> + Send + Sync>;

#[derive(Clone)]
pub enum Body {
    File(PathBuf),
    Live(Pour),
    Text(String),
}

#[derive(Clone)]
pub struct Good {
    pub body: Body,
    pub kind: String,
    /// `contentFeatures.dlna.org`
    pub features: &'static str,
    /// نشانی زیرنویس؛ سامسونگ آن را از سربرگ همین جواب هم می‌خواند.
    pub captions: Option<String>,
}

struct Shared {
    guest: Ipv4Addr,
    goods: Mutex<HashMap<String, Good>>,
    stopped: AtomicBool,
}

/// با رها شدن بسته می‌شود و تلویزیون دیگر چیزی نمی‌گیرد.
pub struct Shop {
    shared: Arc<Shared>,
    own: SocketAddr,
}

impl Shop {
    /// `own` نشانی این کامپیوتر از دید تلویزیون است.
    pub fn open(own: Ipv4Addr, guest: Ipv4Addr) -> io::Result<Self> {
        let bind = |port| TcpListener::bind((own, port));
        let listener = (PORT..=PORT + MORE_PORTS)
            .find_map(|port| bind(port).ok())
            .map_or_else(|| bind(0), Ok)?;
        let own = listener.local_addr()?;
        let shared = Arc::new(Shared {
            guest,
            goods: Mutex::default(),
            stopped: AtomicBool::new(false),
        });
        let shop = shared.clone();
        thread::spawn(move || listen(&listener, &shop));
        Ok(Self { shared, own })
    }

    /// گذاشتن چیزی برای تلویزیون؛ جواب، نشانی آن است.
    pub fn offer(&self, name: &str, good: Good) -> io::Result<String> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
        let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let path = format!("/{key}/{name}");
        lock(&self.shared.goods).insert(path.clone(), good);
        Ok(format!("http://{}{path}", self.own))
    }

    /// فیلم قبلی دیگر داده نمی‌شود.
    pub fn clear(&self) {
        lock(&self.shared.goods).clear();
    }
}

impl Drop for Shop {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Relaxed);
        self.clear();
        let _ = TcpStream::connect_timeout(&self.own, Duration::from_millis(200));
    }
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
        if stream.peer_addr().map(|a| a.ip()).ok() != Some(IpAddr::V4(shared.guest)) {
            continue;
        }
        let shared = shared.clone();
        thread::spawn(move || {
            // تلویزیون اتصال‌ها را وسط کار می‌بندد و دوباره باز می‌کند؛ خطا نیست.
            let _ = serve(&stream, &shared);
        });
    }
}

struct Request {
    only_head: bool,
    path: String,
    range: Option<String>,
}

fn read(stream: &TcpStream) -> io::Result<Request> {
    let bad = || io::Error::from(ErrorKind::InvalidData);
    let mut head = BufReader::new(stream).take(LONGEST_HEAD);
    let mut line = String::new();
    head.read_line(&mut line)?;
    let mut words = line.split_whitespace();
    let only_head = match words.next() {
        Some("GET") => false,
        Some("HEAD") => true,
        _ => return Err(bad()),
    };
    let path = words.next().ok_or_else(bad)?.to_owned();
    let mut range = None;
    loop {
        line.clear();
        if head.read_line(&mut line)? == 0 {
            return Err(bad());
        }
        let Some((name, value)) = line.trim_end().split_once(':') else {
            break;
        };
        if name.eq_ignore_ascii_case("range") {
            range = Some(value.trim().to_owned());
        }
    }
    Ok(Request {
        only_head,
        path,
        range,
    })
}

/// بایت اول و آخر خواسته‌شده؛ `Err` یعنی چنین جایی در فایل نیست.
fn wanted(range: Option<&str>, length: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(range) = range.and_then(|r| r.trim().strip_prefix("bytes=")) else {
        return Ok(None);
    };
    // چند بازه در یک درخواست را هیچ تلویزیونی لازم ندارد؛ همهٔ فایل هم جواب درستی است.
    let Some((from, to)) = range.split_once('-').filter(|_| !range.contains(',')) else {
        return Ok(None);
    };
    let (from, to) = (from.trim(), to.trim());
    let last = length.checked_sub(1).ok_or(())?;
    let part = if from.is_empty() {
        let count: u64 = to.parse().map_err(|_| ())?;
        (length.saturating_sub(count), last)
    } else {
        let to = if to.is_empty() {
            last
        } else {
            to.parse().map_err(|_| ())?
        };
        (from.parse().map_err(|_| ())?, to.min(last))
    };
    if part.0 > part.1 {
        Err(())
    } else {
        Ok(Some(part))
    }
}

fn serve(stream: &TcpStream, shared: &Shared) -> io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.set_nodelay(true)?;
    let request = read(stream)?;
    let good = lock(&shared.goods).get(&request.path).cloned();
    let Some(good) = good else {
        return respond(stream, shared, "404 Not Found", "Content-Length: 0\r\n");
    };
    let mut head = format!(
        "Content-Type: {}\r\nServer: MakaPlayer UPnP/1.0 DLNADOC/1.50\r\n\
         contentFeatures.dlna.org: {}\r\ntransferMode.dlna.org: {}\r\n",
        good.kind,
        good.features,
        if matches!(good.body, Body::Text(_)) {
            "Interactive"
        } else {
            "Streaming"
        },
    );
    if let Some(captions) = &good.captions {
        head += &format!("CaptionInfo.sec: {captions}\r\n");
    }
    match good.body {
        Body::Text(text) => {
            head += &format!("Content-Length: {}\r\n", text.len());
            respond(stream, shared, "200 OK", &head)?;
            if request.only_head {
                return Ok(());
            }
            send(stream, shared, text.as_bytes())
        }
        Body::File(file) => {
            let mut file = File::open(file)?;
            let length = file.metadata()?.len();
            head += "Accept-Ranges: bytes\r\n";
            let part = match wanted(request.range.as_deref(), length) {
                Ok(part) => part,
                Err(()) => {
                    head += &format!("Content-Range: bytes */{length}\r\nContent-Length: 0\r\n");
                    return respond(stream, shared, "416 Range Not Satisfiable", &head);
                }
            };
            let (status, from, count) = match part {
                Some((from, to)) => {
                    head += &format!("Content-Range: bytes {from}-{to}/{length}\r\n");
                    ("206 Partial Content", from, to - from + 1)
                }
                None => ("200 OK", 0, length),
            };
            head += &format!("Content-Length: {count}\r\n");
            respond(stream, shared, status, &head)?;
            if request.only_head {
                return Ok(());
            }
            file.seek(SeekFrom::Start(from))?;
            let mut file = file.take(count);
            let mut piece = vec![0; PIECE];
            loop {
                let read = file.read(&mut piece)?;
                if read == 0 {
                    return Ok(());
                }
                send(stream, shared, &piece[..read])?;
            }
        }
        Body::Live(pour) => {
            // طول معلوم نیست؛ پایان اتصال پایان فیلم است.
            let from = request.range.as_deref().and_then(|r| {
                let from = r.strip_prefix("bytes=")?.split('-').next()?;
                from.parse::<u64>().ok()
            });
            respond(stream, shared, "200 OK", &head)?;
            if request.only_head {
                return Ok(());
            }
            let mut at = from.unwrap_or(0);
            while let Some(piece) = pour(at) {
                send(stream, shared, &piece)?;
                at += piece.len() as u64;
                if shared.stopped.load(Ordering::Relaxed) {
                    break;
                }
            }
            Ok(())
        }
    }
}

fn respond(stream: &TcpStream, shared: &Shared, status: &str, head: &str) -> io::Result<()> {
    let head = format!("HTTP/1.1 {status}\r\n{head}Connection: close\r\n\r\n");
    send(stream, shared, head.as_bytes())
}

/// تلویزیونی که فیلم را نگه داشته ممکن است ساعت‌ها چیزی نخواند؛ اتصالش باز می‌ماند.
fn send(mut stream: &TcpStream, shared: &Shared, mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        match stream.write(bytes) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(sent) => bytes = &bytes[sent..],
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                if shared.stopped.load(Ordering::Relaxed) {
                    return Err(e);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;

    fn ask(url: &str, method: &str, more: &str) -> String {
        let rest = url.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(stream, "{method} /{path} HTTP/1.1\r\n{more}\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    fn good(body: Body) -> Good {
        Good {
            body,
            kind: "video/mp4".into(),
            features: "DLNA.ORG_OP=01",
            captions: Some("http://a/b.srt".into()),
        }
    }

    #[test]
    fn a_part_of_the_film_is_exactly_that_part() {
        assert_eq!(wanted(None, 10), Ok(None));
        assert_eq!(wanted(Some("bytes=0-"), 10), Ok(Some((0, 9))));
        assert_eq!(wanted(Some("bytes=3-5"), 10), Ok(Some((3, 5))));
        assert_eq!(wanted(Some("bytes=3-50"), 10), Ok(Some((3, 9))));
        assert_eq!(wanted(Some("bytes=-4"), 10), Ok(Some((6, 9))));
        for wrong in ["bytes=10-", "bytes=5-3", "bytes=a-b"] {
            assert_eq!(wanted(Some(wrong), 10), Err(()), "{wrong}");
        }
        assert_eq!(wanted(Some("bytes=0-"), 0), Err(()));
    }

    #[test]
    fn a_file_is_served_whole_in_parts_and_as_a_head() {
        let shop = Shop::open(HERE, HERE).unwrap();
        let file = std::env::temp_dir().join(format!("maka-tv-{}", std::process::id()));
        std::fs::write(&file, "0123456789").unwrap();
        let url = shop
            .offer("film.mp4", good(Body::File(file.clone())))
            .unwrap();
        let all = ask(&url, "GET", "");
        assert!(all.starts_with("HTTP/1.1 200") && all.ends_with("\r\n\r\n0123456789"));
        assert!(all.contains("CaptionInfo.sec: http://a/b.srt\r\n"));
        let part = ask(&url, "GET", "Range: bytes=4-6\r\n");
        assert!(part.starts_with("HTTP/1.1 206") && part.ends_with("\r\n\r\n456"));
        assert!(part.contains("Content-Range: bytes 4-6/10\r\n"));
        let head = ask(&url, "HEAD", "");
        assert!(head.contains("Content-Length: 10\r\n") && head.ends_with("\r\n\r\n"));
        assert!(ask(&url, "GET", "Range: bytes=20-\r\n").starts_with("HTTP/1.1 416"));
        shop.clear();
        assert!(ask(&url, "GET", "").starts_with("HTTP/1.1 404"));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_live_film_ends_with_the_connection() {
        let shop = Shop::open(HERE, HERE).unwrap();
        let pour: Pour = Arc::new(|at| match at {
            0 => Some(b"ab".to_vec()),
            2 => Some(b"cd".to_vec()),
            _ => None,
        });
        let url = shop.offer("film.ts", good(Body::Live(pour))).unwrap();
        assert!(ask(&url, "GET", "").ends_with("\r\n\r\nabcd"));
        assert!(ask(&url, "GET", "Range: bytes=2-\r\n").ends_with("\r\n\r\ncd"));
        assert!(!ask(&url, "GET", "").contains("Content-Length"));
    }

    #[test]
    fn other_devices_get_nothing() {
        let shop = Shop::open(HERE, Ipv4Addr::new(192, 168, 1, 40)).unwrap();
        let url = shop.offer("a.srt", good(Body::Text("x".into()))).unwrap();
        let host = url.split('/').nth(2).unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        let _ = write!(stream, "GET / HTTP/1.1\r\n\r\n");
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        assert_eq!(answer, "");
    }
}
