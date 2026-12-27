//! جمله‌های زیرنویس یک فایل را چاپ می‌کند: `dialogue <فایل> [شمارهٔ زیرنویس]`
use std::time::Instant;

use maka_subtitle::Dialogue;

fn main() -> std::io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let file = std::path::PathBuf::from(args.next().expect("نام فایل لازم است"));
    let track = args
        .next()
        .and_then(|n| n.to_str()?.parse().ok())
        .unwrap_or(1);
    let began = Instant::now();
    let mut dialogue = Dialogue::from_video(&file, track, &|| false)?;
    if dialogue.is_empty() {
        dialogue = Dialogue::from_file(&file)?;
    }
    for line in dialogue.lines().iter().take(5) {
        println!("{:8.2} {:8.2}  {}", line.start, line.end, line.text);
    }
    println!("{} جمله در {:?}", dialogue.lines().len(), began.elapsed());
    Ok(())
}
