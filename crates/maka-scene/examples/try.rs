//! نزدیکی هر توصیف به هر تصویر: `try <پوشهٔ مدل> <فایل تصویرهای خام> < توصیف‌ها`

use std::io::BufRead;
use std::path::Path;
use std::time::Instant;

use maka_scene::{Describer, Eye, SIDE};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, pictures] = args.as_slice() else {
        panic!("try <folder> <pictures.rgba>");
    };
    let started = Instant::now();
    let eye = Eye::load(Path::new(folder)).unwrap();
    println!("eye: {:?}", started.elapsed());
    let raw = std::fs::read(pictures).unwrap();
    let started = Instant::now();
    let pictures = raw.as_chunks::<{ SIDE * SIDE * 4 }>().0.iter();
    let seen: Vec<_> = pictures.map(|p| eye.look(p).unwrap()).collect();
    println!("{} pictures: {:?}", seen.len(), started.elapsed());
    let started = Instant::now();
    let describer = Describer::load(Path::new(folder)).unwrap();
    println!("describer: {:?}", started.elapsed());
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let started = Instant::now();
        let wanted = describer.understand(&line).unwrap();
        let near = |s: &Vec<f32>| s.iter().zip(&wanted).map(|(a, b)| a * b).sum::<f32>();
        let marks: Vec<String> = seen.iter().map(|s| format!("{:.4}", near(s))).collect();
        println!("{line}\t{}\t{:?}", marks.join(" "), started.elapsed());
    }
}
