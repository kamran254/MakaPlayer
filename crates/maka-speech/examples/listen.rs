//! احتمال گفتار در صدای خام ۸ کیلوهرتز ۱۶ بیتی، برای مقایسه با مدل اصلی.
use std::io::{Read, Write};

fn main() -> std::io::Result<()> {
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes)?;
    let samples = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b));
    let heard = maka_speech::Listener::new().feed(samples);
    let out: Vec<u8> = heard.iter().flat_map(|p| p.to_le_bytes()).collect();
    std::io::stdout().write_all(&out)
}
