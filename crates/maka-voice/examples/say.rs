//! `say <پوشهٔ مدل> <man|woman> <پیشوند خروجی> <فایل متن>`: هر سطر متن را در یک فایل WAV می‌گوید.

use std::io::Write;
use std::path::Path;
use std::time::Instant;

use maka_voice::{RATE, Speaker, Voice};

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, model, who, out, text] = args.as_slice() else {
        return Err(std::io::Error::other(
            "say <model> <man|woman> <out> <text>",
        ));
    };
    let start = Instant::now();
    let voice = Voice::load(Path::new(model))?;
    println!("load {:?}", start.elapsed());
    let who = if who == "man" {
        Speaker::Man
    } else {
        Speaker::Woman
    };
    for (n, line) in std::fs::read_to_string(text)?.lines().enumerate() {
        let start = Instant::now();
        let sound = voice.say(line, who);
        let seconds = sound.len() as f32 / RATE as f32;
        println!("{n} {seconds:.1}s in {:?}", start.elapsed());
        let size = u32::try_from(sound.len() * 2).map_err(std::io::Error::other)?;
        let mut file = std::fs::File::create(format!("{out}_{n:02}.wav"))?;
        file.write_all(b"RIFF")?;
        file.write_all(&(36 + size).to_le_bytes())?;
        file.write_all(b"WAVEfmt \x10\0\0\0\x01\0\x01\0")?;
        file.write_all(&RATE.to_le_bytes())?;
        file.write_all(&(RATE * 2).to_le_bytes())?;
        file.write_all(b"\x02\0\x10\0data")?;
        file.write_all(&size.to_le_bytes())?;
        let bytes: Vec<u8> = sound
            .iter()
            .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
            .collect();
        file.write_all(&bytes)?;
    }
    Ok(())
}
