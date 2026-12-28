//! فرمان دادن به تلویزیون (SOAP) و خواندن جواب آن.

use std::time::Duration;

use ureq::Agent;

use crate::find::{Loose as _, Tv};
use crate::words::{escape, seconds};

const PATIENCE: Duration = Duration::from_secs(5);
const LONGEST_ANSWER: u64 = 512 * 1024;

pub fn agent() -> Agent {
    Agent::config_builder()
        .timeout_global(Some(PATIENCE))
        // تلویزیون در همین خانه است؛ پراکسی اینترنت راهی به آن ندارد.
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into()
}

pub fn get(agent: &Agent, url: &str) -> Result<String, String> {
    let mut answer = agent.get(url).call().map_err(|e| e.to_string())?;
    let body = answer.body_mut().with_config().limit(LONGEST_ANSWER);
    body.read_to_string().map_err(|e| e.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// تلویزیون جواب نداد.
    Silent,
    /// شمارهٔ خطای UPnP؛ ۷۰۱ یعنی الان وقتش نیست.
    Refused(u32),
}

/// حالت پخش، همان‌طور که تلویزیون می‌گوید
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Playing,
    Paused,
    Stopped,
    /// در حال باز کردن یا پر کردن حافظه
    Busy,
}

pub struct Control {
    agent: Agent,
    tv: Tv,
}

impl Control {
    pub fn new(tv: Tv) -> Self {
        Self { agent: agent(), tv }
    }

    pub fn show(&self, url: &str, about: &str) -> Result<(), Fault> {
        let rest = [("CurrentURI", url), ("CurrentURIMetaData", about)];
        self.transport("SetAVTransportURI", &rest).map(drop)
    }

    pub fn play(&self) -> Result<(), Fault> {
        self.transport("Play", &[("Speed", "1")]).map(drop)
    }

    pub fn pause(&self) -> Result<(), Fault> {
        self.transport("Pause", &[]).map(drop)
    }

    pub fn stop(&self) -> Result<(), Fault> {
        self.transport("Stop", &[]).map(drop)
    }

    pub fn seek(&self, clock: &str) -> Result<(), Fault> {
        let rest = [("Unit", "REL_TIME"), ("Target", clock)];
        self.transport("Seek", &rest).map(drop)
    }

    /// حالت پخش و این‌که خود تلویزیون خطایی گزارش کرده است
    pub fn state(&self) -> Result<(Transport, bool), Fault> {
        let answer = self.transport("GetTransportInfo", &[])?;
        let state = match field(&answer, "CurrentTransportState").as_deref() {
            Some("PLAYING") => Transport::Playing,
            Some("PAUSED_PLAYBACK") => Transport::Paused,
            Some("STOPPED" | "NO_MEDIA_PRESENT") => Transport::Stopped,
            _ => Transport::Busy,
        };
        let status = field(&answer, "CurrentTransportStatus");
        Ok((state, status.as_deref() == Some("ERROR_OCCURRED")))
    }

    pub fn position(&self) -> Result<Option<f64>, Fault> {
        let answer = self.transport("GetPositionInfo", &[])?;
        Ok(field(&answer, "RelTime").as_deref().and_then(seconds))
    }

    pub fn volume(&self) -> Result<Option<(u8, bool)>, Fault> {
        let answer = self.sound("GetVolume", &[])?;
        let volume = field(&answer, "CurrentVolume").and_then(|v| v.parse().ok());
        let answer = self.sound("GetMute", &[])?;
        let muted = matches!(
            field(&answer, "CurrentMute").as_deref(),
            Some("1" | "true" | "True")
        );
        Ok(volume.map(|v: u8| (v.min(100), muted)))
    }

    pub fn set_volume(&self, volume: u8) -> Result<(), Fault> {
        let volume = volume.min(100).to_string();
        self.sound("SetVolume", &[("DesiredVolume", &volume)])
            .map(drop)
    }

    pub fn set_muted(&self, muted: bool) -> Result<(), Fault> {
        let muted = if muted { "1" } else { "0" };
        self.sound("SetMute", &[("DesiredMute", muted)]).map(drop)
    }

    /// نوع فایل‌هایی که تلویزیون می‌گوید می‌شناسد؛ همه آن را جواب نمی‌دهند.
    pub fn formats(&self) -> Vec<String> {
        let Some(url) = &self.tv.formats else {
            return Vec::new();
        };
        let answer = self.call(url, "ConnectionManager", "GetProtocolInfo", &[]);
        let sink = answer.ok().and_then(|a| field(&a, "Sink"));
        kinds(&sink.unwrap_or_default())
    }

    fn transport(&self, action: &str, rest: &[(&str, &str)]) -> Result<String, Fault> {
        let mut all = vec![("InstanceID", "0")];
        all.extend(rest);
        self.call(&self.tv.transport, "AVTransport", action, &all)
    }

    fn sound(&self, action: &str, rest: &[(&str, &str)]) -> Result<String, Fault> {
        let url = self.tv.sound.as_ref().ok_or(Fault::Refused(0))?;
        let mut all = vec![("InstanceID", "0"), ("Channel", "Master")];
        all.extend(rest);
        self.call(url, "RenderingControl", action, &all)
    }

    fn call(
        &self,
        url: &str,
        service: &str,
        action: &str,
        fields: &[(&str, &str)],
    ) -> Result<String, Fault> {
        let answer = self
            .agent
            .post(url)
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header(
                "SOAPAction",
                format!("\"urn:schemas-upnp-org:service:{service}:1#{action}\""),
            )
            .header("Connection", "close")
            .send(envelope(service, action, fields));
        let mut answer = answer.map_err(|_| Fault::Silent)?;
        let good = answer.status().is_success();
        let body = answer.body_mut().with_config().limit(LONGEST_ANSWER);
        let text = body.read_to_string().map_err(|_| Fault::Silent)?;
        if good {
            Ok(text)
        } else {
            let code = field(&text, "errorCode").and_then(|c| c.parse().ok());
            Err(Fault::Refused(code.unwrap_or(0)))
        }
    }
}

fn envelope(service: &str, action: &str, fields: &[(&str, &str)]) -> String {
    let fields: String = fields
        .iter()
        // بعضی سامسونگ‌ها گیومهٔ تبدیل‌شده را در معرفی فیلم نمی‌فهمند و این‌جا هم لازم نیست.
        .map(|(name, value)| (name, escape(value).replace("&quot;", "\"")))
        .map(|(name, value)| format!("<{name}>{value}</{name}>"))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body>\
         <u:{action} xmlns:u=\"urn:schemas-upnp-org:service:{service}:1\">{fields}</u:{action}>\
         </s:Body></s:Envelope>"
    )
}

fn field(answer: &str, name: &str) -> Option<String> {
    let document = roxmltree::Document::parse(answer).ok()?;
    let node = document.descendants().find(|n| n.has_tag_name_any(name))?;
    Some(node.text().unwrap_or_default().trim().to_owned())
}

/// `http-get:*:video/mp4:*` برای هر نوع، جدا با ویرگول
fn kinds(sink: &str) -> Vec<String> {
    let mut kinds: Vec<_> = sink
        .split(',')
        .filter_map(|entry| entry.split(':').nth(2))
        .map(|kind| kind.trim().to_ascii_lowercase())
        .filter(|kind| kind.starts_with("video/"))
        .collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_is_carried_as_text() {
        let about = "<item id=\"1\"><t>a &amp; &quot;b&quot;</t></item>";
        let sent = envelope("AVTransport", "Play", &[("A", about)]);
        assert_eq!(field(&sent, "A").unwrap(), about);
        assert!(sent.contains("&lt;item id=\"1\"&gt;"));
        assert!(sent.contains("<u:Play xmlns:u=\"urn:schemas-upnp-org:service:AVTransport:1\">"));
    }

    #[test]
    fn formats_are_read_once_each() {
        let sink = "http-get:*:video/x-mkv:*,http-get:*:audio/mpeg:DLNA.ORG_PN=MP3,\
                    http-get:*:video/mp4:DLNA.ORG_PN=AVC,http-get:*:video/mp4:*";
        assert_eq!(kinds(sink), ["video/mp4", "video/x-mkv"]);
        assert!(kinds("").is_empty());
    }
}
