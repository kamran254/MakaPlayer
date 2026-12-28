//! پیدا کردن تلویزیون‌ها: یک پرسش به همهٔ شبکهٔ خانه (SSDP) و خواندن معرفی هر جواب‌دهنده.

use std::collections::HashSet;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use crate::control::{agent, get};

const EVERYONE: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
/// تلویزیون بعضی خانه‌ها فقط به یکی از این دو نام جواب می‌دهد.
const NAMES: [&str; 2] = [
    "urn:schemas-upnp-org:device:MediaRenderer:1",
    "urn:schemas-upnp-org:service:AVTransport:1",
];
const PATIENCE: Duration = Duration::from_millis(2600);
/// پرسش روی وای‌فای ممکن است گم شود.
const AGAIN: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_millis(500),
    Duration::from_millis(1200),
];
const MOST: usize = 32;

/// یک تلویزیون که فیلم می‌پذیرد
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tv {
    /// شناسه‌ای که خود دستگاه دارد و با عوض شدن نشانی عوض نمی‌شود
    pub id: String,
    pub name: String,
    pub maker: String,
    pub address: Ipv4Addr,
    pub(crate) transport: String,
    pub(crate) sound: Option<String>,
    pub(crate) formats: Option<String>,
}

impl Tv {
    pub fn is_samsung(&self) -> bool {
        self.maker.to_ascii_lowercase().contains("samsung")
    }
}

/// تلویزیون‌های روشن خانه. `from` نشانی‌های خود این کامپیوتر است؛ حدود سه ثانیه طول می‌کشد.
pub fn look(from: &[Ipv4Addr]) -> Vec<Tv> {
    look_at(from, EVERYONE)
}

fn look_at(from: &[Ipv4Addr], everyone: SocketAddrV4) -> Vec<Tv> {
    let (tell, found) = channel();
    for own in from.iter().copied() {
        let tell = tell.clone();
        thread::spawn(move || {
            let _ = ask(own, everyone, |address, place| {
                let tell = tell.clone();
                thread::spawn(move || {
                    if let Some(tv) = describe(address, &place) {
                        let _ = tell.send(tv);
                    }
                });
            });
        });
    }
    drop(tell);
    let mut tvs: Vec<Tv> = Vec::new();
    for tv in found {
        if !tvs.iter().any(|t| t.id == tv.id) {
            tvs.push(tv);
        }
    }
    tvs.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    tvs
}

fn ask(
    own: Ipv4Addr,
    everyone: SocketAddrV4,
    mut found: impl FnMut(Ipv4Addr, String),
) -> io::Result<()> {
    let socket = UdpSocket::bind((own, 0))?;
    // وگرنه کامپیوتری که چند کارت شبکه دارد، همهٔ پرسش‌ها را از یکی می‌فرستد.
    socket2::SockRef::from(&socket).set_multicast_if_v4(&own)?;
    let began = Instant::now();
    let mut asked = 0;
    let mut seen = HashSet::new();
    let mut packet = [0; 2048];
    while began.elapsed() < PATIENCE {
        if AGAIN.get(asked).is_some_and(|t| began.elapsed() >= *t) {
            asked += 1;
            for name in NAMES {
                let question = format!(
                    "M-SEARCH * HTTP/1.1\r\nHOST: {everyone}\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {name}\r\n\r\n"
                );
                socket.send_to(question.as_bytes(), everyone)?;
            }
        }
        socket.set_read_timeout(Some(Duration::from_millis(100)))?;
        // ویندوز «جوابی نیست» را هم گاهی خطای قطع اتصال می‌گوید.
        let Ok((length, SocketAddr::V4(sender))) = socket.recv_from(&mut packet) else {
            continue;
        };
        let answer = String::from_utf8_lossy(&packet[..length]);
        if let Some(place) = place(&answer)
            && seen.len() < MOST
            && seen.insert(place.to_owned())
        {
            found(*sender.ip(), place.to_owned());
        }
    }
    Ok(())
}

fn place(answer: &str) -> Option<&str> {
    let mut lines = answer.lines();
    lines.next().filter(|l| l.contains("200"))?;
    lines
        .filter_map(|l| l.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("location"))
        .map(|(_, value)| value.trim())
}

/// فقط نشانی‌ای که مال خود جواب‌دهنده است؛ وگرنه هر دستگاه خانه می‌توانست برنامه را وادار
/// کند به جای دیگری درخواست بفرستد.
fn belongs(url: &str, address: Ipv4Addr) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once(':').map_or(host, |(host, _)| host);
    host.parse() == Ok(address) && (address.is_private() || address.is_loopback())
}

fn describe(address: Ipv4Addr, place: &str) -> Option<Tv> {
    if !belongs(place, address) {
        return None;
    }
    let text = get(&agent(), place).ok()?;
    read(&text, place, address)
}

/// خواندن معرفی دستگاه؛ تلویزیون گاهی داخل دستگاه دیگری معرفی می‌شود.
fn read(text: &str, place: &str, address: Ipv4Addr) -> Option<Tv> {
    let document = roxmltree::Document::parse(text).ok()?;
    let base = document
        .descendants()
        .find(|n| n.has_tag_name_any("URLBase"))
        .and_then(|n| n.text())
        .filter(|base| belongs(base, address))
        .unwrap_or(place);
    let device = document.descendants().find(|n| {
        n.has_tag_name_any("device")
            && n.child("deviceType")
                .is_some_and(|t| t.contains(":MediaRenderer:"))
    })?;
    let service = |kind: &str| {
        let list = device
            .children()
            .find(|n| n.has_tag_name_any("serviceList"))?;
        let service = list
            .children()
            .find(|s| s.child("serviceType").is_some_and(|t| t.contains(kind)))?;
        let url = join(base, service.child("controlURL")?.trim())?;
        belongs(&url, address).then_some(url)
    };
    let field = |name| device.child(name).unwrap_or_default().trim().to_owned();
    // سامسونگ این نشانه را سر نام همهٔ تلویزیون‌هایش می‌گذارد.
    let name = field("friendlyName")
        .trim_start_matches("[TV]")
        .trim()
        .to_owned();
    Some(Tv {
        transport: service(":AVTransport:")?,
        sound: service(":RenderingControl:"),
        formats: service(":ConnectionManager:"),
        id: field("UDN"),
        name: if name.is_empty() {
            field("modelName")
        } else {
            name
        },
        maker: field("manufacturer"),
        address,
    })
}

fn join(base: &str, path: &str) -> Option<String> {
    if path.starts_with("http://") {
        return Some(path.to_owned());
    }
    let start = "http://".len();
    let end = base[start..].find('/').map_or(base.len(), |i| start + i);
    Some(if path.starts_with('/') {
        format!("{}{path}", &base[..end])
    } else {
        let folder = base.rfind('/').filter(|i| *i >= end).unwrap_or(end);
        format!("{}/{path}", &base[..folder])
    })
}

/// فضای نام در معرفی دستگاه‌ها یکسان نیست.
pub(crate) trait Loose {
    fn has_tag_name_any(&self, name: &str) -> bool;
    fn child(&self, name: &str) -> Option<&str>;
}

impl Loose for roxmltree::Node<'_, '_> {
    fn has_tag_name_any(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }

    fn child(&self, name: &str) -> Option<&str> {
        self.children()
            .find(|n| n.has_tag_name_any(name))
            .and_then(|n| n.text())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const HOME: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 40);

    pub const SAMSUNG: &str = r#"<?xml version="1.0"?>
<root xmlns="urn:schemas-upnp-org:device-1-0" xmlns:sec="http://www.sec.co.kr/dlna">
 <device>
  <deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType>
  <friendlyName>[TV] Hall &amp; Kitchen</friendlyName>
  <manufacturer>Samsung Electronics</manufacturer>
  <modelName>QE55Q70</modelName>
  <UDN>uuid:1234</UDN>
  <serviceList>
   <service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><controlURL>/upnp/control/RenderingControl1</controlURL></service>
   <service><serviceType>urn:schemas-upnp-org:service:ConnectionManager:1</serviceType><controlURL>/upnp/control/ConnectionManager1</controlURL></service>
   <service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/upnp/control/AVTransport1</controlURL></service>
  </serviceList>
 </device>
</root>"#;

    #[test]
    fn a_tv_is_known_by_its_description() {
        let tv = read(SAMSUNG, "http://192.168.1.40:9197/dmr", HOME).unwrap();
        assert_eq!(tv.name, "Hall & Kitchen");
        assert!(tv.is_samsung());
        assert_eq!(
            tv.transport,
            "http://192.168.1.40:9197/upnp/control/AVTransport1"
        );
        assert!(tv.sound.is_some() && tv.formats.is_some());
    }

    #[test]
    fn something_that_cannot_play_is_not_a_tv() {
        let router = SAMSUNG.replace("MediaRenderer", "InternetGatewayDevice");
        assert!(read(&router, "http://192.168.1.40/a.xml", HOME).is_none());
        assert!(read("not xml", "http://192.168.1.40/", HOME).is_none());
    }

    #[test]
    fn a_device_may_only_speak_for_itself() {
        assert!(belongs("http://192.168.1.40:80/x", HOME));
        for wrong in [
            "http://192.168.1.41/x",
            "https://192.168.1.40/x",
            "http://example.com/x",
            "http://192.168.1.40@example.com/x",
            "file:///etc/passwd",
        ] {
            assert!(!belongs(wrong, HOME), "{wrong}");
        }
        let elsewhere = SAMSUNG.replace("/upnp/control/AV", "http://10.0.0.1/AV");
        assert!(read(&elsewhere, "http://192.168.1.40/dmr", HOME).is_none());
        assert!(!belongs("http://8.8.8.8/x", Ipv4Addr::new(8, 8, 8, 8)));
    }

    #[test]
    fn paths_are_joined_like_a_browser_does() {
        let join = |b, p| join(b, p).unwrap();
        assert_eq!(join("http://a:1/b/c.xml", "/d"), "http://a:1/d");
        assert_eq!(join("http://a:1/b/c.xml", "d"), "http://a:1/b/d");
        assert_eq!(join("http://a:1", "d"), "http://a:1/d");
    }

    #[test]
    fn only_a_real_answer_has_a_place() {
        let answer = "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nLocation: http://192.168.1.40:9197/dmr\r\n\r\n";
        assert_eq!(place(answer), Some("http://192.168.1.40:9197/dmr"));
        assert_eq!(place("NOTIFY * HTTP/1.1\r\nLOCATION: http://x/\r\n"), None);
    }
}
