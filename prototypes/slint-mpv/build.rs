fn main() {
    // پوشه‌ای که mpv.lib (ویندوز) یا libmpv.so در آن است.
    println!("cargo:rerun-if-env-changed=MPV_LIB_DIR");
    if let Ok(dir) = std::env::var("MPV_LIB_DIR") {
        println!("cargo:rustc-link-search=native={dir}");
    }
    slint_build::compile("ui/main.slint").expect("compile ui/main.slint");
}
