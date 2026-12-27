//! `compare <زیرنویس> <احتمال‌های گفتار f32>`: داوری دربارهٔ هماهنگی یک زیرنویس.
use std::path::Path;

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(subtitle), Some(speech)) = (args.next(), args.next()) else {
        return Ok(());
    };
    let dialogue = maka_subtitle::Dialogue::from_file(Path::new(&subtitle))?;
    let bytes = std::fs::read(speech)?;
    let speech: Vec<f32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    let start = std::time::Instant::now();
    let verdict = maka_subtitle::sync::compare(dialogue.lines(), &speech, 0.032);
    println!(
        "{verdict:?} {} {:?}",
        dialogue.lines().len(),
        start.elapsed()
    );
    Ok(())
}
