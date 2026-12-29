//! صفحهٔ «وضعیت پخش»: فیلم از چه راهی پخش می‌شود، چه چیزی روی آن اثر گذاشته، و اگر روان
//! نیست چرا. صفحه فقط نشان می‌دهد؛ تنها دکمه‌اش همان پیشنهادی است که نوشته شده.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use maka_core::PlaybackState;
use maka_player::{Route, Status, TrackKind};
use slint::{ModelRc, VecModel};

use crate::app::{change_settings, settings};
use crate::labels::{OWN_SUBTITLE, TRANSLATED_SUBTITLE, language_name, persian};
use crate::window::{Panel, PlayerWindow, StatusLine};

/// روان بودن فیلم از همین چند ثانیهٔ آخر معلوم می‌شود، نه از کل فیلم.
const RECENT: Duration = Duration::from_secs(20);
/// کوتاه‌تر از این هنوز نمی‌شود دربارهٔ روانی چیزی گفت.
const ENOUGH: Duration = Duration::from_secs(4);
/// کمتر از این سهم از فریم‌ها دیده نمی‌شود.
const VISIBLE: f64 = 0.02;
const PACE: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct Health {
    /// زمان و تعداد فریم‌های جاافتاده تا آن زمان
    counts: RefCell<VecDeque<(Instant, u64)>>,
    advice: Cell<Option<Advice>>,
    shown: Cell<Option<Instant>>,
}

/// آنچه در فشار بودن دستگاه را سبک می‌کند
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Advice {
    SmoothOff,
    AiOff,
}

impl Advice {
    fn title(self) -> &'static str {
        match self {
            Self::SmoothOff => "خاموش کردن حرکت روان‌تر",
            Self::AiOff => "خاموش کردن بازسازی با هوش مصنوعی",
        }
    }
}

/// آنچه حکم روانی از روی آن داده می‌شود
#[derive(Debug, Clone, Copy, Default)]
struct Strain {
    /// سهم فریم‌های جاافتاده در چند ثانیهٔ آخر؛ `None` یعنی هنوز معلوم نیست.
    lost: Option<f64>,
    buffering: bool,
    smooth: bool,
    ai: bool,
    /// ساختن زیرنویس، ترجمه یا دیدن صحنه‌ها
    busy: bool,
    /// فیلم بزرگ با پردازنده باز می‌شود.
    heavy: bool,
    fast: bool,
}

/// حکم، توضیح آن و کاری که می‌شود کرد
fn judge(s: Strain) -> (&'static str, &'static str, Option<Advice>) {
    if s.buffering {
        return (
            "منتظر اینترنت است",
            "فیلم کندتر از تماشا می‌رسد. کیفیت پایین‌تر از منوی زیرنویس کمک می‌کند.",
            None,
        );
    }
    let Some(lost) = s.lost else {
        return ("در حال سنجش", "چند ثانیه پخش برای نتیجه لازم است.", None);
    };
    if lost < VISIBLE {
        return ("روان پخش می‌شود", "دستگاه به همهٔ فریم‌ها می‌رسد.", None);
    }
    let (note, advice) = if s.smooth {
        (
            "ساختن فریم‌های میانی برای این فیلم سنگین است.",
            Some(Advice::SmoothOff),
        )
    } else if s.ai {
        (
            "بازسازی با هوش مصنوعی برای این فیلم سنگین است.",
            Some(Advice::AiOff),
        )
    } else if s.busy {
        (
            "کار پس‌زمینه پردازنده را گرفته است و بعد از تمام شدنش بهتر می‌شود.",
            None,
        )
    } else if s.fast {
        ("سرعت پخش بالاتر از توان دستگاه است.", None)
    } else if s.heavy {
        (
            "کارت گرافیک این قالب را باز نمی‌کند و پردازنده به‌تنهایی به آن نمی‌رسد.",
            None,
        )
    } else {
        (
            "دستگاه در فشار است. شاید برنامهٔ دیگری پردازنده یا کارت گرافیک را گرفته باشد.",
            None,
        )
    };
    ("روان نیست", note, advice)
}

fn codec_name(codec: &str) -> String {
    match codec {
        "h264" => "H.264",
        "hevc" => "HEVC",
        "av1" => "AV1",
        "vp9" => "VP9",
        "vp8" => "VP8",
        "mpeg4" => "MPEG-4",
        "mpeg2video" => "MPEG-2",
        "aac" => "AAC",
        "ac3" => "Dolby AC-3",
        "eac3" => "Dolby E-AC-3",
        "truehd" => "Dolby TrueHD",
        "dts" | "dca" => "DTS",
        "mp3" | "mp3float" => "MP3",
        "opus" => "Opus",
        "flac" => "FLAC",
        "vorbis" => "Vorbis",
        other => return other.to_uppercase(),
    }
    .to_owned()
}

/// نام راه کارت گرافیک؛ «-copy» یعنی فریم بازشده به حافظهٔ اصلی برمی‌گردد.
fn card_way(way: &str) -> String {
    let base = way.trim_end_matches("-copy");
    match base {
        "d3d11va" => "Direct3D 11",
        "dxva2" => "DXVA2",
        "nvdec" => "NVDEC",
        "cuda" => "CUDA",
        "vaapi" => "VA-API",
        "vulkan" => "Vulkan",
        other => other,
    }
    .to_owned()
}

fn channels(count: u32) -> String {
    match count {
        0 => String::new(),
        1 => "تک‌کاناله".into(),
        2 => "استریو".into(),
        6 => persian("5.1"),
        8 => persian("7.1"),
        n => persian(&format!("{n} کانال")),
    }
}

fn join(parts: &[String]) -> String {
    let parts: Vec<_> = parts.iter().filter(|p| !p.is_empty()).cloned().collect();
    // نشانهٔ راست‌به‌چپ نمی‌گذارد عدد بعد از «H.264،» به آن بچسبد.
    parts.join("،\u{200f} ")
}

/// متنی که با نام لاتین شروع می‌شود هم از راست به چپ خوانده شود.
fn rightward(text: String) -> slint::SharedString {
    if text.starts_with(|c: char| c.is_ascii_alphabetic()) && !text.is_ascii() {
        slint::format!("\u{200f}{text}")
    } else {
        text.into()
    }
}

fn line(
    heading: &str,
    name: &str,
    value: impl Into<String>,
    note: impl Into<String>,
) -> StatusLine {
    StatusLine {
        heading: heading.into(),
        name: name.into(),
        value: rightward(value.into()),
        note: rightward(note.into()),
    }
}

fn picture_lines(route: &Route, status: &Status) -> Vec<StatusLine> {
    let (w, h) = route.size;
    let size = if w > 0 && h > 0 {
        // عددها جدا فارسی می‌شوند تا ترتیبشان در متن راست‌به‌چپ عوض نشود.
        persian(&format!("{w} در {h}"))
    } else {
        String::new()
    };
    let fps = if status.fps > 1.0 {
        let text = format!("{:.3}", status.fps);
        let text = text.trim_end_matches('0').trim_end_matches('.');
        persian(&format!("{text} فریم در ثانیه"))
    } else {
        String::new()
    };
    let bits = if route.deep {
        "رنگ ۱۰ بیتی"
    } else {
        ""
    };
    let codec = codec_name(&route.codec);
    let mut lines = vec![line(
        "تصویر",
        "فیلم",
        size,
        join(&[codec.clone(), fps, bits.to_owned()]),
    )];
    lines.push(if route.card.is_empty() {
        line(
            "",
            "باز کردن فیلم",
            "با پردازنده",
            format!("کارت گرافیک راه امنی برای این {codec} نداد. برای فیلم‌های معمولی فرقی نمی‌کند."),
        )
    } else {
        line(
            "",
            "باز کردن فیلم",
            "با کارت گرافیک",
            format!("{}؛ پردازنده آزاد می‌ماند.", card_way(&route.card)),
        )
    });
    lines.push(if route.is_hdr() {
        line(
            "",
            "رنگ",
            "HDR، تبدیل‌شده",
            "رنگ و نور فیلم برای نمایشگر معمولی تبدیل می‌شود. خروجی HDR واقعی نداریم.",
        )
    } else {
        line("", "رنگ", "معمولی", "بدون تبدیل HDR")
    });
    lines
}

fn sound_line(route: &Route) -> StatusLine {
    let (inside, out) = route.channels;
    let mixed = if out > 0 && out < inside {
        format!("برای خروجی {} ترکیب می‌شود.", channels(out))
    } else {
        String::new()
    };
    let rate = if route.rate > 0 {
        persian(&format!("{} کیلوهرتز", f64::from(route.rate) / 1000.0))
    } else {
        String::new()
    };
    let value = join(&[codec_name(&route.sound), channels(inside)]);
    line("صدا", "صدای فیلم", value, join(&[rate, mixed]))
}

impl PlayerWindow {
    pub fn forget_health(&self) {
        self.health.counts.borrow_mut().clear();
        self.health.shown.set(None);
    }

    /// در هر تیک؛ شمارش همیشه انجام می‌شود تا صفحه از همان اول جواب داشته باشد.
    pub fn watch_health(&self, status: &Status) {
        let now = Instant::now();
        let Some(route) = self.player.as_ref().map(|p| p.route()) else {
            return;
        };
        {
            let mut counts = self.health.counts.borrow_mut();
            let total = status.dropped_frames + route.skipped;
            // شمارندهٔ mpv با هر فیلم از صفر شروع می‌شود و مکث هم سنجش را بی‌معنی می‌کند.
            if status.state != PlaybackState::Playing
                || counts.back().is_some_and(|(_, last)| *last > total)
            {
                counts.clear();
            }
            if status.state == PlaybackState::Playing {
                counts.push_back((now, total));
            }
            while counts.front().is_some_and(|(at, _)| now - *at > RECENT) {
                counts.pop_front();
            }
        }
        let due = self.health.shown.get().is_none_or(|at| now - at >= PACE);
        if self.ui_panel() == Panel::Status && due {
            self.health.shown.set(Some(now));
            self.show_health(status, &route);
        }
    }

    /// سهم فریم‌هایی که در چند ثانیهٔ آخر دیده نشده‌اند
    fn lost(&self, status: &Status) -> Option<f64> {
        let counts = self.health.counts.borrow();
        let ((first, before), (last, after)) = (counts.front()?, counts.back()?);
        let time = *last - *first;
        if time < ENOUGH {
            return None;
        }
        let fps = if status.fps > 1.0 { status.fps } else { 25.0 };
        Some((after - before) as f64 / (time.as_secs_f64() * fps * status.speed))
    }

    fn show_health(&self, status: &Status, route: &Route) {
        let model = self.model();
        if self.is_empty() {
            model.set_status_title("هنوز فیلمی باز نیست".into());
            model.set_status_note("با پخش یک فیلم، این صفحه پر می‌شود.".into());
            model.set_status_fix("".into());
            model.set_status_lines(ModelRc::default());
            return;
        }
        let smooth = self.wanted_smooth().is_some();
        let ai = self.ai.is_running();
        let work = self.background_work();
        let (title, note, advice) = judge(Strain {
            lost: self.lost(status),
            buffering: status.buffering,
            smooth,
            ai,
            busy: !work.is_empty(),
            heavy: route.card.is_empty() && route.size.0 > 1920,
            fast: status.speed > 1.5,
        });
        self.health.advice.set(advice);

        let mut lines = picture_lines(route, status);
        let dropped = status.dropped_frames + route.skipped;
        lines.push(line(
            "",
            "فریم‌های جاافتاده",
            persian(&dropped.to_string()),
            "از باز شدن فیلم؛ چند فریم بعد از پرش یا عوض شدن تنظیم طبیعی است.",
        ));
        self.show_ai();
        self.show_smoothing();
        let state = model.get_ai();
        let on = |on: bool| if on { "روشن" } else { "خاموش" };
        lines.push(line(
            "اثر برنامه روی تصویر",
            "بازسازی با هوش مصنوعی",
            on(ai),
            {
                if settings().ai {
                    state.note.to_string()
                } else {
                    String::new()
                }
            },
        ));
        lines.push(line("", "حرکت روان‌تر", on(smooth), {
            if settings().smooth {
                model.get_smooth_note().to_string()
            } else {
                String::new()
            }
        }));
        lines.push(line(
            "",
            "نور خودکار هر صحنه",
            on(settings().scene_light),
            "",
        ));
        let tuning = self.tuning.borrow();
        lines.push(line(
            "",
            "نور و رنگ",
            if tuning.look.is_plain() {
                "اصلی"
            } else {
                "تنظیم‌شده"
            },
            "",
        ));
        lines.push(sound_line(route));
        let own = tuning.sound == maka_audio::Sound::default()
            && !settings().clear_speech
            && !self.is_dubbing();
        lines.push(line(
            "",
            "تغییر صدا",
            if own {
                "اصلی"
            } else {
                "تنظیم‌شده"
            },
            "",
        ));
        drop(tuning);
        lines.push(self.subtitle_line());
        lines.push(if work.is_empty() {
            line("دستگاه", "کار پس‌زمینه", "ندارد", "")
        } else {
            line("دستگاه", "کار پس‌زمینه", "در حال انجام", work.join("، "))
        });
        lines.push(line("", "کارت گرافیک", state.card.to_string(), ""));

        model.set_status_title(title.into());
        model.set_status_note(note.into());
        model.set_status_fix(advice.map(Advice::title).unwrap_or_default().into());
        // فهرست تازه جای پیمایش را عوض نمی‌کند، چون تعداد خط‌ها ثابت است.
        model.set_status_lines(ModelRc::from(Rc::new(VecModel::from(lines))));
    }

    fn subtitle_line(&self) -> StatusLine {
        let tracks = self.tracks.borrow();
        let shown = tracks
            .iter()
            .find(|t| t.kind == TrackKind::Subtitle && t.selected);
        let Some(track) = shown else {
            return line("زیرنویس", "منبع", "خاموش", "");
        };
        let (value, note) = match track.title.as_deref() {
            Some(OWN_SUBTITLE) => (
                "ساخته‌شده از صدا",
                "کار مدل گفتار روی همین دستگاه است و ممکن است اشتباه داشته باشد.",
            ),
            Some(TRANSLATED_SUBTITLE) => (
                "ترجمهٔ ماشینی",
                "روی همین دستگاه ترجمه شده و ممکن است اشتباه داشته باشد.",
            ),
            _ if track.external_file.is_some() => ("فایل جدا", ""),
            _ => ("داخل خود فیلم", ""),
        };
        let language = track.language.as_deref().map(language_name);
        let note = join(&[language.unwrap_or_default(), note.to_owned()]);
        line("زیرنویس", "منبع", value, note)
    }

    /// کارهایی که همین حالا پردازنده را می‌گیرند
    fn background_work(&self) -> Vec<String> {
        let percent = |name: &str, part: f64| persian(&format!("{name} {:.0}٪", part * 100.0));
        let mut work = Vec::new();
        let seen = self.film.borrow().seen();
        if self.is_studying() && seen < 1.0 {
            work.push(percent("شناخت فیلم", seen));
        }
        if let Some(part) = self.captions_progress() {
            work.push(percent("ساختن زیرنویس", part));
        }
        if let Some(part) = self.sights_progress() {
            work.push(percent("دیدن صحنه‌ها", part));
        }
        work
    }

    pub fn follow_advice(&self) {
        match self.health.advice.take() {
            Some(Advice::SmoothOff) => change_settings(|s| s.smooth = false),
            Some(Advice::AiOff) => change_settings(|s| s.ai = false),
            None => return,
        }
        // سنجش از نو، تا نتیجهٔ همین تغییر دیده شود.
        self.forget_health();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strained() -> Strain {
        Strain {
            lost: Some(0.2),
            ..Strain::default()
        }
    }

    #[test]
    fn a_smooth_film_needs_no_advice() {
        let (title, _, advice) = judge(Strain {
            lost: Some(0.001),
            smooth: true,
            ai: true,
            ..Strain::default()
        });
        assert!(title.starts_with("روان پخش") && advice.is_none());
    }

    #[test]
    fn the_heaviest_extra_is_blamed_first() {
        let all = Strain {
            smooth: true,
            ai: true,
            busy: true,
            ..strained()
        };
        assert_eq!(judge(all).2, Some(Advice::SmoothOff));
        let all = Strain {
            smooth: false,
            ..all
        };
        assert_eq!(judge(all).2, Some(Advice::AiOff));
        let (title, _, advice) = judge(strained());
        assert!(title == "روان نیست" && advice.is_none());
    }

    #[test]
    fn waiting_for_the_web_is_not_blamed_on_the_card() {
        let (title, _, advice) = judge(Strain {
            buffering: true,
            smooth: true,
            ..strained()
        });
        assert!(advice.is_none());
        assert!(title.contains("اینترنت"));
    }

    #[test]
    fn a_film_from_the_processor_and_an_hdr_film_say_so() {
        let route = Route {
            codec: "hevc".into(),
            size: (3840, 2160),
            gamma: "pq".into(),
            deep: true,
            ..Route::default()
        };
        let status = Status {
            fps: 23.976,
            ..Status::default()
        };
        let lines = picture_lines(&route, &status);
        assert_eq!(lines[0].value, "۳۸۴۰ در ۲۱۶۰");
        assert!(lines[0].note.contains("۲۳٫۹۷۶") || lines[0].note.contains("۲۳.۹۷۶"));
        assert_eq!(lines[1].value, "با پردازنده");
        assert!(lines[2].value.contains("HDR"));
    }

    #[test]
    fn surround_sound_on_two_speakers_is_explained() {
        let route = Route {
            sound: "eac3".into(),
            rate: 48000,
            channels: (6, 2),
            ..Route::default()
        };
        let line = sound_line(&route);
        assert!(line.value.contains("Dolby E-AC-3"));
        assert!(line.note.contains("استریو"));
    }
}
