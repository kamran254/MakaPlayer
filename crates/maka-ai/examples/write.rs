//! نوشتن سایه‌زن‌ها در یک پوشه، برای آزمایش با خود mpv:
//! `cargo run -p maka-ai --example write -- پوشه شدت مرز`

use maka_ai::{Finish, Level, second_pass};

fn main() -> std::io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let number = |i: usize| args.get(i).and_then(|a| a.parse().ok());
    let folder = std::path::PathBuf::from(args.first().map_or(".", String::as_str));
    let finish = Finish {
        strength: number(1).unwrap_or(0.6),
        split: number(2).unwrap_or(0.0),
    };
    for level in Level::ALL {
        std::fs::write(
            folder.join(format!("{}.glsl", level.key())),
            level.network(),
        )?;
        let last = folder.join(format!("{}-out.glsl", level.key()));
        std::fs::write(last, level.finish(finish))?;
    }
    std::fs::write(folder.join("second.glsl"), second_pass())
}
