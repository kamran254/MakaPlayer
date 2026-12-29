//! ترک‌های صدا و زیرنویس فایل باز.

use std::ffi::CStr;

use crate::analysis::Thumbnail;
use crate::sys::{self, MpvNode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Audio,
    Subtitle,
}

impl TrackKind {
    /// نام ویژگی mpv که ترک انتخاب‌شده را نگه می‌دارد.
    pub(crate) fn selection_property(self) -> &'static str {
        match self {
            TrackKind::Audio => "aid",
            TrackKind::Subtitle => "sid",
        }
    }

    /// نام گزینهٔ mpv برای زبان‌های ترجیحی.
    pub(crate) fn language_option(self) -> &'static str {
        match self {
            TrackKind::Audio => "alang",
            TrackKind::Subtitle => "slang",
        }
    }

    pub(crate) fn add_command(self) -> &'static str {
        match self {
            TrackKind::Audio => "audio-add",
            TrackKind::Subtitle => "sub-add",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub kind: TrackKind,
    /// شماره‌ای که mpv می‌شناسد؛ برای هر نوع از ۱ شروع می‌شود.
    pub id: i64,
    pub title: Option<String>,
    /// کد زبان، همان‌طور که در فایل نوشته شده است؛ مثل `fa` یا `per`.
    pub language: Option<String>,
    /// مسیر فایل جدا، اگر ترک داخل خود ویدئو نباشد.
    pub external_file: Option<String>,
    /// تعداد کانال‌های صدا
    pub channels: Option<i64>,
    /// قالب ترک، مثل `subrip` یا `hdmv_pgs_subtitle`
    pub codec: String,
    /// فقط جمله‌هایی که به زبان دیگری گفته می‌شوند.
    pub forced: bool,
    pub selected: bool,
}

/// خواندن مقدار ویژگی `track-list`؛ ترک‌های تصویر کنار گذاشته می‌شوند.
///
/// # Safety
/// `node` باید گره معتبری باشد که mpv ساخته و هنوز آزاد نکرده است.
pub(crate) unsafe fn read_tracks(node: &MpvNode) -> Vec<Track> {
    unsafe { items(node) }
        .filter_map(|(_, track)| unsafe { read_track(track) })
        .collect()
}

/// فصلی که سازندهٔ فایل نوشته است
#[derive(Debug, Clone, PartialEq)]
pub struct Chapter {
    pub start: f64,
    pub title: Option<String>,
}

/// خواندن مقدار ویژگی `chapter-list` به ترتیب زمان.
///
/// # Safety
/// مثل [`read_tracks`].
pub(crate) unsafe fn read_chapters(node: &MpvNode) -> Vec<Chapter> {
    let mut chapters: Vec<_> = unsafe { items(node) }
        .filter_map(|(_, chapter)| {
            let (mut start, mut title) = (None, None);
            for (key, value) in unsafe { items(chapter) } {
                match key? {
                    "time" if value.format == sys::FORMAT_DOUBLE => {
                        start = Some(unsafe { value.value.double });
                    }
                    "title" => title = unsafe { text(value) },
                    _ => {}
                }
            }
            Some(Chapter {
                start: start?,
                title,
            })
        })
        .collect();
    chapters.sort_by(|a, b| a.start.total_cmp(&b.start));
    chapters
}

/// خواندن جواب `screenshot-raw`.
///
/// # Safety
/// مثل [`read_tracks`].
pub(crate) unsafe fn read_picture(node: &MpvNode) -> Option<Thumbnail> {
    let (mut width, mut height, mut stride, mut bytes) = (0, 0, 0, None);
    for (key, value) in unsafe { items(node) } {
        let number = || {
            let whole = value.format == sys::FORMAT_INT64;
            whole.then(|| usize::try_from(unsafe { value.value.int64 }).ok())?
        };
        match key? {
            "w" => width = number()?,
            "h" => height = number()?,
            "stride" => stride = number()?,
            "format" if unsafe { text(value) }? != "bgr0" => return None,
            "data" if value.format == sys::FORMAT_BYTE_ARRAY => {
                let array = unsafe { value.value.bytes.as_ref() }?;
                bytes = Some(unsafe {
                    std::slice::from_raw_parts(array.data.cast::<u8>(), array.size)
                });
            }
            _ => {}
        }
    }
    let bytes = bytes?;
    let row = width.checked_mul(4)?;
    if row == 0 || stride < row || bytes.len() < stride.checked_mul(height)? {
        return None;
    }
    let mut rgba = Vec::with_capacity(row * height);
    for line in bytes.chunks(stride).take(height) {
        let pixels = line[..row].as_chunks::<4>().0.iter();
        rgba.extend(pixels.flat_map(|[b, g, r, _]| [*r, *g, *b, 255]));
    }
    Some(Thumbnail {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

unsafe fn read_track(node: &MpvNode) -> Option<Track> {
    let mut kind = None;
    let mut track = Track {
        kind: TrackKind::Audio,
        id: 0,
        title: None,
        language: None,
        external_file: None,
        channels: None,
        codec: String::new(),
        forced: false,
        selected: false,
    };
    for (key, value) in unsafe { items(node) } {
        unsafe {
            match key? {
                "type" => {
                    kind = match text(value)?.as_str() {
                        "audio" => Some(TrackKind::Audio),
                        "sub" => Some(TrackKind::Subtitle),
                        _ => None,
                    }
                }
                "id" if value.format == sys::FORMAT_INT64 => track.id = value.value.int64,
                "title" => track.title = text(value),
                "lang" => track.language = text(value),
                "external-filename" => track.external_file = text(value),
                "demux-channel-count" if value.format == sys::FORMAT_INT64 => {
                    track.channels = Some(value.value.int64);
                }
                "codec" => track.codec = text(value).unwrap_or_default(),
                "forced" if value.format == sys::FORMAT_FLAG => {
                    track.forced = value.value.flag != 0;
                }
                "selected" if value.format == sys::FORMAT_FLAG => {
                    track.selected = value.value.flag != 0;
                }
                _ => {}
            }
        }
    }
    track.kind = kind?;
    Some(track)
}

unsafe fn text(node: &MpvNode) -> Option<String> {
    if node.format != sys::FORMAT_STRING {
        return None;
    }
    let text = unsafe { CStr::from_ptr(node.value.string) }.to_string_lossy();
    (!text.is_empty()).then(|| text.into_owned())
}

/// عضوهای یک آرایه یا نگاشت؛ کلید فقط در نگاشت وجود دارد.
unsafe fn items(node: &MpvNode) -> impl Iterator<Item = (Option<&str>, &MpvNode)> {
    let is_map = node.format == sys::FORMAT_NODE_MAP;
    let list = if is_map || node.format == sys::FORMAT_NODE_ARRAY {
        unsafe { node.value.list.as_ref() }
    } else {
        None
    };
    let count = list.map_or(0, |list| usize::try_from(list.num).unwrap_or(0));
    (0..count).filter_map(move |i| {
        let list = list?;
        unsafe {
            let key = is_map.then(|| CStr::from_ptr(*list.keys.add(i)).to_str().unwrap_or(""));
            Some((key, &*list.values.add(i)))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::{MpvNodeList, MpvNodeValue};
    use std::ffi::c_char;
    use std::ptr;

    /// ساخت نگاشت مثل mpv؛ حافظه در آزمون آزاد نمی‌شود.
    fn map(entries: Vec<(&'static CStr, MpvNode)>) -> MpvNode {
        let (keys, values): (Vec<*const c_char>, Vec<MpvNode>) =
            entries.into_iter().map(|(k, v)| (k.as_ptr(), v)).unzip();
        list(sys::FORMAT_NODE_MAP, values, keys.leak().as_ptr())
    }

    fn list(format: i32, values: Vec<MpvNode>, keys: *const *const c_char) -> MpvNode {
        let list = Box::leak(Box::new(MpvNodeList {
            num: values.len() as i32,
            values: values.leak().as_ptr(),
            keys,
        }));
        MpvNode {
            value: MpvNodeValue { list },
            format,
        }
    }

    fn string(text: &'static CStr) -> MpvNode {
        MpvNode {
            value: MpvNodeValue {
                string: text.as_ptr(),
            },
            format: sys::FORMAT_STRING,
        }
    }

    fn int(value: i64) -> MpvNode {
        MpvNode {
            value: MpvNodeValue { int64: value },
            format: sys::FORMAT_INT64,
        }
    }

    fn flag(value: bool) -> MpvNode {
        MpvNode {
            value: MpvNodeValue {
                flag: i32::from(value),
            },
            format: sys::FORMAT_FLAG,
        }
    }

    #[test]
    fn audio_and_subtitle_tracks_are_read_and_video_is_skipped() {
        let node = list(
            sys::FORMAT_NODE_ARRAY,
            vec![
                map(vec![(c"id", int(1)), (c"type", string(c"video"))]),
                map(vec![
                    (c"id", int(2)),
                    (c"type", string(c"audio")),
                    (c"lang", string(c"per")),
                    (c"title", string(c"دوبله")),
                    (c"selected", flag(true)),
                    (c"demux-fps", int(0)),
                ]),
                map(vec![
                    (c"id", int(1)),
                    (c"type", string(c"sub")),
                    (c"title", string(c"")),
                    (c"selected", flag(false)),
                    (c"external-filename", string(c"D:\\a.srt")),
                ]),
            ],
            ptr::null(),
        );
        let tracks = unsafe { read_tracks(&node) };
        assert_eq!(
            tracks,
            [
                Track {
                    kind: TrackKind::Audio,
                    id: 2,
                    title: Some("دوبله".into()),
                    language: Some("per".into()),
                    external_file: None,
                    channels: None,
                    codec: String::new(),
                    forced: false,
                    selected: true,
                },
                Track {
                    kind: TrackKind::Subtitle,
                    id: 1,
                    title: None,
                    language: None,
                    external_file: Some("D:\\a.srt".into()),
                    channels: None,
                    codec: String::new(),
                    forced: false,
                    selected: false,
                },
            ]
        );
    }

    #[test]
    fn a_value_that_is_not_a_list_has_no_tracks() {
        assert_eq!(unsafe { read_tracks(&int(3)) }, []);
    }
}
