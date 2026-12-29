//! پخش از وب: خواندن فهرست کیفیت‌های HLS و گرفتن فایل با ادامهٔ خودکار.
//!
//! خود پخش با mpv است. اینجا فقط کارهایی است که mpv یا ندارد یا کند انجام می‌دهد:
//! در فهرست چندکیفیتی، mpv همهٔ کیفیت‌ها را یکی‌یکی باز می‌کند و شروع پخش طول می‌کشد.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use ring::digest::{Context, SHA256};
use url::Url;

/// یک کیفیت از فهرست پخش HLS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quality {
    pub address: String,
    /// ارتفاع تصویر؛ بعضی سایت‌ها نمی‌گویند.
    pub height: Option<u32>,
    /// بیت در ثانیه
    pub bandwidth: u64,
}

/// آنچه از یک نشانی m3u8 فهمیده می‌شود.
#[derive(Debug, Clone, Default)]
pub struct Playlist {
    /// از بهتر به ساده‌تر؛ خالی یعنی خود نشانی باید باز شود.
    pub qualities: Vec<Quality>,
    /// پخش زنده آخر ندارد.
    pub live: bool,
}

const LIST_TIMEOUT: Duration = Duration::from_secs(12);
/// بزرگ‌تر از این فهرست پخش نیست.
const LIST_LIMIT: u64 = 4 << 20;
/// بیشتر از این روی بیشتر نمایشگرها دیده نمی‌شود و اینترنت را هدر می‌دهد.
const ENOUGH: u32 = 1080;

pub fn is_playlist(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.path().to_ascii_lowercase().ends_with(".m3u8")
    })
}

/// خواندن فهرست کیفیت‌ها و زنده بودن پخش.
pub fn read_playlist(address: &str) -> io::Result<Playlist> {
    let (mut text, base) = read_text(address)?;
    let qualities = parse_master(&text, &base);
    if let Some(quality) = qualities.get(starting_quality(&qualities)) {
        // اگر این یکی خوانده نشد، فقط زنده بودن پخش معلوم نمی‌شود.
        text = read_text(&quality.address).map_or_else(|_| String::new(), |(text, _)| text);
    }
    Ok(Playlist {
        qualities,
        live: is_live(&text),
    })
}

fn is_live(text: &str) -> bool {
    text.contains("#EXTINF")
        && !text.contains("#EXT-X-ENDLIST")
        && !text.contains("#EXT-X-PLAYLIST-TYPE:VOD")
}

fn settings() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    // گواهی‌ها از خود ویندوز می‌آیند تا آنتی‌ویروس و شبکه‌های اداری مانع نشوند.
    let certificates = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder().tls_config(certificates)
}

/// متن نشانی، و نشانی واقعی آن پس از هدایت.
fn read_text(address: &str) -> io::Result<(String, String)> {
    let agent = ureq::Agent::new_with_config(settings().timeout_global(Some(LIST_TIMEOUT)).build());
    let mut response = agent.get(address).call().map_err(io::Error::other)?;
    // نشانی‌های داخل فهرست نسبت به جایی هستند که پس از هدایت به آن رسیدیم.
    let base = ureq::ResponseExt::get_uri(&response).to_string();
    let text = response
        .body_mut()
        .with_config()
        .limit(LIST_LIMIT)
        .read_to_string()
        .map_err(io::Error::other)?;
    Ok((text, base))
}

fn parse_master(text: &str, base: &str) -> Vec<Quality> {
    let Ok(base) = Url::parse(base) else {
        return Vec::new();
    };
    // صدای جدا از تصویر فقط با باز کردن کل فهرست پخش می‌شود.
    let separate_sound = text.lines().any(|l| {
        l.starts_with("#EXT-X-MEDIA:")
            && attribute(l, "TYPE") == Some("AUDIO")
            && attribute(l, "URI").is_some()
    });
    if separate_sound {
        return Vec::new();
    }
    let mut found: Vec<Quality> = Vec::new();
    let mut lines = text.lines().map(str::trim);
    while let Some(line) = lines.next() {
        if !line.starts_with("#EXT-X-STREAM-INF:") {
            continue;
        }
        let Some(address) = lines.find(|l| !l.is_empty() && !l.starts_with('#')) else {
            break;
        };
        let Ok(address) = base.join(address) else {
            continue;
        };
        let height = attribute(line, "RESOLUTION")
            .and_then(|r| r.split_once('x'))
            .and_then(|(_, height)| height.parse().ok());
        let bandwidth = attribute(line, "BANDWIDTH")
            .and_then(|b| b.parse().ok())
            .unwrap_or(0);
        found.push(Quality {
            address: address.into(),
            height,
            bandwidth,
        });
    }
    // کیفیت فقط صدا کنار کیفیت‌های تصویری به کار بیننده نمی‌آید.
    if found.iter().any(|q| q.height.is_some()) {
        found.retain(|q| q.height.is_some());
    }
    found.sort_by_key(|q| std::cmp::Reverse((q.height, q.bandwidth)));
    // نشانی‌های پشتیبان همان کیفیت‌ها را تکرار می‌کنند.
    found.dedup_by_key(|q| (q.height, q.bandwidth));
    found
}

/// کیفیت آغازین: بهترینی که از ۱۰۸۰ بیشتر نباشد.
pub fn starting_quality(qualities: &[Quality]) -> usize {
    qualities
        .iter()
        .position(|q| q.height.is_none_or(|h| h <= ENOUGH))
        .unwrap_or(qualities.len().saturating_sub(1))
}

/// مقدار یک ویژگی در خط `#EXT-X-…`؛ ویرگول داخل گیومه جداکننده نیست.
fn attribute<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = line.split_once(':')?.1;
    loop {
        let (key, after) = rest.split_once('=')?;
        let (value, next) = match after.strip_prefix('"') {
            Some(quoted) => {
                let (value, next) = quoted.split_once('"')?;
                (value, next.trim_start_matches(','))
            }
            None => after.split_once(',').unwrap_or((after, "")),
        };
        if key.trim() == name {
            return Some(value.trim());
        }
        rest = next;
    }
}

/// یک فایل کوچک، حداکثر `most` بایت. `about` نشانی خود برنامه است، برای سایتی که از برنامه‌ها
/// معرفی می‌خواهد.
pub fn fetch(address: &str, most: u64, about: &str) -> io::Result<Vec<u8>> {
    let agent = ureq::Agent::new_with_config(
        settings()
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent(format!(
                "MakaPlayer/{} ({about})",
                env!("CARGO_PKG_VERSION")
            ))
            .http_status_as_error(false)
            .build(),
    );
    let ask = || agent.get(address).call().map_err(io::Error::other);
    let mut response = ask()?;
    // «کمی آرام‌تر»؛ سایت خودش می‌گوید چند ثانیه.
    if response.status() == 429
        && let Some(wait) = wait_asked(response.headers().get("retry-after"))
    {
        std::thread::sleep(wait);
        response = ask()?;
    }
    if response.status() == 429 {
        return Err(io::Error::new(
            io::ErrorKind::QuotaExceeded,
            "too many requests",
        ));
    }
    if !response.status().is_success() {
        return Err(io::Error::other(format!("status {}", response.status())));
    }
    let body = response.body_mut().with_config().limit(most);
    body.read_to_vec().map_err(io::Error::other)
}

/// صبری که سایت خواسته، اگر آن‌قدر کوتاه باشد که بشود همان‌جا منتظر ماند
fn wait_asked(header: Option<&ureq::http::HeaderValue>) -> Option<Duration> {
    let Some(header) = header else {
        return Some(Duration::from_secs(2));
    };
    // گاهی «11.000» است.
    let seconds: f64 = header.to_str().ok()?.trim().parse().ok()?;
    (0.0..=10.0)
        .contains(&seconds)
        .then(|| Duration::from_secs_f64(seconds))
}

/// گرفتن فایل با ادامه از جای قطع‌شده؛ `progress` از ۰ تا ۱ است.
///
/// فایل تا کامل نشود با پسوند `part` می‌ماند.
pub fn download(address: &str, to: &Path, progress: impl FnMut(f32)) -> io::Result<()> {
    // تکهٔ دانلود پیشین شاید از نسخهٔ دیگری باشد.
    let _ = fs::remove_file(to.with_extension("part"));
    resume_download(address, to, || true, progress)
}

/// مثل [`download`] برای فایلی که هیچ‌وقت عوض نمی‌شود؛ حتی بعد از بستن برنامه ادامه پیدا
/// می‌کند. با `false` از `wanted`، کار نیمه‌تمام می‌ماند.
pub fn resume_download(
    address: &str,
    to: &Path,
    wanted: impl Fn() -> bool,
    progress: impl FnMut(f32),
) -> io::Result<()> {
    keep_trying(address, None, to, &wanted, progress)
}

/// مثل [`resume_download`] برای `size` بایت از وسط فایل، از بایت `from`؛ درستی آن با `sha256`
/// بررسی می‌شود.
pub fn download_piece(
    address: &str,
    (from, size): (u64, u64),
    sha256: &str,
    to: &Path,
    wanted: impl Fn() -> bool,
    progress: impl FnMut(f32),
) -> io::Result<()> {
    keep_trying(address, Some((from, size)), to, &wanted, progress)?;
    if digest(to)? != sha256 {
        fs::remove_file(to)?;
        return Err(io::Error::other(
            "downloaded piece is not what was expected",
        ));
    }
    Ok(())
}

fn digest(file: &Path) -> io::Result<String> {
    let mut source = fs::File::open(file)?;
    let mut state = Context::new(&SHA256);
    let mut buffer = vec![0; 1 << 16];
    loop {
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        state.update(&buffer[..n]);
    }
    let bytes = state.finish();
    Ok(bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// سرور جواب داده که این فایل را نمی‌دهد؛ مثلاً در بعضی کشورها بسته است.
pub fn is_refused(error: &io::Error) -> bool {
    let inner = error.get_ref().and_then(|e| e.downcast_ref());
    matches!(
        inner,
        Some(ureq::Error::StatusCode(401 | 403 | 404 | 410 | 451))
    )
}

fn keep_trying(
    address: &str,
    piece: Option<(u64, u64)>,
    to: &Path,
    wanted: &impl Fn() -> bool,
    mut progress: impl FnMut(f32),
) -> io::Result<()> {
    const TRIES: u32 = 6;
    let part = to.with_extension("part");
    let mut tries = 0;
    loop {
        let before = fs::metadata(&part).map_or(0, |m| m.len());
        if piece.is_some_and(|(_, size)| before == size) {
            return fs::rename(&part, to);
        }
        match fetch_rest(address, piece, &part, before, wanted, &mut progress) {
            Ok(()) => return fs::rename(&part, to),
            Err(e) if !wanted() => return Err(e),
            // نبودن فایل یا بسته بودن سرور با تکرار درست نمی‌شود.
            Err(e) if is_refused(&e) => return Err(e),
            Err(e) => {
                let after = fs::metadata(&part).map_or(0, |m| m.len());
                tries = if after > before { 0 } else { tries + 1 };
                if tries >= TRIES {
                    return Err(e);
                }
                std::thread::sleep(Duration::from_secs(1 << tries.min(4)));
            }
        }
    }
}

/// سرعت دانلود از همان سرور، بایت در ثانیه؛ با دانلود حداکثر `most` بایت و چند ثانیه.
pub fn measure_speed(address: &str, most: usize) -> io::Result<f64> {
    const LONGEST: f64 = 4.0;
    // سرعت در اول هر اتصال هنوز بالا نرفته است.
    const WARM_UP: usize = 300_000;
    let agent = ureq::Agent::new_with_config(
        settings()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(10)))
            .timeout_recv_body(Some(Duration::from_secs(15)))
            .build(),
    );
    let mut response = agent
        .get(address)
        .header("Range", format!("bytes=0-{}", most - 1))
        .call()
        .map_err(io::Error::other)?;
    let mut body = response.body_mut().as_reader();
    let mut buffer = vec![0; 1 << 16];
    let begun = Instant::now();
    let (mut have, mut warm) = (0, None);
    while have < most && begun.elapsed().as_secs_f64() < LONGEST {
        let n = body.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        have += n;
        if warm.is_none() && have >= WARM_UP {
            warm = Some((Instant::now(), have));
        }
    }
    let (since, before) = match warm {
        Some((at, before)) if have > before => (at, before),
        _ => (begun, 0),
    };
    if have == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok((have - before) as f64 / since.elapsed().as_secs_f64().max(0.001))
}

fn fetch_rest(
    address: &str,
    piece: Option<(u64, u64)>,
    part: &Path,
    from: u64,
    wanted: &impl Fn() -> bool,
    progress: &mut impl FnMut(f32),
) -> io::Result<()> {
    let agent = ureq::Agent::new_with_config(
        settings()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .build(),
    );
    let mut request = agent.get(address);
    if let Some((start, size)) = piece {
        let range = format!("bytes={}-{}", start + from, start + size - 1);
        request = request.header("Range", range);
    } else if from > 0 {
        request = request.header("Range", format!("bytes={from}-"));
    }
    let mut response = request.call().map_err(io::Error::other)?;
    let partial = response.status().as_u16() == 206;
    if piece.is_some() && !partial {
        return Err(io::Error::other("server sent the whole file"));
    }
    let resumed = partial && from > 0;
    let length = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .ok_or_else(|| io::Error::other("content-length is missing"))?;
    let mut have = if resumed { from } else { 0 };
    let total = have + length;
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(resumed)
        .truncate(!resumed)
        .open(part)?;
    let mut body = response.body_mut().as_reader();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let n = body.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        if !wanted() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        file.write_all(&buffer[..n])?;
        have += n as u64;
        progress(have as f32 / total.max(1) as f32);
    }
    if have != total {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    const MASTER: &str = "#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=900000,CODECS=\"avc1.4d,mp4a.40\",RESOLUTION=640x360
low/a.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40\"
sound.m3u8
#EXT-X-STREAM-INF:RESOLUTION=3840x2160,BANDWIDTH=16000000

https://other.example/4k.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080
/hd/a.m3u8?x=1
";

    #[test]
    fn a_site_is_waited_for_only_when_it_asks_for_a_short_while() {
        let asked = |text| wait_asked(Some(&ureq::http::HeaderValue::from_static(text)));
        assert_eq!(asked("1.500"), Some(Duration::from_millis(1500)));
        assert_eq!(asked("1000"), None);
        assert_eq!(asked("-1"), None);
        assert_eq!(asked("NaN"), None);
        assert_eq!(wait_asked(None), Some(Duration::from_secs(2)));
    }

    #[test]
    fn master_lists_real_qualities_best_first() {
        let found = parse_master(MASTER, "https://site.example/live/index.m3u8");
        let heights: Vec<_> = found.iter().map(|q| q.height).collect();
        assert_eq!(heights, [Some(2160), Some(1080), Some(360)]);
        assert_eq!(found[1].address, "https://site.example/hd/a.m3u8?x=1");
        assert_eq!(found[2].address, "https://site.example/live/low/a.m3u8");
        assert_eq!(starting_quality(&found), 1);
        assert_eq!(starting_quality(&found[..1]), 0);
    }

    #[test]
    fn plain_and_split_playlists_are_opened_as_they_are() {
        let plain = "#EXTM3U\n#EXTINF:4,\na0.ts\n#EXT-X-ENDLIST\n";
        assert!(parse_master(plain, "https://a.example/x.m3u8").is_empty());
        let split = format!("{MASTER}#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",URI=\"fa.m3u8\"\n");
        assert!(parse_master(&split, "https://a.example/x.m3u8").is_empty());
        assert!(!is_live(plain));
        assert!(is_live("#EXTM3U\n#EXTINF:4,\na7.ts\n"));
        assert!(!is_live(MASTER));
        assert!(is_playlist("https://a.example/X.M3U8?token=1"));
        assert!(!is_playlist("https://a.example/film.mp4?next=.m3u8"));
        assert!(!is_playlist("/home/a.m3u8"));
    }

    #[test]
    fn a_wrong_piece_is_thrown_away() {
        const SUM: &str = "d6a9a933c8aafc51e55ac0662b6e4d4a5b1a5e6e3a2e5c8d9b1b6f6f3a0f3c1b";
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/model", server.local_addr().unwrap());
        let serving = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = server.accept().unwrap();
                let mut request = [0; 2048];
                let n = stream.read(&mut request).unwrap();
                asked.push(String::from_utf8_lossy(&request[..n]).to_lowercase());
                let reply = "HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc";
                stream.write_all(reply.as_bytes()).unwrap();
            }
            asked
        });
        let folder = std::env::temp_dir().join(format!("maka-piece-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("model.bin");
        let get = |sum| download_piece(&address, (5, 3), sum, &file, || true, |_| {});
        let good = get("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let kept = fs::read_to_string(&file);
        let bad = get(SUM);
        let left = file.exists();
        fs::remove_dir_all(&folder).unwrap();
        good.unwrap();
        assert_eq!(kept.unwrap(), "abc");
        assert!(bad.is_err() && !left);
        assert!(serving.join().unwrap()[0].contains("range: bytes=5-7"));
    }

    /// سرور بار اول وسط کار قطع می‌کند و بار دوم از همان‌جا ادامه می‌دهد.
    #[test]
    fn broken_download_continues() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/tool", server.local_addr().unwrap());
        let serving = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for reply in [
                "HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n0123",
                "HTTP/1.1 206 Partial Content\r\nContent-Length: 6\r\nConnection: close\r\n\r\n456789",
            ] {
                let (mut stream, _) = server.accept().unwrap();
                let mut request = [0; 2048];
                let n = stream.read(&mut request).unwrap();
                asked.push(String::from_utf8_lossy(&request[..n]).to_lowercase());
                stream.write_all(reply.as_bytes()).unwrap();
            }
            asked
        });
        let folder = std::env::temp_dir().join(format!("maka-stream-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("tool.exe");
        let mut last = 0.0;
        let result = download(&address, &file, |p| last = p);
        let text = fs::read_to_string(&file);
        fs::remove_dir_all(&folder).unwrap();
        result.unwrap();
        assert_eq!(text.unwrap(), "0123456789");
        assert_eq!(last, 1.0);
        assert!(serving.join().unwrap()[1].contains("range: bytes=4-"));
    }
}
