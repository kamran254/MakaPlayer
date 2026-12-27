//! ترک‌ها با libmpv واقعی. اگر libmpv روی دستگاه نباشد، آزمون رد می‌شود.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use maka_player::{Player, PlayerError, Track, TrackKind};

/// ۲ ثانیه سکوت، ۸ بیتی و ۸ کیلوهرتز.
fn write_silence(path: &Path) {
    let samples = 16_000u32;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + samples).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(8_000u32.to_le_bytes());
    wav.extend(8_000u32.to_le_bytes());
    wav.extend([1, 0, 8, 0]);
    wav.extend(b"data");
    wav.extend(samples.to_le_bytes());
    wav.resize(wav.len() + samples as usize, 0x80);
    fs::write(path, wav).unwrap();
}

fn write_subtitle(path: &Path) {
    fs::write(path, "1\n00:00:00,000 --> 00:00:02,000\nسلام\n").unwrap();
}

struct Files {
    _dir: tempfile::TempDir,
    media: PathBuf,
    next: PathBuf,
    extra: PathBuf,
    broken: PathBuf,
}

fn files() -> Files {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    write_silence(&path("قسمت 1.wav"));
    write_silence(&path("قسمت 10.wav"));
    write_subtitle(&path("قسمت 1.fa.srt"));
    write_subtitle(&path("قسمت 10.srt"));
    write_subtitle(&path("other.srt"));
    fs::write(path("broken.srt"), [0, 1, 2]).unwrap();
    Files {
        media: path("قسمت 1.wav"),
        next: path("قسمت 10.wav"),
        extra: path("other.srt"),
        broken: path("broken.srt"),
        _dir: dir,
    }
}

fn player() -> Option<Player> {
    match Player::new(|| {}) {
        Ok(player) => Some(player),
        Err(PlayerError::LibraryMissing(reason)) => {
            eprintln!("skipped, no libmpv: {reason}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// خواندن رویدادها تا برقرار شدن شرط.
fn wait(player: &Player, what: &str, mut done: impl FnMut(&[Track], bool) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let rejected = player.poll().track_rejected;
        let tracks = player.tracks();
        if done(&tracks, rejected) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}: {tracks:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn subtitles(tracks: &[Track]) -> Vec<&Track> {
    tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Subtitle)
        .collect()
}

#[test]
fn subtitles_can_be_found_added_switched_and_turned_off() {
    let Some(player) = player() else { return };
    let files = files();

    player.open(&files.media).unwrap();
    wait(&player, "own subtitle only", |tracks, _| {
        let subtitles = subtitles(tracks);
        subtitles.len() == 1
            && subtitles[0].selected
            && subtitles[0]
                .external_file
                .as_ref()
                .is_some_and(|f| f.ends_with("قسمت 1.fa.srt"))
    });

    player.add_track(TrackKind::Subtitle, &files.extra).unwrap();
    wait(&player, "added and selected", |tracks, _| {
        let subtitles = subtitles(tracks);
        subtitles.len() == 2 && !subtitles[0].selected && subtitles[1].selected
    });

    player.select_track(TrackKind::Subtitle, Some(1)).unwrap();
    wait(&player, "switched back", |tracks, _| {
        let subtitles = subtitles(tracks);
        subtitles[0].selected && !subtitles[1].selected
    });

    player
        .add_track(TrackKind::Subtitle, &files.broken)
        .unwrap();
    wait(&player, "broken file is reported", |_, rejected| rejected);

    player.select_track(TrackKind::Subtitle, None).unwrap();
    wait(&player, "turned off", |tracks, _| {
        subtitles(tracks).iter().all(|t| !t.selected)
    });

    // خاموش بودن در فایل بعدی هم می‌ماند، ولی ترک‌ها تازه‌اند.
    player.open(&files.next).unwrap();
    wait(&player, "next file stays off", |tracks, _| {
        let subtitles = subtitles(tracks);
        subtitles.len() == 1 && !subtitles[0].selected
    });
}
