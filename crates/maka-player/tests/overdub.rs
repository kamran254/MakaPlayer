//! صدای دوم باید بعد از شروع، پرش و عوض شدن سرعت با فیلم هم‌زمان بماند.

use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use maka_player::{Overdub, Player, PlayerError};

fn silence(seconds: u32) -> Vec<u8> {
    let samples = 8_000 * seconds;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + samples).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(8_000u32.to_le_bytes());
    wav.extend(8_000u32.to_le_bytes());
    wav.extend(b"\x01\0\x08\0data");
    wav.extend(samples.to_le_bytes());
    wav.resize(wav.len() + samples as usize, 0x80);
    wav
}

#[test]
fn second_sound_follows_the_film() {
    const RATE: u32 = 24_000;
    let folder = tempfile::tempdir().unwrap();
    let film = folder.path().join("film.wav");
    fs::write(&film, silence(120)).unwrap();
    let player = match Player::new(|| {}) {
        Ok(player) => player,
        Err(PlayerError::LibraryMissing(reason)) => {
            eprintln!("skipped, no libmpv: {reason}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            player.poll();
            assert!(Instant::now() < deadline, "{what}");
            thread::sleep(Duration::from_millis(20));
        }
    };
    player.open(&film).unwrap();
    wait("opened", &|| player.status().duration > 0.0);
    player.begin().unwrap();
    player.play().unwrap();

    let asked = Arc::new(AtomicU64::new(0));
    let last = asked.clone();
    let dub = Overdub::start(
        player.clock(),
        120.0,
        RATE,
        Box::new(move |from, out| {
            out.fill(0);
            last.store(from + out.len() as u64, Ordering::Relaxed);
        }),
    );
    let read = || asked.load(Ordering::Relaxed) as f64 / f64::from(RATE);
    let run = |time: u64| {
        for _ in 0..time / 20 {
            player.poll();
            thread::sleep(Duration::from_millis(20));
        }
    };
    let follows = |what: &str| {
        run(1800);
        let (at, _) = player.clock().now().unwrap();
        let (off, read) = (dub.offset().unwrap(), read());
        eprintln!(
            "{what}: at {at:.2}, off {off:.3}, read ahead {:.2}",
            read - at
        );
        assert!(dub.is_running());
        assert!(off.abs() < 0.2, "{what}: {off}");
        // تکه‌ای که دو ثانیه دیگر گفته می‌شود هنوز فرصت رسیدن دارد.
        assert!(read > at - 0.2 && read < at + 2.0, "{what}: {read} {at}");
    };
    follows("start");
    player.seek_to(60.0).unwrap();
    follows("jump");
    player.set_speed(1.5).unwrap();
    follows("faster");
    player.toggle_pause().unwrap();
    run(600);
    let still = read();
    run(400);
    assert!((read() - still).abs() < 0.01);
    player.play().unwrap();
    follows("again");
    let stopping = Instant::now();
    drop(dub);
    eprintln!("stopped in {:?}", stopping.elapsed());
}
