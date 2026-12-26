use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    // پوشه‌ای که mpv.lib (ویندوز) یا libmpv.so در آن است.
    println!("cargo:rerun-if-env-changed=MPV_LIB_DIR");
    if let Ok(dir) = std::env::var("MPV_LIB_DIR") {
        println!("cargo:rustc-link-search=native={dir}");
    }
    let mut builder = CxxQtBuilder::new_qml_module(QmlModule::new("maka").qml_file("qml/main.qml"))
        .qt_module("Network")
        .qt_module("Quick")
        .qt_module("OpenGL")
        .file("src/player.rs")
        .include_dir("cpp")
        .cpp_file("cpp/video_surface.h")
        .cpp_file("cpp/video_surface.cpp");
    // سرآیندهای mpv/client.h و mpv/render_gl.h
    println!("cargo:rerun-if-env-changed=MPV_INCLUDE_DIR");
    if let Ok(dir) = std::env::var("MPV_INCLUDE_DIR") {
        builder = builder.include_dir(dir);
    }
    builder.build();
}
