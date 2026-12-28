//! آیا تلویزیون خود فایل را پخش می‌کند، یا کامپیوتر باید آن را تبدیل کند؟
//!
//! جدول‌ها از فهرست قالب‌های سامسونگ (۲۰۱۹ و ۲۰۲۴) آمده‌اند و محتاط‌اند: تلویزیون دربارهٔ
//! صدای ناشناس معمولاً چیزی نمی‌گوید و فیلم را بی‌صدا پخش می‌کند. تصویر ناشناس را خودش رد
//! می‌کند و آن وقت هم می‌شود سراغ تبدیل رفت.

/// آنچه از فایل باید دانست
#[derive(Debug, Clone, Default)]
pub struct Film {
    pub extension: String,
    /// قالب‌ها به نام ffmpeg
    pub video: String,
    pub sound: Option<String>,
    /// بیشتر از ۸ بیت برای هر رنگ
    pub deep: bool,
    /// صدایی که بیننده می‌خواهد همان است که تلویزیون خودش انتخاب می‌کند.
    pub first_sound: bool,
}

/// چرا خود فایل به کار نمی‌آید
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Container,
    Picture,
    Sound,
    OtherSound,
}

const CONTAINERS: &[(&[&str], &[&str])] = &[
    (&["mkv"], &["video/x-matroska", "video/x-mkv"]),
    (&["mp4", "m4v"], &["video/mp4"]),
    (&["webm"], &["video/webm"]),
    (&["avi"], &["video/x-msvideo", "video/avi", "video/x-avi"]),
    (&["mov"], &["video/quicktime", "video/mov"]),
    (
        &["ts", "m2ts", "mts", "tp", "trp"],
        &["video/mp2t", "video/vnd.dlna.mpeg-tts", "video/mpeg"],
    ),
    (&["mpg", "mpeg", "vob"], &["video/mpeg", "video/mp2p"]),
    (&["wmv", "asf"], &["video/x-ms-wmv", "video/x-ms-asf"]),
    (&["flv"], &["video/x-flv"]),
    (&["3gp"], &["video/3gpp"]),
];

const PICTURES: &[&str] = &[
    "h264",
    "hevc",
    "av1",
    "vp9",
    "vp8",
    "mpeg4",
    "msmpeg4v3",
    "msmpeg4v2",
    "mpeg2video",
    "mpeg1video",
];

/// DTS و TrueHD و FLAC در فهرست نیستند.
const SOUNDS: &[&str] = &["aac", "ac3", "eac3", "mp3", "mp2", "opus", "vorbis"];

/// نوع فایل به زبانی که این تلویزیون می‌شناسد، یا دلیل تبدیل. `sink` فهرستی است که خود
/// تلویزیون داده و ممکن است خالی باشد.
pub fn plays(film: &Film, sink: &[String]) -> Result<&'static str, Why> {
    let extension = film.extension.to_ascii_lowercase();
    let (_, names) = CONTAINERS
        .iter()
        .find(|(all, _)| all.contains(&extension.as_str()))
        .ok_or(Why::Container)?;
    if !PICTURES.contains(&film.video.as_str()) || film.deep && film.video == "h264" {
        return Err(Why::Picture);
    }
    if let Some(sound) = &film.sound {
        let raw = sound.starts_with("pcm_");
        // opus و vorbis را فقط در قالب‌های خودشان می‌شناسد.
        let loose = matches!(sound.as_str(), "opus" | "vorbis");
        let home = matches!(extension.as_str(), "webm" | "mkv");
        if !(raw || SOUNDS.contains(&sound.as_str())) || loose && !home {
            return Err(Why::Sound);
        }
        if !film.first_sound {
            return Err(Why::OtherSound);
        }
    }
    let known = names
        .iter()
        .find(|name| sink.iter().any(|s| s.eq_ignore_ascii_case(name)));
    Ok(known.unwrap_or(&names[0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film(extension: &str, video: &str, sound: &str) -> Film {
        Film {
            extension: extension.into(),
            video: video.into(),
            sound: Some(sound.into()),
            deep: false,
            first_sound: true,
        }
    }

    #[test]
    fn usual_films_go_as_they_are_under_the_name_the_tv_uses() {
        let mkv = film("MKV", "hevc", "eac3");
        assert_eq!(plays(&mkv, &[]), Ok("video/x-matroska"));
        assert_eq!(plays(&mkv, &["video/x-mkv".into()]), Ok("video/x-mkv"));
        assert_eq!(plays(&film("mp4", "h264", "aac"), &[]), Ok("video/mp4"));
        assert!(plays(&film("mkv", "h264", "pcm_s16le"), &[]).is_ok());
    }

    #[test]
    fn what_the_tv_would_play_silently_or_not_at_all_is_converted() {
        assert_eq!(plays(&film("mkv", "h264", "dts"), &[]), Err(Why::Sound));
        assert_eq!(plays(&film("mp4", "h264", "opus"), &[]), Err(Why::Sound));
        assert_eq!(
            plays(&film("ogv", "theora", "vorbis"), &[]),
            Err(Why::Container)
        );
        assert_eq!(plays(&film("mkv", "theora", "ac3"), &[]), Err(Why::Picture));
        let mut deep = film("mkv", "h264", "aac");
        deep.deep = true;
        assert_eq!(plays(&deep, &[]), Err(Why::Picture));
        let mut dubbed = film("mkv", "hevc", "ac3");
        dubbed.first_sound = false;
        assert_eq!(plays(&dubbed, &[]), Err(Why::OtherSound));
    }
}
