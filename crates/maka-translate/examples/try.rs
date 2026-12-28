//! ترجمهٔ خط‌های ورودی: `try <پوشهٔ مدل‌ها> <از> <به>`

use std::io::BufRead;
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, from, to] = args.as_slice() else {
        panic!("try <folder> <from> <to>");
    };
    let route = maka_translate::route(from, to).expect("no route");
    let translator = maka_translate::Translator::load(&route, Path::new(folder)).unwrap();
    let started = std::time::Instant::now();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        println!("{line}\n    {}", translator.translate(&line));
    }
    println!("{:?}", started.elapsed());
}
