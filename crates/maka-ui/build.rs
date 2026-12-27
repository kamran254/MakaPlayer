fn main() {
    slint_build::compile("ui/main.slint").expect("compile ui/main.slint");

    println!("cargo::rerun-if-changed=icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // آیکون و مشخصات فایل اجرایی در ویندوز.
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("icon.ico")
            .set("ProductName", "Maka Player")
            .set("FileDescription", "Maka Player")
            .set("OriginalFilename", "MakaPlayer.exe");
        if cfg!(not(windows)) {
            resource
                .set_windres_path("x86_64-w64-mingw32-windres")
                .set_ar_path("x86_64-w64-mingw32-ar");
        }
        resource.compile().expect("compile Windows resources");
    }
}
