//! اندازه‌گیری سرعت تحلیل: `cargo run --release -p maka-player --example film_map -- فیلم.mkv`

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maka_player::{Analysis, Finding};

fn main() {
    let file = PathBuf::from(std::env::args_os().nth(1).expect("نشانی فیلم لازم است"));
    let start = Instant::now();
    let counts = Arc::new(Mutex::new((0usize, 0usize, 0.0, 0.0)));
    let seen = counts.clone();
    let analysis = Analysis::start(&file, 300, Default::default(), move |finding| {
        let mut seen = seen.lock().unwrap();
        let now = start.elapsed().as_secs_f64();
        match finding {
            Finding::Frame { index, image, .. } => {
                if index == 134 {
                    let mut ppm = format!("P6 {} {} 255\n", image.width, image.height).into_bytes();
                    ppm.extend(
                        image
                            .rgba
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .flat_map(|p| [p[0], p[1], p[2]]),
                    );
                    std::fs::write(std::env::temp_dir().join("maka-frame.ppm"), ppm).unwrap();
                }
                seen.0 += 1;
                seen.2 = now;
            }
            Finding::Loudness { decibels, .. } => {
                seen.1 += decibels.len();
                seen.3 = now;
            }
            Finding::Speech { .. } | Finding::AllHeard => {}
        }
    });
    while !analysis.is_finished() {
        std::thread::sleep(Duration::from_millis(20));
    }
    let (frames, windows, frames_at, loudness_at) = *counts.lock().unwrap();
    println!("frames {frames} in {frames_at:.1}s, loudness {windows} in {loudness_at:.1}s");
}
